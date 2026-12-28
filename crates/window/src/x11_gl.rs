//! Native Linux OpenGL backend using dynamically loaded `libX11.so.6` and `libGL.so.1` (GLX).
//!
//! No external C crates or OpenGL loaders are used. Libraries are loaded lazily via `dlopen`/`dlsym`
//! only when `GlWindow::open` is called. A dedicated thread owns the X11 `Display`, `Window`,
//! `Colormap`, and `GLXContext`, receives one `Frame` at a time via channel, renders with OpenGL 1.1
//! depth-buffered triangles, swaps buffers, and reports `glGetError()`.
#![allow(non_snake_case, non_camel_case_types)]
use crate::gl::{Frame, Mat4};
use crate::input::Button;
use crate::pointer::{middle, Pointer};
use crate::{Error, Key};
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CStr, CString};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const RTLD_LAZY: c_int = 0x1;
const LAST: Duration = Duration::from_secs(3);

// X11 constants (<X11/X.h>).
const INPUT_OUTPUT: c_uint = 1;
const ALLOC_NONE: c_int = 0;
const CW_BACK_PIXEL: c_ulong = 1 << 1;
const CW_BORDER_PIXEL: c_ulong = 1 << 3;
const CW_EVENT_MASK: c_ulong = 1 << 11;
const CW_COLORMAP: c_ulong = 1 << 13;

const KEY_PRESS_MASK: c_long = 1 << 0;
const KEY_RELEASE_MASK: c_long = 1 << 1;
const BUTTON_PRESS_MASK: c_long = 1 << 2;
const BUTTON_RELEASE_MASK: c_long = 1 << 3;
const POINTER_MOTION_MASK: c_long = 1 << 6;
const MOUSE_MASK: c_long = BUTTON_PRESS_MASK | BUTTON_RELEASE_MASK | POINTER_MOTION_MASK;
const EXPOSURE_MASK: c_long = 1 << 15;
const STRUCTURE_NOTIFY_MASK: c_long = 1 << 17;
const FOCUS_CHANGE_MASK: c_long = 1 << 21;

const KEY_PRESS: c_int = 2;
const KEY_RELEASE: c_int = 3;
const BUTTON_PRESS: c_int = 4;
const BUTTON_RELEASE: c_int = 5;
const MOTION_NOTIFY: c_int = 6;
const FOCUS_IN: c_int = 9;
const FOCUS_OUT: c_int = 10;
const DESTROY_NOTIFY: c_int = 17;
const CONFIGURE_NOTIFY: c_int = 22;
const CLIENT_MESSAGE: c_int = 33;

const GRAB_MODE_ASYNC: c_int = 1;

// GLX constants (<GL/glx.h>).
const GLX_RGBA: c_int = 4;
const GLX_DOUBLEBUFFER: c_int = 5;
const GLX_RED_SIZE: c_int = 8;
const GLX_GREEN_SIZE: c_int = 9;
const GLX_BLUE_SIZE: c_int = 10;
const GLX_ALPHA_SIZE: c_int = 11;
const GLX_DEPTH_SIZE: c_int = 12;
const GLX_STENCIL_SIZE: c_int = 13;
const GL_TRUE: c_int = 1;

// OpenGL 1.1 constants (<GL/gl.h>).
const GL_COLOR_BUFFER_BIT: u32 = 0x0000_4000;
const GL_DEPTH_BUFFER_BIT: u32 = 0x0000_0100;
const GL_DEPTH_TEST: u32 = 0x0B71;
const GL_LEQUAL: u32 = 0x0203;
const GL_MODELVIEW: u32 = 0x1700;
const GL_PROJECTION: u32 = 0x1701;
const GL_TRIANGLES: u32 = 0x0004;

