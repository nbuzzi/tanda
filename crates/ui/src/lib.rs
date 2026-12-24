//! Controls for programs that have a loop of their own: buttons, boxes, fields, sliders and lists, drawn on a canvas of `tanda-window`.
//!
//! Each frame the program calls one function for each control, and the result says what the user did:
//!
//! ```
//! use tanda_ui::Ui;
//! use tanda_window::{Options, Window};
//! let (mut window, _remote) = Window::without_screen(Options::new("Form", 320, 200))?;
//! let mut ui = Ui::new();
//! let (mut name, mut loud, mut seconds) = (String::new(), false, 0.0);
//! for _ in 0..3 {
//!     ui.begin(window.input(), seconds);
//!     let canvas = window.canvas();
//!     canvas.clear(ui.theme().background);
//!     name = ui.field(canvas, "name", &name);
//!     loud = ui.checkbox(canvas, "Loud", loud);
//!     if ui.button(canvas, "Greet") {
//!         println!("{}{name}", if loud { "HELLO " } else { "hello " });
//!     }
//!     ui.finish(canvas).map_err(|e| tanda_window::Error::Limit(e.to_string()))?;
//!     seconds = window.show()?;
//! }
//! # Ok::<(), tanda_window::Error>(())
//! ```
//!
//! What the program cares about, such as the text of a field, is a value that goes in and comes back. What it does not care about, such
//! as where the cursor is, is kept here under an id. There are no callbacks. docs/decisions/020-controls.md has the reasons.
//!
//! `layout.rs` gives places, `controls.rs` has the simple controls, `field.rs` the text field, `list.rs` the list, `theme.rs` sizes and
//! colors.
#![deny(unsafe_code)]

mod controls;
mod field;
mod layout;
mod list;
#[cfg(test)]
mod tests;
mod theme;

use layout::Layout;
use std::collections::BTreeMap;
use tanda_window::{Button, Canvas, Input, Key, Rect};
pub use theme::{Theme, MAX_SIZE};

/// The most controls, rows, columns and panels of one frame. More are not drawn and give back what they got.
pub const MAX_CONTROLS: usize = 4096;
/// How deep rows, columns and panels may lie inside of each other
pub const MAX_DEPTH: usize = 32;
/// The most characters of the text of a field. A longer one is cut, and nothing more can be typed.
pub const MAX_TEXT: usize = 4096;
/// The most characters that are drawn of a label, a title, an option or a row of a list, and that count for an id
pub const MAX_LABEL: usize = 1024;
/// The most rows of a list. Those behind are not there.
pub const MAX_ROWS: usize = 1_000_000;
/// The most options of a choice
pub const MAX_OPTIONS: usize = 64;
/// The longest time between two frames that counts, in seconds
pub const MAX_STEP: f64 = 1.0;
/// A key that is held counts again after so many seconds, and then every so many
const REPEAT_AFTER: f64 = 0.4;
const REPEAT_EVERY: f64 = 0.05;
/// The keys that count again while they are held
const REPEATING: [Key; 11] =
    [Key::Left, Key::Right, Key::Up, Key::Down, Key::Home, Key::End, Key::PageUp, Key::PageDown, Key::Backspace, Key::Delete, Key::Tab];

/// A limit that a frame met. The text is for the user.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    Limit(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Error::Limit(text) = self;
        f.write_str(text)
    }
}

impl std::error::Error for Error {}

/// What is kept for a field or a list between two frames
#[derive(Debug, Clone, Copy, Default)]
struct State {
    /// The frame in which it was called last
    frame: u64,
    /// Field: where the cursor is and where the selection began, in characters
    cursor: usize,
    anchor: usize,
    /// How far the inside is moved, in pixels
    scroll: f64,
    /// Seconds since the cursor moved
    blink: f64,
    /// Field: it had the keyboard in the last frame. List: the mouse holds the bar.
    flag: bool,
    /// List: the row that was selected in the last frame
    last: Option<usize>,
}

