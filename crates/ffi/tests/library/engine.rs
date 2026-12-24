//! A library that wants to be closed. It notes in a file what happens to it, and shows with the file `LOG.in` that it is in a function that
//! only comes back when there is a file `LOG.go`.
use std::ffi::{c_char, CStr};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread::ThreadId;

struct Open {
    log: PathBuf,
    name: String,
    thread: ThreadId,
}
static OPEN: Mutex<Option<Open>> = Mutex::new(None);

impl Open {
    fn beside(&self, ending: &str) -> PathBuf {
        let mut path = self.log.clone().into_os_string();
        path.push(ending);
        path.into()
    }
    fn note(&self, text: &str) {
        let mut file = std::fs::File::options().create(true).append(true).open(&self.log).unwrap();
        file.write_all(format!("{text}\n").as_bytes()).unwrap();
    }
    fn wait(&self) {
        std::fs::write(self.beside(".in"), "").unwrap();
        // It ends by itself when a test has failed.
        for _ in 0..6000 {
            if self.beside(".go").exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

/// # Safety
/// Both are texts of C.
#[no_mangle]
pub unsafe extern "C" fn engine_open(log: *const c_char, name: *const c_char) {
    let text = |p| CStr::from_ptr(p).to_str().unwrap().to_string();
    let open = Open { log: text(log).into(), name: text(name), thread: std::thread::current().id() };
    open.note(&format!("open {}", open.name));
    *OPEN.lock().unwrap() = Some(open);
}

/// The same under other names, for a program with two of these libraries
///
/// # Safety
/// The same
#[no_mangle]
pub unsafe extern "C" fn other_open(log: *const c_char, name: *const c_char) {
    engine_open(log, name)
}
#[no_mangle]
pub extern "C" fn other_close() {
    engine_close();
}

#[no_mangle]
pub extern "C" fn engine_block() {
    OPEN.lock().unwrap().as_ref().unwrap().wait();
}

#[no_mangle]
pub extern "C" fn engine_version() -> i32 {
    3
}

/// Notes its thread, and what is in the file `f` beside the log in this moment. It waits when there is a file `LOG.hang`.
#[no_mangle]
pub extern "C" fn engine_close() -> f64 {
    let Some(open) = OPEN.lock().unwrap().take() else { return 1.5 };
    if open.beside(".hang").exists() {
        open.wait();
    }
    let thread = if std::thread::current().id() == open.thread { "" } else { " on another thread" };
    let file = std::fs::read_to_string(open.log.with_file_name("f")).unwrap_or("-".into());
    open.note(&format!("close {}{thread}, f is {file}", open.name));
    0.5
}
