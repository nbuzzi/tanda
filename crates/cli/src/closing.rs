//! Closing the console window, logging off and shutting down, on Windows. The system ends the process as soon as its handler for these
//! returns, so the one of `ctrlc`, which only wakes up another thread, is not enough for them.
use std::time::Duration;
use windows_sys::Win32::Foundation::{BOOL, FALSE};
use windows_sys::Win32::System::Console::{SetConsoleCtrlHandler, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT};

/// From here on the console begins the clean end, which `crate::stop` knows.
pub fn on_close() {
    // SAFETY: `handler` has the signature that the system calls, lives as long as the process, and uses nothing but `crate::stop`, which may be
    // called on any thread.
    unsafe { SetConsoleCtrlHandler(Some(handler), 1) };
}

/// The system calls it on a thread of its own.
unsafe extern "system" fn handler(event: u32) -> BOOL {
    if !matches!(event, CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT) {
        return FALSE; // Ctrl+C and Ctrl+Break are for the next handler
    }
    crate::stop();
    // The process ends when the run is taken back, or when the system has waited long enough.
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}