type Display = c_void;
type Visual = c_void;
type GLXContext = *mut c_void;
type Window = c_ulong;
type Drawable = c_ulong;
type Colormap = c_ulong;
type Pixmap = c_ulong;
type Cursor = c_ulong;
type Atom = c_ulong;
type VisualID = c_ulong;
type Bool = c_int;
type Status = c_int;

#[repr(C)]
struct XVisualInfo {
    visual: *mut Visual,
    visualid: VisualID,
    screen: c_int,
    depth: c_int,
    class: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
    colormap_size: c_int,
    bits_per_rgb: c_int,
}

#[repr(C)]
struct XSetWindowAttributes {
    background_pixmap: c_ulong,
    background_pixel: c_ulong,
    border_pixmap: c_ulong,
    border_pixel: c_ulong,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: Bool,
    event_mask: c_long,
    do_not_propagate_mask: c_long,
    override_redirect: Bool,
    colormap: Colormap,
    cursor: c_ulong,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XKeyEvent {
    // XButtonEvent and XMotionEvent are the same up to `state`. Then comes the button in place of the key.
    kind: c_int,
    serial: c_ulong,
    send_event: Bool,
    display: *mut Display,
    window: Window,
    root: Window,
    subwindow: Window,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    keycode: c_uint,
    same_screen: Bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XConfigureEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: Bool,
    display: *mut Display,
    event: Window,
    window: Window,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    border_width: c_int,
    above: Window,
    override_redirect: Bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XClientMessageEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: Bool,
    display: *mut Display,
    window: Window,
    message_type: Atom,
    format: c_int,
    data: [c_long; 5],
}

#[repr(C)]
#[derive(Default)]
struct XColor {
    pixel: c_ulong,
    red: u16,
    green: u16,
    blue: u16,
    flags: c_char,
    pad: c_char,
}

#[repr(C)]
union XEvent {
    kind: c_int,
    key: XKeyEvent,
    configure: XConfigureEvent,
    client: XClientMessageEvent,
    pad: [c_long; 24],
}

const _: () = assert!(size_of::<XEvent>() == 24 * size_of::<c_long>());
const _: () = assert!(size_of::<XKeyEvent>() <= size_of::<XEvent>());
const _: () = assert!(size_of::<XConfigureEvent>() <= size_of::<XEvent>());
const _: () = assert!(size_of::<XClientMessageEvent>() <= size_of::<XEvent>());

#[link(name = "dl")]
extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

fn last_dl_error() -> String {
    // SAFETY: `dlerror()` returns either null or a valid NUL-terminated static buffer.
    let ptr = unsafe { dlerror() };
    if ptr.is_null() {
        "unknown dynamic loader error".into()
    } else {
        unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
    }
}

fn open_lib(name: &CStr) -> Result<*mut c_void, String> {
    // SAFETY: `name` is NUL-terminated; loaded library handles are kept for the process lifetime.
    let handle = unsafe { dlopen(name.as_ptr(), RTLD_LAZY) };
    if handle.is_null() {
        Err(format!("cannot load {}: {}", name.to_string_lossy(), last_dl_error()))
    } else {
        Ok(handle)
    }
}

fn load_sym(handle: *mut c_void, name: &CStr) -> Result<*mut c_void, String> {
    // SAFETY: `handle` came from `dlopen` and `name` is NUL-terminated.
    let ptr = unsafe { dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        Err(format!("missing symbol {}: {}", name.to_string_lossy(), last_dl_error()))
    } else {
        Ok(ptr)
    }
}

macro_rules! c_fns {
    (@ty $($a:ty),* => $r:ty) => { unsafe extern "C" fn($($a),*) -> $r };
    (@nm $n:ident) => {
        const { match CStr::from_bytes_with_nul(concat!(stringify!($n), "\0").as_bytes()) { Ok(s) => s, Err(_) => c"" } }
    };
    ($set:ident { $($name:ident($($arg:ty),*) -> $ret:ty;)* }) => {
        struct $set { $($name: c_fns!(@ty $($arg),* => $ret)),* }
        impl $set {
            fn load(handle: *mut c_void) -> Result<$set, String> {
                // SAFETY: signatures match libX11 / libGL (GLX 1.2 + OpenGL 1.1) C ABI documentation.
                Ok($set { $($name: unsafe {
                    std::mem::transmute::<*mut c_void, c_fns!(@ty $($arg),* => $ret)>(load_sym(handle, c_fns!(@nm $name))?)
                }),* })
            }
        }
    };
}

c_fns!(X11Api {
    XInitThreads() -> Status;
    XOpenDisplay(*const c_char) -> *mut Display;
    XCloseDisplay(*mut Display) -> c_int;
    XDefaultScreen(*mut Display) -> c_int;
    XRootWindow(*mut Display, c_int) -> Window;
    XCreateColormap(*mut Display, Window, *mut Visual, c_int) -> Colormap;
    XFreeColormap(*mut Display, Colormap) -> c_int;
    XCreateWindow(*mut Display, Window, c_int, c_int, c_uint, c_uint, c_uint, c_int, c_uint, *mut Visual, c_ulong, *mut XSetWindowAttributes) -> Window;
    XDestroyWindow(*mut Display, Window) -> c_int;
    XMapWindow(*mut Display, Window) -> c_int;
    XStoreName(*mut Display, Window, *const c_char) -> c_int;
    XInternAtom(*mut Display, *const c_char, Bool) -> Atom;
    XSetWMProtocols(*mut Display, Window, *mut Atom, c_int) -> Status;
    XPending(*mut Display) -> c_int;
    XGrabPointer(*mut Display, Window, Bool, c_uint, c_int, c_int, Window, Cursor, c_ulong) -> c_int;
    XUngrabPointer(*mut Display, c_ulong) -> c_int;
    XWarpPointer(*mut Display, Window, Window, c_int, c_int, c_uint, c_uint, c_int, c_int) -> c_int;
    XCreateBitmapFromData(*mut Display, Drawable, *const c_char, c_uint, c_uint) -> Pixmap;
    XCreatePixmapCursor(*mut Display, Pixmap, Pixmap, *mut XColor, *mut XColor, c_uint, c_uint) -> Cursor;
    XFreePixmap(*mut Display, Pixmap) -> c_int;
    XFreeCursor(*mut Display, Cursor) -> c_int;
    XNextEvent(*mut Display, *mut XEvent) -> c_int;
    XFlush(*mut Display) -> c_int;
    XFree(*mut c_void) -> c_int;
});

c_fns!(GlApi {
    glXQueryExtension(*mut Display, *mut c_int, *mut c_int) -> Bool;
    glXChooseVisual(*mut Display, c_int, *mut c_int) -> *mut XVisualInfo;
    glXCreateContext(*mut Display, *mut XVisualInfo, GLXContext, Bool) -> GLXContext;
    glXMakeCurrent(*mut Display, Drawable, GLXContext) -> Bool;
    glXDestroyContext(*mut Display, GLXContext) -> ();
    glXSwapBuffers(*mut Display, Drawable) -> ();
    glClearColor(f32, f32, f32, f32) -> ();
    glClear(u32) -> ();
    glEnable(u32) -> ();
    glDepthFunc(u32) -> ();
    glViewport(i32, i32, i32, i32) -> ();
    glMatrixMode(u32) -> ();
    glLoadMatrixf(*const f32) -> ();
    glBegin(u32) -> ();
    glEnd() -> ();
    glColor3f(f32, f32, f32) -> ();
    glVertex3f(f32, f32, f32) -> ();
    glGetError() -> u32;
    glFlush() -> ();
});

struct Apis {
    x11: X11Api,
    gl: GlApi,
}

static APIS: OnceLock<Result<Apis, String>> = OnceLock::new();

fn apis() -> Result<&'static Apis, Error> {
    APIS.get_or_init(|| {
        let x11_lib = open_lib(c"libX11.so.6")?;
        let gl_lib = open_lib(c"libGL.so.1")?;
        let x11 = X11Api::load(x11_lib)?;
        let gl = GlApi::load(gl_lib)?;
        // SAFETY: safe to invoke before opening any X11 display connection.
        unsafe { (x11.XInitThreads)() };
        Ok(Apis { x11, gl })
    })
    .as_ref()
    .map_err(|msg| Error::NoScreen(msg.clone()))
}

