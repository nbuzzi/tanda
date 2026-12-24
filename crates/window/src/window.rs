//! A window as a program sees it. What a system has to do for it is the trait `System`.
use crate::canvas::{Canvas, MAX_PIXELS, MAX_SIDE};
use crate::input::{self, Event, Input};
use crate::{fit, Error};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How big the canvas is
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    /// Always as it was asked for. The window shows it as big as possible, and the rest is black. So a program needs to know nothing about
    /// sizes and screens.
    Fixed,
    /// Always the pixels of the window. It is empty again after a change of size.
    Follow,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub title: String,
    /// As on a screen with 96 pixels an inch. On a denser one the window has more pixels and looks as big.
    pub width: u32,
    pub height: u32,
    pub size: Size,
    pub resizable: bool,
    /// Frames in a second, 1 to 1000
    pub rate: u32,
}

impl Options {
    /// A canvas of a fixed size in a window that can be resized, 60 frames a second
    pub fn new(title: &str, width: u32, height: u32) -> Options {
        Options { title: title.into(), width, height, size: Size::Fixed, resizable: true, rate: 60 }
    }
}

/// What a system does for a window
pub(crate) trait System: Send {
    /// Puts what happened since the last time behind the events. It never waits.
    fn events(&mut self, events: &mut Vec<Event>) -> Result<(), Error>;
    /// Shows pixels of 0x00RRGGBB in the left upper corner of the window
    fn show(&mut self, pixels: &[u32], width: u32, height: u32) -> Result<(), Error>;
    fn title(&mut self, title: &str) -> Result<(), Error>;
    /// The number of the window, while there is one
    fn handle(&self) -> Option<usize> {
        None
    }
}

/// Closed when it is dropped, and by `close`. It may go to another thread.
pub struct Window {
    system: Option<Box<dyn System>>,
    canvas: Canvas,
    input: Input,
    options: Options,
    /// The inside, in pixels of the screen
    inside: (u32, u32),
    /// Where the mouse is there
    mouse: (f64, f64),
    scale: f64,
    focused: bool,
    open: bool,
    pace: Pace,
    shown: Option<Instant>,
    events: Vec<Event>,
    scaled: Vec<u32>,
}

impl Window {
    /// Opens a window. The error says what is missing when there is no screen.
    pub fn open(options: Options) -> Result<Window, Error> {
        // First the canvas, so that a wrong size is the same error with and without a screen
        let canvas = Canvas::new(options.width, options.height)?;
        Window::with(open_system(&options)?, canvas, options)
    }

    /// A window of this system
    #[cfg(all(test, unix, not(target_vendor = "apple")))]
    pub(crate) fn on(system: Box<dyn System>, options: Options) -> Result<Window, Error> {
        let canvas = Canvas::new(options.width, options.height)?;
        Window::with(system, canvas, options)
    }

    /// A window that nobody sees. The other one sends it events and looks at what it shows: for tests, also of programs.
    pub fn without_screen(options: Options) -> Result<(Window, Remote), Error> {
        let canvas = Canvas::new(options.width, options.height)?;
        let remote = Remote::default();
        remote.send(Event::Resized { width: options.width, height: options.height });
        remote.send(Event::Focused(true));
        Ok((Window::with(Box::new(remote.clone()), canvas, options)?, remote))
    }

    fn with(system: Box<dyn System>, canvas: Canvas, options: Options) -> Result<Window, Error> {
        let mut window = Window {
            system: Some(system),
            inside: (options.width, options.height),
            pace: Pace::new(options.rate),
            canvas,
            input: Input::default(),
            options,
            mouse: (0.0, 0.0),
            scale: 1.0,
            focused: false,
            open: true,
            shown: None,
            events: vec![],
            scaled: vec![],
        };
        window.pump()?;
        Ok(window)
    }

    /// Until the user closes it, or the program
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn canvas(&mut self) -> &mut Canvas {
        &mut self.canvas
    }

