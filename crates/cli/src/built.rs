//! A program made by `tanda build`, from its start to its end: this same code, with a pack in its file.
use crate::args::{Grant, Settings};
use crate::build::image;
use crate::output::{self, Cut};
use crate::pack::{Pack, SECTION};
use crate::run::{self, Failure, Script};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tanda_core::{Effect, Error, Sources};

/// The section with the mark. `tanda build` finds it in the file, and the program finds it in its memory, without looking into its file.
pub const MARK_SECTION: &str = ".tandart";
/// `runtime` becomes `program` by its first letter. The number is the form of the pack.
pub const MARK_TEXT: &str = concat!("tanda runtime 1 ", env!("CARGO_PKG_VERSION"), "\n");
/// Where that letter stands
pub const KIND: usize = 6;
pub const PROGRAM: u8 = b'P';

#[used]
#[cfg_attr(any(windows, target_os = "linux"), link_section = ".tandart")]
static MARK: [u8; MARK_TEXT.len()] = {
    let mut out = [0; MARK_TEXT.len()];
    let mut i = 0;
    while i < out.len() {
        out[i] = MARK_TEXT.as_bytes()[i];
        i += 1;
    }
    out
};

fn is_program() -> bool {
    // SAFETY: a valid reference to a byte. It is read like this because its value in the file may be another one than in the source, which
    // the compiler must not know better.
    unsafe { std::ptr::read_volatile(&MARK[KIND]) == PROGRAM }
}

/// Can this version build with the runtime that has this mark? The error is for a sentence.
pub fn is_runtime(mark: &[u8]) -> Result<(), String> {
    if mark == MARK_TEXT.as_bytes() {
        return Ok(());
    }
    let text = std::str::from_utf8(mark).ok().and_then(|text| text.strip_suffix('\n'));
    // It is shown, so it has to look like one.
    let shown = |text: &&str| text.starts_with("tanda ") && text.len() < 64 && text.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
    let text = text.filter(shown).ok_or("it is not tanda")?;
    if text.as_bytes().get(KIND) == Some(&PROGRAM) {
        return Err("it is already a built program".into());
    }
    Err(format!("it is tanda {}, and this is {}", text.rsplit(' ').next().unwrap_or(""), env!("CARGO_PKG_VERSION")))
}

/// None when this is `tanda` itself. Otherwise the program has run, and this is its exit code.
pub fn main() -> Option<i32> {
    is_program().then(|| match pack() {
        Ok(pack) => start(Arc::new(pack)),
        Err(why) => {
            let name = std::env::current_exe().ok().and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned()));
            // Nothing says whether it has a console, so the window comes when there is no other place.
            screen::complain(&name.unwrap_or("this program".into()), &why, true);
            2
        }
    })
}

fn pack() -> Result<Pack, String> {
    // Also when the file was moved or deleted since
    let own = if cfg!(target_os = "linux") { Ok("/proc/self/exe".into()) } else { std::env::current_exe() };
    let file = own.and_then(std::fs::File::open).map_err(|e| format!("this program cannot read its own file: {e}"))?;
    let bytes = image::section(&mut image::of_file(file), SECTION);
    bytes.and_then(|bytes| Pack::read(&bytes)).ok_or("this file is damaged: get it again".into())
}

fn start(pack: Arc<Pack>) -> i32 {
    let complain = |text: &str| screen::complain(&pack.name, text, !pack.console);
    let words: Result<Vec<String>, _> = std::env::args_os().skip(1).map(|arg| arg.into_string()).collect();
    let args = match words {
        Ok(args) => args,
        Err(arg) => {
            complain(&format!("{}: the argument {arg:?} is not valid text", pack.name));
            return 2;
        }
    };
    let root = match root(pack.own_folder) {
        Ok(root) => root,
        Err(why) => {
            complain(&format!("{}: the project folder is not there: {why}", pack.name));
            return 2;
        }
    };
    let script = Script { text: pack.text.clone(), file: None, pack: Some(pack.clone()) };
    if args.first().is_some_and(|arg| arg == "--tanda-needs") {
        return match run::guarded(|| needs(&script)) {
            Ok(Ok(text)) => {
                screen::say(&pack.name, &text, !pack.console);
                0
            }
            Ok(Err(failure)) => {
                complain(&output::failed(&failure));
                2
            }
            Err(panic) => {
                complain(&panic);
                2
            }
        };
    }
    let set = Settings { args, root, ..pack.set.clone() };
    let job = crate::job(&pack.name, Cut::No);
    let set = Settings { native: set.code.is_some(), ..set };
    crate::time_limit(&job, &pack.name, &set);
    let mode = run::Mode { stdin: true, live: Some(crate::live), built: true, ..Default::default() };
    let report = run::run(&script, &set, mode, &job, |value| Ok(output::Shown::new(value)));
    crate::unless_stopped(&job);
    let (text, error) = output::text(&report, false, Cut::No);
    crate::show(&text);
    if !error.is_empty() {
        complain(&error);
    }
    report.end.as_ref().err().map_or(0, crate::exit_code)
}

