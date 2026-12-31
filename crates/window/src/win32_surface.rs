//! A 3D window on Windows: the `HWND`, its size, keys and mouse, and the thread that owns all of this. What draws in it is a renderer,
//! which lives on the same thread: it gets the handle of the window once, and then one `Frame` at a time via a channel.
//!
//! All libraries are loaded exclusively from System32, when the first such window opens.
#![allow(non_snake_case)]
use crate::dx12::{Card, Dx12};
use crate::gl::Frame;
use crate::input::Button;
use crate::pointer::{middle, Pointer};
use crate::win32_gl::Gl;
use crate::{Error, Key, Renderer};
use std::ffi::{c_void, CStr};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{GetLastError, BOOL, HANDLE, HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleExW, GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub(crate) type Address = unsafe extern "system" fn() -> isize;

const LEAVE: u32 = WM_APP + 1;
const LAST: Duration = Duration::from_secs(3);

static GL_CLASS_NAME: [u16; 8] = [b'T' as u16, b'a' as u16, b'n' as u16, b'd' as u16, b'a' as u16, b'G' as u16, b'L' as u16, 0];
static CLASS_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn load_system(name: &str) -> Option<HMODULE> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: `wide` is null-terminated and lives for the call; only System32 is searched.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    (!module.is_null()).then_some(module)
}

pub(crate) fn proc_addr(module: HMODULE, name: &CStr) -> Option<Address> {
    // SAFETY: `module` is never freed and `name` is null-terminated.
    unsafe { GetProcAddress(module, name.as_ptr().cast()) }
}

macro_rules! system_fns {
    (@ty $($a:ty),* => $r:ty) => { unsafe extern "system" fn($($a),*) -> $r };
    (@nm $n:ident) => {
        const { match std::ffi::CStr::from_bytes_with_nul(concat!(stringify!($n), "\0").as_bytes()) { Ok(s) => s, Err(_) => c"" } }
    };
    ($set:ident { $($name:ident($($arg:ty),*) -> $ret:ty;)* }) => {
        struct $set { $($name: system_fns!(@ty $($arg),* => $ret)),* }
        impl $set {
            fn load(module: windows_sys::Win32::Foundation::HMODULE) -> Option<$set> {
                // SAFETY: signatures match Microsoft's Win32, OpenGL 1.1 and DirectX documentation.
                Some($set { $($name: unsafe {
                    std::mem::transmute::<$crate::win32_surface::Address, system_fns!(@ty $($arg),* => $ret)>($crate::win32_surface::proc_addr(module, system_fns!(@nm $name))?)
                }),* })
            }
        }
    };
}
pub(crate) use system_fns;

system_fns!(UserApi {
    AdjustWindowRectEx(*mut RECT, u32, BOOL, u32) -> BOOL;
    ClientToScreen(HWND, *mut POINT) -> BOOL;
    ClipCursor(*const RECT) -> BOOL;
    CreateWindowExW(u32, PCWSTR, PCWSTR, u32, i32, i32, i32, i32, HWND, HMENU, HINSTANCE, *const c_void) -> HWND;
    DefWindowProcW(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    DestroyWindow(HWND) -> BOOL;
    DispatchMessageW(*const MSG) -> LRESULT;
    GetClientRect(HWND, *mut RECT) -> BOOL;
    GetProcessWindowStation() -> HANDLE;
    GetUserObjectInformationW(HANDLE, i32, *mut c_void, u32, *mut u32) -> BOOL;
    GetWindowLongPtrW(HWND, i32) -> isize;
    LoadCursorW(HINSTANCE, PCWSTR) -> HCURSOR;
    MapVirtualKeyW(u32, u32) -> u32;
    PeekMessageW(*mut MSG, HWND, u32, u32, u32) -> BOOL;
    PostMessageW(HWND, u32, WPARAM, LPARAM) -> BOOL;
    RegisterClassW(*const WNDCLASSW) -> u16;
    ReleaseCapture() -> BOOL;
    SetCapture(HWND) -> HWND;
    SetCursorPos(i32, i32) -> BOOL;
    SetForegroundWindow(HWND) -> BOOL;
    SetWindowLongPtrW(HWND, i32, isize) -> isize;
    ShowCursor(BOOL) -> i32;
    ShowWindow(HWND, i32) -> BOOL;
    TranslateMessage(*const MSG) -> BOOL;
    UnregisterClassW(PCWSTR, HINSTANCE) -> BOOL;
});

static USER: OnceLock<Option<UserApi>> = OnceLock::new();

fn user_api() -> Result<&'static UserApi, Error> {
    USER.get_or_init(|| UserApi::load(load_system("user32.dll")?))
        .as_ref()
        .ok_or_else(|| Error::NoScreen("cannot load the window library of Windows, user32.dll".into()))
}