    pub fn input(&self) -> &Input {
        &self.input
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// How many pixels of the screen are one of 96 an inch. A program needs it only with `Size::Follow`.
    pub fn scale(&self) -> f64 {
        self.scale
    }

    pub fn set_title(&mut self, title: &str) -> Result<(), Error> {
        self.options.title = title.into();
        self.system.as_mut().map_or(Ok(()), |s| s.title(title))
    }

    /// The number by which the system knows the window: the HWND on Windows, the id of the window on X11. A library can put a window of
    /// its own into it, as a child, and draw there, for example with Direct3D. `show` does not paint over children. It is `None` after
    /// `close` and for a window without a screen. When the user closed the window, it is still there until the program closes it.
    ///
    /// What the owner of a child has to know:
    ///
    /// - The window lives in a thread of its own, and the child belongs to the thread that made it. On Windows that thread has to take in
    ///   its messages (`PeekMessageW`) in each frame: the two threads share their input, so one that does not can stop both.
    /// - Opening a window makes the thread that opened it take sizes in real pixels (`SetThreadDpiAwarenessContext`). Another thread that
    ///   asks for the size of the window has to do that itself, or gets a smaller one on a dense screen.
    /// - Nobody changes the size of the child. When the window has another size (`GetClientRect` with this handle), its owner moves it and
    ///   gives its buffers the new size.
    /// - What the user does with the mouse over the child, and with the keyboard while it has the focus, goes to the child and not to
    ///   `input`.
    /// - The child has to go first: free what draws into it and destroy it before `close` and before the window is dropped. The system
    ///   destroys children that are left together with the window, and what still draws into them then fails.
    pub fn handle(&self) -> Option<usize> {
        self.system.as_ref()?.handle()
    }

    /// Closes it at once. After that nothing is an error, and nothing happens.
    pub fn close(&mut self) {
        self.open = false;
        self.input.apply(Event::Closed);
        self.system = None;
    }

    /// Shows the canvas, waits until it is time for the next frame, and takes in what the user did. Gives the seconds since the last
    /// time, 0 at the first one. What was drawn stays in the canvas.
    pub fn show(&mut self) -> Result<f64, Error> {
        self.present()?;
        std::thread::sleep(self.pace.wait(Instant::now()));
        self.pump()?;
        let now = Instant::now();
        Ok(self.shown.replace(now).map_or(0.0, |last| now.duration_since(last).as_secs_f64()))
    }

    /// The same without waiting, for tests that may not depend on the time
    pub fn show_now(&mut self) -> Result<(), Error> {
        self.present()?;
        self.pump()
    }

    fn present(&mut self) -> Result<(), Error> {
        let shown = self.give();
        if shown.is_err() {
            self.close();
        }
        shown
    }

    /// Where the canvas stands in the window: its left upper corner in pixels of the screen, and how much bigger it is there. All are 0
    /// when nothing of it can be seen.
    pub fn view(&self) -> (f64, f64, f64) {
        let place = fit::place((self.canvas.width(), self.canvas.height()), self.inside);
        (f64::from(place.x), f64::from(place.y), f64::from(place.width) / f64::from(self.canvas.width()))
    }

    /// Gives the canvas to the system.
    fn give(&mut self) -> Result<(), Error> {
        let (width, height) = self.inside;
        if let (true, Some(system)) = (self.open && width > 0 && height > 0, &mut self.system) {
            let size = (self.canvas.width(), self.canvas.height());
            if size == self.inside {
                system.show(self.canvas.pixels(), width, height)?;
            } else {
                fit::scale(self.canvas.pixels(), size, self.inside, &mut self.scaled);
                system.show(&self.scaled, width, height)?;
            }
        }
        Ok(())
    }

    /// Takes in what the user did, without waiting. A new frame begins: `pressed`, the text and the wheel are about what came since the
    /// last time. `show` does it too. When the window has another size, the mouse is counted for the new one at once, and the picture
    /// follows with the next `show`.
    pub fn pump(&mut self) -> Result<(), Error> {
        self.input.next_frame();
        let mut events = std::mem::take(&mut self.events);
        let asked = self.system.as_mut().map_or(Ok(()), |s| s.events(&mut events));
        let before = self.inside;
        for event in events.drain(..) {
            self.input.apply(event);
            match event {
                Event::MouseMoved { x, y } if x.is_finite() && y.is_finite() => self.mouse = (x, y),
                Event::Resized { width, height } => self.inside = within(width, height),
                Event::Scaled(scale) if scale.is_finite() && scale > 0.0 => self.scale = scale,
                Event::Focused(focused) => self.focused = focused,
                Event::Closed => (self.open, self.focused) = (false, false),
                _ => {}
            }
        }
        self.events = events;
        if self.options.size == Size::Follow && self.inside != before && self.inside.0 > 0 && self.inside.1 > 0 {
            self.canvas = Canvas::new(self.inside.0, self.inside.1)?;
        }
        let place = fit::place((self.canvas.width(), self.canvas.height()), self.inside);
        if place.width > 0 && place.height > 0 {
            let along = |at: f64, start: u32, length: u32, size: u32| (at - f64::from(start)) * f64::from(size) / f64::from(length);
            self.input.mouse = (
                along(self.mouse.0, place.x, place.width, self.canvas.width()),
                along(self.mouse.1, place.y, place.height, self.canvas.height()),
            );
        }
        if asked.is_err() {
            self.close();
        }
        asked
    }
}

/// A size that a canvas can have. No screen of today is bigger.
fn within(width: u32, height: u32) -> (u32, u32) {
    let (width, height) = (width.min(MAX_SIDE), height.min(MAX_SIDE));
    match width {
        0 => (0, height),
        width => (width, height.min((MAX_PIXELS / u64::from(width)) as u32)),
    }
}

/// Keeps frames at the same distance. After a frame that took too long it goes on from there, and does not hurry to catch up.
pub(crate) struct Pace {
    step: Duration,
    next: Option<Instant>,
}

impl Pace {
    pub(crate) fn new(rate: u32) -> Pace {
        Pace { step: Duration::from_secs(1) / rate.clamp(1, 1000), next: None }
    }

