//! What the user does: the events that a system sends, and what a program asks between two frames.
use crate::keys::Key;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// What a system tells about a window. Places are pixels of the screen, counted from the left upper corner of what is inside of the frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// Also while it repeats: only the first one counts
    KeyDown(Key),
    KeyUp(Key),
    /// A character that was typed, after dead keys and the like
    Typed(char),
    MouseMoved {
        x: f64,
        y: f64,
    },
    ButtonDown(Button),
    ButtonUp(Button),
    /// In steps of the wheel, to the right and up
    Wheel {
        x: f64,
        y: f64,
    },
    /// The new size of the inside
    Resized {
        width: u32,
        height: u32,
    },
    /// The density of the screen, 1 for 96 pixels an inch
    Scaled(f64),
    Focused(bool),
    /// The user wants the window closed, or it is gone
    Closed,
}

/// Events that wait while a program does something else. More are not kept.
const WAITING: usize = 10_000;
/// Characters that are kept between two frames
const TYPED: usize = 4096;

/// Puts an event behind the others. A movement takes the place of the one before it. When a program does not look for so long that there
/// are too many, all keys count as released, and only what the window itself is now stays.
pub(crate) fn push(events: &mut Vec<Event>, event: Event) {
    use Event::{Closed, Focused, MouseMoved, Resized, Scaled};
    match (events.last_mut(), event) {
        (Some(last @ MouseMoved { .. }), MouseMoved { .. }) | (Some(last @ Resized { .. }), Resized { .. }) => {
            *last = event;
            return;
        }
        _ => {}
    }
    if events.len() >= WAITING {
        let last = |wanted: fn(&Event) -> bool| events.iter().rev().find(|e| wanted(e)).copied();
        let focus = last(|e| matches!(e, Focused(_)));
        let kept = [
            last(|e| matches!(e, Resized { .. })),
            last(|e| matches!(e, Scaled(_))),
            last(|e| matches!(e, MouseMoved { .. })),
            Some(Focused(false)),
            Some(focus.unwrap_or(Focused(true))),
            last(|e| matches!(e, Closed)),
        ];
        *events = kept.into_iter().flatten().collect();
    }
    events.push(event);
}

/// Keys, buttons, wheel and text since the last frame
#[derive(Debug, Clone, Default)]
pub struct Input {
    keys: [u128; 3],
    buttons: [u128; 3],
    text: String,
    wheel: (f64, f64),
    pub(crate) mouse: (f64, f64),
}

/// The three sets: what is down now, and what went down and up since the last frame
const HELD: usize = 0;
const PRESSED: usize = 1;
const RELEASED: usize = 2;

fn down(sets: &mut [u128; 3], bit: u128) {
    if sets[HELD] & bit == 0 {
        sets[HELD] |= bit;
        sets[PRESSED] |= bit;
    }
}

fn up(sets: &mut [u128; 3], bits: u128) {
    sets[RELEASED] |= sets[HELD] & bits;
    sets[HELD] &= !bits;
}

impl Input {
    pub fn held(&self, key: Key) -> bool {
        self.keys[HELD] & key.bit() != 0
    }

    /// Did it go down since the last frame? It may be up again already.
    pub fn pressed(&self, key: Key) -> bool {
        self.keys[PRESSED] & key.bit() != 0
    }

    pub fn released(&self, key: Key) -> bool {
        self.keys[RELEASED] & key.bit() != 0
    }

    pub fn button_held(&self, button: Button) -> bool {
        self.buttons[HELD] & 1 << button as u32 != 0
    }

    pub fn button_pressed(&self, button: Button) -> bool {
        self.buttons[PRESSED] & 1 << button as u32 != 0
    }

    pub fn button_released(&self, button: Button) -> bool {
        self.buttons[RELEASED] & 1 << button as u32 != 0
    }

    /// What was typed since the last frame, in the language of the keyboard. Enter, tab and backspace are keys and not text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Where the mouse is, in pixels of the canvas. It can lie outside of it.
    pub fn mouse(&self) -> (f64, f64) {
        self.mouse
    }

    /// Steps of the wheel since the last frame, to the right and up
    pub fn wheel(&self) -> (f64, f64) {
        self.wheel
    }

    pub(crate) fn next_frame(&mut self) {
        self.keys = [self.keys[HELD], 0, 0];
        self.buttons = [self.buttons[HELD], 0, 0];
        self.text.clear();
        self.wheel = (0.0, 0.0);
    }

    pub(crate) fn apply(&mut self, event: Event) {
        match event {
            Event::KeyDown(key) => down(&mut self.keys, key.bit()),
            Event::KeyUp(key) => up(&mut self.keys, key.bit()),
            Event::Typed(c) if !c.is_control() && self.text.len() < TYPED => self.text.push(c),
            Event::ButtonDown(button) => down(&mut self.buttons, 1 << button as u32),
            Event::ButtonUp(button) => up(&mut self.buttons, 1 << button as u32),
            Event::Wheel { x, y } if x.is_finite() && y.is_finite() => self.wheel = (self.wheel.0 + x, self.wheel.1 + y),
            // Nobody tells a window without the focus that a key went up.
            Event::Focused(false) | Event::Closed => {
                up(&mut self.keys, u128::MAX);
                up(&mut self.buttons, u128::MAX);
            }
            _ => {}
        }
    }
}
