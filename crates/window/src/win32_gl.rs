//! Native Windows OpenGL backend using dynamically loaded `opengl32.dll`, `user32.dll`, and `gdi32.dll`.
//!
//! No external C crates or OpenGL loaders are used. All libraries are loaded exclusively from System32.
//! A dedicated thread owns the `HWND`, `HDC`, and `HGLRC`, receives one `Frame` at a time via channel,
//! renders with OpenGL 1.1 depth-buffered triangles, swaps buffers, and reports `glGetError()`.
#![allow(non_snake_case)]
use crate::gl::{Frame, Mat4};
use crate::input::Button;
use crate::pointer::{middle, Pointer};
use crate::skin::{self, Skins};
use crate::{Error, Key};
use std::ffi::{c_void, CStr};
use std::mem::{size_of, size_of_val, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{GetLastError, BOOL, HANDLE, HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleExW, GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[allow(clippy::upper_case_acronyms)]
type HGLRC = *mut c_void;
type Address = unsafe extern "system" fn() -> isize;

const LEAVE: u32 = WM_APP + 1;
const LAST: Duration = Duration::from_secs(3);

const PFD_DRAW_TO_WINDOW: u32 = 0x0000_0004;
const PFD_SUPPORT_OPENGL: u32 = 0x0000_0020;
const PFD_DOUBLEBUFFER: u32 = 0x0000_0001;
const PFD_TYPE_RGBA: u8 = 0;
const PFD_MAIN_PLANE: u8 = 0;

const GL_COLOR_BUFFER_BIT: u32 = 0x0000_4000;
const GL_DEPTH_BUFFER_BIT: u32 = 0x0000_0100;
const GL_DEPTH_TEST: u32 = 0x0B71;
const GL_LEQUAL: u32 = 0x0203;
const GL_MODELVIEW: u32 = 0x1700;
const GL_PROJECTION: u32 = 0x1701;
const GL_TRIANGLES: u32 = 0x0004;
const GL_FLOAT: u32 = 0x1406;
const GL_VERTEX_ARRAY: u32 = 0x8074;
const GL_COLOR_ARRAY: u32 = 0x8076;

#[repr(C)]
struct PixelFormatDescriptor {
    n_size: u16,
    n_version: u16,
    dw_flags: u32,
    i_pixel_type: u8,
    c_color_bits: u8,
    c_red_bits: u8,
    c_red_shift: u8,
    c_green_bits: u8,
    c_green_shift: u8,
    c_blue_bits: u8,
    c_blue_shift: u8,
    c_alpha_bits: u8,
    c_alpha_shift: u8,
    c_accum_bits: u8,
    c_accum_red_bits: u8,
    c_accum_green_bits: u8,
    c_accum_blue_bits: u8,
    c_accum_alpha_bits: u8,
    c_depth_bits: u8,
    c_stencil_bits: u8,
    c_aux_buffers: u8,
    i_layer_type: u8,
    b_reserved: u8,
    dw_layer_mask: u32,
    dw_visible_mask: u32,
    dw_damage_mask: u32,
}

const _: () = assert!(size_of::<PixelFormatDescriptor>() == 40);

static GL_CLASS_NAME: [u16; 8] = [b'T' as u16, b'a' as u16, b'n' as u16, b'd' as u16, b'a' as u16, b'G' as u16, b'L' as u16, 0];
static CLASS_LOCK: Mutex<()> = Mutex::new(());

fn load_system(name: &str) -> Option<HMODULE> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: `wide` is null-terminated and lives for the call; only System32 is searched.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    (!module.is_null()).then_some(module)
}

fn proc_addr(module: HMODULE, name: &CStr) -> Option<Address> {
    // SAFETY: `module` is never freed and `name` is null-terminated.
    unsafe { GetProcAddress(module, name.as_ptr().cast()) }
}

macro_rules! gl_fns {
    (@ty $($a:ty),* => $r:ty) => { unsafe extern "system" fn($($a),*) -> $r };
    (@nm $n:ident) => {
        const { match CStr::from_bytes_with_nul(concat!(stringify!($n), "\0").as_bytes()) { Ok(s) => s, Err(_) => c"" } }
    };
    ($set:ident { $($name:ident($($arg:ty),*) -> $ret:ty;)* }) => {
        struct $set { $($name: gl_fns!(@ty $($arg),* => $ret)),* }
        impl $set {
            fn load(module: HMODULE) -> Option<$set> {
                // SAFETY: signatures match Microsoft's Win32 / OpenGL 1.1 documentation.
                Some($set { $($name: unsafe {
                    std::mem::transmute::<Address, gl_fns!(@ty $($arg),* => $ret)>(proc_addr(module, gl_fns!(@nm $name))?)
                }),* })
            }
        }
    };
}

gl_fns!(GlApi {
    wglCreateContext(HDC) -> HGLRC;
    wglMakeCurrent(HDC, HGLRC) -> BOOL;
    wglDeleteContext(HGLRC) -> BOOL;
    glClearColor(f32, f32, f32, f32) -> ();
    glClear(u32) -> ();
    glEnable(u32) -> ();
    glDepthFunc(u32) -> ();
    glViewport(i32, i32, i32, i32) -> ();
    glMatrixMode(u32) -> ();
    glLoadMatrixf(*const f32) -> ();
    glDisable(u32) -> ();
    glEnableClientState(u32) -> ();
    glVertexPointer(i32, u32, i32, *const c_void) -> ();
    glColorPointer(i32, u32, i32, *const c_void) -> ();
    glDrawArrays(u32, i32, i32) -> ();
    glGetError() -> u32;
    glFlush() -> ();
});

gl_fns!(UserApi {
    AdjustWindowRectEx(*mut RECT, u32, BOOL, u32) -> BOOL;
    ClientToScreen(HWND, *mut POINT) -> BOOL;
    ClipCursor(*const RECT) -> BOOL;
    CreateWindowExW(u32, PCWSTR, PCWSTR, u32, i32, i32, i32, i32, HWND, HMENU, HINSTANCE, *const c_void) -> HWND;
    DefWindowProcW(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    DestroyWindow(HWND) -> BOOL;
    DispatchMessageW(*const MSG) -> LRESULT;
    GetClientRect(HWND, *mut RECT) -> BOOL;
    GetDC(HWND) -> HDC;
    GetProcessWindowStation() -> HANDLE;
    GetUserObjectInformationW(HANDLE, i32, *mut c_void, u32, *mut u32) -> BOOL;
    GetWindowLongPtrW(HWND, i32) -> isize;
    LoadCursorW(HINSTANCE, PCWSTR) -> HCURSOR;
    MapVirtualKeyW(u32, u32) -> u32;
    PeekMessageW(*mut MSG, HWND, u32, u32, u32) -> BOOL;
    PostMessageW(HWND, u32, WPARAM, LPARAM) -> BOOL;
    RegisterClassW(*const WNDCLASSW) -> u16;
    ReleaseCapture() -> BOOL;
    ReleaseDC(HWND, HDC) -> i32;
    SetCapture(HWND) -> HWND;
    SetCursorPos(i32, i32) -> BOOL;
    SetForegroundWindow(HWND) -> BOOL;
    SetWindowLongPtrW(HWND, i32, isize) -> isize;
    ShowCursor(BOOL) -> i32;
    ShowWindow(HWND, i32) -> BOOL;
    TranslateMessage(*const MSG) -> BOOL;
    UnregisterClassW(PCWSTR, HINSTANCE) -> BOOL;
});

gl_fns!(GdiApi {
    ChoosePixelFormat(HDC, *const PixelFormatDescriptor) -> i32;
    SetPixelFormat(HDC, i32, *const PixelFormatDescriptor) -> BOOL;
    SwapBuffers(HDC) -> BOOL;
});

struct Apis {
    gl: GlApi,
    skin: skin::Api,
    user: UserApi,
    gdi: GdiApi,
}

static APIS: OnceLock<Option<Apis>> = OnceLock::new();

fn apis() -> Result<&'static Apis, Error> {
    APIS.get_or_init(|| {
        let user = UserApi::load(load_system("user32.dll")?)?;
        let gdi = GdiApi::load(load_system("gdi32.dll")?)?;
        let opengl = load_system("opengl32.dll")?;
        let gl = GlApi::load(opengl)?;
        // SAFETY: `opengl` is never freed and `name` is null-terminated.
        let skin = skin::Api::load(|name| unsafe { GetProcAddress(opengl, name.as_ptr().cast()) }.map(|f| f as *mut c_void))?;
        Some(Apis { gl, skin, user, gdi })
    })
    .as_ref()
    .ok_or_else(|| Error::NoScreen("cannot load opengl32.dll or Win32 window libraries".into()))
}

fn loaded_apis() -> Option<&'static Apis> {
    APIS.get().and_then(Option::as_ref)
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

pub(crate) struct GlBackend {
    shared: Arc<Shared>,
    tx: mpsc::Sender<Command>,
    hwnd: usize,
    thread: Option<JoinHandle<()>>,
}

impl GlBackend {
    pub fn open(title: &str, width: u32, height: u32) -> Result<GlBackend, Error> {
        let api = apis()?;
        if !can_be_seen(&api.user) {
            return Err(Error::NoScreen("there is no screen for an OpenGL window: running without an interactive desktop".into()));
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
            .spawn(move || gl_thread(api, thread_shared, &title, width, height, rx, ready_tx))
            .map_err(|e| Error::NoScreen(format!("cannot open an OpenGL window: {e}")))?;
        let hwnd =
            ready_rx.recv().unwrap_or_else(|_| Err(Error::NoScreen("OpenGL window thread exited before creating a context".into())))?;
        Ok(GlBackend { shared, tx, hwnd, thread: Some(thread) })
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
        self.tx.send(Command::Present(Box::new(frame), ack_tx)).map_err(|_| Error::Lost("the OpenGL window is closed".into()))?;
        ack_rx.recv().unwrap_or(Ok(0))
    }

    pub fn close(&mut self) {
        self.shared.open.store(false, Relaxed);
        let _ = self.tx.send(Command::Close);
        // SAFETY: no pointers passed; posting to a closed HWND harmlessly returns 0.
        unsafe { (apis().map(|a| (a.user.PostMessageW)(self.hwnd as HWND, LEAVE, 0, 0))).ok() };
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

impl Drop for GlBackend {
    fn drop(&mut self) {
        self.close();
    }
}

unsafe extern "system" fn gl_wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(api) = loaded_apis() else { return 0 };
    if msg == WM_NCCREATE {
        let create = &*(l as *const CREATESTRUCTW);
        (api.user.SetWindowLongPtrW)(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    let ptr = (api.user.GetWindowLongPtrW)(hwnd, GWLP_USERDATA) as *const Shared;
    if let Some(shared) = ptr.as_ref() {
        match msg {
            WM_CLOSE | WM_DESTROY | LEAVE => {
                shared.open.store(false, Relaxed);
                if msg == WM_CLOSE {
                    (api.user.DestroyWindow)(hwnd);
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
                    (api.user.SetCapture)(hwnd);
                } else {
                    (api.user.ReleaseCapture)();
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
                    scan = (api.user.MapVirtualKeyW)(w as u32, 0);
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
    (api.user.DefWindowProcW)(hwnd, msg, w, l)
}

/// Holds the mouse in the window while the program wants it and the window has the keyboard. SAFETY: called only on the thread of `hwnd`.
unsafe fn follow(api: &Apis, hwnd: HWND, shared: &Shared, wanted: bool) {
    let held = shared.held.load(Relaxed);
    if wanted != held {
        shared.held.store(wanted, Relaxed);
        (api.user.ShowCursor)(i32::from(!wanted));
        if wanted {
            // From here to the middle is no movement.
            let middle = shared.middle();
            shared.pointer().at = middle;
        } else {
            (api.user.ClipCursor)(null());
        }
    }
    if wanted && (!held || shared.far.swap(false, Relaxed)) {
        let mut inside: RECT = zeroed();
        (api.user.GetClientRect)(hwnd, &mut inside);
        let mut corner = POINT { x: 0, y: 0 };
        (api.user.ClientToScreen)(hwnd, &mut corner);
        let edges = RECT { left: corner.x, top: corner.y, right: corner.x + inside.right, bottom: corner.y + inside.bottom };
        (api.user.ClipCursor)(&edges);
        let middle = shared.middle();
        (api.user.SetCursorPos)(corner.x + middle.0 as i32, corner.y + middle.1 as i32);
    }
}

fn gl_thread(
    api: &'static Apis,
    shared: Arc<Shared>,
    title: &str,
    width: u32,
    height: u32,
    rx: mpsc::Receiver<Command>,
    ready: mpsc::SyncSender<Result<usize, Error>>,
) {
    let setup = unsafe { create_gl_window(api, &shared, title, width, height) };
    let (hwnd, hdc, hglrc) = match setup {
        Ok(handles) => handles,
        Err(err) => {
            shared.open.store(false, Relaxed);
            let _ = ready.send(Err(err));
            return;
        }
    };
    let _ = ready.send(Ok(hwnd as usize));

    // SAFETY: `hwnd`, `hdc`, and `hglrc` are valid and exclusively owned by this thread until cleanup below.
    unsafe {
        (api.gl.glEnable)(GL_DEPTH_TEST);
        (api.gl.glDepthFunc)(GL_LEQUAL);
        let mut msg: MSG = zeroed();
        let mut skins = Skins::default();
        while shared.open.load(Relaxed) {
            while (api.user.PeekMessageW)(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                (api.user.TranslateMessage)(&msg);
                (api.user.DispatchMessageW)(&msg);
            }
            if !shared.open.load(Relaxed) {
                break;
            }
            follow(api, hwnd, &shared, shared.look.load(Relaxed) && shared.focused.load(Relaxed));
            match rx.recv_timeout(Duration::from_millis(4)) {
                Ok(Command::Present(frame, ack)) => {
                    let (w, h) = (shared.width.load(Relaxed).max(1), shared.height.load(Relaxed).max(1));
                    (api.gl.glViewport)(0, 0, w as i32, h as i32);
                    (api.gl.glClearColor)(frame.clear_color[0], frame.clear_color[1], frame.clear_color[2], 1.0);
                    (api.gl.glClear)(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
                    (api.gl.glMatrixMode)(GL_PROJECTION);
                    (api.gl.glLoadMatrixf)(frame.projection.0.as_ptr());
                    (api.gl.glMatrixMode)(GL_MODELVIEW);
                    (api.gl.glLoadMatrixf)(frame.view.0.as_ptr());
                    draw(api, &frame);
                    skins.draw(&api.skin, &frame.textured);
                    if !frame.flat.is_empty() {
                        glass(api, &frame);
                    }
                    (api.gl.glFlush)();
                    let err = (api.gl.glGetError)();
                    (api.gdi.SwapBuffers)(hdc);
                    let _ = ack.send(Ok(err));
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
        follow(api, hwnd, &shared, false);
        (api.gl.wglMakeCurrent)(null_mut(), null_mut());
        (api.gl.wglDeleteContext)(hglrc);
        (api.user.ReleaseDC)(hwnd, hdc);
        (api.user.SetWindowLongPtrW)(hwnd, GWLP_USERDATA, 0);
        (api.user.DestroyWindow)(hwnd);
        let _guard = CLASS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        (api.user.UnregisterClassW)(GL_CLASS_NAME.as_ptr(), module());
    }
}

/// The triangles of the scene that have only colors, as one array: two calls for each corner would be most of the time of a big
/// scene. SAFETY: on the thread of the context, with the matrices of the scene loaded.
unsafe fn draw(api: &Apis, frame: &Frame) {
    let floats = |p: *const f32| p.cast::<c_void>();
    (api.gl.glEnableClientState)(GL_VERTEX_ARRAY);
    (api.gl.glEnableClientState)(GL_COLOR_ARRAY);
    let corners = frame.verts.len().min(frame.colors.len());
    if corners > 0 {
        (api.gl.glVertexPointer)(3, GL_FLOAT, 0, floats(frame.verts.as_ptr().cast()));
        (api.gl.glColorPointer)(3, GL_FLOAT, 0, floats(frame.colors.as_ptr().cast()));
        (api.gl.glDrawArrays)(GL_TRIANGLES, 0, corners as i32);
    }
}

/// Text lies on the glass: its places are those of the screen already, and nothing hides it. SAFETY: as `draw`.
unsafe fn glass(api: &Apis, frame: &Frame) {
    type Flat = ([f32; 2], [f32; 3]);
    let floats = |p: *const f32| p.cast::<c_void>();
    let all = frame.flat.as_ptr().cast::<u8>();
    let as_it_is = Mat4::identity();
    (api.gl.glLoadMatrixf)(as_it_is.0.as_ptr());
    (api.gl.glMatrixMode)(GL_PROJECTION);
    (api.gl.glLoadMatrixf)(as_it_is.0.as_ptr());
    let step = size_of_val(&frame.flat[0]) as i32;
    let place = all.add(std::mem::offset_of!(Flat, 0)).cast();
    let color = all.add(std::mem::offset_of!(Flat, 1)).cast();
    (api.gl.glVertexPointer)(2, GL_FLOAT, step, floats(place));
    (api.gl.glColorPointer)(3, GL_FLOAT, step, floats(color));
    (api.gl.glDisable)(GL_DEPTH_TEST);
    (api.gl.glDrawArrays)(GL_TRIANGLES, 0, frame.flat.len() as i32);
    (api.gl.glEnable)(GL_DEPTH_TEST);
}

/// SAFETY: called only on the dedicated GL thread with valid `api` pointers; `shared` outlives the HWND.
unsafe fn create_gl_window(
    api: &'static Apis,
    shared: &Arc<Shared>,
    title: &str,
    width: u32,
    height: u32,
) -> Result<(HWND, HDC, HGLRC), Error> {
    let hinst = module();
    let class = WNDCLASSW {
        style: CS_OWNDC,
        lpfnWndProc: Some(gl_wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: null_mut(),
        hCursor: (api.user.LoadCursorW)(null_mut(), IDC_ARROW),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: GL_CLASS_NAME.as_ptr(),
    };
    {
        let _guard = CLASS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        (api.user.RegisterClassW)(&class);
    }
    let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
    let mut rect = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
    (api.user.AdjustWindowRectEx)(&mut rect, style, 0, 0);
    let title_w = wide(title);
    let hwnd = (api.user.CreateWindowExW)(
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
        return Err(Error::NoScreen(format!("cannot create OpenGL window: Windows error {}", GetLastError())));
    }
    let hdc = (api.user.GetDC)(hwnd);
    if hdc.is_null() {
        (api.user.DestroyWindow)(hwnd);
        return Err(Error::NoScreen("cannot acquire device context for OpenGL window".into()));
    }
    let pfd = PixelFormatDescriptor {
        n_size: size_of::<PixelFormatDescriptor>() as u16,
        n_version: 1,
        dw_flags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
        i_pixel_type: PFD_TYPE_RGBA,
        c_color_bits: 32,
        c_red_bits: 0,
        c_red_shift: 0,
        c_green_bits: 0,
        c_green_shift: 0,
        c_blue_bits: 0,
        c_blue_shift: 0,
        c_alpha_bits: 0,
        c_alpha_shift: 0,
        c_accum_bits: 0,
        c_accum_red_bits: 0,
        c_accum_green_bits: 0,
        c_accum_blue_bits: 0,
        c_accum_alpha_bits: 0,
        c_depth_bits: 24,
        c_stencil_bits: 8,
        c_aux_buffers: 0,
        i_layer_type: PFD_MAIN_PLANE,
        b_reserved: 0,
        dw_layer_mask: 0,
        dw_visible_mask: 0,
        dw_damage_mask: 0,
    };
    let format = (api.gdi.ChoosePixelFormat)(hdc, &pfd);
    if format == 0 || (api.gdi.SetPixelFormat)(hdc, format, &pfd) == 0 {
        (api.user.ReleaseDC)(hwnd, hdc);
        (api.user.DestroyWindow)(hwnd);
        return Err(Error::NoScreen(format!("cannot set OpenGL pixel format: Windows error {}", GetLastError())));
    }
    let hglrc = (api.gl.wglCreateContext)(hdc);
    if hglrc.is_null() || (api.gl.wglMakeCurrent)(hdc, hglrc) == 0 {
        if !hglrc.is_null() {
            (api.gl.wglDeleteContext)(hglrc);
        }
        (api.user.ReleaseDC)(hwnd, hdc);
        (api.user.DestroyWindow)(hwnd);
        return Err(Error::NoScreen(format!("cannot create OpenGL context: Windows error {}", GetLastError())));
    }
    let mut client: RECT = zeroed();
    (api.user.GetClientRect)(hwnd, &mut client);
    shared.width.store(client.right.max(1) as u32, Relaxed);
    shared.height.store(client.bottom.max(1) as u32, Relaxed);
    (api.user.ShowWindow)(hwnd, SW_SHOWNORMAL);
    (api.user.SetForegroundWindow)(hwnd);
    Ok((hwnd, hdc, hglrc))
}

#[cfg(test)]
mod tests {
    use crate::gl::GlWindow;
    use crate::{Error, Key};

    #[test]
    fn wgl_smoke_test() {
        let mut w = match GlWindow::open("Tanda GL Smoke", 320, 240) {
            Ok(w) => w,
            Err(Error::NoScreen(msg)) => {
                eprintln!("skipping WGL smoke test (headless environment): {msg}");
                return;
            }
            Err(err) => panic!("unexpected OpenGL error: {err}"),
        };
        assert!(w.is_open());
        w.clear(0.1, 0.2, 0.35).unwrap();
        w.camera(0.0, 1.5, 4.0, 0.0, 0.0, 0.0, 60.0).unwrap();
        w.cube(0.0, 0.0, 0.0, 0.4, 0.7, 0.0, 1.0, 0.9, 0.35, 0.2).unwrap();
        assert_eq!(w.show().unwrap(), 0.0, "no time has passed before the first frame");
        assert!(w.show().unwrap() > 0.0);
        assert_eq!(w.last_error(), 0, "glGetError() must be 0");
        let _ = w.key_held(Key::Escape);
        w.close();
        assert!(!w.is_open());
    }
}
