//! The program as code that LLVM makes, for who asks for it: `tanda-llvm` writes the IR in the text form of LLVM, an installed `clang`
//! links a small library of it, and `image` takes the code out of that. The system never loads it as a library. Building Tanda needs no
//! LLVM, and a program that `tanda build` made with such code needs none to run.
//!
//! What `clang` gets to see is made only by `tanda-llvm`, in a new folder that nobody else can write into, and the folder is removed when
//! the code was taken. `clang` is looked for only in folders that the program cannot write into, gets none of the variables of the
//! process but what it cannot work without, and runs in that folder.
//!
//! With a cache, the code is kept there under the SHA-256 of all that it is made from: the module as `lower` gives it before any pass, the
//! limit of calls, the options, the `clang` and its flags, and this build of Tanda (build.rs). So a run that finds its code passes over
//! the module, writes no text and starts no `clang`. What is run from there has to be a file that nobody was meant to write (on Linux, not even its owner can, in a folder that only its owner can enter), and no program can touch
//! that folder.
use std::path::{Path, PathBuf};
use tanda_core::Error;
pub use tanda_llvm::How;

/// Whether there is such code for this system
pub const SUPPORTED: bool = cfg!(all(target_arch = "x86_64", any(target_os = "linux", windows)));

/// The variable that names the `clang` to use, with its full path
pub const CLANG: &str = "TANDA_CLANG";

/// For Windows, or else Linux, which is what this system needs
pub fn how(release: bool) -> How {
    How { windows: cfg!(windows), release, wraps: false }
}

#[cfg(not(all(target_arch = "x86_64", any(target_os = "linux", windows))))]
pub use other::{find_clang, make, Background, Library, Making, Request};
#[cfg(all(target_arch = "x86_64", any(target_os = "linux", windows)))]
pub use real::{find_clang, make, Background, Library, Making, Request};

fn no(message: impl std::fmt::Display) -> Error {
    Error::new("R009", format!("--llvm: {message}"))
}

#[cfg(all(target_arch = "x86_64", any(target_os = "linux", windows)))]
mod real {
    use super::{how, no, How, Path, PathBuf, CLANG};
    use crate::image::Image;
    use crate::memory::Code;
    use sha2::{Digest, Sha256};
    use std::hash::{Hash, Hasher};
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{RecvTimeoutError, Sender};
    use std::sync::Arc;
    use std::time::{Duration, Instant, SystemTime};
    use tanda_core::Error;
    use tanda_ir::Module;

    /// The SHA-256 of the sources of this build and of how it was compiled: see build.rs
    const TANDA: &str = env!("TANDA_BUILD");

    /// So long `clang` may work
    const PATIENCE: Duration = Duration::from_secs(120);

