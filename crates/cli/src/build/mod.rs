//! `tanda build`: one file with a runtime and a program. docs/decisions/026-one-file-to-give-away.md says why it looks as it does.
mod elf;
pub mod image;
mod pe;
mod resources;

use crate::args::Settings;
use crate::built;
use crate::pack::{Noted, Pack, SECTION};
use crate::run::{self, Failure, Problem, Script};
use image::Target;
use resources::{About, Icon};
use std::path::{Path, PathBuf};
use tanda_core::{Diag, Effect, Error, Need, Sources, Span};
use tanda_host::Project;

/// Why nothing was built: the program, as `tanda check` says it, or something else, in one line
pub enum Wrong {
    Program(Failure),
    Other(String),
}

impl From<String> for Wrong {
    fn from(msg: String) -> Wrong {
        Wrong::Other(msg)
    }
}

pub struct Made {
    pub file: PathBuf,
    pub bytes: usize,
    pub target: Target,
    /// What the user should know, a line each
    pub notes: Vec<String>,
}

pub fn build(script: &Script, set: &Settings) -> Result<Made, Wrong> {
    let mut sources = Sources::new(&*script.text);
    let mut files = Noted { files: Project::new(&set.root, script.file.as_deref()), found: vec![] };
    // On a thread with enough stack, as every run
    let checked = run::guarded(|| {
        let tree = tanda_syntax::load(&mut sources, &mut files)?;
        tanda_check::check_all(&tree, &sources)
    });
    let checked = checked.unwrap_or_else(|panic| Err(vec![Diag::new("P000", Span::default(), format!("error inside of tanda: {panic}"))]));
    let needs = checked.map_err(|diags| Wrong::Program(run::problems(diags, &sources)))?.needs;
    let too_much = |error: Error| Wrong::Program(Problem::error(error, &sources).into());
    run::fits(&needs, set).map_err(too_much)?;

    let (runtime, target) = runtime(set)?;
    let out = output(script, set, target)?;
    let file = out.file_name().and_then(|n| n.to_str()).ok_or("the name of the file is not valid text".to_string())?;
    let stem = if target.is_windows() { &file[..file.len() - 4] } else { file };
    let name = set.build.name.as_deref().unwrap_or(stem);
    if name.chars().any(char::is_control) || name.chars().count() > 100 {
        return Err("a name is one line of at most 100 characters".to_string().into());
    }
    let numbers = set.build.version.as_deref().map(version).transpose()?;
    let icon = match &set.build.icon {
        Some(path) => Some(Icon::read(&read(path)?).map_err(|why| format!("{}: {why}", path.display()))?),
        None => None,
    };
    if !target.is_windows() && (icon.is_some() || set.build.no_console) {
        return Err(format!("--icon and --no-console are for Windows, and this file is for {}", target.name()).into());
    }
    let keep = [&script.file, &set.build.icon, &set.build.runtime].into_iter().flatten().cloned();
    let used = files.found.iter().map(|f| set.root.join(&f.name));
    not_over(&out, keep.chain(used).chain(std::env::current_exe()))?;

    let pack = Pack {
        name: name.into(),
        version: set.build.version.clone().unwrap_or_default(),
        console: !set.build.no_console,
        own_folder: set.build.own_folder,
        set: set.clone(),
        text: script.text.clone(),
        main: sources.name(0).into(),
        files: files.found,
    };
    let version = Some(pack.version.as_str()).filter(|v| !v.is_empty()).unwrap_or("0.0.0");
    let about = About { icon, name, version, numbers: numbers.unwrap_or_default(), file };
    let image = join(runtime, target, pack.bytes()?, &about, pack.console).map_err(|why| format!("this runtime cannot be used: {why}"))?;
    write(&out, &image).map_err(|e| format!("{}: {e}", out.display()))?;

    let mut notes = without_permission(&needs, set);
    if cfg!(windows) && !target.is_windows() {
        notes.push(format!("on Linux, allow it to run first: chmod +x {file}"));
    }
    Ok(Made { file: out, bytes: image.len(), target, notes })
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The bytes of the runtime, and which system it is for: this `tanda`, or the one that the user named
fn runtime(set: &Settings) -> Result<(Vec<u8>, Target), String> {
    let (here, wanted) = (Target::here(), set.build.target);
    let path = match (&set.build.runtime, wanted) {
        (Some(path), _) => path.clone(),
        (None, None) if here.is_none() => {
            return Err("programs are built for Windows and Linux: give --target and --runtime, see tanda --help".into())
        }
        (None, Some(target)) if here != wanted => {
            let version = env!("CARGO_PKG_VERSION");
            let file = if target.is_windows() { "tanda.exe" } else { "tanda" };
            return Err(format!(
                "for {} give --runtime FILE: the {file} of version {version} for {}. Nothing is downloaded",
                target.name(),
                target.package()
            ));
        }
        _ => std::env::current_exe().map_err(|e| format!("tanda cannot find its own file: {e}"))?,
    };
    let bytes = read(&path)?;
    let refuse = |why: String| format!("{} cannot be the runtime: {why}", path.display());
    let (target, _) = image::sections(&mut image::of_bytes(&bytes))
        .ok_or_else(|| refuse("it is not a program for windows-x64, linux-x64 or linux-arm64, or its table of sections is gone".into()))?;
    if let Some(wanted) = wanted.filter(|wanted| *wanted != target) {
        return Err(refuse(format!("it is for {}, and not for {}", target.name(), wanted.name())));
    }
    let mark = image::section(&mut image::of_bytes(&bytes), built::MARK_SECTION).ok_or_else(|| refuse("it is not tanda".into()))?;
    built::is_runtime(&mark).map_err(refuse)?;
    Ok((bytes, target))
}

/// Where the file goes. Without `-o` it has the name of the program and lies in the current folder.
fn output(script: &Script, set: &Settings, target: Target) -> Result<PathBuf, String> {
    let mut out = match (&set.build.out, &script.file) {
        (Some(out), _) => out.clone(),
        (None, Some(file)) => file.file_stem().map(PathBuf::from).unwrap_or_default(),
        (None, None) => return Err("say which file to make: -o NAME".into()),
    };
    let exe = out.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if target.is_windows() && !exe && out.file_name().is_some() {
        out.as_mut_os_string().push(".exe");
    }
    if out.file_name().is_none() || out.is_dir() {
        return Err(format!("{} is a folder: give the file a name with -o", out.display()));
    }
    Ok(out)
}

/// What went into the file is not lost by a wrong `-o`.
fn not_over(out: &Path, all: impl Iterator<Item = PathBuf>) -> Result<(), String> {
    let Ok(place) = out.canonicalize() else { return Ok(()) };
    match all.into_iter().any(|path| path.canonicalize().is_ok_and(|path| path == place)) {
        true => Err(format!("{} is needed to build it, and would be lost: give another name with -o", out.display())),
        false => Ok(()),
    }
}

/// One to four numbers, as Windows keeps them
fn version(text: &str) -> Result<[u16; 4], String> {
    let numbers: Option<Vec<u16>> = text.split('.').map(|n| n.parse().ok().filter(|_| n.bytes().all(|c| c.is_ascii_digit()))).collect();
    let numbers = numbers
        .filter(|list| list.len() <= 4)
        .ok_or(format!("--app-version needs up to four numbers to 65535, such as 1.2.3, and not {text}"))?;
    let mut out = [0; 4];
    out[..numbers.len()].copy_from_slice(&numbers);
    Ok(out)
}

fn join(mut runtime: Vec<u8>, target: Target, pack: Vec<u8>, about: &About, console: bool) -> Result<Vec<u8>, String> {
    let broken = || "its mark is not where it should be".to_string();
    let (_, all) = image::sections(&mut image::of_bytes(&runtime)).ok_or_else(broken)?;
    let mark = all.iter().find(|s| s.name == built::MARK_SECTION).ok_or_else(broken)?;
    *runtime.get_mut(mark.at as usize + built::KIND).ok_or_else(broken)? = built::PROGRAM;
    if !target.is_windows() {
        elf::add(&mut runtime, SECTION, &pack)?;
        return Ok(runtime);
    }
    let mut exe = pe::Exe::open(runtime)?;
    exe.section(SECTION, pack)?;
    exe.resources(|place| resources::section(about, place))?;
    if !console {
        exe.without_console();
    }
    Ok(exe.finish())
}

/// Through another file beside it, so that there is never half a program.
fn write(out: &Path, image: &[u8]) -> std::io::Result<()> {
    let mut name = out.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let new = out.with_file_name(name);
    let done = std::fs::write(&new, image).and_then(|()| may_run(&new)).and_then(|()| std::fs::rename(&new, out));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

#[cfg(unix)]
fn may_run(file: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // Who may read it may run it, as a compiler leaves it.
    let mode = std::fs::metadata(file)?.permissions().mode();
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(mode | (mode & 0o444) >> 2))
}
#[cfg(not(unix))]
fn may_run(_: &Path) -> std::io::Result<()> {
    Ok(())
}

/// The program says that it uses all of a kind, and the user allowed nothing of it: each use will fail, and nobody can allow it later.
fn without_permission(needs: &[Need], set: &Settings) -> Vec<String> {
    let nothing = |effect| match effect {
        Effect::Exec => set.exec.is_none(),
        Effect::Net => set.net.is_none(),
        Effect::Env => set.env.is_none(),
        Effect::Lib => set.lib.is_none(),
        Effect::Write => set.read_only && set.write.is_empty(),
        Effect::Read | Effect::None => false,
    };
    let mut out: Vec<String> = vec![];
    for need in needs.iter().filter(|need| need.scope.is_empty() && nothing(need.effect)) {
        let word = need.effect.word();
        let what = if need.effect == Effect::Write { "--read-only forbids it".into() } else { format!("--allow-{word} was not given") };
        let line = format!("the program declares {word}, and {what}, so the built one will fail when it uses it");
        if !out.contains(&line) {
            out.push(line);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(version("1.2.3"), Ok([1, 2, 3, 0]));
        assert_eq!(version("65535"), Ok([65535, 0, 0, 0]));
        for bad in ["", "1.", "1.2.3.4.5", "65536", "+1", "1.2-beta", "v1"] {
            assert!(version(bad).is_err(), "{bad}");
        }
    }

    /// The runtimes of both systems, from the same parts. The real ones are in tests/binary/build.rs.
    #[test]
    fn a_program_goes_into_both_formats() {
        let about = About { icon: None, name: "a", version: "1", numbers: [1, 0, 0, 0], file: "a" };
        for (runtime, target) in [
            (pe::tests::small(built::MARK_TEXT.as_bytes()), Target::WindowsX64),
            (elf::tests::small(built::MARK_TEXT.as_bytes(), 62), Target::LinuxX64),
            (elf::tests::small(built::MARK_TEXT.as_bytes(), 183), Target::LinuxArm64),
        ] {
            let make = || join(runtime.clone(), target, b"pack".to_vec(), &about, true).unwrap();
            let made = make();
            assert_eq!(made, make());
            assert_eq!(image::sections(&mut image::of_bytes(&made)).unwrap().0, target);
            assert_eq!(image::section(&mut image::of_bytes(&made), SECTION).unwrap(), b"pack");
            let mark = image::section(&mut image::of_bytes(&made), built::MARK_SECTION).unwrap();
            assert!(built::is_runtime(&mark).unwrap_err().contains("already"));
        }
    }
}