fn module() -> HMODULE {
    const FROM_ADDRESS_NOT_COUNTED: u32 = 4 | 2;
    let mut h = null_mut();
    // SAFETY: valid static pointer inside this module.
    unsafe {
        if GetModuleHandleExW(FROM_ADDRESS_NOT_COUNTED, GL_CLASS_NAME.as_ptr(), &mut h) == 0 {
            h = GetModuleHandleW(null());
        }
    }
    h
}

fn wide(text: &str) -> Vec<u16> {
    text.chars().filter(|c| *c != '\0').take(1000).collect::<String>().encode_utf16().chain([0]).collect()
}

fn can_be_seen(user: &UserApi) -> bool {
    const FLAGS: i32 = 1;
    const VISIBLE: u32 = 1;
    let mut flags = [0u32; 3];
    // SAFETY: writes at most size_of::<[u32; 3]>() bytes into `flags`.
    let known = unsafe {
        let station = (user.GetProcessWindowStation)();
        (user.GetUserObjectInformationW)(station, FLAGS, flags.as_mut_ptr().cast(), size_of::<[u32; 3]>() as u32, null_mut())
    };
    known == 0 || flags[2] & VISIBLE != 0
}

/// What draws in the window, on its thread
enum Painter {
    Gl(Gl),
    Dx12(Box<Dx12>),
}

impl Painter {
    /// SAFETY: on the thread of `hwnd`, which is a window of this program that lives longer than what this gives.
    unsafe fn open(hwnd: HWND, renderer: Renderer) -> Result<Painter, Error> {
        Ok(match renderer {
            Renderer::OpenGl => Painter::Gl(Gl::open(hwnd)?),
            Renderer::DirectX12 => Painter::Dx12(Box::new(Dx12::open(hwnd, Card::First)?)),
            Renderer::DirectX12Software => Painter::Dx12(Box::new(Dx12::open(hwnd, Card::Software)?)),
        })
    }

    /// Draws and shows a frame, and gives the error of OpenGL, which is 0 for none and with DirectX 12. SAFETY: as `open`.
    unsafe fn draw(&mut self, frame: &Frame, size: (u32, u32)) -> Result<u32, Error> {
        match self {
            Painter::Gl(gl) => gl.draw(frame, size),
            Painter::Dx12(dx12) => dx12.draw(frame, size).map(|()| 0),
        }
    }
}

struct Shared {
    open: AtomicBool,
    width: AtomicU32,
    height: AtomicU32,
    keys: Mutex<u128>,
    /// What went down since the last frame, also when it is up again
    pressed: Mutex<u128>,
    pointer: Mutex<Pointer>,
    /// The program wants the mouse held in the window.
    look: AtomicBool,
    /// The window has the keyboard.
    focused: AtomicBool,
    /// The mouse is held now, and has to go back to the middle.
    held: AtomicBool,
    far: AtomicBool,
}

impl Shared {
    fn pointer(&self) -> std::sync::MutexGuard<'_, Pointer> {
        self.pointer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn middle(&self) -> (f32, f32) {
        middle(self.width.load(Relaxed), self.height.load(Relaxed))
    }
}

enum Command {
    Present(Box<Frame>, mpsc::SyncSender<Result<u32, Error>>),
    Close,
}

pub(crate) struct Surface {
    shared: Arc<Shared>,
    tx: mpsc::Sender<Command>,
    hwnd: usize,
    thread: Option<JoinHandle<()>>,
}

