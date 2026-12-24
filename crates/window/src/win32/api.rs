//! The functions of Windows for windows and drawing. They are looked for when the first window is opened and not when the program starts:
//! so `tanda` also runs on a Windows without them, and a program without a window pays nothing.
#![allow(non_snake_case)]
use crate::Error;
use std::ffi::{c_void, CStr};
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{BOOL, HANDLE, HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BITMAPINFO, HDC, PAINTSTRUCT};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows_sys::Win32::UI::WindowsAndMessaging::{HCURSOR, HMENU, MSG, WNDCLASSW};

type Address = unsafe extern "system" fn() -> isize;

fn library(name: &str) -> Option<HMODULE> {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the name ends in a zero and lives until the end of the call. Only the folder of the system is searched.
    let module = unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    (!module.is_null()).then_some(module)
}

fn find(module: HMODULE, name: &CStr) -> Option<Address> {
    // SAFETY: the module is never freed, and the name ends in a zero.
    unsafe { GetProcAddress(module, name.as_ptr().cast()) }
}

macro_rules! functions {
    (@type $($arg:ty),* => $ret:ty) => { unsafe extern "system" fn($($arg),*) -> $ret };
    (@name $name:ident) => {
        const { match CStr::from_bytes_with_nul(concat!(stringify!($name), "\0").as_bytes()) { Ok(name) => name, Err(_) => c"" } }
    };
    ($(#[$doc:meta])* needed $set:ident { $($name:ident($($arg:ty),*) -> $ret:ty;)* }) => {
        $(#[$doc])*
        pub(crate) struct $set { $(pub $name: functions!(@type $($arg),* => $ret)),* }

        impl $set {
            fn load(module: HMODULE) -> Option<$set> {
                // SAFETY: the types are those of the documentation of Windows, and a function and its address have the same size.
                Some($set { $($name: unsafe {
                    std::mem::transmute::<Address, functions!(@type $($arg),* => $ret)>(find(module, functions!(@name $name))?)
                }),* })
            }
        }
    };
    ($(#[$doc:meta])* optional $set:ident { $($name:ident($($arg:ty),*) -> $ret:ty;)* }) => {
        $(#[$doc])*
        pub(crate) struct $set { $(pub $name: Option<functions!(@type $($arg),* => $ret)>),* }

        impl $set {
            fn load(module: HMODULE) -> $set {
                $set { $($name: find(module, functions!(@name $name)).map(|address| {
                    // SAFETY: as above
                    unsafe { std::mem::transmute::<Address, functions!(@type $($arg),* => $ret)>(address) }
                })),* }
            }
        }
    };
}

functions! {
    needed User {
        AdjustWindowRectEx(*mut RECT, u32, BOOL, u32) -> BOOL;
        BeginPaint(HWND, *mut PAINTSTRUCT) -> HDC;
        CreateWindowExW(u32, PCWSTR, PCWSTR, u32, i32, i32, i32, i32, HWND, HMENU, HINSTANCE, *const c_void) -> HWND;
        DefWindowProcW(HWND, u32, WPARAM, LPARAM) -> LRESULT;
        DestroyWindow(HWND) -> BOOL;
        DispatchMessageW(*const MSG) -> LRESULT;
        EndPaint(HWND, *const PAINTSTRUCT) -> BOOL;
        GetClientRect(HWND, *mut RECT) -> BOOL;
        GetMessageTime() -> i32;
        GetMessageW(*mut MSG, HWND, u32, u32) -> BOOL;
        GetProcessWindowStation() -> HANDLE;
        GetUserObjectInformationW(HANDLE, i32, *mut c_void, u32, *mut u32) -> BOOL;
        GetWindowLongPtrW(HWND, i32) -> isize;
        InvalidateRect(HWND, *const RECT, BOOL) -> BOOL;
        LoadCursorW(HINSTANCE, PCWSTR) -> HCURSOR;
        MapVirtualKeyW(u32, u32) -> u32;
        PeekMessageW(*mut MSG, HWND, u32, u32, u32) -> BOOL;
        PostMessageW(HWND, u32, WPARAM, LPARAM) -> BOOL;
        PostQuitMessage(i32) -> ();
        RegisterClassW(*const WNDCLASSW) -> u16;
        ReleaseCapture() -> BOOL;
        SetCapture(HWND) -> HWND;
        SetForegroundWindow(HWND) -> BOOL;
        SetWindowPos(HWND, HWND, i32, i32, i32, i32, u32) -> BOOL;
        SetWindowTextW(HWND, PCWSTR) -> BOOL;
        SetWindowLongPtrW(HWND, i32, isize) -> isize;
        ShowWindow(HWND, i32) -> BOOL;
        SystemParametersInfoW(u32, u32, *mut c_void, u32) -> BOOL;
        TranslateMessage(*const MSG) -> BOOL;
        UnregisterClassW(PCWSTR, HINSTANCE) -> BOOL;
    }
}

functions! {
    needed Gdi {
        PatBlt(HDC, i32, i32, i32, i32, u32) -> BOOL;
        StretchDIBits(HDC, i32, i32, i32, i32, i32, i32, i32, i32, *const c_void, *const BITMAPINFO, u32, u32) -> i32;
    }
}

functions! {
    /// Only newer versions of Windows have these.
    optional Scale {
        AdjustWindowRectExForDpi(*mut RECT, u32, BOOL, u32, u32) -> BOOL;
        GetDpiForSystem() -> u32;
        GetDpiForWindow(HWND) -> u32;
        SetThreadDpiAwarenessContext(isize) -> isize;
    }
}

pub(crate) struct Api {
    pub user: User,
    pub gdi: Gdi,
    pub scale: Scale,
}

static API: OnceLock<Option<Api>> = OnceLock::new();

pub(crate) fn load() -> Result<&'static Api, Error> {
    let api = API.get_or_init(|| {
        let user = library("user32.dll")?;
        Some(Api { user: User::load(user)?, gdi: Gdi::load(library("gdi32.dll")?)?, scale: Scale::load(user) })
    });
    api.as_ref().ok_or_else(|| Error::NoScreen("this Windows cannot show windows: user32 or gdi32 is missing".into()))
}

/// What `load` found
pub(crate) fn loaded() -> Option<&'static Api> {
    API.get()?.as_ref()
}
