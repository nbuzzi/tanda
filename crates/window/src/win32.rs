//! A window of Windows. It has a thread of its own: while the user moves a window or changes its size, Windows keeps the thread that owns
//! it, and the program shall go on. The two share the events that wait and the picture that is shown.
//!
//! `api.rs` finds the functions of `user32` and `gdi32`, and only here is `unsafe` code. Three things make it hold: a handle of a window
//! is only used after it was made, and Windows refuses one that is gone; every pointer that is given lives until the end of the call; and
//! what the window points to, a `Desk`, is dropped only after its loop has ended, when no message can come any more.
use crate::input::{push, Button, Event};
use crate::window::{at_scale, session_ends, Options, System};
use crate::{Error, Key};
use api::Api;
use std::cell::Cell;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{GetLastError, HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, BLACKNESS, PAINTSTRUCT, SRCCOPY};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleExW, GetModuleHandleW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

mod api;

static NAME_OF_CLASS: [u16; 6] = [b'T' as u16, b'a' as u16, b'n' as u16, b'd' as u16, b'a' as u16, 0];
/// Asks the thread of the window to end
const LEAVE: u32 = WM_APP;
const MOUSE_WHEEL_SIDEWAYS: u32 = 0x020E;
const CAPTURE_CHANGED: u32 = 0x0215;
const DPI_CHANGED: u32 = 0x02E0;
/// So long the end of the session, and somebody who closes the window, wait at most. Windows itself ends a process after about 5 s.
const LAST: Duration = Duration::from_secs(3);
const VK_CONTROL: usize = 0x11;
const VK_MENU: usize = 0x12;
const VK_SHIFT: usize = 0x10;
const VK_SNAPSHOT: usize = 0x2C;

/// Held while the class of the windows comes and goes, so that no other window loses it between two calls
static CLASS: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct Shared {
    events: Mutex<Vec<Event>>,
    /// The session of the user ends, and the thread of the window only waits for the end of the process.
    ends: AtomicBool,
    picture: Mutex<Picture>,
}

#[derive(Default)]
struct Picture {
    pixels: Vec<u32>,
    width: u32,
    height: u32,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The end of the program
pub(crate) struct Desktop {
    api: &'static Api,
    shared: Arc<Shared>,
    window: usize,
    thread: Option<JoinHandle<()>>,
}

impl Desktop {
    pub fn open(options: &Options) -> Result<Desktop, Error> {
        let api = api::load()?;
        // The thread of the program takes sizes in real pixels too, as the one of the window does. Otherwise a library that asks for the
        // size of the window there gets a smaller one on a dense screen, and cannot put a child into it.
        real_pixels(api);
        let shared = Arc::<Shared>::default();
        let (tell, told) = mpsc::channel();
        let (options, theirs) = (options.clone(), shared.clone());
        let run = move || run(api, theirs, &options, &tell);
        let thread = std::thread::Builder::new().name("window".into()).spawn(run);
        let thread = thread.map_err(|e| Error::NoScreen(format!("cannot open a window: {e}")))?;
        let window = told.recv().unwrap_or_else(|_| Err(Error::NoScreen("cannot open a window".into())))?;
        Ok(Desktop { api, shared, window, thread: Some(thread) })
    }
}

impl System for Desktop {
    fn events(&mut self, events: &mut Vec<Event>) -> Result<(), Error> {
        events.append(&mut lock(&self.shared.events));
        Ok(())
    }

    fn show(&mut self, pixels: &[u32], width: u32, height: u32) -> Result<(), Error> {
        let mut picture = lock(&self.shared.picture);
        picture.pixels.clear();
        picture.pixels.extend_from_slice(pixels);
        (picture.width, picture.height) = (width, height);
        drop(picture);
        // SAFETY: no pointer to anything, and any thread may ask for this. A window that is gone gives an error that does not matter.
        unsafe { (self.api.user.InvalidateRect)(self.window as HWND, null(), 0) };
        Ok(())
    }

    fn title(&mut self, title: &str) -> Result<(), Error> {
        let title = wide(title);
        // SAFETY: the text ends in a zero and lives until the end of the call, which waits for the thread of the window.
        unsafe { (self.api.user.SetWindowTextW)(self.window as HWND, title.as_ptr()) };
        Ok(())
    }

