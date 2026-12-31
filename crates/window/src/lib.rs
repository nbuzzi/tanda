//! A window, what the user does in it, and drawing in 2D, for programs that have a loop of their own:
//!
//! ```no_run
//! use tanda_window::{Color, Key, Options, Window};
//! let mut window = Window::open(Options::new("Moving", 320, 200))?;
//! let mut x = 0.0;
//! while window.is_open() {
//!     if window.input().held(Key::Right) {
//!         x += 2.0;
//!     }
//!     window.canvas().clear(Color::BLACK);
//!     window.canvas().circle(x, 100.0, 10.0, Color::WHITE);
//!     window.show()?;
//! }
//! # Ok::<(), tanda_window::Error>(())
//! ```
//!
//! `canvas.rs` draws, `input.rs` keeps what the user did, `fit.rs` brings a picture to the size of the window. They know no system and
//! have no `unsafe` code. `win32.rs` and `x11.rs` turn what a system says into events and show a picture. Nothing of a system is loaded
//! or asked before a window is opened. docs/decisions/011-windows-and-drawing.md has the reasons.
#![deny(unsafe_code)]

mod accents;
mod canvas;
#[cfg(windows)]
#[allow(unsafe_code)]
mod dx12;
mod fit;
mod font;
mod gl;
mod input;
mod keys;
mod mesh;
mod pad;
mod pointer;
mod renderer;
#[cfg(all(test, any(windows, target_os = "linux")))]
mod scenes;
#[cfg(any(windows, target_os = "linux"))]
#[allow(unsafe_code)]
mod skin;
#[cfg(test)]
mod tests;
#[cfg(windows)]
#[allow(unsafe_code)]
mod win32;
#[cfg(windows)]
#[allow(unsafe_code)]
mod win32_gl;
#[cfg(windows)]
#[allow(unsafe_code)]
mod win32_pad;
#[cfg(windows)]
#[allow(unsafe_code)]
mod win32_surface;
mod window;
#[cfg(all(unix, not(target_vendor = "apple")))]
mod x11;
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod x11_gl;

pub use canvas::{text_size, Canvas, Color, Image, Rect, MAX_CORNERS, MAX_PIXELS, MAX_SIDE};
pub use gl::{GlWindow, Mat4, Vec3, MAX_TRIANGLES};
pub use input::{Button, Event, Input};
pub use keys::Key;
pub use mesh::{Mesh, Texture, MAX_TEXTURE_SIDE};
pub use pad::{Gamepad, Pads, PADS, PAD_BUTTONS};
pub use renderer::Renderer;
#[cfg(windows)]
pub use window::on_session_end;
pub use window::{Options, Remote, Size, Window};

/// Why something did not work. The text is for the user.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// There is no screen, or it cannot be reached
    NoScreen(String),
    /// A size or number that is not possible
    Limit(String),
    /// The system took the window away or refused something
    Lost(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let (Error::NoScreen(text) | Error::Limit(text) | Error::Lost(text)) = self;
        f.write_str(text)
    }
}

impl std::error::Error for Error {}
