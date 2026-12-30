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
use crate::skin::{self, Skins};
use crate::{Error, Key};
use std::cell::Cell;
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CStr, CString};
use std::mem::{size_of, size_of_val, zeroed};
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
const GL_FLOAT: u32 = 0x1406;
const GL_VERTEX_ARRAY: u32 = 0x8074;
const GL_COLOR_ARRAY: u32 = 0x8076;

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

type ErrorHandler = unsafe extern "C" fn(*mut Display, *mut c_void) -> c_int;
type IoErrorHandler = unsafe extern "C" fn(*mut Display) -> c_int;
type IoExitHandler = unsafe extern "C" fn(*mut Display, *mut c_void);

// Without handlers of our own, Xlib ends the whole process: when somebody destroys the window, or the connection is cut. A run
// that ends so writes nothing that it was to write. The handlers belong to the process, so those of others are called as before.
thread_local! {
    /// This thread belongs to a window of this file.
    static OURS: Cell<bool> = const { Cell::new(false) };
    /// The number of its window and its `Shared`, while the window is in use
    static WINDOW: Cell<(c_ulong, *const Shared)> = const { Cell::new((0, null())) };
}

/// The head of what Xlib says about a request that was refused
#[repr(C)]
struct XErrorEvent {
    kind: c_int,
    display: *mut Display,
    resource: c_ulong,
    serial: c_ulong,
    code: u8,
}

const BAD_WINDOW: u8 = 3;
const BAD_DRAWABLE: u8 = 9;
/// From here on the codes are those of extensions, such as GLX.
const FIRST_OF_EXTENSIONS: u8 = 128;
static ERRORS_BEFORE: OnceLock<Option<ErrorHandler>> = OnceLock::new();
static IO_ERRORS_BEFORE: OnceLock<Option<IoErrorHandler>> = OnceLock::new();

/// What Xlib calls when the server refuses a request. When it says that our window is gone, the thread goes no further, as after a cut
/// connection: the library of OpenGL would draw on with sizes that it never got, and write over memory that is not its own.
unsafe extern "C" fn on_error(display: *mut Display, event: *mut c_void) -> c_int {
    if !OURS.get() {
        if let Some(Some(before)) = ERRORS_BEFORE.get() {
            return before(display, event);
        }
    }
    let (window, shared) = WINDOW.get();
    let error = &*event.cast::<XErrorEvent>();
    let gone = matches!(error.code, BAD_WINDOW | BAD_DRAWABLE | FIRST_OF_EXTENSIONS..);
    if gone && window != 0 && error.resource == window {
        stay(display, shared);
    }
    0
}

/// What Xlib calls when the connection breaks, before it calls the one that may end the process.
unsafe extern "C" fn on_io_error(display: *mut Display) -> c_int {
    if !OURS.get() {
        if let Some(Some(before)) = IO_ERRORS_BEFORE.get() {
            return before(display);
        }
    }
    0
}

/// Where the thread of a window ends up when its window or its connection is taken away while the libraries may still use it. It waits
/// here until the process ends, and keeps all that it has: nothing of it is used or given back again. Xlib locks the display for the
/// one who has the error, and the library of OpenGL locks each display once more when the process ends, so the lock is given back
/// first, or the process never ends. SAFETY: in a handler of Xlib, and `shared` is the `Shared` of the window of this thread.
unsafe fn stay(display: *mut Display, shared: *const Shared) -> ! {
    let shared = &*shared;
    shared.lost.store(true, Relaxed);
    shared.open.store(false, Relaxed);
    if let Ok(api) = apis() {
        (api.x11.XUnlockDisplay)(display);
    }
    loop {
        std::thread::park();
    }
}