    fn handle(&self) -> Option<usize> {
        // The thread ends when the window is gone, also when somebody else destroyed it.
        self.thread.as_ref().filter(|t| !t.is_finished()).map(|_| self.window)
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: no pointer to anything.
        let asked = unsafe { (self.api.user.PostMessageW)(self.window as HWND, LEAVE, 0, 0) } != 0;
        if let Some(thread) = self.thread.take().filter(|t| asked || t.is_finished()) {
            // A library may have put a child into the window that belongs to this thread. Windows asks it when the child is destroyed,
            // and waits for the answer: so this thread cannot only wait. Looking for a message is what gives the answer. When the child
            // belongs to another thread, which does not answer, the window is left alone: it goes with the process.
            let end = Instant::now() + LAST;
            while !thread.is_finished() {
                if self.shared.ends.load(SeqCst) || Instant::now() > end {
                    return;
                }
                // SAFETY: `message` lives until the end of the call. No message is taken away.
                unsafe {
                    let mut message: MSG = zeroed();
                    (self.api.user.PeekMessageW)(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = thread.join();
        }
    }
}

fn real_pixels(api: &Api) {
    if let Some(aware) = api.scale.SetThreadDpiAwarenessContext {
        // Each screen by itself, second version. SAFETY: no pointer, and it only changes this thread.
        unsafe { aware(-4) };
    }
}

/// The program or library that this code is in. A class belongs to it, so two of them in one process do not get the windows of each other.
fn module() -> HMODULE {
    const FROM_ADDRESS_AND_NOT_COUNTED: u32 = 4 | 2;
    let mut module = null_mut();
    // SAFETY: with these flags the second argument is an address inside of the module and no text. `module` is a place for the answer.
    unsafe {
        if GetModuleHandleExW(FROM_ADDRESS_AND_NOT_COUNTED, NAME_OF_CLASS.as_ptr(), &mut module) == 0 {
            module = GetModuleHandleW(null());
        }
    }
    module
}

fn wide(text: &str) -> Vec<u16> {
    text.chars().filter(|c| *c != '\0').take(1000).collect::<String>().encode_utf16().chain([0]).collect()
}

/// What the window knows. Messages come while others are handled, so nothing in it is borrowed over a call.
struct Desk {
    api: &'static Api,
    shared: Arc<Shared>,
    /// The first half of a character of two halves
    half: Cell<u16>,
    /// The buttons that are down
    buttons: Cell<u8>,
}

/// The thread of the window, from its first moment to its last
fn run(api: &'static Api, shared: Arc<Shared>, options: &Options, tell: &mpsc::Sender<Result<usize, Error>>) {
    let desk = Desk { api, shared, half: Cell::new(0), buttons: Cell::new(0) };
    let window = match make(&desk, options) {
        Err(error) => {
            forget_class(api);
            let _ = tell.send(Err(error));
            return;
        }
        Ok(window) => window,
    };
    let _ = tell.send(Ok(window as usize));
    // SAFETY: `message` is a place for a message, and lives for all calls. The window belongs to this thread.
    unsafe {
        let mut message: MSG = zeroed();
        while (api.user.GetMessageW)(&mut message, null_mut(), 0, 0) > 0 {
            (api.user.TranslateMessage)(&message);
            (api.user.DispatchMessageW)(&message);
        }
        // The window is gone by now. Should it ever not be, it must not find the desk any more.
        (api.user.SetWindowLongPtrW)(window, GWLP_USERDATA, 0);
    }
    forget_class(api);
}

/// Windows does not do this when a library is unloaded, and the next window would call code that is gone. It refuses while there are other
/// windows.
fn forget_class(api: &Api) {
    let _alone = lock(&CLASS);
    // SAFETY: the name ends in a zero and is always there.
    unsafe { (api.user.UnregisterClassW)(NAME_OF_CLASS.as_ptr(), module()) };
}

fn make(desk: &Desk, options: &Options) -> Result<HWND, Error> {
    let user = &desk.api.user;
    if !can_be_seen(desk.api) {
        return Err(Error::NoScreen("there is no screen for a window: this program runs as a service or without a desktop".into()));
    }
    // Windows before 10 does not know this, and then makes the window bigger itself.
    real_pixels(desk.api);
    // SAFETY: the texts end in a zero, and all structures live until the end of their calls. The class has a procedure with the right
    // form, and `desk` outlives the window: `run` keeps it until the loop of the window has ended.
    unsafe {
        let scale = desk.api.scale.GetDpiForSystem.map_or(1.0, |dpi| f64::from(dpi()) / 96.0);
        let module = module();
        let class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(procedure),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: module,
            hIcon: null_mut(),
            hCursor: (user.LoadCursorW)(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: NAME_OF_CLASS.as_ptr(),
        };
        let alone = lock(&CLASS);
        // From the second window on it is there already, and then this changes nothing.
        (user.RegisterClassW)(&class);
        // The canvas does not paint over a child that a library puts into the window.
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        let style = if options.resizable { style } else { style & !(WS_THICKFRAME | WS_MAXIMIZEBOX) };
        let (width, height) = outside(desk.api, options, scale, style);
        let title = wide(&options.title);
        let place = (CW_USEDEFAULT, CW_USEDEFAULT);
        let window = (user.CreateWindowExW)(
            0,
            NAME_OF_CLASS.as_ptr(),
            title.as_ptr(),
            style,
            place.0,
            place.1,
            width,
            height,
            null_mut(),
            null_mut(),
            module,
            (desk as *const Desk).cast(),
        );
        if window.is_null() {
            return Err(Error::NoScreen(format!("cannot open a window: error {} of Windows", GetLastError())));
        }
        drop(alone);
        // It may stand on a screen with another density than the first one.
        let here = desk.api.scale.GetDpiForWindow.map_or(scale, |dpi| f64::from(dpi(window)) / 96.0);
        if here != scale && here > 0.0 {
            let (width, height) = outside(desk.api, options, here, style);
            (user.SetWindowPos)(window, null_mut(), 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        desk.push(Event::Scaled(here));
        let mut inside: RECT = zeroed();
        (user.GetClientRect)(window, &mut inside);
        desk.push(Event::Resized { width: inside.right.max(0) as u32, height: inside.bottom.max(0) as u32 });
        // The first call obeys who started the program, and many agents start programs hidden. The second one is obeyed.
        (user.ShowWindow)(window, SW_SHOWNORMAL);
        (user.ShowWindow)(window, SW_SHOWNORMAL);
        (user.SetForegroundWindow)(window);
        Ok(window)
    }
}

/// Is this a session that somebody can look at? A service can make windows too, but nobody sees them.
fn can_be_seen(api: &Api) -> bool {
    const FLAGS: i32 = 1;
    const VISIBLE: u32 = 1;
    // Three words: inherited, reserved, flags
    let mut flags = [0u32; 3];
    // SAFETY: the call writes at most the size that it is told into `flags`.
    let known = unsafe {
        let station = (api.user.GetProcessWindowStation)();
        (api.user.GetUserObjectInformationW)(station, FLAGS, flags.as_mut_ptr().cast(), size_of::<[u32; 3]>() as u32, null_mut())
    };
    known == 0 || flags[2] & VISIBLE != 0
}

/// The size of a new window with its frame. It never is bigger than the screen without the bar of Windows.
fn outside(api: &Api, options: &Options, scale: f64, style: u32) -> (i32, i32) {
    let (mut frame, mut screen) = (RECT { left: 0, top: 0, right: 0, bottom: 0 }, RECT { left: 0, top: 0, right: 0, bottom: 0 });
    // SAFETY: both live until the end of their calls, and the second call writes one RECT.
    let known = unsafe {
        match api.scale.AdjustWindowRectExForDpi {
            Some(adjust) => adjust(&mut frame, style, 0, 0, (scale * 96.0) as u32),
            None => (api.user.AdjustWindowRectEx)(&mut frame, style, 0, 0),
        };
        (api.user.SystemParametersInfoW)(SPI_GETWORKAREA, 0, (&mut screen as *mut RECT).cast(), 0) != 0
    };
    let (sides, ends) = (frame.right - frame.left, frame.bottom - frame.top);
    let room = |length: i32| if known { length.max(1) as u32 } else { u32::MAX };
    let room = (room(screen.right - screen.left - sides), room(screen.bottom - screen.top - ends));
    let (width, height) = at_scale(options, scale, room);
    (width as i32 + sides, height as i32 + ends)
}

/// Windows calls this with each message, always on the thread of the window.
unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: with WM_NCCREATE `l` points to what CreateWindowExW was given, whose first field is the desk. After that the window keeps
    // the pointer, and the desk lives longer than the window. Before it, and in a window of somebody else, it is null.
    unsafe {
        let Some(api) = api::loaded() else { return 0 };
        if message == WM_NCCREATE {
            let desk = (*(l as *const CREATESTRUCTW)).lpCreateParams;
            (api.user.SetWindowLongPtrW)(window, GWLP_USERDATA, desk as _);
        }
        let desk = (api.user.GetWindowLongPtrW)(window, GWLP_USERDATA) as *const Desk;
        match desk.as_ref().and_then(|desk| desk.message(window, message, w, l)) {
            Some(result) => result,
            None => (api.user.DefWindowProcW)(window, message, w, l),
        }
    }
}

impl Desk {
    fn push(&self, event: Event) {
        push(&mut lock(&self.shared.events), event);
    }

    /// What the window does with a message. `None` leaves it to Windows.
    ///
    /// SAFETY: the message is one that Windows sent to this window, so that its two numbers mean what the documentation says.
    unsafe fn message(&self, window: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let user = &self.api.user;
        let halves = ((l & 0xFFFF) as i16, (l >> 16 & 0xFFFF) as i16);
        match message {
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
                self.key(window, message, w, l);
                // With Alt they are also for Windows: Alt+F4 closes.
                matches!(message, WM_KEYDOWN | WM_KEYUP).then_some(0)
            }
            WM_CHAR => {
                let unit = w as u16;
                if (0xD800..0xDC00).contains(&unit) {
                    self.half.set(unit);
                } else {
                    let first = self.half.replace(0);
                    let units = if first == 0 { vec![unit] } else { vec![first, unit] };
                    char::decode_utf16(units).filter_map(Result::ok).for_each(|c| self.push(Event::Typed(c)));
                }
                Some(0)
            }
            // Otherwise it beeps.
            WM_SYSCHAR => Some(0),
            // Alt alone would open a menu that is not there, and stop everything until the next key.
            WM_SYSCOMMAND if w & 0xFFF0 == SC_KEYMENU as usize => Some(0),
            WM_MOUSEMOVE => {
                self.push(Event::MouseMoved { x: f64::from(halves.0) + 0.5, y: f64::from(halves.1) + 0.5 });
                Some(0)
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                let (button, down) = match message {
                    WM_LBUTTONDOWN => (Button::Left, true),
                    WM_LBUTTONUP => (Button::Left, false),
                    WM_RBUTTONDOWN => (Button::Right, true),
                    WM_RBUTTONUP => (Button::Right, false),
                    WM_MBUTTONDOWN => (Button::Middle, true),
                    _ => (Button::Middle, false),
                };
                let (before, bit) = (self.buttons.get(), 1 << button as u8);
                let after = if down { before | bit } else { before & !bit };
                self.buttons.set(after);
                self.push(Event::MouseMoved { x: f64::from(halves.0) + 0.5, y: f64::from(halves.1) + 0.5 });
                self.push(if down { Event::ButtonDown(button) } else { Event::ButtonUp(button) });
                // While a button is down, the mouse belongs to the window outside of it too.
                if before == 0 && after != 0 {
                    (user.SetCapture)(window);
                } else if before != 0 && after == 0 {
                    (user.ReleaseCapture)();
                }
                Some(0)
            }
            CAPTURE_CHANGED => {
                let lost = self.buttons.replace(0);
                for button in [Button::Left, Button::Middle, Button::Right] {
                    if lost & 1 << button as u8 != 0 {
                        self.push(Event::ButtonUp(button));
                    }
                }
                Some(0)
            }
            WM_MOUSEWHEEL => {
                self.push(Event::Wheel { x: 0.0, y: f64::from((w >> 16) as i16) / 120.0 });
                Some(0)
            }
            MOUSE_WHEEL_SIDEWAYS => {
                self.push(Event::Wheel { x: f64::from((w >> 16) as i16) / 120.0, y: 0.0 });
                Some(0)
            }
            WM_SIZE => {
                // A window that is only a button of the taskbar keeps its size for the program.
                if w != SIZE_MINIMIZED as usize {
                    self.push(Event::Resized { width: (l & 0xFFFF) as u32, height: (l >> 16 & 0xFFFF) as u32 });
                }
                Some(0)
            }
            DPI_CHANGED => {
                self.push(Event::Scaled((w & 0xFFFF) as f64 / 96.0));
                // `l` points to the place that Windows proposes.
                let r = *(l as *const RECT);
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                (user.SetWindowPos)(window, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, flags);
                Some(0)
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                self.half.set(0);
                self.push(Event::Focused(message == WM_SETFOCUS));
                Some(0)
            }
            // The picture covers everything, and emptying it first would flicker.
            WM_ERASEBKGND => Some(1),
            WM_PAINT => {
                self.paint(window);
                Some(0)
            }
            // The program decides when it goes.
            WM_CLOSE => {
                self.push(Event::Closed);
                Some(0)
            }
            // The question whether the session may end is answered with yes by Windows. Others can still say no, so nothing is done
            // before it is certain. The process may end when this returns.
            WM_ENDSESSION if w != 0 => {
                self.shared.ends.store(true, SeqCst);
                if session_ends() {
                    std::thread::sleep(LAST);
                }
                Some(0)
            }
            LEAVE => {
                (user.DestroyWindow)(window);
                Some(0)
            }
            WM_DESTROY => {
                self.push(Event::Closed);
                (user.PostQuitMessage)(0);
                Some(0)
            }
            _ => None,
        }
    }

    /// SAFETY: as for `message`
    unsafe fn key(&self, window: HWND, message: u32, w: WPARAM, l: LPARAM) {
        let user = &self.api.user;
        let down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
        let extended = l >> 24 & 1 == 1;
        // Bit 30: it was down before, so it only repeats.
        if down && l >> 30 & 1 == 1 {
            return;
        }
        if !down {
            match w {
                // With both shifts down Windows tells nothing when the first one goes up. This is the last one.
                VK_SHIFT => {
                    self.push(Event::KeyUp(Key::ShiftLeft));
                    self.push(Event::KeyUp(Key::ShiftRight));
                    return;
                }
                // Windows takes this key for itself, and tells only that it went up.
                VK_SNAPSHOT => {
                    self.push(Event::KeyDown(Key::PrintScreen));
                    self.push(Event::KeyUp(Key::PrintScreen));
                    return;
                }
                _ => {}
            }
        }
        // AltGr comes as the left control key and the right alt key. The first one was not touched.
        if w == VK_CONTROL && !extended {
            let mut next: MSG = zeroed();
            let there = (user.PeekMessageW)(&mut next, window, WM_KEYFIRST, WM_KEYLAST, PM_NOREMOVE) != 0;
            let alt = next.wParam == VK_MENU && next.lParam >> 24 & 1 == 1;
            if there && alt && next.time == (user.GetMessageTime)() as u32 {
                return;
            }
        }
        // Programs that type for the user often leave out the place.
        let place = match (l >> 16 & 0xFF) as u32 {
            0 => match (user.MapVirtualKeyW)(w as u32, 4) {
                code if code >> 8 == 0xE0 => code & 0xFF | 0x100,
                code => code & 0xFF,
            },
            code => code | (extended as u32) << 8,
        };
        // The right shift has the bit for newer keys on some systems, and it is still the same key.
        let place = if place == 0x136 { 0x36 } else { place };
        if let Some(key) = Key::from_windows(place) {
            self.push(if down { Event::KeyDown(key) } else { Event::KeyUp(key) });
        }
    }

    /// SAFETY: as for `message`
    unsafe fn paint(&self, window: HWND) {
        let (user, gdi) = (&self.api.user, &self.api.gdi);
        let mut paint: PAINTSTRUCT = zeroed();
        let mut inside: RECT = zeroed();
        let screen = (user.BeginPaint)(window, &mut paint);
        if screen.is_null() {
            return;
        }
        (user.GetClientRect)(window, &mut inside);
        let picture = lock(&self.shared.picture);
        let (width, height) = (picture.width as i32, picture.height as i32);
        // Windows reads as many pixels as the size says, so they have to be there.
        if width > 0 && picture.pixels.len() == picture.width as usize * picture.height as usize {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            // Negative: the first row is the upper one.
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let pixels = picture.pixels.as_ptr().cast::<c_void>();
            (gdi.StretchDIBits)(screen, 0, 0, width, height, 0, 0, width, height, pixels, &info, 0, SRCCOPY);
        }
        drop(picture);
        // While the user makes the window bigger, the picture is still the old one.
        if inside.right > width {
            (gdi.PatBlt)(screen, width, 0, inside.right - width, inside.bottom, BLACKNESS);
        }
        if inside.bottom > height {
            (gdi.PatBlt)(screen, 0, height, width, inside.bottom - height, BLACKNESS);
        }
        (user.EndPaint)(window, &paint);
    }
}
