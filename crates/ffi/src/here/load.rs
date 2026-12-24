//! Finds functions in libraries. What was loaded stays loaded: a library may have started threads, or given out addresses.
use crate::{fail, identity, Address, Going, Identity, Library, Runs};
use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hasher};
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::time::Duration;
use tanda_core::foreign::{whole, ENDINGS};
use tanda_core::Error;

#[derive(Default)]
struct Known {
    /// What the system calls the library
    handle: usize,
    /// None for a library of the system
    stamp: Option<Stamp>,
    functions: HashMap<String, usize>,
}

/// What a file was when it was loaded
struct Stamp {
    quick: Quick,
    hash: u64,
}

/// Seen without reading it
struct Quick {
    /// With the time of its last change, which a program cannot set back
    file: Option<Identity>,
    len: u64,
}

impl Quick {
    fn of(path: &Path) -> std::io::Result<Quick> {
        Ok(Quick { file: identity(path), len: std::fs::metadata(path)?.len() })
    }
}

impl Stamp {
    fn of(path: &Path) -> std::io::Result<Stamp> {
        Ok(Stamp { quick: Quick::of(path)?, hash: hash(path)? })
    }

    /// Does the file have the same contents? One that was put back is the same.
    fn holds(&mut self, path: &Path) -> std::io::Result<bool> {
        let now = Quick::of(path)?;
        if !self.quick.file.zip(now.file).is_some_and(|(then, now)| then.is_untouched(&now)) {
            if now.len != self.quick.len || hash(path)? != self.hash {
                return Ok(false);
            }
            self.quick = now;
        }
        Ok(true)
    }
}