fn check_display(display: Option<&str>, wayland: bool) -> Result<(), Error> {
    if display.unwrap_or_default().is_empty() {
        let why = if wayland {
            "there is no X11 DISPLAY for an OpenGL window (Wayland requires Xwayland)"
        } else {
            "there is no screen for an OpenGL window: DISPLAY is not set"
        };
        return Err(Error::NoScreen(why.into()));
    }
    Ok(())
}

fn c_title(text: &str) -> CString {
    let clean: String = text.chars().filter(|c| *c != '\0').take(1000).collect();
    CString::new(clean).unwrap_or_default()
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
    thread: Option<JoinHandle<()>>,
}

impl GlBackend {
    pub fn open(title: &str, width: u32, height: u32) -> Result<GlBackend, Error> {
        let display_env = std::env::var("DISPLAY").ok();
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        check_display(display_env.as_deref(), has_wayland)?;

        let api = apis()?;
        let shared = Arc::new(Shared {
            open: AtomicBool::new(true),
            width: AtomicU32::new(width),
            height: AtomicU32::new(height),
            keys: Mutex::new(0),
            pressed: Mutex::new(0),
            pointer: Mutex::new(Pointer::default()),
            look: AtomicBool::new(false),
            focused: AtomicBool::new(true),
        });
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread_shared = shared.clone();
        let title = title.to_string();
        let thread = std::thread::Builder::new()
            .name("glx-window".into())
            .spawn(move || glx_thread(api, thread_shared, &title, width, height, rx, ready_tx))
            .map_err(|e| Error::NoScreen(format!("cannot open an OpenGL window: {e}")))?;
        ready_rx.recv().unwrap_or_else(|_| Err(Error::NoScreen("OpenGL window thread exited before creating a GLX context".into())))?;
        Ok(GlBackend { shared, tx, thread: Some(thread) })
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

struct GlxHandles {
    display: *mut Display,
    window: Window,
    colormap: Colormap,
    context: GLXContext,
    wm_delete: Atom,
}

/// Holds the mouse in the window while the program wants it and the window has the keyboard.
struct Hold {
    unseen: Cursor,
    on: bool,
}

impl Hold {
    /// SAFETY: called only on the thread that owns `handles`.
    unsafe fn new(api: &Apis, handles: &GlxHandles) -> Hold {
        let nothing = [0 as c_char];
        let dot = (api.x11.XCreateBitmapFromData)(handles.display, handles.window, nothing.as_ptr(), 1, 1);
        let (mut front, mut back) = (XColor::default(), XColor::default());
        let unseen = (api.x11.XCreatePixmapCursor)(handles.display, dot, dot, &mut front, &mut back, 0, 0);
        (api.x11.XFreePixmap)(handles.display, dot);
        Hold { unseen, on: false }
    }

    /// SAFETY: as `new`.
    unsafe fn follow(&mut self, api: &Apis, handles: &GlxHandles, shared: &Shared) {
        let wanted = shared.look.load(Relaxed) && shared.focused.load(Relaxed);
        if wanted == self.on {
            return;
        }
        if wanted {
            // It is refused while another program holds the mouse, or before the window is seen. Then the next round tries again.
            let window = handles.window;
            let way = GRAB_MODE_ASYNC;
            if (api.x11.XGrabPointer)(handles.display, window, 1, MOUSE_MASK as c_uint, way, way, window, self.unseen, 0) != 0 {
                return;
            }
            self.on = true;
            // From here to the middle is no movement.
            let middle = shared.middle();
            shared.pointer().at = middle;
            self.back(api, handles, middle);
        } else {
            self.on = false;
            (api.x11.XUngrabPointer)(handles.display, 0);
        }
        (api.x11.XFlush)(handles.display);
    }

    /// Puts the mouse into the middle. SAFETY: as `new`.
    unsafe fn back(&self, api: &Apis, handles: &GlxHandles, middle: (f32, f32)) {
        (api.x11.XWarpPointer)(handles.display, 0, handles.window, 0, 0, 0, 0, middle.0 as c_int, middle.1 as c_int);
    }
}

fn glx_thread(
    api: &'static Apis,
    shared: Arc<Shared>,
    title: &str,
    width: u32,
    height: u32,
    rx: mpsc::Receiver<Command>,
    ready: mpsc::SyncSender<Result<(), Error>>,
) {
    // SAFETY: all X11 and GLX calls for this window happen exclusively on this thread.
    let handles = match unsafe { create_glx_window(api, title, width, height) } {
        Ok(h) => h,
        Err(err) => {
            shared.open.store(false, Relaxed);
            let _ = ready.send(Err(err));
            return;
        }
    };
    let _ = ready.send(Ok(()));

    // SAFETY: `handles` are valid and exclusively owned by this thread until cleanup below.
    unsafe {
        (api.gl.glEnable)(GL_DEPTH_TEST);
        (api.gl.glDepthFunc)(GL_LEQUAL);
        let mut ev: XEvent = zeroed();
        let mut hold = Hold::new(api, &handles);
        while shared.open.load(Relaxed) {
            hold.follow(api, &handles, &shared);
            let mut far = false;
            while (api.x11.XPending)(handles.display) > 0 {
                (api.x11.XNextEvent)(handles.display, &mut ev);
                match ev.kind {
                    KEY_PRESS | KEY_RELEASE => {
                        let down = ev.kind == KEY_PRESS;
                        let code = ev.key.keycode.wrapping_sub(8);
                        if let Some(key) = Key::from_linux(code) {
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
                    }
                    MOTION_NOTIFY => {
                        let middle = hold.on.then(|| shared.middle());
                        far = shared.pointer().go(ev.key.x as f32, ev.key.y as f32, middle);
                    }
                    BUTTON_PRESS | BUTTON_RELEASE => {
                        // The others are the wheel.
                        let button = match ev.key.keycode {
                            1 => Some(Button::Left),
                            2 => Some(Button::Middle),
                            3 => Some(Button::Right),
                            _ => None,
                        };
                        if let Some(button) = button {
                            shared.pointer().button(button, ev.kind == BUTTON_PRESS);
                        }
                    }
                    FOCUS_IN => shared.focused.store(true, Relaxed),
                    FOCUS_OUT => {
                        shared.focused.store(false, Relaxed);
                        shared.pointer().let_go();
                        *shared.keys.lock().unwrap_or_else(PoisonError::into_inner) = 0;
                    }
                    CONFIGURE_NOTIFY => {
                        let w = ev.configure.width.max(1) as u32;
                        let h = ev.configure.height.max(1) as u32;
                        shared.width.store(w, Relaxed);
                        shared.height.store(h, Relaxed);
                    }
                    DESTROY_NOTIFY => {
                        shared.open.store(false, Relaxed);
                    }
                    CLIENT_MESSAGE if ev.client.data[0] as Atom == handles.wm_delete => {
                        shared.open.store(false, Relaxed);
                    }
                    _ => {}
                }
            }
            if !shared.open.load(Relaxed) {
                break;
            }
            if far && hold.on {
                hold.back(api, &handles, shared.middle());
                (api.x11.XFlush)(handles.display);
            }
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
                    (api.gl.glBegin)(GL_TRIANGLES);
                    for (v, c) in frame.verts.iter().zip(&frame.colors) {
                        (api.gl.glColor3f)(c[0], c[1], c[2]);
                        (api.gl.glVertex3f)(v[0], v[1], v[2]);
                    }
                    (api.gl.glEnd)();
                    // Text lies on the glass: its places are those of the screen already, and it is nearer than everything.
                    if !frame.flat.is_empty() {
                        let as_it_is = Mat4::identity();
                        (api.gl.glLoadMatrixf)(as_it_is.0.as_ptr());
                        (api.gl.glMatrixMode)(GL_PROJECTION);
                        (api.gl.glLoadMatrixf)(as_it_is.0.as_ptr());
                        (api.gl.glBegin)(GL_TRIANGLES);
                        for ([x, y], c) in &frame.flat {
                            (api.gl.glColor3f)(c[0], c[1], c[2]);
                            (api.gl.glVertex3f)(*x, *y, -0.9999);
                        }
                        (api.gl.glEnd)();
                    }
                    (api.gl.glFlush)();
                    let err = (api.gl.glGetError)();
                    (api.gl.glXSwapBuffers)(handles.display, handles.window);
                    let _ = ack.send(Ok(err));
                }
                Ok(Command::Close) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    shared.open.store(false, Relaxed);
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        (api.x11.XFreeCursor)(handles.display, hold.unseen);
        (api.gl.glXMakeCurrent)(handles.display, 0, null_mut());
        (api.gl.glXDestroyContext)(handles.display, handles.context);
        (api.x11.XDestroyWindow)(handles.display, handles.window);
        (api.x11.XFreeColormap)(handles.display, handles.colormap);
        (api.x11.XFlush)(handles.display);
        (api.x11.XCloseDisplay)(handles.display);
    }
}

/// SAFETY: called only on the dedicated GLX thread with valid `api` pointers.
unsafe fn create_glx_window(api: &'static Apis, title: &str, width: u32, height: u32) -> Result<GlxHandles, Error> {
    let display = (api.x11.XOpenDisplay)(null());
    if display.is_null() {
        return Err(Error::NoScreen("cannot open X11 display for an OpenGL window".into()));
    }
    let mut err_base = 0;
    let mut ev_base = 0;
    if (api.gl.glXQueryExtension)(display, &mut err_base, &mut ev_base) == 0 {
        (api.x11.XCloseDisplay)(display);
        return Err(Error::NoScreen("the X11 server does not support the GLX extension".into()));
    }
    let screen = (api.x11.XDefaultScreen)(display);
    let root = (api.x11.XRootWindow)(display, screen);
    let mut preferred = [
        GLX_RGBA,
        GLX_DOUBLEBUFFER,
        GLX_RED_SIZE,
        8,
        GLX_GREEN_SIZE,
        8,
        GLX_BLUE_SIZE,
        8,
        GLX_ALPHA_SIZE,
        8,
        GLX_DEPTH_SIZE,
        24,
        GLX_STENCIL_SIZE,
        8,
        0,
    ];
    let mut vi = (api.gl.glXChooseVisual)(display, screen, preferred.as_mut_ptr());
    if vi.is_null() {
        let mut fallback = [GLX_RGBA, GLX_DOUBLEBUFFER, GLX_DEPTH_SIZE, 16, 0];
        vi = (api.gl.glXChooseVisual)(display, screen, fallback.as_mut_ptr());
    }
    if vi.is_null() {
        (api.x11.XCloseDisplay)(display);
        return Err(Error::NoScreen("cannot find a double-buffered GLX visual".into()));
    }
    let visual = (*vi).visual;
    let depth = (*vi).depth;
    let colormap = (api.x11.XCreateColormap)(display, root, visual, ALLOC_NONE);
    let mut swa: XSetWindowAttributes = zeroed();
    swa.colormap = colormap;
    swa.event_mask = KEY_PRESS_MASK | KEY_RELEASE_MASK | MOUSE_MASK | EXPOSURE_MASK | STRUCTURE_NOTIFY_MASK | FOCUS_CHANGE_MASK;
    let window = (api.x11.XCreateWindow)(
        display,
        root,
        0,
        0,
        width.max(1),
        height.max(1),
        0,
        depth,
        INPUT_OUTPUT,
        visual,
        CW_BACK_PIXEL | CW_BORDER_PIXEL | CW_COLORMAP | CW_EVENT_MASK,
        &mut swa,
    );
    if window == 0 {
        (api.x11.XFreeColormap)(display, colormap);
        (api.x11.XFree)(vi.cast());
        (api.x11.XCloseDisplay)(display);
        return Err(Error::NoScreen("cannot create X11 window for OpenGL".into()));
    }
    let title_c = c_title(title);
    (api.x11.XStoreName)(display, window, title_c.as_ptr());
    let mut wm_delete = (api.x11.XInternAtom)(display, c"WM_DELETE_WINDOW".as_ptr(), 0);
    if wm_delete != 0 {
        (api.x11.XSetWMProtocols)(display, window, &mut wm_delete, 1);
    }
    (api.x11.XMapWindow)(display, window);
    let context = (api.gl.glXCreateContext)(display, vi, null_mut(), GL_TRUE);
    (api.x11.XFree)(vi.cast());
    if context.is_null() || (api.gl.glXMakeCurrent)(display, window, context) == 0 {
        if !context.is_null() {
            (api.gl.glXDestroyContext)(display, context);
        }
        (api.x11.XDestroyWindow)(display, window);
        (api.x11.XFreeColormap)(display, colormap);
        (api.x11.XCloseDisplay)(display);
        return Err(Error::NoScreen("cannot create or activate GLX OpenGL context".into()));
    }
    Ok(GlxHandles { display, window, colormap, context, wm_delete })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gl::GlWindow;

    #[test]
    fn missing_display_gives_clear_error() {
        let err = check_display(None, false).unwrap_err();
        assert!(matches!(err, Error::NoScreen(ref msg) if msg.contains("DISPLAY is not set")), "{err}");
        let err = check_display(Some(""), true).unwrap_err();
        assert!(matches!(err, Error::NoScreen(ref msg) if msg.contains("Xwayland")), "{err}");
        assert!(check_display(Some(":0"), false).is_ok());
    }

    #[test]
    fn x_event_layout_matches_xlib() {
        assert_eq!(size_of::<XEvent>(), 24 * size_of::<c_long>());
        assert!(size_of::<XKeyEvent>() <= size_of::<XEvent>());
        assert!(size_of::<XConfigureEvent>() <= size_of::<XEvent>());
        assert!(size_of::<XClientMessageEvent>() <= size_of::<XEvent>());
    }

    #[test]
    fn glx_smoke_test() {
        let mut w = match GlWindow::open("Tanda GLX Smoke", 320, 240) {
            Ok(w) => w,
            Err(Error::NoScreen(msg)) => {
                eprintln!("skipping GLX smoke test (headless environment): {msg}");
                return;
            }
            Err(err) => panic!("unexpected OpenGL error: {err}"),
        };
        assert!(w.is_open());
        w.clear(0.1, 0.2, 0.35).unwrap();
        w.camera(0.0, 1.5, 4.0, 0.0, 0.0, 0.0, 60.0).unwrap();
        w.cube(0.0, 0.0, 0.0, 0.4, 0.7, 0.0, 1.0, 0.9, 0.35, 0.2).unwrap();
        let dt = w.show().unwrap();
        assert!(dt > 0.0);
        assert_eq!(w.last_error(), 0, "glGetError() must be 0");
        let _ = w.key_held(Key::Escape);
        w.close();
        assert!(!w.is_open());
    }
}