/// In place of `exit`, on the thread of the window. Xlib would go on with a connection that is gone. SAFETY: as `stay`.
unsafe extern "C" fn on_cut(display: *mut Display, shared: *mut c_void) {
    stay(display, shared.cast());
}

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
    XUnlockDisplay(*mut Display) -> ();
    XFree(*mut c_void) -> c_int;
    XSetErrorHandler(Option<ErrorHandler>) -> Option<ErrorHandler>;
    XSetIOErrorHandler(Option<IoErrorHandler>) -> Option<IoErrorHandler>;
    XkbSetDetectableAutoRepeat(*mut Display, Bool, *mut Bool) -> Bool;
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
    glDisable(u32) -> ();
    glEnableClientState(u32) -> ();
    glVertexPointer(c_int, u32, c_int, *const c_void) -> ();
    glColorPointer(c_int, u32, c_int, *const c_void) -> ();
    glDrawArrays(u32, c_int, c_int) -> ();
    glGetError() -> u32;
    glFlush() -> ();
});

struct Apis {
    x11: X11Api,
    gl: GlApi,
    skin: skin::Api,
    /// Since libX11 1.7. With an older one a cut connection still ends the process.
    on_cut: Option<unsafe extern "C" fn(*mut Display, Option<IoExitHandler>, *mut c_void)>,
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
        let on_cut = load_sym(x11_lib, c"XSetIOErrorExitHandler").ok().map(|symbol| {
            // SAFETY: the signature is that of Xlib.
            unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut Display, Option<IoExitHandler>, *mut c_void)>(symbol) }
        });
        // SAFETY: the handlers have the signatures of Xlib and stay as long as the process.
        unsafe {
            ERRORS_BEFORE.get_or_init(|| (x11.XSetErrorHandler)(Some(on_error)));
            if on_cut.is_some() {
                IO_ERRORS_BEFORE.get_or_init(|| (x11.XSetIOErrorHandler)(Some(on_io_error)));
            }
        }
        let skin =
            skin::Api::load(|name| load_sym(gl_lib, name).ok()).ok_or_else(|| "libGL.so.1 lacks a function of OpenGL 1.1".to_string())?;
        Ok(Apis { x11, gl, skin, on_cut })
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
    /// The window or the connection was taken away, and the thread of the window does not come back.
    lost: AtomicBool,
    /// The number of the window, by which a test finds it
    #[cfg(test)]
    id: std::sync::atomic::AtomicUsize,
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
            lost: AtomicBool::new(false),
            #[cfg(test)]
            id: std::sync::atomic::AtomicUsize::new(0),
        });
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread_shared = shared.clone();
        let title = title.to_string();
        let thread = std::thread::Builder::new()
            .name("glx-window".into())
            .spawn(move || glx_thread(api, thread_shared, &title, width, height, rx, ready_tx))
            .map_err(|e| Error::NoScreen(format!("cannot open an OpenGL window: {e}")))?;
        loop {
            match ready_rx.recv_timeout(Duration::from_millis(10)) {
                Err(mpsc::RecvTimeoutError::Timeout) if !shared.lost.load(Relaxed) => {}
                Ok(ready) => break ready?,
                Err(_) => return Err(Error::NoScreen("OpenGL window thread exited before creating a GLX context".into())),
            }
        }
        Ok(GlBackend { shared, tx, thread: Some(thread) })
    }

    #[cfg(test)]
    pub fn number(&self) -> usize {
        self.shared.id.load(Relaxed)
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
        if self.tx.send(Command::Present(Box::new(frame), ack_tx)).is_err() {
            // Its user may have closed it just now.
            return if self.is_open() { Err(Error::Lost("the OpenGL window is closed".into())) } else { Ok(0) };
        }
        loop {
            match ack_rx.recv_timeout(Duration::from_millis(10)) {
                // A connection that is cut while the frame is drawn: no answer comes.
                Err(mpsc::RecvTimeoutError::Timeout) if !self.shared.lost.load(Relaxed) => {}
                answer => return answer.unwrap_or(Ok(0)),
            }
        }
    }

    pub fn close(&mut self) {
        self.shared.open.store(false, Relaxed);
        let _ = self.tx.send(Command::Close);
        if let Some(thread) = self.thread.take() {
            let end = Instant::now() + LAST;
            while !thread.is_finished() && !self.shared.lost.load(Relaxed) && Instant::now() < end {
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
    OURS.set(true);
    // SAFETY: all X11 and GLX calls for this window happen exclusively on this thread.
    let handles = match unsafe { create_glx_window(api, &shared, title, width, height) } {
        Ok(h) => h,
        Err(err) => {
            shared.open.store(false, Relaxed);
            let _ = ready.send(Err(err));
            return;
        }
    };
    WINDOW.set((handles.window, Arc::as_ptr(&shared)));
    #[cfg(test)]
    shared.id.store(handles.window as usize, Relaxed);
    let _ = ready.send(Ok(()));

    // SAFETY: `handles` are valid and exclusively owned by this thread until cleanup below.
    unsafe {
        (api.gl.glEnable)(GL_DEPTH_TEST);
        (api.gl.glDepthFunc)(GL_LEQUAL);
        let mut ev: XEvent = zeroed();
        let mut hold = Hold::new(api, &handles);
        let mut skins = Skins::default();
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
                    draw(api, &frame);
                    skins.draw(&api.skin, &frame.textured);
                    if !frame.flat.is_empty() {
                        glass(api, &frame);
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
        // From here on it may well be gone: that is what is wanted.
        WINDOW.set((0, null()));
        (api.x11.XDestroyWindow)(handles.display, handles.window);
        (api.x11.XFreeColormap)(handles.display, handles.colormap);
        (api.x11.XFlush)(handles.display);
        (api.x11.XCloseDisplay)(handles.display);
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
        (api.gl.glDrawArrays)(GL_TRIANGLES, 0, corners as c_int);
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
    let step = size_of_val(&frame.flat[0]) as c_int;
    let place = all.add(std::mem::offset_of!(Flat, 0)).cast();
    let color = all.add(std::mem::offset_of!(Flat, 1)).cast();
    (api.gl.glVertexPointer)(2, GL_FLOAT, step, floats(place));
    (api.gl.glColorPointer)(3, GL_FLOAT, step, floats(color));
    (api.gl.glDisable)(GL_DEPTH_TEST);
    (api.gl.glDrawArrays)(GL_TRIANGLES, 0, frame.flat.len() as c_int);
    (api.gl.glEnable)(GL_DEPTH_TEST);
}

/// SAFETY: called only on the dedicated GLX thread with valid `api` pointers, and `shared` lives as long as the display is used.
unsafe fn create_glx_window(api: &'static Apis, shared: &Shared, title: &str, width: u32, height: u32) -> Result<GlxHandles, Error> {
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
    // A key that is held then repeats without going up in between, so it is pressed once.
    (api.x11.XkbSetDetectableAutoRepeat)(display, 1, null_mut());
    if let Some(on_cut_of) = api.on_cut {
        on_cut_of(display, Some(on_cut), std::ptr::from_ref(shared).cast_mut().cast());
    }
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

    type Fake = unsafe extern "C" fn(*mut Display, c_uint, Bool, c_ulong) -> c_int;
    type Sync = unsafe extern "C" fn(*mut Display, Bool) -> c_int;
    type Kill = unsafe extern "C" fn(*mut Display, c_ulong) -> c_int;
    type Focus = unsafe extern "C" fn(*mut Display, Window, c_int, c_ulong) -> c_int;

    /// Another program on the same screen, as somebody who sits there
    struct Desk {
        api: &'static Apis,
        display: *mut Display,
    }

    impl Desk {
        fn new() -> Desk {
            let api = apis().unwrap();
            // SAFETY: the connection is used by this test alone.
            let display = unsafe { (api.x11.XOpenDisplay)(null()) };
            assert!(!display.is_null());
            Desk { api, display }
        }

        fn sym<F: Copy>(&self, library: &CStr, name: &CStr) -> F {
            let symbol = load_sym(open_lib(library).unwrap(), name).unwrap();
            assert_eq!(size_of::<F>(), size_of::<*mut c_void>());
            // SAFETY: the types above are those of the documents of Xlib and XTEST.
            unsafe { std::mem::transmute_copy::<*mut c_void, F>(&symbol) }
        }

        fn done(&self) {
            let sync: Sync = self.sym(c"libX11.so.6", c"XSync");
            // SAFETY: as `new`.
            unsafe { sync(self.display, 0) };
        }

        fn key(&self, code: c_uint, down: bool) {
            let fake: Fake = self.sym(c"libXtst.so.6", c"XTestFakeKeyEvent");
            // SAFETY: as `new`.
            unsafe { fake(self.display, code, c_int::from(down), 0) };
            self.done();
        }
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            // SAFETY: opened in `new` and closed once.
            unsafe { (self.api.x11.XCloseDisplay)(self.display) };
        }
    }

    fn on_a_screen(title: &str) -> Option<GlBackend> {
        match GlBackend::open(title, 320, 240) {
            Ok(backend) => Some(backend),
            Err(Error::NoScreen(msg)) => {
                eprintln!("skipping (headless environment): {msg}");
                None
            }
            Err(err) => panic!("unexpected OpenGL error: {err}"),
        }
    }

    fn until(mut what: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(10);
        while !what() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        what()
    }

    #[test]
    #[ignore = "types into the screen: run it under xvfb-run, with --include-ignored"]
    fn a_held_key_is_pressed_once() {
        let Some(mut window) = on_a_screen("Tanda held key") else { return };
        let desk = Desk::new();
        std::thread::sleep(Duration::from_millis(500));
        let id = window.shared.id.load(Relaxed) as Window;
        // The keys go to this window, also when another test opens one over it.
        let focus: Focus = desk.sym(c"libX11.so.6", c"XSetInputFocus");
        // SAFETY: the window of this test; 1 gives the keys back to where the mouse is when it is gone.
        unsafe { focus(desk.display, id, 1, 0) };
        desk.done();
        std::thread::sleep(Duration::from_millis(200));
        // The key `a`
        desk.key(38, true);
        assert!(until(|| window.key_held(Key::A)), "the key never arrived");
        let (mut presses, mut gaps) = (0, 0);
        // Longer than a key waits before it repeats
        let end = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < end {
            presses += u32::from(window.take_pressed() & Key::A.bit() != 0);
            gaps += u32::from(!window.key_held(Key::A));
            std::thread::sleep(Duration::from_millis(5));
        }
        desk.key(38, false);
        assert!(until(|| !window.key_held(Key::A)), "the key stays down");
        assert_eq!((presses, gaps), (1, 0), "presses and moments in which it was up");
        window.close();
    }

    #[test]
    fn a_window_that_somebody_destroys_is_closed() {
        let Some(mut window) = on_a_screen("Tanda destroyed") else { return };
        let desk = Desk::new();
        // SAFETY: the window of this test.
        unsafe { (desk.api.x11.XDestroyWindow)(desk.display, window.shared.id.load(Relaxed) as Window) };
        desk.done();
        assert!(until(|| !window.is_open()));
        window.close();
    }

    #[test]
    fn a_window_whose_connection_is_cut_is_closed() {
        let Some(mut window) = on_a_screen("Tanda killed") else { return };
        let desk = Desk::new();
        let kill: Kill = desk.sym(c"libX11.so.6", c"XKillClient");
        // SAFETY: it ends the connection of the window of this test.
        unsafe { kill(desk.display, window.shared.id.load(Relaxed) as c_ulong) };
        desk.done();
        assert!(until(|| !window.is_open()));
        window.close();
    }

    #[test]
    fn a_connection_that_is_cut_while_a_frame_is_drawn_closes_the_window() {
        taken_away_while_drawn("Tanda cut while drawing", cut);
    }

    #[test]
    fn a_window_that_is_destroyed_while_a_frame_is_drawn_is_closed() {
        taken_away_while_drawn("Tanda destroyed while drawing", destroy);
    }

    fn taken_away_while_drawn(title: &str, take: fn(usize)) {
        let color = crate::Color::parse("white").unwrap();
        // Where in a frame it is noticed is chance, so it is tried many times.
        for round in 0..40_u64 {
            let Ok(mut window) = GlWindow::open(title, 320, 240) else {
                assert_eq!(round, 0, "a window could be opened before");
                return;
            };
            let draw = |window: &mut GlWindow| {
                for i in 0..200 {
                    window.cube(i as f32 * 0.01, 0.0, 0.0, 0.3, 0.6, 0.0, 1.0, 0.9, 0.4, 0.2).unwrap();
                }
                window.text(1.0, 1.0, 12.0, "cut", color).unwrap();
                window.show().unwrap();
            };
            let number = window.number();
            let other = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(round * 7 % 90));
                take(number);
            });
            assert!(until(|| {
                draw(&mut window);
                !window.is_open()
            }));
            other.join().unwrap();
            draw(&mut window);
            window.close();
        }
    }

    /// Ends the connection of the client that made this window, as `xkill` does.
    fn cut(window: usize) {
        let desk = Desk::new();
        let kill: Kill = desk.sym(c"libX11.so.6", c"XKillClient");
        // SAFETY: a window of a test of this file.
        unsafe { kill(desk.display, window as c_ulong) };
        desk.done();
    }

    fn destroy(window: usize) {
        let desk = Desk::new();
        // SAFETY: a window of a test of this file.
        unsafe { (desk.api.x11.XDestroyWindow)(desk.display, window as Window) };
        desk.done();
    }

    type GetImage = unsafe extern "C" fn(*mut Display, Drawable, c_int, c_int, c_uint, c_uint, c_ulong, c_int) -> *mut c_void;
    type GetPixel = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_ulong;
    type Raise = unsafe extern "C" fn(*mut Display, Window) -> c_int;

    impl Desk {
        /// What is seen at a place of a window, as 0xRRGGBB
        fn pixel(&self, window: usize, x: c_int, y: c_int) -> u32 {
            let get: GetImage = self.sym(c"libX11.so.6", c"XGetImage");
            let at: GetPixel = self.sym(c"libX11.so.6", c"XGetPixel");
            // SAFETY: a place inside of a window of this test; 2 is ZPixmap. The image of one pixel stays until the test ends.
            unsafe {
                let image = get(self.display, window as Window, x, y, 1, 1, !0, 2);
                assert!(!image.is_null());
                at(image, 0, 0) as u32 & 0x00FF_FFFF
            }
        }
    }

    /// Whether two colors differ by no more than what a card may round away
    fn like(a: u32, b: u32) -> bool {
        [16, 8, 0].iter().all(|at| (a >> at & 255).abs_diff(b >> at & 255) <= 3)
    }

    const RED: u32 = 0xFF0000;
    const GREEN: u32 = 0x00FF00;
    const BLUE: u32 = 0x0000FF;
    const WHITE: u32 = 0xFFFFFF;

    /// A square that fills the window of the test from corner to corner, with these places in a picture
    fn square(image: &crate::Image, to: f32) -> crate::Mesh {
        let corners = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]];
        let places = [[0.0, 0.0], [to, 0.0], [to, to], [0.0, to]];
        let points = [0, 1, 2, 0, 2, 3].map(|i| corners[i]).to_vec();
        let uvs = [0, 1, 2, 0, 2, 3].map(|i| places[i]).to_vec();
        crate::Mesh::textured(points, uvs, crate::Texture::new(image).unwrap()).unwrap()
    }

    #[test]
    #[ignore = "reads the screen: run it under xvfb-run, with --include-ignored and no other window over it"]
    fn a_picture_is_seen_on_a_shape() {
        // Red and green above, blue and white below
        let rgba = [RED, GREEN, BLUE, WHITE].iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8, 255]).collect();
        let four = crate::Image::from_rgba(2, 2, rgba).unwrap();
        let white = crate::Image::from_rgba(1, 1, vec![255; 4]).unwrap();
        let mut window = GlWindow::open("Tanda picture", 64, 64).unwrap();
        let desk = Desk::new();
        let raise: Raise = desk.sym(c"libX11.so.6", c"XRaiseWindow");
        // SAFETY: the window of this test.
        unsafe { raise(desk.display, window.number() as Window) };
        desk.done();

        // Draws a frame until what is seen at `places` is `wanted`: the server may be a moment behind.
        let mut see = |what: &str, scene: &dyn Fn(&mut GlWindow), places: &[(c_int, c_int)], wanted: &[u32]| {
            let mut seen = vec![];
            let right = until(|| {
                window.clear(0.0, 0.0, 1.0).unwrap();
                // At a distance of 1 with 90 degrees, the square from -1 to 1 fills the window.
                window.camera(0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 90.0).unwrap();
                scene(&mut window);
                window.show().unwrap();
                seen = places.iter().map(|(x, y)| desk.pixel(window.number(), *x, *y)).collect();
                seen.iter().zip(wanted).all(|(a, b)| like(*a, *b))
            });
            assert!(right, "{what}: seen {seen:06x?}, wanted {wanted:06x?}");
            assert_eq!(window.last_error(), 0, "{what}");
        };
        let draw = |w: &mut GlWindow, mesh: &crate::Mesh, z: f32, size: f32| w.draw(mesh, 0.0, 0.0, z, 0.0, 0.0, 0.0, size).unwrap();
        let quarters = [(16, 16), (48, 16), (16, 48), (48, 48)];

        let once = square(&four, 1.0);
        see("as the picture is", &|w| draw(w, &once, 0.0, 1.0), &quarters, &[RED, GREEN, BLUE, WHITE]);

        // From 0 to 2, the picture is there twice in each direction.
        let twice = square(&four, 2.0);
        let eighths = [(8, 8), (24, 8), (40, 8), (8, 24), (56, 56)];
        see("again", &|w| draw(w, &twice, 0.0, 1.0), &eighths, &[RED, GREEN, RED, BLUE, WHITE]);

        see(
            "with the light from the side",
            &|w| {
                w.light(1.0, 0.0, 0.0, 0.5).unwrap();
                draw(w, &once, 0.0, 1.0);
                w.light(0.0, 0.0, 1.0, 1.0).unwrap();
            },
            &quarters,
            &[0x800000, 0x008000, 0x000080, 0x808080],
        );

        // The corners are the root of 3 away, so half of the fog is over them: half of the picture and half of the blue behind.
        let far = 2.0 * 3f32.sqrt();
        let foggy = [0x800080, 0x008080, 0x0000FF, 0x8080FF];
        see(
            "in the fog",
            &|w| {
                w.fog(0.0, far).unwrap();
                draw(w, &once, 0.0, 1.0);
            },
            &quarters,
            &foggy,
        );
        see(
            "twice at the same place, and the fog only once",
            &|w| {
                draw(w, &once, 0.0, 1.0);
                draw(w, &once, 0.0, 1.0);
            },
            &quarters,
            &foggy,
        );
        let red = crate::Mesh::new(
            vec![[-1.0, -1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [-1.0, -1.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 1.0, 0.0]],
            vec![[1.0, 0.0, 0.0]; 6],
        )
        .unwrap();
        // The left half is a red shape in front, the right half the picture: what is hidden gets no fog on what hides it.
        see(
            "behind a colored shape",
            &|w| {
                w.fog(0.0, 1000.0).unwrap();
                draw(w, &once, 0.0, 1.0);
                w.fog(999.0, 1000.0).unwrap();
                draw(w, &red, 0.5, 0.5);
                w.fog(0.0, 1000.0).unwrap();
            },
            &[(24, 24), (48, 16)],
            &[RED, GREEN],
        );

        // Text is in front, in its own color, and what comes after it in the next frame has the picture again.
        let corners = crate::mesh::letters(0.0, 0.0, 60.0, "I");
        let middle = |of: fn(&(f64, f64)) -> f64| (corners.iter().map(of).sum::<f64>() / corners.len() as f64) as c_int;
        let middle = (middle(|c| c.0), middle(|c| c.1));
        let plain = square(&white, 1.0);
        see(
            "under a text",
            &|w| {
                w.fog(999.0, 1000.0).unwrap();
                draw(w, &once, 0.0, 1.0);
                let green = crate::Color::parse("#00ff00").unwrap();
                w.text(0.0, 0.0, 60.0, "I", green).unwrap();
                draw(w, &plain, -1.0, 0.1);
            },
            &[(48, 48), middle],
            &[WHITE, GREEN],
        );
        window.close();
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
        assert_eq!(w.show().unwrap(), 0.0, "no time has passed before the first frame");
        assert!(w.show().unwrap() > 0.0);
        assert_eq!(w.last_error(), 0, "glGetError() must be 0");
        let _ = w.key_held(Key::Escape);
        w.close();
        assert!(!w.is_open());
    }
}