/// With a key that only this process knows, so that nobody can make another file that has the same.
fn hash(path: &Path) -> std::io::Result<u64> {
    static KEY: OnceLock<RandomState> = OnceLock::new();
    let (mut file, mut buf, mut state) = (std::fs::File::open(path)?, vec![0; 1 << 16], KEY.get_or_init(RandomState::new).build_hasher());
    loop {
        match file.read(&mut buf) {
            Ok(0) => return Ok(state.finish()),
            Ok(n) => state.write(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

fn replaced(lib: &str) -> Error {
    fail(format!("{lib} was replaced after it was loaded: start the server again, or the program when it is no server"))
}

static KNOWN: Mutex<BTreeMap<String, Known>> = Mutex::new(BTreeMap::new());
/// Held while one is loaded, which runs its own code for as long as that takes. Functions that are known already do not wait for it.
static LOADING: Mutex<()> = Mutex::new(());

/// The address of a function when its library is there already, and has not changed since
fn known(key: &str, library: Library, lib: &str, name: &str) -> Result<Option<Address>, Error> {
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(it) = known.get_mut(key) else { return Ok(None) };
    if let (Library::File(path), Some(stamp)) = (library, it.stamp.as_mut()) {
        match stamp.holds(path) {
            Ok(true) => {}
            Ok(false) => return Err(replaced(lib)),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Err(fail(format!("{lib} was removed after it was loaded: put it back, or start again without it")))
            }
            Err(e) => return Err(unread(lib, e)),
        }
    }
    Ok(it.functions.get(name).map(|&function| Address { function, library: it.handle }))
}

pub fn is_loaded(path: &Path) -> bool {
    let Some(file) = identity(path) else { return false };
    let known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let is = |k: &Known| k.stamp.as_ref().and_then(|s| s.quick.file).is_some_and(|f| f.is_file(&file));
    known.values().any(is)
}

fn unread(lib: &str, e: std::io::Error) -> Error {
    fail(format!("cannot read {lib}: {e}"))
}

/// Nobody knows how long another library takes, so whoever waits for it asks `going` whether to go on.
fn turn(going: Going) -> Result<MutexGuard<'static, ()>, Error> {
    loop {
        match LOADING.try_lock() {
            Ok(one) => return Ok(one),
            Err(TryLockError::Poisoned(one)) => return Ok(one.into_inner()),
            Err(TryLockError::WouldBlock) => going()?,
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The address of a function. The library is loaded the first time, which runs its own code for that.
pub fn find(library: Library, lib: &str, name: &str, runs: Runs, going: Going) -> Result<Address, Error> {
    let lib = &*whole(lib);
    // A path has a sign that no name has, so the two cannot be mixed up.
    let key = match library {
        Library::Name(name) => name,
        Library::File(path) => {
            path.to_str().filter(|p| crate::is_path(p)).ok_or_else(|| fail(format!("{lib} is not a path that can be used")))?
        }
    };
    if key.is_empty() || key.contains('\0') || name.contains('\0') {
        return Err(fail("the name of the library is empty or has a zero character"));
    }
    if let Some(address) = known(key, library, lib, name)? {
        return Ok(address);
    }
    let _one = turn(going)?;
    // Another thread may have loaded it meanwhile.
    if let Some(address) = known(key, library, lib, name)? {
        return Ok(address);
    }
    let all = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let loaded = all().get(key).map(|k| k.handle);
    let handle = match loaded {
        Some(handle) => handle,
        None => {
            let (handle, stamp) = load(library, lib, runs)?;
            all().insert(key.to_string(), Known { handle, stamp, functions: HashMap::new() });
            handle
        }
    };
    let function = system::function(handle, name).ok_or_else(|| fail(format!("{lib} has no function {name:?}")))?;
    if let Some(known) = all().get_mut(key) {
        known.functions.insert(name.to_string(), function);
    }
    Ok(Address { function, library: handle })
}

fn load(library: Library, lib: &str, runs: Runs) -> Result<(usize, Option<Stamp>), Error> {
    let Library::File(path) = library else { return Ok((system::load(library, lib, runs)?, None)) };
    if !path.exists() {
        return Err(absent(path, lib));
    }
    // Windows would open a file without the dot, and perhaps give it another ending.
    if cfg!(windows) && lib.ends_with(['.', ' ']) {
        return Err(fail(format!("{lib} ends in a dot or space, which Windows drops")));
    }
    let mut stamp = Stamp::of(path).map_err(|e| unread(lib, e))?;
    // A system gives what it has in memory for any name of a file.
    let other = |s: &Stamp| s.quick.file.zip(stamp.quick.file).is_some_and(|(a, b)| a.is_file(&b)) && s.hash != stamp.hash;
    if KNOWN.lock().unwrap_or_else(PoisonError::into_inner).values().any(|k| k.stamp.as_ref().is_some_and(other)) {
        return Err(replaced(lib));
    }
    let handle = system::load(library, lib, runs)?;
    match stamp.holds(path).map_err(|e| unread(lib, e))? {
        true => Ok((handle, Some(stamp))),
        false => Err(replaced(lib)),
    }
}

/// Nothing is there, and nothing else is taken instead. But it can be said.
fn absent(path: &Path, shown: &str) -> Error {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let near = |name: &str| (path.with_file_name(name).is_file(), format!("{}{name}", &shown[..shown.len() - tail(shown)]));
    if let (true, other) = near(&format!("lib{name}")) {
        return fail(format!("there is no {shown}, but there is {other}: rename it, because a library is never searched for"));
    }
    if let Some(stem) = ENDINGS.iter().find_map(|end| name.strip_suffix(end)).filter(|s| !s.is_empty() && !s.contains('.')) {
        if let (true, other) = near(&format!("{stem}{}", std::env::consts::DLL_SUFFIX)) {
            let short = near(stem).1;
            return fail(format!("there is no {shown}, but there is {other}: write {short}, which is the right file on every system"));
        }
    }
    fail(format!("there is no {shown}"))
}

/// The length of the last part of a path as it was written
fn tail(shown: &str) -> usize {
    shown.len() - shown.rfind(|c| c == '/' || (cfg!(windows) && c == '\\')).map_or(0, |at| at + 1)
}

#[cfg(windows)]
mod system {
    use crate::{fail, Library, Runs};
    use std::ffi::{CString, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;
    use std::ptr::null_mut;
    use tanda_core::Error;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_BAD_EXE_FORMAT, ERROR_DLL_INIT_FAILED, ERROR_MOD_NOT_FOUND};
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    /// The file in System32. With a name alone, Windows would give back any library with this name that is loaded already, wherever it
    /// came from. Only the names of API sets are no files, and belong to Windows.
    fn locate(name: &str) -> Option<OsString> {
        let mut text = [0; 1024];
        // SAFETY: `text` has room for as many units as the call is told.
        let len = unsafe { GetSystemDirectoryW(text.as_mut_ptr(), text.len() as u32) } as usize;
        let folder = PathBuf::from(OsString::from_wide(text.get(..len)?));
        let file = if name.contains('.') { name.to_string() } else { format!("{name}.dll") };
        let path = folder.join(&file);
        let set = ["api-ms-", "ext-ms-"].iter().any(|s| file.to_ascii_lowercase().starts_with(s));
        match path.is_file() {
            true => Some(path.into_os_string()),
            false => set.then(|| file.into()),
        }
    }

    /// A name only in System32, and never in the folder of the program, the current one or those of PATH.
    pub fn load(library: Library, shown: &str, runs: Runs) -> Result<usize, Error> {
        let (name, flags) = match library {
            Library::Name(name) => {
                let path = locate(name).ok_or_else(|| fail(format!("there is no library {name:?} in the folder of the system")))?;
                (path, LOAD_LIBRARY_SEARCH_SYSTEM32)
            }
            // What the library itself needs may stand next to it.
            Library::File(path) => {
                let path = std::path::absolute(path).map_err(|e| fail(format!("cannot load {shown}: {e}")))?;
                (path.into_os_string(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)
            }
        };
        let wide: Vec<u16> = name.encode_wide().chain([0]).collect();
        runs(true);
        // SAFETY: `wide` ends in a zero and lives until the end of the call, and the second argument has to be null. The code that the
        // library runs when it is loaded is what the user allowed.
        let (handle, error) = unsafe {
            let handle = LoadLibraryExW(wide.as_ptr(), null_mut(), flags);
            (handle as usize, GetLastError())
        };
        if handle != 0 {
            return Ok(handle);
        }
        // With this one its code ran, and said that it does not want to be loaded.
        if error != ERROR_DLL_INIT_FAILED {
            runs(false);
        }
        Err(fail(match error {
            ERROR_MOD_NOT_FOUND => format!("{shown} is not there, or it needs another library that is missing"),
            ERROR_BAD_EXE_FORMAT => format!("{shown} is not a library for this processor"),
            _ => format!("cannot load {shown}: error {error} of Windows"),
        }))
    }

    pub fn function(handle: usize, name: &str) -> Option<usize> {
        let name = CString::new(name).ok()?;
        // SAFETY: the handle is of a library that is never freed, and the name ends in a zero.
        unsafe { GetProcAddress(handle as _, name.as_ptr().cast()) }.map(|f| f as usize)
    }
}

#[cfg(not(windows))]
mod system {
    use crate::{fail, Library, Runs};
    use std::ffi::{CStr, CString};
    use std::path::{Path, PathBuf};
    use tanda_core::Error;

    /// Where distributions keep libraries. The loader would also look into LD_LIBRARY_PATH, and into the current folder when that has an
    /// empty part, so it is only given whole paths.
    const FOLDERS: [&str; 9] = [
        "/lib/x86_64-linux-gnu",
        "/usr/lib/x86_64-linux-gnu",
        "/lib64",
        "/usr/lib64",
        "/lib",
        "/usr/lib",
        "/usr/local/lib/x86_64-linux-gnu",
        "/usr/local/lib64",
        "/usr/local/lib",
    ];

    fn locate(name: &str) -> Result<PathBuf, Error> {
        if let Some(found) = FOLDERS.iter().map(|f| Path::new(f).join(name)).find(|p| p.is_file()) {
            return Ok(found);
        }
        let mut near: Vec<String> = vec![];
        let begins = [format!("lib{name}.so"), format!("{name}.so")];
        for entry in FOLDERS.iter().filter_map(|f| std::fs::read_dir(f).ok()).flatten().flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            if begins.iter().any(|b| file.starts_with(b.as_str())) && !near.contains(&file) {
                near.push(file);
            }
        }
        near.sort();
        near.truncate(5);
        let hint = if near.is_empty() { String::new() } else { format!(": there is {}", near.join(", ")) };
        Err(fail(format!("there is no library {name:?} in the folders of the system{hint}")))
    }

    pub fn load(library: Library, shown: &str, runs: Runs) -> Result<usize, Error> {
        let path = match library {
            Library::Name(name) => locate(name)?,
            Library::File(path) => std::path::absolute(path).map_err(|e| fail(format!("cannot load {shown}: {e}")))?,
        };
        let path = path.to_str().and_then(|p| CString::new(p).ok()).ok_or_else(|| fail(format!("cannot load {shown}")))?;
        runs(true);
        // SAFETY: the path ends in a zero. The code that the library runs when it is loaded is what the user allowed. The text of
        // `dlerror` belongs to this thread and is copied before anything else can change it.
        unsafe {
            let handle = libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if !handle.is_null() {
                return Ok(handle as usize);
            }
            let why = libc::dlerror();
            let why = if why.is_null() { "no reason".into() } else { CStr::from_ptr(why).to_string_lossy().replace('\n', " ") };
            // Whatever is missing is noticed before any code runs.
            runs(false);
            Err(fail(format!("cannot load {shown}: {why}")))
        }
    }

    pub fn function(handle: usize, name: &str) -> Option<usize> {
        let name = CString::new(name).ok()?;
        // SAFETY: the handle is of a library that is never closed, and the name ends in a zero.
        let address = unsafe { libc::dlsym(handle as *mut libc::c_void, name.as_ptr()) };
        (!address.is_null()).then_some(address as usize)
    }
}
