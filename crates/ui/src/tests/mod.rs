//! Everything is tested without a screen: a window that nobody sees gets events, and its canvas is read pixel by pixel.
mod controls;
mod field;
mod layout;
mod list;
mod robust;

use crate::{Error, Theme, Ui};
use tanda_window::{Button, Canvas, Color, Event, Key, Options, Rect, Remote, Window};

/// A window without a screen, the other end of it, and the controls
pub struct Desk {
    pub window: Window,
    pub remote: Remote,
    pub ui: Ui,
}

pub fn desk() -> Desk {
    let (window, remote) = Window::without_screen(Options { rate: 1000, ..Options::new("Test", 320, 240) }).unwrap();
    Desk { window, remote, ui: Ui::new() }
}

impl Desk {
    /// One frame: the events arrive, the form is called, and the first limit that was met comes back with what the form gave
    pub fn timed<T>(&mut self, events: &[Event], seconds: f64, form: impl FnOnce(&mut Ui, &mut Canvas) -> T) -> (T, Result<(), Error>) {
        events.iter().for_each(|event| self.remote.send(*event));
        self.window.pump().unwrap();
        self.ui.begin(self.window.input(), seconds);
        let canvas = self.window.canvas();
        canvas.clear(self.ui.theme().background);
        let result = form(&mut self.ui, canvas);
        let met = self.ui.finish(canvas);
        (result, met)
    }

    /// A frame that meets no limit
    pub fn frame<T>(&mut self, events: &[Event], form: impl FnOnce(&mut Ui, &mut Canvas) -> T) -> T {
        let (result, met) = self.timed(events, 0.0, form);
        assert_eq!(met, Ok(()));
        result
    }

    pub fn pixel(&mut self, x: u32, y: u32) -> Color {
        self.window.canvas().get(x, y).unwrap()
    }
}

pub fn light() -> Theme {
    Theme::light()
}

pub fn to(x: f64, y: f64) -> Event {
    Event::MouseMoved { x, y }
}

pub const DOWN: Event = Event::ButtonDown(Button::Left);
pub const UP: Event = Event::ButtonUp(Button::Left);

/// A key goes down and up
pub fn key(key: Key) -> [Event; 2] {
    [Event::KeyDown(key), Event::KeyUp(key)]
}

pub fn typed(text: &str) -> Vec<Event> {
    text.chars().map(Event::Typed).collect()
}

/// A place that is easy to count with
pub const PLACE: Rect = Rect::new(100.0, 100.0, 100.0, 24.0);