    /// How long to wait before the frame that is ready now
    pub(crate) fn wait(&mut self, now: Instant) -> Duration {
        let due = match self.next {
            Some(next) if now <= next + self.step => next,
            _ => now,
        };
        self.next = Some(due + self.step);
        due.saturating_duration_since(now)
    }
}

#[cfg(windows)]
static SESSION: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// What a window does when the user logs off or shuts the computer down. Windows ends the process as soon as the window has answered, so
/// the answer comes after 3 seconds, or never when the process has ended by itself. `stop` begins to end it on another thread, and does
/// not wait. A program that has a window hears nothing of this from its console, not even after the window is closed.
#[cfg(windows)]
pub fn on_session_end(stop: impl Fn() + Send + Sync + 'static) {
    let _ = SESSION.set(Box::new(stop));
}

/// Did somebody want to know?
#[cfg(windows)]
pub(crate) fn session_ends() -> bool {
    SESSION.get().map(|stop| stop()).is_some()
}

/// The other end of a window without a screen. Copies are the same one.
#[derive(Clone, Default)]
pub struct Remote(Arc<Mutex<Desk>>);

#[derive(Default)]
struct Desk {
    events: Vec<Event>,
    shown: Option<(Vec<u32>, u32, u32)>,
    frames: u64,
    title: Option<String>,
}

impl Remote {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The window gets it with its next frame.
    pub fn send(&self, event: Event) {
        input::push(&mut self.desk().events, event);
    }

    /// What the window shows now: its pixels as 0x00RRGGBB, its width and its height
    pub fn shown(&self) -> Option<(Vec<u32>, u32, u32)> {
        self.desk().shown.clone()
    }

    /// How often something was shown
    pub fn frames(&self) -> u64 {
        self.desk().frames
    }

    /// The last title that the program set
    pub fn title(&self) -> Option<String> {
        self.desk().title.clone()
    }
}

impl System for Remote {
    fn events(&mut self, events: &mut Vec<Event>) -> Result<(), Error> {
        events.append(&mut self.desk().events);
        Ok(())
    }

    fn show(&mut self, pixels: &[u32], width: u32, height: u32) -> Result<(), Error> {
        let mut desk = self.desk();
        desk.shown = Some((pixels.to_vec(), width, height));
        desk.frames += 1;
        Ok(())
    }

    fn title(&mut self, title: &str) -> Result<(), Error> {
        self.desk().title = Some(title.into());
        Ok(())
    }
}

/// The size of a new window in pixels of the screen. One that has no room there gets smaller, and keeps its form.
#[cfg(any(windows, all(unix, not(target_vendor = "apple")), test))]
pub(crate) fn at_scale(options: &Options, scale: f64, room: (u32, u32)) -> (u32, u32) {
    let side = |side: u32| (f64::from(side) * scale).round().clamp(1.0, f64::from(MAX_SIDE)) as u32;
    let (width, height) = within(side(options.width), side(options.height));
    if width <= room.0 && height <= room.1 {
        return (width, height);
    }
    let place = fit::place((width, height), (room.0.max(1), room.1.max(1)));
    (place.width, place.height)
}

#[cfg(windows)]
fn open_system(options: &Options) -> Result<Box<dyn System>, Error> {
    Ok(Box::new(crate::win32::Desktop::open(options)?))
}

#[cfg(all(unix, not(target_vendor = "apple")))]
fn open_system(options: &Options) -> Result<Box<dyn System>, Error> {
    Ok(Box::new(crate::x11::Client::open(options)?))
}

#[cfg(not(any(windows, all(unix, not(target_vendor = "apple")))))]
fn open_system(_: &Options) -> Result<Box<dyn System>, Error> {
    let here = if std::env::consts::OS.is_empty() { std::env::consts::ARCH } else { std::env::consts::OS };
    Err(Error::NoScreen(format!("windows work on Windows and Linux, and this is {here}")))
}
