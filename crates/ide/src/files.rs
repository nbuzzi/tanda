//! The files of the open folder: list, read, write, create, rename, remove, bring back.
use crate::disk::{self, fault, Dir, Root, TEMP};
use crate::protocol::{limit, Fault};
use crate::tree::{inner, Place};
use serde_json::{json, Value as Json};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use xxhash_rust::xxh3::{xxh3_128, Xxh3};

const MARK: &str = "\u{feff}";

pub fn large(name: &str) -> Fault {
    Fault::new("E_TOO_LARGE", format!("over the limit {name}")).data(json!({"limit": name, "most": limit(name)}))
}

/// Names the content. It is no protection against somebody who looks for two files with the same one, who could only fool himself.
fn version(bytes: &[u8]) -> String {
    format!("{:032x}", xxh3_128(bytes))
}

/// Of a file of any size, without having it in memory.
fn version_of(mut file: File) -> io::Result<String> {
    let (mut state, mut buffer) = (Xxh3::new(), vec![0; 1 << 16]);
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(format!("{:032x}", state.digest128())),
            Ok(n) => state.update(&buffer[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

pub fn list(root: &Root, path: &str) -> Result<Json, Fault> {
    let dir = root.dir(path)?;
    let place = Place::at(root, &dir.real);
    let most = limit("listEntries");
    let (mut found, mut more) = (vec![], false);
    for entry in dir.entries().map_err(|e| fault(&e))? {
        let entry = entry.map_err(|e| fault(&e))?;
        let file_name = entry.file_name();
        if file_name.to_string_lossy().starts_with(TEMP) {
            continue;
        }
        if found.len() == most {
            more = true;
            break;
        }
        // Gone in this moment
        let Ok(kind) = entry.file_type() else { continue };
        let name = file_name.to_string_lossy().into_owned();
        let shown = if path.is_empty() { name.clone() } else { format!("{path}/{name}") };
        // The name has to be one that the other calls take, or nothing would work with it.
        let usable = file_name.to_str().is_some_and(|name| crate::paths::parts(name).is_ok());
        let mut out = json!({"name": name, "path": shown, "kind": "other", "quiet": false});
        let mut folder = false;
        if usable && kind.is_symlink() {
            let to = root.end_of(&shown);
            folder = to == "folder";
            out["kind"] = "link".into();
            out["to"] = to.into();
        } else if usable && kind.is_dir() {
            folder = true;
            out["kind"] = "folder".into();
        } else if usable && kind.is_file() {
            out["kind"] = "file".into();
            out["size"] = entry.metadata().map_or(0, |m| m.len()).into();
        }
        // For Git a link is a file.
        let real = place.real.join(&file_name);
        out["quiet"] = (name.starts_with('.') || inner(root, &real) || place.ignores(&real, folder && !kind.is_symlink())).into();
        found.push(((out["kind"] != "folder", name.to_lowercase(), name), out));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(json!({"entries": found.into_iter().map(|(_, entry)| entry).collect::<Vec<_>>(), "more": more}))
}

/// Not longer than what the IDE reads.
fn content(file: File) -> Result<Vec<u8>, Fault> {
    let most = limit("fileBytes");
    if file.metadata().map_err(|e| fault(&e))?.len() > most as u64 {
        return Err(large("fileBytes"));
    }
    let mut bytes = vec![];
    file.take(most as u64 + 1).read_to_end(&mut bytes).map_err(|e| fault(&e))?;
    if bytes.len() > most {
        return Err(large("fileBytes"));
    }
    Ok(bytes)
}

pub fn read(root: &Root, path: &str) -> Result<Json, Fault> {
    let bytes = content(root.file(path)?)?;
    let writable = root.parent(path, true).is_ok_and(|(dir, name)| dir.free(root, &name).is_ok() && dir.writable(&name));
    let version = version(&bytes);
    let no = |why| Fault::new("E_NOT_TEXT", why);
    let text = String::from_utf8(bytes).map_err(|_| no("this is not UTF-8"))?;
    if text.contains('\0') {
        return Err(no("this has a zero character, as only data has"));
    }
    let (mark, text) = match text.strip_prefix(MARK) {
        Some(rest) => (true, rest),
        None => (false, &*text),
    };
    Ok(json!({"path": path, "text": text, "mark": mark, "version": version, "writable": writable}))
}

/// A name for an unfinished file, that nobody else has.
fn temp() -> OsString {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    format!("{TEMP}ide-{}-{}", std::process::id(), COUNT.fetch_add(1, Relaxed)).into()
}

/// The place that was changed, and the version that it has now.
pub fn write(root: &Root, path: &str, text: &str, mark: bool, old: Option<&str>) -> Result<(PathBuf, String), Fault> {
    if text.contains('\0') {
        return Err(Fault::new("E_INPUT", "a text cannot have a zero character"));
    }
    let bytes = [if mark { MARK } else { "" }, text].concat().into_bytes();
    if bytes.len() > limit("fileBytes") {
        return Err(large("fileBytes"));
    }
    let (dir, name) = root.parent(path, true)?;
    dir.free(root, &name)?;
    same(&dir, &name, old)?;
    let temp = temp();
    let write = || -> Result<(), Fault> {
        let mut file = dir.create(&temp, old.is_some()).map_err(|e| fault(&e))?;
        let there = dir.look(&name)?;
        if let Some(meta) = &there {
            if !dir.writable(&name) {
                return Err(Fault::new("E_IO", "this file can only be read"));
            }
            like(&file, meta).map_err(|e| fault(&e))?;
        }
        file.write_all(&bytes).and_then(|()| file.sync_all()).map_err(|e| fault(&e))?;
        drop(file);
        // Writing takes a moment. The last look is as late as it can be.
        same(&dir, &name, old)?;
        match there {
            Some(_) => dir.replace(&temp, &name),
            None => dir.move_to(&temp, &dir, &name),
        }
        .map_err(|e| fault(&e))
    };
    write().inspect_err(|_| drop(dir.delete_file(&temp)))?;
    Ok((dir.real.join(&name), version(&bytes)))
}

/// Is it still what the text was made from?
fn same(dir: &Dir, name: &OsStr, old: Option<&str>) -> Result<(), Fault> {
    let changed = |version: Option<String>| Fault::new("E_CHANGED", "the file has another version").data(json!({"version": version}));
    match (dir.file(name)?, old) {
        (None, None) => Ok(()),
        (Some(_), None) => Err(Fault::new("E_EXISTS", "there is a file with this name")),
        (None, Some(_)) => Err(changed(None)),
        (Some(file), Some(old)) => {
            let now = version_of(file).map_err(|e| fault(&e))?;
            if now == old {
                Ok(())
            } else {
                Err(changed(Some(now)))
            }
        }
    }
}

/// The rights of the old file for the new one.
#[cfg(unix)]
fn like(file: &File, old: &fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::{fchown, MetadataExt};
    // Only root may give files away, and a group only who belongs to it.
    let _ = fchown(file, Some(old.uid()), Some(old.gid())).or_else(|_| fchown(file, None, Some(old.gid())));
    file.set_permissions(old.permissions())
}
#[cfg(not(unix))]
fn like(_: &File, _: &fs::Metadata) -> io::Result<()> {
    Ok(())
}

pub fn create(root: &Root, path: &str, folder: bool) -> Result<PathBuf, Fault> {
    let (dir, name) = root.parent_made(path)?;
    dir.free(root, &name)?;
    match folder {
        true => dir.make_folder(&name),
        false => dir.create(&name, false).map(drop),
    }
    .map_err(|e| fault(&e))?;
    Ok(dir.real.join(name))
}

/// Both places.
pub fn rename(root: &Root, from: &str, to: &str) -> Result<[PathBuf; 2], Fault> {
    if to.strip_prefix(from).is_some_and(|rest| rest.starts_with('/')) {
        return Err(Fault::new("E_INPUT", "a folder cannot go into itself"));
    }
    let (a, old) = root.parent(from, false)?;
    a.free(root, &old)?;
    if a.look(&old)?.is_none() {
        return Err(Fault::new("E_NOT_FOUND", "this is not there"));
    }
    let (b, _) = root.parent_made(to)?;
    // As it is written, because another case of the letters is what somebody may want.
    let new = OsString::from(to.rsplit('/').next().unwrap_or(to));
    b.free(root, &new)?;
    a.move_to(&old, &b, &new).map_err(|e| fault(&e))?;
    Ok([a.real.join(old), b.real.join(new)])
}

/// Something that was removed and can come back.
pub struct Kept {
    path: String,
    file: PathBuf,
}

/// `keep` is a place outside of the folder, on whatever disk. None: it goes away for good.
pub fn remove(root: &Root, path: &str, keep: Option<PathBuf>) -> Result<(PathBuf, Option<Kept>), Fault> {
    let (dir, name) = root.parent(path, false)?;
    dir.free(root, &name)?;
    if dir.look(&name)?.is_none() {
        return Err(Fault::new("E_NOT_FOUND", "this is not there"));
    }
    let real = dir.real.join(&name);
    let Some(keep) = keep else {
        dir.delete(&name).map_err(|e| fault(&e))?;
        return Ok((real, None));
    };
    let way = dir.way(&name);
    measure(&way, &mut 0)?;
    carry(&way, &keep).map_err(|e| fault(&e))?;
    Ok((real, Some(Kept { path: path.into(), file: keep })))
}

/// Not over the limit?
fn measure(path: &Path, sum: &mut u64) -> Result<(), Fault> {
    let meta = fs::symlink_metadata(path).map_err(|e| fault(&e))?;
    if meta.is_dir() {
        for entry in fs::read_dir(path).map_err(|e| fault(&e))? {
            measure(&entry.map_err(|e| fault(&e))?.path(), sum)?;
        }
    } else if meta.is_file() {
        *sum += meta.len();
    }
    if *sum > limit("removedBytes") as u64 {
        return Err(large("removedBytes"));
    }
    Ok(())
}

/// A rename, or on another disk a copy. The old one goes away when the copy is whole.
fn carry(from: &Path, to: &Path) -> io::Result<()> {
    match disk::move_new(from, to) {
        // 17 is what Windows says about it.
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices || (cfg!(windows) && e.raw_os_error() == Some(17)) => {
            if let Err(e) = copy(from, to) {
                let _ = disk::delete(to);
                return Err(e);
            }
            disk::delete(from)
        }
        end => end,
    }
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.is_symlink() {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(fs::read_link(from)?, to);
        #[cfg(not(unix))]
        return Err(io::Error::other("a link cannot be kept on another disk"));
    }
    if meta.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        return fs::set_permissions(to, meta.permissions());
    }
    if !meta.is_file() {
        return Err(io::Error::other("this is neither a file nor a folder, and cannot be kept"));
    }
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::copy(from, to)?;
    File::options().write(true).open(to).and_then(|f| f.set_modified(meta.modified()?)).or(Ok(()))
}

pub fn restore(root: &Root, kept: &Kept) -> Result<(PathBuf, String), Fault> {
    let (dir, name) = root.parent_made(&kept.path)?;
    if dir.look(&name)?.is_some() {
        return Err(Fault::new("E_EXISTS", "there is something with this name again"));
    }
    carry(&kept.file, &dir.way(&name)).map_err(|e| fault(&e))?;
    Ok((dir.real.join(name), kept.path.clone()))
}