/// What the mouse and the focus mean for one control in this frame
#[derive(Debug, Clone, Copy, Default)]
struct Touch {
    /// The mouse is over it, and holds nothing else
    hot: bool,
    /// The button went down on it in this frame
    began: bool,
    /// The button went down on it and is still down
    held: bool,
    /// The button went down on it and came up over it
    clicked: bool,
    /// It has the keyboard
    focused: bool,
}

/// The kinds of controls, so that a button and a box with the same label are two
#[derive(Clone, Copy)]
enum Kind {
    Button = 1,
    Checkbox,
    Choice,
    Field,
    Slider,
    List,
    Panel,
}

/// Everything that controls remember between frames. One for each window.
#[derive(Debug)]
pub struct Ui {
    theme: Theme,
    input: Input,
    seconds: f64,
    frame: u64,
    open: bool,
    enabled: bool,
    count: usize,
    /// Groups that were not opened because of a limit: their ends close nothing
    skipped: usize,
    trouble: Option<Error>,
    layout: Layout,
    /// The panels around the next control, for its id
    scopes: Vec<u64>,
    /// How often each id was made in this frame
    seen: BTreeMap<u64, u32>,
    states: BTreeMap<u64, State>,
    focus: Option<u64>,
    focus_seen: bool,
    /// What the mouse holds since its button went down
    active: Option<u64>,
    press_taken: bool,
    /// The controls that Tab stops at, in this frame and in the last one
    order: Vec<u64>,
    before: Vec<u64>,
    repeat: Option<Key>,
    wait: f64,
    fire: bool,
}

impl Default for Ui {
    fn default() -> Ui {
        Ui::new()
    }
}