impl Surface {
    pub fn open(title: &str, width: u32, height: u32, renderer: Renderer) -> Result<Surface, Error> {
        let user = user_api()?;
        if !can_be_seen(user) {
            return Err(Error::NoScreen("there is no screen for a 3D window: running without an interactive desktop".into()));
        }
        let shared = Arc::new(Shared {
            open: AtomicBool::new(true),
            width: AtomicU32::new(width),
            height: AtomicU32::new(height),
            keys: Mutex::new(0),
            pressed: Mutex::new(0),
            pointer: Mutex::new(Pointer::default()),
            look: AtomicBool::new(false),
            focused: AtomicBool::new(true),
            held: AtomicBool::new(false),
            far: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread_shared = shared.clone();
        let title = title.to_string();
        let thread = std::thread::Builder::new()
            .name("gl-window".into())
            .spawn(move || window_thread(user, thread_shared, &title, (width, height), renderer, rx, ready_tx))
            .map_err(|e| Error::NoScreen(format!("cannot open a 3D window: {e}")))?;
        let hwnd = ready_rx
            .recv()
            .unwrap_or_else(|_| Err(Error::NoScreen("the thread of the 3D window ended before anything could draw in it".into())))?;
        Ok(Surface { shared, tx, hwnd, thread: Some(thread) })
    }

    /// The handle of the window, for tests
    #[cfg(test)]
    pub fn number(&self) -> usize {
        self.hwnd
    }

    pub fn is_open(&self) -> bool {
        self.shared.open.load(Relaxed)
    }

    pub fn size(&self) -> (u32, u32) {
        (self.shared.width.load(Relaxed), self.shared.height.load(Relaxed))
    }

    pub fn key_held(&self, key: Key) -> bool {
        let bits = *self.shared.keys.lock().unwrap_or_else(PoisonError::into_inner);
        bits & key.bit() != 0
    }

    /// The keys that went down since this was asked the last time
    pub fn take_pressed(&self) -> u128 {
        std::mem::take(&mut *self.shared.pressed.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// What the mouse did since this was asked the last time
    pub fn take_pointer(&self) -> Pointer {
        self.shared.pointer().take()
    }

    /// Holds the mouse in the window, where nobody sees it, or lets it go
    pub fn look(&self, on: bool) {
        self.shared.look.store(on, Relaxed);
    }

    pub fn present(&mut self, frame: Frame) -> Result<u32, Error> {
        if !self.is_open() {
            return Ok(0);
        }
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        self.tx.send(Command::Present(Box::new(frame), ack_tx)).map_err(|_| Error::Lost("the 3D window is closed".into()))?;
        ack_rx.recv().unwrap_or(Ok(0))
    }

    pub fn close(&mut self) {
        self.shared.open.store(false, Relaxed);
        let _ = self.tx.send(Command::Close);
        // SAFETY: no pointers passed; posting to a closed HWND harmlessly returns 0.
        unsafe { (user_api().map(|user| (user.PostMessageW)(self.hwnd as HWND, LEAVE, 0, 0))).ok() };
        if let Some(thread) = self.thread.take() {
            let end = Instant::now() + LAST;
            while !thread.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(2));
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.close();
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(user) = USER.get().and_then(Option::as_ref) else { return 0 };
    if msg == WM_NCCREATE {
        let create = &*(l as *const CREATESTRUCTW);
        (user.SetWindowLongPtrW)(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    let ptr = (user.GetWindowLongPtrW)(hwnd, GWLP_USERDATA) as *const Shared;
    if let Some(shared) = ptr.as_ref() {
        match msg {
            WM_CLOSE | WM_DESTROY | LEAVE => {
                shared.open.store(false, Relaxed);
                // The thread of the window takes it away, after what draws in it.
                if msg == WM_CLOSE {
                    return 0;
                }
            }
            WM_SIZE => {
                let width = (l & 0xFFFF) as u32;
                let height = ((l >> 16) & 0xFFFF) as u32;
                shared.width.store(width.max(1), Relaxed);
                shared.height.store(height.max(1), Relaxed);
                return 0;
            }
            WM_SETFOCUS => {
                shared.focused.store(true, Relaxed);
                return 0;
            }
            WM_MOUSEMOVE => {
                let part = |at: isize| f32::from((l >> at) as u16 as i16);
                let middle = shared.held.load(Relaxed).then(|| shared.middle());
                let far = shared.pointer().go(part(0), part(16), middle);
                shared.far.store(far, Relaxed);
                return 0;
            }
            WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
                let button = match msg {
                    WM_LBUTTONDOWN | WM_LBUTTONUP => Button::Left,
                    WM_MBUTTONDOWN | WM_MBUTTONUP => Button::Middle,
                    _ => Button::Right,
                };
                let any = {
                    let mut pointer = shared.pointer();
                    pointer.button(button, matches!(msg, WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN));
                    pointer.is_any_down()
                };
                // While a button is down, the window hears of the mouse outside of it too.
                if any {
                    (user.SetCapture)(hwnd);
                } else {
                    (user.ReleaseCapture)();
                }
                return 0;
            }
            WM_KILLFOCUS => {
                shared.focused.store(false, Relaxed);
                shared.pointer().let_go();
                *shared.keys.lock().unwrap_or_else(PoisonError::into_inner) = 0;
                return 0;
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
                let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
                let mut scan = ((l >> 16) & 0xFF) as u32;
                if scan == 0 {
                    scan = (user.MapVirtualKeyW)(w as u32, 0);
                }
                if (l >> 24) & 1 != 0 {
                    scan |= 0x100;
                }
                if let Some(key) = Key::from_windows(scan) {
                    let mut bits = shared.keys.lock().unwrap_or_else(PoisonError::into_inner);
                    if down {
                        // It repeats while it is held, and only the first one counts.
                        if *bits & key.bit() == 0 {
                            *shared.pressed.lock().unwrap_or_else(PoisonError::into_inner) |= key.bit();
                        }
                        *bits |= key.bit();
                    } else {
                        *bits &= !key.bit();
                    }
                }
                if matches!(msg, WM_KEYDOWN | WM_KEYUP) {
                    return 0;
                }
            }
            _ => {}
        }
    }
    (user.DefWindowProcW)(hwnd, msg, w, l)
}

/// Holds the mouse in the window while the program wants it and the window has the keyboard. SAFETY: called only on the thread of `hwnd`.
unsafe fn follow(user: &UserApi, hwnd: HWND, shared: &Shared, wanted: bool) {
    let held = shared.held.load(Relaxed);
    if wanted != held {
        shared.held.store(wanted, Relaxed);
        (user.ShowCursor)(i32::from(!wanted));
        if wanted {
            // From here to the middle is no movement.
            let middle = shared.middle();
            shared.pointer().at = middle;
        } else {
            (user.ClipCursor)(null());
        }
    }
    if wanted && (!held || shared.far.swap(false, Relaxed)) {
        let mut inside: RECT = zeroed();
        (user.GetClientRect)(hwnd, &mut inside);
        let mut corner = POINT { x: 0, y: 0 };
        (user.ClientToScreen)(hwnd, &mut corner);
        let edges = RECT { left: corner.x, top: corner.y, right: corner.x + inside.right, bottom: corner.y + inside.bottom };
        (user.ClipCursor)(&edges);
        let middle = shared.middle();
        (user.SetCursorPos)(corner.x + middle.0 as i32, corner.y + middle.1 as i32);
    }
}

fn window_thread(
    user: &'static UserApi,
    shared: Arc<Shared>,
    title: &str,
    size: (u32, u32),
    renderer: Renderer,
    rx: mpsc::Receiver<Command>,
    ready: mpsc::SyncSender<Result<usize, Error>>,
) {
    // SAFETY: `shared` lives until the end of this function, and so longer than the window.
    let setup = unsafe { create_window(user, &shared, title, size, renderer) };
    let (hwnd, mut painter) = match setup {
        Ok(both) => both,
        Err(err) => {
            shared.open.store(false, Relaxed);
            let _ = ready.send(Err(err));
            return;
        }
    };
    let _ = ready.send(Ok(hwnd as usize));

    // SAFETY: `hwnd` and `painter` are valid and exclusively owned by this thread until cleanup below.
    unsafe {
        let mut msg: MSG = zeroed();
        while shared.open.load(Relaxed) {
            while (user.PeekMessageW)(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                (user.TranslateMessage)(&msg);
                (user.DispatchMessageW)(&msg);
            }
            if !shared.open.load(Relaxed) {
                break;
            }
            follow(user, hwnd, &shared, shared.look.load(Relaxed) && shared.focused.load(Relaxed));
            match rx.recv_timeout(Duration::from_millis(4)) {
                Ok(Command::Present(frame, ack)) => {
                    let size = (shared.width.load(Relaxed).max(1), shared.height.load(Relaxed).max(1));
                    let _ = ack.send(painter.draw(&frame, size));
                }
                Ok(Command::Close) => {
                    shared.open.store(false, Relaxed);
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    shared.open.store(false, Relaxed);
                    break;
                }
            }
        }
        follow(user, hwnd, &shared, false);
        drop(painter);
        (user.SetWindowLongPtrW)(hwnd, GWLP_USERDATA, 0);
        (user.DestroyWindow)(hwnd);
        let _guard = CLASS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        (user.UnregisterClassW)(GL_CLASS_NAME.as_ptr(), module());
    }
}

/// The window and what draws in it. SAFETY: called only on the thread of the window; `shared` outlives the HWND.
unsafe fn create_window(
    user: &'static UserApi,
    shared: &Arc<Shared>,
    title: &str,
    (width, height): (u32, u32),
    renderer: Renderer,
) -> Result<(HWND, Painter), Error> {
    let hinst = module();
    let class = WNDCLASSW {
        style: CS_OWNDC,
        lpfnWndProc: Some(window_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: null_mut(),
        hCursor: (user.LoadCursorW)(null_mut(), IDC_ARROW),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: GL_CLASS_NAME.as_ptr(),
    };
    {
        let _guard = CLASS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        (user.RegisterClassW)(&class);
    }
    let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
    let mut rect = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
    (user.AdjustWindowRectEx)(&mut rect, style, 0, 0);
    let title_w = wide(title);
    let hwnd = (user.CreateWindowExW)(
        0,
        GL_CLASS_NAME.as_ptr(),
        title_w.as_ptr(),
        style,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        rect.right - rect.left,
        rect.bottom - rect.top,
        null_mut(),
        null_mut(),
        hinst,
        Arc::as_ptr(shared).cast(),
    );
    if hwnd.is_null() {
        return Err(Error::NoScreen(format!("cannot create a 3D window: Windows error {}", GetLastError())));
    }
    let painter = match Painter::open(hwnd, renderer) {
        Ok(painter) => painter,
        Err(e) => {
            (user.DestroyWindow)(hwnd);
            return Err(e);
        }
    };
    let mut client: RECT = zeroed();
    (user.GetClientRect)(hwnd, &mut client);
    shared.width.store(client.right.max(1) as u32, Relaxed);
    shared.height.store(client.bottom.max(1) as u32, Relaxed);
    (user.ShowWindow)(hwnd, SW_SHOWNORMAL);
    (user.SetForegroundWindow)(hwnd);
    Ok((hwnd, painter))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;

    /// What draws in a window has to go before the window does, also when the user closes it.
    #[test]
    fn a_window_that_the_user_closes_is_there_until_nothing_draws_in_it() {
        let user = user_api().unwrap();
        if !can_be_seen(user) {
            return;
        }
        let shared = Arc::new(Shared {
            open: AtomicBool::new(true),
            width: AtomicU32::new(64),
            height: AtomicU32::new(64),
            keys: Mutex::new(0),
            pressed: Mutex::new(0),
            pointer: Mutex::new(Pointer::default()),
            look: AtomicBool::new(false),
            focused: AtomicBool::new(true),
            held: AtomicBool::new(false),
            far: AtomicBool::new(false),
        });
        // SAFETY: all happens on this thread, and `shared` lives until the end.
        unsafe {
            let (hwnd, painter) = match create_window(user, &shared, "Tanda closed", (64, 64), Renderer::OpenGl) {
                Ok(both) => both,
                Err(Error::NoScreen(_)) => return,
                Err(e) => panic!("{e}"),
            };
            window_proc(hwnd, WM_CLOSE, 0, 0);
            assert!(!shared.open.load(Relaxed));
            assert!(IsWindow(hwnd) != 0, "the window is gone, and something still draws in it");
            drop(painter);
            (user.SetWindowLongPtrW)(hwnd, GWLP_USERDATA, 0);
            (user.DestroyWindow)(hwnd);
        }
    }
}