    /// How hard `clang` tries. Without `--release`, floats are computed by instructions that it does not look into (see `tanda-llvm`),
    /// and -O3 or vectorizing measured no gain. With `--release` they do: bench/speed/tanda/nbody.tanda takes about a fifth less.
    fn level(release: bool) -> &'static [&'static str] {
        if release {
            &["-O3", "-fslp-vectorize"]
        } else {
            &["-O2", "-fno-slp-vectorize"]
        }
    }

    #[cfg(not(windows))]
    const FLAGS: &[&str] = &[
        "--no-default-config",
        "--target=x86_64-unknown-linux-gnu",
        "-ffp-contract=off",
        "-fPIC",
        "-shared",
        "-nostdlib",
        "-Wl,--no-undefined",
        "-Wl,-z,noexecstack",
        "-x",
        "ir",
        "-o",
    ];
    /// With the linker that comes with `clang`, and no library: neither Visual Studio nor its library of C is asked for.
    #[cfg(windows)]
    const FLAGS: &[&str] = &[
        "--no-default-config",
        "--target=x86_64-pc-windows-msvc",
        "-ffp-contract=off",
        "-shared",
        "-nostdlib",
        "-fuse-ld=lld",
        "-Wl,/noentry",
        "-x",
        "ir",
        "-o",
    ];

    const CLANG_FILE: &str = if cfg!(windows) { "clang.exe" } else { "clang" };

    /// So much the kept code may take together
    const MOST_KEPT: u64 = 256 << 20;
    /// No kept file is larger.
    const MOST_ONE: u64 = 64 << 20;

    fn is_program(path: &Path) -> bool {
        path.metadata().is_ok_and(|about| {
            #[cfg(unix)]
            let may = std::os::unix::fs::PermissionsExt::mode(&about.permissions()) & 0o111 != 0;
            #[cfg(not(unix))]
            let may = true;
            about.is_file() && may
        })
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
            safe_path(keep_out).into_iter().map(|dir| dir.join(CLANG_FILE)).find(|clang| is_program(clang) && !inside(clang, keep_out));
        found.ok_or_else(|| {
            no(format!(
                "it needs clang 16 or newer, and there is none on PATH outside of the project folder: install it, set {CLANG} to its full \
                 path, or leave out --llvm"
            ))
        })
    }

    /// A new folder that only this user can read and write. It is in the folder for kept code, which no program may touch, also one that
    /// runs meanwhile. Where nothing can be made there it is one for temporary files, which on Windows is the user's own.
    struct Private(PathBuf);

    impl Private {
        fn new() -> std::io::Result<Private> {
            let kept = tanda_core::made_code::folder().filter(|folder| private_folder(folder).is_ok());
            if let Some(Ok(made)) = kept.map(Private::within) {
                return Ok(made);
            }
            let base = std::env::temp_dir();
            Private::within(if base.is_absolute() || cfg!(windows) { base } else { PathBuf::from("/tmp") })
        }

        fn within(base: PathBuf) -> std::io::Result<Private> {
            let base = std::path::absolute(base)?;
            let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |t| t.as_nanos());
            let mut last = None;
            for n in 0..100 {
                let dir = base.join(format!("tanda-llvm-{}-{time:x}-{n}", std::process::id()));
                #[allow(unused_mut)]
                let mut builder = std::fs::DirBuilder::new();
                #[cfg(unix)]
                std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
                // It fails when anything is there already, also a link.
                match builder.create(&dir) {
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

    /// Makes the folder and those above it, where they are not there, for this user alone.
    fn private_folder(folder: &Path) -> std::io::Result<()> {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(folder)
    }

    /// A file that was not there, and on Linux that only this user can read
    fn write_new(path: &Path, content: &[u8]) -> std::io::Result<()> {
        let mut how = std::fs::OpenOptions::new();
        how.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut how, 0o600);
        how.open(path)?.write_all(content)
    }

    /// Runs `clang` on `module.ll` in the folder, and gives the library that it linked. It is stopped as soon as `stop` is set.
    fn compile(clang: &Path, release: bool, folder: &Path, keep_out: &[PathBuf], stop: &AtomicBool) -> Result<Vec<u8>, Error> {
        let said = folder.join("said");
        let errors = std::fs::File::create(&said).map_err(no)?;
        let out = folder.join(if cfg!(windows) { "module.dll" } else { "module.so" });
        let path = std::env::join_paths(safe_path(keep_out)).map_err(no)?;
        let mut command = Command::new(clang);
        command.args(level(release)).args(FLAGS).arg(&out).arg(folder.join("module.ll")).env_clear().env("PATH", path);
        #[cfg(not(windows))]
        command.env("TMPDIR", folder).env("LC_ALL", "C");
        #[cfg(windows)]
        {
            command.env("TEMP", folder).env("TMP", folder);
            command.envs(std::env::var_os("SystemRoot").map(|root| ("SystemRoot", root)));
        }
        command.current_dir(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(errors);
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
                None if stop.load(Ordering::Relaxed) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(no("the run is over"));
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
        std::fs::read(&out).map_err(no)
    }

    /// The code of `text` as `clang` makes it
    fn translate(text: &str, exports: usize, clang: &Path, release: bool, keep_out: &[PathBuf], stop: &AtomicBool) -> Result<Image, Error> {
        let folder = Private::new().map_err(|e| no(format!("no folder for temporary files: {e}")))?;
        write_new(&folder.0.join("module.ll"), text.as_bytes()).map_err(no)?;
        let library = compile(clang, release, &folder.0, keep_out, stop)?;
        let image = if cfg!(windows) { Image::from_pe(&library, exports) } else { Image::from_elf(&library, exports) };
        image.ok_or_else(|| no("what clang made needs more than its own code"))
    }

    /// Code that is ready to run, with the function for each of `Module::exports`
    pub struct Library {
        code: Code,
        exports: Vec<usize>,
    }

    /// What `tanda build` puts into a program: the SHA-256 of the text, and the code.
    pub fn make(module: &Module, how: How, clang: &Path, keep_out: &[PathBuf]) -> Result<Vec<u8>, Error> {
        let text = tanda_llvm::emit(module, how);
        let image = translate(&text, module.exports.len(), clang, how.release, keep_out, &AtomicBool::new(false))?;
        let mut out = Sha256::digest(text.as_bytes()).to_vec();
        out.extend(image.bytes());
        Ok(out)
    }

    /// Code that only this user can have written
    fn kept(file: &Path) -> bool {
        let Some(folder) = file.parent() else { return false };
        let (Ok(folder), Ok(file)) = (folder.symlink_metadata(), file.symlink_metadata()) else { return false };
        if !folder.is_dir() || !file.is_file() || file.len() > MOST_ONE {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // SAFETY: it only asks who we are.
            let me = unsafe { libc::geteuid() };
            folder.uid() == me && folder.mode() & 0o7777 == 0o700 && file.uid() == me && file.mode() & 0o7777 == 0o400 && file.nlink() == 1
        }
        // The folder for caches is the user's own, and a program cannot make a file read-only.
        #[cfg(not(unix))]
        file.permissions().readonly()
    }

    /// Takes away a file that may only be read.
    fn remove(file: &Path) -> std::io::Result<()> {
        #[cfg(windows)]
        if let Ok(about) = file.symlink_metadata() {
            let mut may = about.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            may.set_readonly(false);
            let _ = std::fs::set_permissions(file, may);
        }
        std::fs::remove_file(file)
    }

    /// The folders that `Private` made for a run that was killed before it took them away. No `clang` runs for as long as these are old.
    fn clear_left(folder: &Path) {
        let Ok(all) = std::fs::read_dir(folder) else { return };
        let day = Duration::from_secs(24 * 60 * 60);
        for entry in all.flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with("tanda-llvm-")) {
            let old =
                entry.metadata().is_ok_and(|about| about.is_dir() && about.modified().is_ok_and(|at| at.elapsed().is_ok_and(|t| t > day)));
            if old {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    /// Writes `content` to `file`, and takes away the oldest ones when they are too much together.
    fn keep(content: &[u8], file: &Path) -> std::io::Result<()> {
        let folder = file.parent().expect("it is in a folder");
        private_folder(folder)?;
        // Another run may be doing the same: each writes a file of its own, and the name goes to a whole one.
        let new = file.with_extension(format!("{}.new", std::process::id()));
        let _ = remove(&new);
        write_new(&new, content)?;
        let mut may = std::fs::metadata(&new)?.permissions();
        #[cfg(unix)]
        std::os::unix::fs::PermissionsExt::set_mode(&mut may, 0o400);
        #[cfg(not(unix))]
        may.set_readonly(true);
        std::fs::set_permissions(&new, may)?;
        // Windows does not rename onto a file that may only be read.
        #[cfg(windows)]
        let _ = remove(file);
        std::fs::rename(&new, file)?;
        clear_left(folder);
        let mut all: Vec<(SystemTime, u64, PathBuf)> = std::fs::read_dir(folder)?
            .flatten()
            .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.metadata().ok()?.len(), entry.path())))
            .collect();
        all.sort();
        let mut together: u64 = all.iter().map(|(_, size, _)| size).sum();
        for (_, size, old) in all {
            if together <= MOST_KEPT {
                break;
            }
            if old != file && remove(&old).is_ok() {
                together -= size;
            }
        }
        Ok(())
    }

    /// What `Hash` writes, gathered to take the SHA-256 of it
    struct Gather(Vec<u8>);

    impl Hasher for Gather {
        fn write(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
        fn finish(&self) -> u64 {
            unreachable!("the bytes are taken, and no number is asked for")
        }
    }

    /// The `clang` that is asked: where it is, after all links, how long its file is and when it changed
    type Clang<'a> = (&'a Path, u64, u128);

    /// The name of the kept code: of everything that `ir::fewer_checks`, `improve` and `tanda_llvm::emit` are given, and of what runs them.
    /// What they give follows from that. `plain` is the module before those passes.
    fn name(tanda: &str, plain: &Module, how: How, depth: usize, (path, length, changed): Clang) -> String {
        // Nothing may be left out by being forgotten. Sites are places in the source, which only the run looks at: the code has their
        // positions, so a changed comment finds the same code.
        let Module { layouts, blocks, statics, funcs, sites: _, exports } = plain;
        let How { windows, release, wraps } = how;
        let mut all = Gather(Vec::new());
        (tanda, windows, release, wraps, depth).hash(&mut all);
        (path.as_os_str().as_encoded_bytes(), length, changed, level(release), FLAGS).hash(&mut all);
        (layouts, blocks, statics, funcs, exports).hash(&mut all);
        Sha256::digest(&all.0).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// The code for a module, before it is known whether it has to be made
    pub struct Request {
        how: How,
        clang: PathBuf,
        keep_out: Vec<PathBuf>,
        /// How many functions the runtime calls, which no pass changes
        exports: usize,
        /// Where the code lies once it was made
        file: Option<PathBuf>,
    }

    impl Request {
        /// `plain` is the module as `tanda_lower::lower_plain` gives it, and `depth` the limit of calls that its passes will be given.
        /// `cache` is the folder for what was made before, if there is one.
        pub fn new(plain: &Module, how: How, depth: usize, clang: &Path, keep_out: &[PathBuf], cache: Option<&Path>) -> Request {
            // Another `clang` at the same place gives another name too.
            let which = clang.canonicalize().and_then(|path| Ok((path.metadata()?, path)));
            let file = cache.zip(which.ok()).map(|(folder, (about, path))| {
                let changed = about.modified().ok().and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok());
                let changed = changed.map_or(0, |at| at.as_nanos());
                folder.join(name(TANDA, plain, how, depth, (&path, about.len(), changed)) + ".code")
            });
            Request { how, clang: clang.to_path_buf(), keep_out: keep_out.to_vec(), exports: plain.exports.len(), file }
        }

        /// The code that was kept before, when there is some that can be trusted, and what `Making::frame` said of its module
        pub fn cached(&self) -> Option<(Library, usize)> {
            let begun = Instant::now();
            let file = self.file.as_deref().filter(|file| kept(file))?;
            let content = std::fs::read(file).ok()?;
            let (image, frame) = content.split_last_chunk::<8>()?;
            let image = Image::read(image)?;
            let library = Library::open(&image, self.exports).ok()?;
            said(begun);
            Some((library, usize::try_from(u64::from_le_bytes(*frame)).ok()?))
        }

        /// What `clang` is asked to make. `module` is the one of `new` after all its passes, and has to be one that `ir::verify` accepts.
        /// `frame` is kept with the code, for who runs it without those passes.
        pub fn of(self, module: &Module, frame: usize) -> Making {
            Making { text: tanda_llvm::emit(module, self.how), frame, to: self }
        }
    }

    /// Code that has to be made
    pub struct Making {
        text: String,
        frame: usize,
        to: Request,
    }

    impl Making {
        fn build(&self, stop: &AtomicBool) -> Result<Image, Error> {
            let to = &self.to;
            let image = translate(&self.text, to.exports, &to.clang, to.how.release, &to.keep_out, stop)?;
            // A cache that cannot be written costs time the next time, and nothing else.
            if let Some(file) = &to.file {
                let mut content = image.bytes();
                content.extend((self.frame as u64).to_le_bytes());
                let _ = keep(&content, file);
            }
            Ok(image)
        }

        /// Makes the code now, and keeps it.
        pub fn library(&self) -> Result<Library, Error> {
            let begun = Instant::now();
            let library = Library::open(&self.build(&AtomicBool::new(false))?, self.to.exports)?;
            said(begun);
            Ok(library)
        }
    }

    /// For who measures: how long the run waited for its code.
    fn said(begun: Instant) {
        if std::env::var_os("TANDA_LLVM_TIMES").is_some() {
            eprintln!("llvm: compile {:.1} ms", begun.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// A run that is over before this starts no `clang`. It would be stopped before it is done, and be started again at every run.
    const LATE: Duration = Duration::from_millis(100);

    /// `clang` at work while the program runs by other code. What it made is kept for the next run. Dropping this stops it.
    pub struct Background {
        stop: Arc<AtomicBool>,
        /// Dropped to say that the run is over
        running: Option<Sender<()>>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Background {
        /// Nothing where it could not be kept, or where there is no processor to spare.
        pub fn start(making: Making) -> Option<Background> {
            if making.to.file.is_none() || std::thread::available_parallelism().map_or(true, |n| n.get() < 2) {
                return None;
            }
            let stop = Arc::new(AtomicBool::new(false));
            let seen = stop.clone();
            let (running, over) = std::sync::mpsc::channel();
            let work = move || {
                if over.recv_timeout(LATE) == Err(RecvTimeoutError::Timeout) {
                    let _ = making.build(&seen);
                }
            };
            let thread = std::thread::Builder::new().spawn(work).ok()?;
            Some(Background { stop, running: Some(running), thread: Some(thread) })
        }
    }

    impl Drop for Background {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            self.running = None;
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    impl Library {
        /// New code, which is not kept: for who has a module and no program. `module` has to be one that `ir::verify` accepts.
        pub fn new(module: &Module, how: How, clang: &Path, keep_out: &[PathBuf]) -> Result<Library, Error> {
            Request::new(module, how, 0, clang, keep_out, None).of(module, 0).library()
        }

        /// The code that `make` put into a program, when it is the one of this module. It needs no `clang`.
        pub fn built(module: &Module, release: bool, made: &[u8]) -> Option<Library> {
            let (of, image) = made.split_at_checked(32)?;
            if Sha256::digest(tanda_llvm::emit(module, how(release)).as_bytes()).as_slice() != of {
                return None;
            }
            Library::open(&Image::read(image)?, module.exports.len()).ok()
        }

        fn open(image: &Image, exports: usize) -> Result<Library, Error> {
            if image.exports.len() != exports {
                return Err(no("a function is missing in the code"));
            }
            let pieces = image.pieces.iter().map(|p| (p.at, p.bytes.as_slice(), p.code));
            let code = Code::pieces(pieces, &image.fix).map_err(|e| no(format!("the system gives no memory for code: {e}")))?;
            Ok(Library { code, exports: image.exports.clone() })
        }

        /// The function for `Module::exports[i]`: `extern "sysv64" fn(context) -> status`. It is there as long as the library is.
        pub fn export(&self, i: usize) -> *const u8 {
            self.code.at(self.exports[i])
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use tanda_ir::{parse, BlockKind, Site, Static};

        const ONE: &str = "layout l0 8 { int @0 }
block k0 text
static s0 text k0 \"a\"
site 0 4 9 f0
export f0
func f0 \"main\" () -> (int, int) {
b0:
  v0 = int 0
  v1 = int 1
  ret v0, v1
}
";

        /// Whatever is given to the passes or runs them makes another name, and what only the run looks at does not.
        #[test]
        fn the_name_of_kept_code_has_all_that_it_is_made_from() {
            let module = parse(ONE).unwrap();
            let how = How { windows: false, release: false, wraps: false };
            let clang: Clang = (Path::new("/a/clang"), 10, 20);
            let first = name("t", &module, how, 1000, clang);
            assert_eq!(first, name("t", &module.clone(), how, 1000, clang));
            let mut others = vec![
                name("u", &module, how, 1000, clang),
                name("t", &module, How { windows: true, ..how }, 1000, clang),
                name("t", &module, How { release: true, ..how }, 1000, clang),
                name("t", &module, How { wraps: true, ..how }, 1000, clang),
                name("t", &module, how, 999, clang),
                name("t", &module, how, 1000, (Path::new("/b/clang"), 10, 20)),
                name("t", &module, how, 1000, (Path::new("/a/clang"), 11, 20)),
                name("t", &module, how, 1000, (Path::new("/a/clang"), 10, 21)),
            ];
            let changes: [fn(&mut Module); 7] = [
                |m| m.layouts[0].size = 16,
                |m| m.blocks.push(BlockKind::Value),
                |m| m.statics[0] = Static::Text(0, b"b".to_vec()),
                |m| m.funcs[0].name.push('x'),
                |m| m.funcs[0].blocks[0].insts[1].op = tanda_ir::Op::Int(2),
                |m| m.funcs[0].blocks[0].cold = true,
                |m| m.exports.push(0),
            ];
            for change in changes {
                let mut changed = module.clone();
                change(&mut changed);
                others.push(name("t", &changed, how, 1000, clang));
            }
            others.push(first.clone());
            let all = others.len();
            others.sort();
            others.dedup();
            assert_eq!(others.len(), all);
            let mut moved = module.clone();
            moved.sites[0] = Site { start: 100, end: 200, func: 0 };
            assert_eq!(name("t", &moved, how, 1000, clang), first);
            assert_eq!(tanda_llvm::emit(&moved, how), tanda_llvm::emit(&module, how));
        }
    }
}

#[cfg(not(all(target_arch = "x86_64", any(target_os = "linux", windows))))]
mod other {
    use super::{no, How, Path, PathBuf};
    use tanda_core::Error;
    use tanda_ir::Module;

    const NOT_HERE: &str = "there is no code of LLVM for this system, only for Linux and Windows on x86-64: leave out --llvm";

    pub enum Library {}
    pub enum Request {}
    pub enum Making {}
    pub enum Background {}

    impl Request {
        pub fn new(_: &Module, _: How, _: usize, _: &Path, _: &[PathBuf], _: Option<&Path>) -> Request {
            unreachable!("there is no `clang` to ask for on this system")
        }
        pub fn cached(&self) -> Option<(Library, usize)> {
            match *self {}
        }
        pub fn of(self, _: &Module, _: usize) -> Making {
            match self {}
        }
    }

    impl Making {
        pub fn library(&self) -> Result<Library, Error> {
            match *self {}
        }
    }

    impl Background {
        pub fn start(making: Making) -> Option<Background> {
            match making {}
        }
    }

    pub fn find_clang(_: &[PathBuf]) -> Result<PathBuf, Error> {
        Err(no(NOT_HERE))
    }

    pub fn make(_: &Module, _: How, _: &Path, _: &[PathBuf]) -> Result<Vec<u8>, Error> {
        Err(no(NOT_HERE))
    }

    impl Library {
        pub fn new(_: &Module, _: How, _: &Path, _: &[PathBuf]) -> Result<Library, Error> {
            Err(no(NOT_HERE))
        }
        pub fn built(_: &Module, _: bool, _: &[u8]) -> Option<Library> {
            None
        }
        pub fn export(&self, _: usize) -> *const u8 {
            match *self {}
        }
    }
}