/// FNV-1a over 64 bits: the same on every machine and in every run
fn hash(seed: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(seed ^ 0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// At most so many characters from the start
fn cut(text: &str, most: usize) -> &str {
    text.char_indices().nth(most).map_or(text, |(at, _)| &text[..at])
}

fn inside(rect: Rect, (x, y): (f64, f64)) -> bool {
    x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
}

impl Ui {
    /// With the light theme
    pub fn new() -> Ui {
        Ui::with_theme(Theme::light())
    }

    pub fn with_theme(theme: Theme) -> Ui {
        Ui {
            theme: theme.safe(),
            input: Input::default(),
            seconds: 0.0,
            frame: 0,
            open: false,
            enabled: true,
            count: 0,
            skipped: 0,
            trouble: None,
            layout: Layout::default(),
            scopes: vec![],
            seen: BTreeMap::new(),
            states: BTreeMap::new(),
            focus: None,
            focus_seen: false,
            active: None,
            press_taken: false,
            order: vec![],
            before: vec![],
            repeat: None,
            wait: 0.0,
            fire: false,
        }
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// From the next control on. A size that is no number or beyond `MAX_SIZE` is taken from the light theme.
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme.safe();
    }

    /// A new frame. `input` is what the user did since the last one, and `seconds` the time since then, as `Window::show` gives it:
    /// it makes the cursor blink and a held key count again. Tab and Shift+Tab move the keyboard to the next control here.
    pub fn begin(&mut self, input: &Input, seconds: f64) {
        if self.open {
            self.settle();
        }
        self.input = input.clone();
        self.seconds = if seconds.is_finite() { seconds.clamp(0.0, MAX_STEP) } else { 0.0 };
        self.frame = self.frame.wrapping_add(1);
        (self.open, self.enabled, self.count, self.skipped) = (true, true, 0, 0);
        (self.focus_seen, self.press_taken) = (false, false);
        self.trouble = None;
        self.layout.groups.clear();
        (self.layout.width, self.layout.height, self.layout.at) = (None, None, None);
        self.scopes.clear();
        self.seen.clear();
        self.before = std::mem::take(&mut self.order);

        self.fire = false;
        if let Some(key) = REPEATING.into_iter().find(|key| input.pressed(*key)) {
            (self.repeat, self.wait) = (Some(key), REPEAT_AFTER);
        } else if let Some(key) = self.repeat {
            if input.held(key) {
                self.wait -= self.seconds;
                if self.wait <= 0.0 {
                    (self.fire, self.wait) = (true, REPEAT_EVERY);
                }
            } else {
                self.repeat = None;
            }
        }

        if self.stroke(Key::Tab) && !self.with([Key::AltLeft, Key::AltRight]) && !self.before.is_empty() {
            let count = self.before.len();
            let at = self.focus.and_then(|focus| self.before.iter().position(|id| *id == focus));
            let next = match (at, self.shift()) {
                (None, false) => 0,
                (None, true) => count - 1,
                (Some(at), false) => (at + 1) % count,
                (Some(at), true) => (at + count - 1) % count,
            };
            self.focus = Some(self.before[next]);
        }
    }

    /// Ends the frame: closes the rows, columns and panels that are still open, and forgets every control that was not called in this
    /// frame, with its cursor, its scrolling and the keyboard if it had it. A click on no control takes the keyboard away here too, so
    /// the ring is gone in the next frame. The error is the first limit that the frame met; everything else was still drawn.
    pub fn finish(&mut self, canvas: &mut Canvas) -> Result<(), Error> {
        if self.open {
            while self.layout.groups.len() > 1 {
                self.close(canvas);
            }
            self.settle();
        }
        self.trouble.take().map_or(Ok(()), Err)
    }

    fn settle(&mut self) {
        let frame = self.frame;
        self.states.retain(|_, state| state.frame == frame);
        let pressed = self.input.button_pressed(Button::Left);
        if !self.focus_seen || pressed && !self.press_taken {
            self.focus = None;
        }
        if !self.input.button_held(Button::Left) {
            self.active = None;
        }
        self.open = false;
    }

    /// The first limit that this frame met until now, for a caller that wants to stop at the call
    pub fn limit_met(&self) -> Option<&Error> {
        self.trouble.as_ref()
    }

    /// Does a control have the keyboard? Then a program leaves the keys to it.
    pub fn has_focus(&self) -> bool {
        self.focus.is_some()
    }

    /// For how many controls something is kept. Never more than `MAX_CONTROLS`.
    pub fn remembered(&self) -> usize {
        self.states.len()
    }

    /// The controls that follow are disabled with `false`: drawn pale, and blind to the mouse and the keyboard. Each frame begins with
    /// `true`.
    pub fn enable(&mut self, on: bool) {
        self.enabled = on;
    }

    /// The width of the next control, row, column or panel, and of nothing after it
    pub fn width(&mut self, pixels: f64) {
        self.layout.width = layout::length(pixels);
    }

    /// The height of the next control, and of nothing after it
    pub fn height(&mut self, pixels: f64) {
        self.layout.height = layout::length(pixels);
    }

    /// The next control goes exactly here, and the row or column around it does not move on. A rectangle with a side that is no number
    /// or negative gives no control at all.
    pub fn at(&mut self, place: Rect) {
        self.layout.at = Some(place);
    }

    /// So many pixels more between the last control and the next one
    pub fn space(&mut self, pixels: f64) {
        if let Some(pixels) = layout::length(pixels) {
            self.layout.space(pixels);
        }
    }

    /// The controls that follow lie beside each other, each as wide as it needs, until `end`
    pub fn row(&mut self, canvas: &Canvas) {
        if self.group(canvas) {
            self.layout.open(true, (0.0, 0.0, 0.0), self.theme.width, false);
        }
    }

    /// The controls that follow lie below each other, each as wide as the column, until `end`. A column in a row is as wide as the theme
    /// says, or as `width` said.
    pub fn column(&mut self, canvas: &Canvas) {
        if self.group(canvas) {
            self.layout.open(false, (0.0, 0.0, 0.0), self.theme.width, false);
        }
    }

    /// Ends the row, column or panel that was opened last
    pub fn end(&mut self, canvas: &mut Canvas) {
        if self.skipped > 0 {
            self.skipped -= 1;
        } else if !self.open || self.layout.groups.len() < 2 {
            self.note("end() was called without a row, a column or a panel that is open".into());
        } else {
            self.close(canvas);
        }
    }

    fn close(&mut self, canvas: &mut Canvas) {
        if let Some((rect, true)) = self.layout.close() {
            self.scopes.pop();
            let color = if self.enabled { self.theme.line } else { self.theme.dim };
            controls::outline(canvas, rect, self.theme.border, color);
        }
    }

    /// May a group be opened? One that may not is counted, so that its end closes nothing.
    fn group(&mut self, canvas: &Canvas) -> bool {
        if !self.open {
            return self.enter(canvas);
        }
        if self.enter(canvas) && self.layout.groups.len() <= MAX_DEPTH {
            return true;
        }
        if self.layout.groups.len() > MAX_DEPTH {
            self.note(format!("rows, columns and panels lie more than {MAX_DEPTH} deep: the rest is not drawn as asked"));
        }
        self.skipped = self.skipped.saturating_add(1);
        false
    }

    fn note(&mut self, text: String) {
        self.trouble.get_or_insert(Error::Limit(text));
    }

    /// Counts a control. `false` when it may not be drawn.
    fn enter(&mut self, canvas: &Canvas) -> bool {
        if !self.open {
            self.note("a control was called before begin() or after finish()".into());
            return false;
        }
        if self.layout.groups.is_empty() {
            self.layout.start(f64::from(canvas.width()), self.theme.padding, self.theme.gap);
        }
        if self.count >= MAX_CONTROLS {
            self.note(format!("a frame has more than {MAX_CONTROLS} controls: the rest is not drawn"));
            (self.layout.width, self.layout.height, self.layout.at) = (None, None, None);
            return false;
        }
        self.count += 1;
        true
    }

    /// The id of a control: its kind, its label, and the panels around it. The second one with the same gets its number added.
    fn id(&mut self, kind: Kind, label: &str) -> u64 {
        let scope = self.scopes.last().copied().unwrap_or(0);
        let id = hash(hash(scope, &[kind as u8]), cut(label, MAX_LABEL).as_bytes());
        let times = self.seen.entry(id).or_insert(0);
        *times += 1;
        match *times {
            1 => id,
            times => hash(id, &times.to_le_bytes()),
        }
    }

    /// Makes a control a place where Tab stops, and says whether it has the keyboard
    fn stop(&mut self, id: u64) -> bool {
        self.order.push(id);
        self.focus_seen |= self.focus == Some(id);
        self.focus == Some(id)
    }

    /// What the mouse does with a control at this place. `stop` says whether Tab stops at it.
    fn touch(&mut self, id: u64, rect: Rect, stop: bool) -> Touch {
        if !self.enabled {
            if self.focus == Some(id) {
                self.focus = None;
            }
            if self.active == Some(id) {
                self.active = None;
            }
            return Touch::default();
        }
        let over = inside(rect, self.input.mouse());
        let began = over && self.input.button_pressed(Button::Left) && !self.press_taken;
        if began {
            self.press_taken = true;
            self.active = Some(id);
            if stop {
                self.focus = Some(id);
            }
        }
        let mine = self.active == Some(id);
        Touch {
            hot: over && (mine || self.active.is_none()),
            began,
            held: mine && self.input.button_held(Button::Left),
            clicked: mine && over && self.input.button_released(Button::Left),
            focused: stop && self.stop(id),
        }
    }

    /// Did this key go down, or does it count again because it is held?
    fn stroke(&self, key: Key) -> bool {
        self.input.pressed(key) || self.fire && self.repeat == Some(key)
    }

    /// Is one of these keys down, or was it in this frame? The order of what happened inside of one frame is not known, so a key that
    /// went up in the same frame as another one went down still counts.
    fn with(&self, keys: [Key; 2]) -> bool {
        keys.into_iter().any(|key| self.input.held(key) || self.input.pressed(key) || self.input.released(key))
    }

    fn shift(&self) -> bool {
        self.with([Key::ShiftLeft, Key::ShiftRight])
    }

    /// Enter or Space went down
    fn pressing(&self) -> bool {
        [Key::Enter, Key::PadEnter, Key::Space].into_iter().any(|key| self.input.pressed(key))
    }

    fn state(&self, id: u64) -> State {
        self.states.get(&id).copied().unwrap_or_default()
    }

    fn keep(&mut self, id: u64, state: State) {
        self.states.insert(id, State { frame: self.frame, ..state });
    }
}