/// The project folder: the current one, or the one of this file, where a link to the file counts as the file.
fn root(own: bool) -> std::io::Result<PathBuf> {
    if !own {
        return std::path::absolute(".");
    }
    let file = std::env::current_exe()?;
    // Linux gives the file itself, and Windows the link by which it was started.
    #[cfg(windows)]
    let file = file.canonicalize().unwrap_or(file);
    Ok(file.parent().unwrap_or(Path::new(".")).to_path_buf())
}

/// A message of the host for somebody who has the program and neither `tanda` nor its options. Only what the host refuses speaks of them.
pub fn for_its_user(mut error: Error) -> Error {
    if error.code != "R011" {
        return error;
    }
    if let Some(at) = error.msg.find("; the option ").filter(|_| error.msg.ends_with(" allows it")) {
        error.msg.truncate(at);
    }
    for (old, new) in [
        (", and allowing a library is allowing everything", ""),
        ("a path has to be allowed by the user as it is written", BUILT_WITHOUT),
        ("the user has not allowed it", BUILT_WITHOUT),
        ("it is outside of what the user allowed", "it is outside of the folders that this program was built to use"),
        ("is more than what the user allowed", "is more than what this program was built with"),
        ("that the user named, and has to stay", "that this program was built to use, and has to stay"),
        ("belongs to tanda undo", "is kept for the safety of the files"),
    ] {
        error.msg = error.msg.replace(old, new);
    }
    error
}
const BUILT_WITHOUT: &str = "this program was built without that permission";

/// What the program can do: what it declares, inside of what was allowed when it was built.
fn needs(script: &Script) -> Result<String, Failure> {
    let pack = script.pack.as_ref().expect("a built program has a pack");
    let mut sources = Sources::new(&*script.text);
    let program = run::check(&mut sources, script, &pack.set).map_err(|diags| run::problems(diags, &sources))?;
    let set = &pack.set;
    let folders = |more: &[PathBuf], project: bool| {
        let project = project.then(|| "the project folder".to_string());
        Some(project.into_iter().chain(more.iter().map(|p| p.display().to_string())).collect::<Vec<_>>()).filter(|all| !all.is_empty())
    };
    let line = |effect: Effect, allowed: Grant| {
        let mut own = program.needs.iter().filter(|need| need.effect == effect).peekable();
        let names = if own.peek().is_none() {
            None
        } else if own.clone().any(|need| need.scope.is_empty()) {
            allowed
        } else {
            let mut names: Vec<String> = own.flat_map(|need| need.scope.clone()).collect();
            names.sort();
            names.dedup();
            Some(names)
        };
        match names {
            None => "nothing".into(),
            Some(names) if names.is_empty() => "everything".into(),
            Some(names) => names.join(", "),
        }
    };
    // Inside of the project no `needs` is asked for to read.
    let read = match line(Effect::Read, folders(&set.read, false)) {
        more if more == "nothing" => "the project folder".to_string(),
        more => format!("the project folder, {more}"),
    };
    let limit = |limit: Option<u64>| limit.map_or("no limit".to_string(), |n| n.to_string());
    let version = if pack.version.is_empty() { String::new() } else { format!(" {}", pack.version) };
    let mut out = format!("{}{version}, made with tanda {}\n", pack.name, env!("CARGO_PKG_VERSION"));
    for (what, value) in [
        ("project folder", if pack.own_folder { "the one of this file" } else { "the one in which it is started" }.to_string()),
        ("read", read),
        ("write", line(Effect::Write, folders(&set.write, !set.read_only))),
        ("exec", line(Effect::Exec, set.exec.clone())),
        ("net", line(Effect::Net, set.net.clone())),
        ("listen", line(Effect::Listen, set.listen.clone())),
        ("env", line(Effect::Env, set.env.clone())),
        ("lib", line(Effect::Lib, set.lib.clone())),
        ("window", line(Effect::Window, set.window.then(Vec::new))),
        ("sound", line(Effect::Sound, set.sound.then(Vec::new))),
        ("seconds", limit(set.seconds)),
        ("steps", limit(set.steps)),
        ("memory in MB", limit(set.memory)),
    ] {
        if matches!(what, "listen" | "window" | "sound") && value == "nothing" {
            continue;
        }
        out.push_str(&format!("{what}: {value}\n"));
    }
    if program.needs.iter().any(|need| need.effect == Effect::Lib) && set.lib.is_some() {
        out.push_str("A library can do everything that you can.\n");
    }
    Ok(out)
}

/// Where a built program writes. One without a console may have no such place, and then a window shows it.
mod screen {
    /// `window` is true for a program without a console.
    pub fn complain(name: &str, text: &str, window: bool) {
        #[cfg(windows)]
        if window && !windows::is_there(windows_sys::Win32::System::Console::STD_ERROR_HANDLE) {
            return windows::show(name, text, true);
        }
        let _ = (name, window);
        crate::write(tanda_host::outlet::Stream::Err, text);
    }

