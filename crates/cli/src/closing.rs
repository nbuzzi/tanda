//! Closing the console window, logging off and shutting down, on Windows. The system ends the process as soon as its handler for these
//! returns, so the one of `ctrlc`, which only wakes up another thread, is not enough for them.
//!
//! For logging off and shutting down Windows does not call it in a process that has opened a window: that one is told, see `on_stop`.
use std::sync::OnceLock;
use std::time::Duration;
use windows_sys::Win32::Foundation::{BOOL, FALSE};
use windows_sys::Win32::System::Console::{SetConsoleCtrlHandler, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT};

static STOP: OnceLock<Box<dyn Fn() -> bool + Send + Sync>> = OnceLock::new();

/// `stop` begins to end the process on another thread, and does not wait for it.
pub fn on_close(stop: impl Fn() -> bool + Send + Sync + 'static) {
    if STOP.set(Box::new(stop)).is_ok() {
        // SAFETY: `handler` has the signature that the system calls, lives as long as the process, and uses only a static that is
        // already set.
        unsafe { SetConsoleCtrlHandler(Some(handler), 1) };
    }
}

/// The system calls it on a thread of its own.
unsafe extern "system" fn handler(event: u32) -> BOOL {
    if !matches!(event, CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT) {
        return FALSE; // Ctrl+C and Ctrl+Break are for the next handler
    }
    if let Some(stop) = STOP.get() {
        stop();
    }
    // The process ends when the run is taken back, or when the system has waited long enough.
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}
