//! The program as code that LLVM makes, for who asks for it: `tanda-llvm` writes the IR in the text form of LLVM, an installed `clang`
//! makes a shared library of it, and this loads it. Building Tanda needs no LLVM.
//!
//! What `clang` gets to see is made only by `tanda-llvm`, in a new folder that nobody else can write into, and the folder is removed as
//! soon as the library is loaded: nothing is ever used a second time. `clang` is looked for only in folders that the program cannot
//! write into, gets none of the variables of the process, and runs in that folder.
use std::path::{Path, PathBuf};
use tanda_core::Error;

/// Whether there is such code for this system
pub const SUPPORTED: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));

/// The variable that names the `clang` to use, with its full path
pub const CLANG: &str = "TANDA_CLANG";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub use linux::{find_clang, Library};
#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
pub use other::{find_clang, Library};

fn no(message: impl std::fmt::Display) -> Error {
    Error::new("R009", format!("--llvm: {message}"))
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod linux {
    use super::{no, Path, PathBuf, CLANG};
    use std::ffi::{c_void, CStr, CString};
    use std::io::{Read, Write};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant, SystemTime};
    use tanda_core::Error;
    use tanda_ir::Module;

    /// So long `clang` may work
    const PATIENCE: Duration = Duration::from_secs(120);

    fn is_program(path: &Path) -> bool {
        path.metadata().is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
    }

    /// Whether `path` lies in one of these folders, after all links. The root of the system does not count: everything is in it.
    fn inside(path: &Path, folders: &[PathBuf]) -> bool {
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let path = real(path);
        folders.iter().map(|f| real(f)).any(|f| f.parent().is_some() && path.starts_with(f))
    }

    /// The folders of `PATH` from which something may be run: those with a full name, outside of what the program can write into.
    fn safe_path(keep_out: &[PathBuf]) -> Vec<PathBuf> {
        let all = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&all).filter(|dir| dir.is_absolute() && !inside(dir, keep_out)).collect()
    }

    /// The `clang` of `TANDA_CLANG`, or the first one of `PATH`. `keep_out` are the folders that the program may write into.
    pub fn find_clang(keep_out: &[PathBuf]) -> Result<PathBuf, Error> {
        if let Some(named) = std::env::var_os(CLANG).filter(|named| !named.is_empty()) {
            let named = PathBuf::from(named);
            if !named.is_absolute() || !is_program(&named) {
                return Err(no(format!("{CLANG} has to be the full path of a clang that can be run, and is {}", named.display())));
            }
            return Ok(named);
        }
        let found =
            safe_path(keep_out).into_iter().map(|dir| dir.join("clang")).find(|clang| is_program(clang) && !inside(clang, keep_out));
        found.ok_or_else(|| {
            no(format!(
                "it needs clang 16 or newer, and there is none on PATH outside of the project folder: install it, set {CLANG} to its full \
                 path, or leave out --llvm"
            ))
        })
    }

    /// A new folder that only this user can read and write
    struct Private(PathBuf);

    impl Private {
        fn new() -> std::io::Result<Private> {
            let base = std::env::temp_dir();
            let base = if base.is_absolute() { base } else { PathBuf::from("/tmp") };
            let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |t| t.as_nanos());
            let mut last = None;
            for n in 0..100 {
                let dir = base.join(format!("tanda-llvm-{}-{time:x}-{n}", std::process::id()));
                // It fails when anything is there already, also a link.
                match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                    Ok(()) => return Ok(Private(dir)),
                    Err(error) => last = Some(error),
                }
            }
            Err(last.expect("it was tried"))
        }
    }

    impl Drop for Private {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write_new(path: &Path, content: &[u8]) -> std::io::Result<()> {
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?.write_all(content)
    }

    /// Runs `clang` on `module.ll` in the folder, and gives the path of the library.
    fn compile(clang: &Path, folder: &Path, keep_out: &[PathBuf]) -> Result<PathBuf, Error> {
        let said = folder.join("said");
        let errors = std::fs::File::create(&said).map_err(no)?;
        let out = folder.join("module.so");
        let path = std::env::join_paths(safe_path(keep_out)).map_err(no)?;
        let mut command = Command::new(clang);
        // Without -fno-slp-vectorize, bench/speed/tanda/mandelbrot.tanda takes about a third longer.
        command
            .args([
                "--no-default-config",
                "-O2",
                "-fno-slp-vectorize",
                "-ffp-contract=off",
                "-fPIC",
                "-shared",
                "-nostdlib",
                "-x",
                "ir",
                "-o",
            ])
            .arg(&out)
            .arg(folder.join("module.ll"))
            .env_clear()
            .env("PATH", path)
            .env("TMPDIR", folder)
            .env("LC_ALL", "C")
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors);
        let mut child = command.spawn().map_err(|e| no(format!("{} does not start: {e}", clang.display())))?;
        let begun = Instant::now();
        let status = loop {
            match child.try_wait().map_err(no)? {
                Some(status) => break status,
                None if begun.elapsed() > PATIENCE => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(no(format!("clang took more than {} s: leave out --llvm", PATIENCE.as_secs())));
                }
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        if !status.success() {
            let mut text = String::new();
            let _ = std::fs::File::open(&said).and_then(|f| f.take(4096).read_to_string(&mut text));
            let first = text.lines().find(|line| line.contains("error")).or_else(|| text.lines().next()).unwrap_or("it says nothing");
            return Err(no(format!("{} could not make the code ({status}): {first}", clang.display())));
        }
        Ok(out)
    }

    /// A loaded library, with the function for each of `Module::exports`
    pub struct Library {
        handle: *mut c_void,
        exports: Vec<*const u8>,
    }

    // SAFETY: it is only read, and code can be run from any thread.
    unsafe impl Send for Library {}
    // SAFETY: as above.
    unsafe impl Sync for Library {}

    impl Library {
        /// `module` has to be one that `ir::verify` accepts.
        pub fn new(module: &Module, clang: &Path, keep_out: &[PathBuf]) -> Result<Library, Error> {
            let begun = Instant::now();
            let folder = Private::new().map_err(|e| no(format!("no folder for temporary files: {e}")))?;
            write_new(&folder.0.join("module.ll"), tanda_llvm::emit(module).as_bytes()).map_err(no)?;
            let out = compile(clang, &folder.0, keep_out)?;
            let out = CString::new(out.as_os_str().as_bytes()).map_err(no)?;
            // SAFETY: the library was made just now from our own text, and has nothing that runs when it is loaded.
            let handle = unsafe { libc::dlopen(out.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            if handle.is_null() {
                // SAFETY: after a failed `dlopen` this is a text.
                let why = unsafe { CStr::from_ptr(libc::dlerror()) }.to_string_lossy().into_owned();
                return Err(no(format!("the code cannot be loaded: {why}")));
            }
            let mut library = Library { handle, exports: Vec::new() };
            for i in 0..module.exports.len() {
                let name = CString::new(format!("tanda_export_{i}")).expect("no zero in it");
                // SAFETY: the handle is open.
                let at = unsafe { libc::dlsym(library.handle, name.as_ptr()) };
                if at.is_null() {
                    return Err(no("a function is missing in the code"));
                }
                library.exports.push(at.cast_const().cast());
            }
            // For who measures: how long the run waited for its code.
            if std::env::var_os("TANDA_LLVM_TIMES").is_some() {
                eprintln!("llvm: compile {:.1} ms", begun.elapsed().as_secs_f64() * 1000.0);
            }
            Ok(library)
        }

        /// The function for `Module::exports[i]`: `extern "sysv64" fn(context) -> status`. It is there as long as the library is.
        pub fn export(&self, i: usize) -> *const u8 {
            self.exports[i]
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            // SAFETY: whoever ran it is done: the result of a run has nothing of it.
            unsafe { libc::dlclose(self.handle) };
        }
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
mod other {
    use super::{no, Path, PathBuf};
    use tanda_core::Error;

    pub enum Library {}

    pub fn find_clang(_: &[PathBuf]) -> Result<PathBuf, Error> {
        Err(no("there is no code of LLVM for this system yet, only for Linux on x86-64: leave out --llvm"))
    }

    impl Library {
        pub fn new(_: &tanda_ir::Module, _: &Path, _: &[PathBuf]) -> Result<Library, Error> {
            Err(no("there is no code of LLVM for this system yet, only for Linux on x86-64: leave out --llvm"))
        }
        pub fn export(&self, _: usize) -> *const u8 {
            match *self {}
        }
    }
}