    pub fn say(name: &str, text: &str, window: bool) {
        #[cfg(windows)]
        if window && !windows::is_there(windows_sys::Win32::System::Console::STD_OUTPUT_HANDLE) {
            return windows::show(name, text, false);
        }
        let _ = (name, window);
        crate::show(text);
    }

    #[cfg(windows)]
    mod windows {
        use std::ffi::c_void;
        use windows_sys::core::PCWSTR;
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_UNKNOWN};
        use windows_sys::Win32::System::Console::GetStdHandle;
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

        /// So much fits on a screen.
        const MOST: usize = 2000;

        pub fn is_there(which: u32) -> bool {
            // SAFETY: neither call has conditions, and both say when there is no such file.
            unsafe {
                let handle = GetStdHandle(which);
                !handle.is_null() && handle != INVALID_HANDLE_VALUE && GetFileType(handle) != FILE_TYPE_UNKNOWN
            }
        }

        fn wide(text: &str) -> Vec<u16> {
            text.replace('\0', " ").encode_utf16().chain([0]).collect()
        }

        /// The message box of the system. Its library is only loaded here: every start of `tanda` would pay for it.
        pub fn show(name: &str, text: &str, error: bool) {
            type MessageBoxW = unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, u32) -> i32;
            const ERROR: u32 = 0x10;
            const INFORMATION: u32 = 0x40;
            const FOREGROUND: u32 = 0x1_0000;
            let mut text = text.trim_end().to_string();
            if let Some((at, _)) = text.char_indices().nth(MOST) {
                text.truncate(at);
                text.push_str("...");
            }
            let (library, name, text) = (wide("user32.dll"), wide(name), wide(&text));
            let kind = FOREGROUND | if error { ERROR } else { INFORMATION };
            // SAFETY: the texts end in a zero and live until the calls are over, and the type is the one that Microsoft documents for
            // MessageBoxW. No window owns the box.
            unsafe {
                let library = LoadLibraryExW(library.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
                if library.is_null() {
                    return;
                }
                if let Some(found) = GetProcAddress(library, c"MessageBoxW".as_ptr().cast()) {
                    let message = std::mem::transmute::<unsafe extern "system" fn() -> isize, MessageBoxW>(found);
                    message(std::ptr::null_mut(), text.as_ptr(), name.as_ptr(), kind);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_says_what_this_is() {
        assert!(!is_program());
        assert_eq!(MARK_TEXT.as_bytes()[KIND], b'r');
        assert_eq!(is_runtime(MARK_TEXT.as_bytes()), Ok(()));
        assert!(is_runtime(b"tanda runtime 1 9.9.9\n").unwrap_err().contains("it is tanda 9.9.9"));
        assert!(is_runtime(b"tanda Puntime 1 0.2.0\n").unwrap_err().contains("already"));
        assert!(is_runtime(b"").is_err());
        // Nothing of a strange file reaches the terminal.
        for odd in [&b"tanda runtime 1 \x1b[2J\n"[..], &[b"tanda runtime 1 ".as_slice(), &[b'9'; 200]].concat(), b"something 1.0"] {
            assert_eq!(is_runtime(odd), Err("it is not tanda".into()));
        }
    }

    /// The words come from the host. When they change there, this has to change too.
    #[test]
    fn no_message_names_what_the_user_does_not_have() {
        use tanda_host::{LocalHost, Options};
        let dir = tempfile::tempdir().unwrap();
        let code = |code: &str| {
            let program = tanda_check::check(&tanda_syntax::parse(code).unwrap(), code).unwrap();
            let host = LocalHost::new(Options { root: dir.path().into(), ..Options::default() }).unwrap();
            match tanda_core::Host::declare(&host, &program.needs) {
                Err(error) => error,
                Ok(()) => tanda_vm::run(&program, &host, &Default::default()).unwrap_err(),
            }
        };
        for program in [
            "needs exec\nexec(\"git\", [])",
            "needs exec\nexec(\"./tool\", [])",
            "needs exec(\"git\")\nexec(\"git\", [])",
            "needs net\nget(\"http://localhost:1\")",
            "needs env\nenv(\"HOME\")",
            "needs read\nread(\"../x\")",
            "needs write\nwrite(\"../x\", \"\")",
            "needs write\nwrite(\".tanda/undo/x\", \"\")",
            "needs lib(\"x\")\n1",
        ] {
            let error = code(program);
            assert_eq!(error.code, "R011", "{program}: {}", error.msg);
            let msg = for_its_user(error).msg;
            assert!(!msg.contains("--") && !msg.contains("the user") && !msg.contains("undo is") && !msg.contains("tanda undo"), "{msg}");
        }
        // Texts of the program itself stay as they are.
        assert_eq!(for_its_user(Error::new("R005", "the user has not allowed it")).msg, "the user has not allowed it");
    }
}
