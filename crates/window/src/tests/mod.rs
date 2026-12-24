//! Everything but the calls to Windows and a real server is tested here, without a screen.
mod drawing;
mod fitting;
#[cfg(windows)]
mod win32;
mod windows;
#[cfg(all(unix, not(target_vendor = "apple")))]
mod x11;
