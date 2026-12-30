//! Windows for programs. The crate `tanda-window` does the work; here is what a program may do, and what its values mean.
//!
//! A window belongs to one loop: the machine does not let `par_map` use it. A lock is held while `show` waits, for one frame at most, so
//! somebody else who closes the window waits no longer than that.
use crate::grants::{not_allowed_at_all, refused, Scope};
use crate::{lock, record, text, wrong, LocalHost};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use tanda_core::open::Thing;
use tanda_core::window::Word;
use tanda_core::{Effect, Error, Value};
use tanda_window::{Button, Color, Image, Key, Options, Rect, Texture, Window, MAX_CORNERS, MAX_SIDE, PADS};

/// So many windows may be open at once in one run.
pub const MAX_WINDOWS: usize = 16;
/// Pixels of all canvases and images together, with 4 bytes each
const MAX_PIXELS: u64 = 128_000_000;
/// So often `show` does nothing after the user closed the window. It is time for a goodbye, and not for a loop that never looks.
const LATE: u32 = 600;
/// What `show` gives in a test, where nobody waits
const FRAME: f64 = 1.0 / 60.0;

/// The pixels of one thing, as a part of what a run may have. They are given back with it.
pub(crate) struct Room(Arc<AtomicU64>, u64);

impl Drop for Room {
    fn drop(&mut self) {
        self.0.fetch_sub(self.1, Relaxed);
    }
}

pub struct Pane {
    state: Mutex<State>,
    _room: Room,
    /// The other end of a window without a screen
    #[cfg(test)]
    pub remote: Option<tanda_window::Remote>,
}

struct State {
    window: Window,
    /// Without a screen and without waiting
    test: bool,
    /// How often `show` was called, and how often after the user had closed it
    frames: u64,
    late: u32,
}

impl Pane {
    pub fn is_open(&self) -> bool {
        lock(&self.state).window.is_open()
    }
}

impl Thing for Pane {
    fn close(&self) {
        lock(&self.state).window.close();
    }
}

struct Picture {
    image: Image,
    /// The picture as shapes wear it, made when the first one asks. All of them have the same one.
    texture: OnceLock<Arc<Texture>>,
    _room: Room,
}

impl Thing for Picture {}

pub fn float(args: &[Value], at: usize) -> Result<f64, Error> {
    match args.get(at) {
        Some(Value::Float(x)) => Ok(*x),
        _ => Err(wrong()),
    }
}

fn floats<const N: usize>(args: &[Value], from: usize) -> Result<[f64; N], Error> {
    let mut all = [0.0; N];
    for (i, x) in all.iter_mut().enumerate() {
        *x = float(args, from + i)?;
    }
    Ok(all)
}

fn color(args: &[Value], at: usize) -> Result<Color, Error> {
    let name = text(args, at)?;
    Color::parse(name).ok_or_else(|| Word::Color.error(name))
}

fn keys(args: &[Value]) -> Result<&'static [Key], Error> {
    let name = text(args, 1)?;
    Key::named(name).ok_or_else(|| Word::Key.error(name))
}

pub(crate) fn pair((x, y): (f64, f64)) -> Value {
    Value::Tuple(Arc::new(vec![Value::Float(x), Value::Float(y)]))
}

pub(crate) fn button(args: &[Value]) -> Result<Button, Error> {
    match text(args, 1)? {
        "left" => Ok(Button::Left),
        "middle" => Ok(Button::Middle),
        "right" => Ok(Button::Right),
        other => Err(Word::Button.error(other)),
    }
}

/// The sides of a window or an image
fn sides(args: &[Value], from: usize) -> Result<(u32, u32), Error> {
    let side = |at: usize| match args.get(at) {
        Some(Value::Int(n)) => u32::try_from(*n).ok().filter(|n| (1..=MAX_SIDE).contains(n)).ok_or_else(|| {
            let what = if at == from { "width" } else { "height" };
            Error::new("R001", format!("the {what} is a number of pixels from 1 to {MAX_SIDE}, and not {n}"))
        }),
        _ => Err(wrong()),
    };
    let (width, height) = (side(from)?, side(from + 1)?);
    if u64::from(width) * u64::from(height) > tanda_window::MAX_PIXELS {
        let most = tanda_window::MAX_PIXELS;
        return Err(Error::new("R001", format!("a picture of {width} by {height} is too big: at most {most} pixels together")));
    }
    Ok((width, height))
}

fn corners(value: Option<&Value>) -> Result<Vec<(f64, f64)>, Error> {
    let Some(Value::List(items)) = value else { return Err(wrong()) };
    if items.len() > MAX_CORNERS {
        return Err(Error::new("R009", format!("a polygon has at most {MAX_CORNERS} corners, and this one has {}", items.len())));
    }
    let corner = |item: &Value| match item {
        Value::Tuple(pair) => floats::<2>(pair, 0).map(|[x, y]| (x, y)),
        _ => Err(wrong()),
    };
    items.iter().map(corner).collect()
}

/// A rectangle as (x, y, width, height)
fn area(args: &[Value], at: usize) -> Result<Rect, Error> {
    let Some(Value::Tuple(sides)) = args.get(at) else { return Err(wrong()) };
    let [x, y, width, height] = floats(sides, 0)?;
    Ok(Rect::new(x, y, width, height))
}

/// What the crate says about a size, a screen and a window that is gone
fn failed(e: tanda_window::Error) -> Error {
    let code = if matches!(e, tanda_window::Error::Limit(_)) { "R001" } else { "R012" };
    Error::new(code, e.to_string())
}

fn full() -> Error {
    Error::new("R009", format!("windows and images that are open have more than {MAX_PIXELS} pixels together: close() ends one"))
}

impl LocalHost {
    pub(crate) fn room(&self, (width, height): (u32, u32)) -> Result<Room, Error> {
        let more = u64::from(width) * u64::from(height);
        let room = Room(self.pixels.clone(), more);
        if self.pixels.fetch_add(more, Relaxed) + more > MAX_PIXELS {
            return Err(full());
        }
        Ok(room)
    }

    pub(crate) fn window(&self, args: &[Value]) -> Result<Value, Error> {
        let (title, size) = (text(args, 0)?, sides(args, 1)?);
        let declared = self.declared().window;
        if !self.allowed.window {
            // Also in a test, where it has no screen: what is tested there would not have started.
            let error = not_allowed_at_all("cannot open a window: the user has not allowed it", Effect::Window);
            return Err(self.note(declared, error));
        }
        if !declared {
            return Err(refused("a window is not declared: the program has to begin with needs window".into()));
        }
        if self.options.plan {
            return Err(refused("cannot open a window: this is only a plan, and what its user does cannot be known without it".into()));
        }
        self.left()?;
        let room = self.room(size)?;
        let test = self.options.hold;
        let options = Options::new(title, size.0, size.1);
        let (window, _remote) = match test {
            true => Window::without_screen(options).map(|(window, remote)| (window, Some(remote))),
            false => Window::open(options).map(|window| (window, None)),
        }
        .map_err(failed)?;
        let state = Mutex::new(State { window, test, frames: 0, late: 0 });
        let window = Pane {
            state,
            _room: room,
            #[cfg(test)]
            remote: _remote,
        };
        self.has_window.store(true, Relaxed);
        self.keep("Window", window)
    }

    /// Who may open a window may hear a gamepad: it is the same person who plays.
    pub(crate) fn gamepad(&self, args: &[Value]) -> Result<Value, Error> {
        let Some(Value::Int(n)) = args.first() else { return Err(wrong()) };
        let index = usize::try_from(*n).ok().filter(|n| *n < PADS);
        let index = index.ok_or_else(|| Error::new("R001", format!("gamepads have the numbers 0 to {}, and not {n}", PADS - 1)))?;
        let declared = self.declared().window;
        if !self.allowed.window {
            return Err(self.note(declared, not_allowed_at_all("cannot use a gamepad: the user has not allowed windows", Effect::Window)));
        }
        if !declared {
            return Err(refused("a gamepad is not declared: the program has to begin with needs window".into()));
        }
        if self.options.plan {
            return Err(refused("cannot use a gamepad: this is only a plan, and what its user does cannot be known without it".into()));
        }
        // A test is the same on every computer, whatever is plugged in.
        let pad = if self.options.hold { None } else { lock(&self.pads).read(index) };
        let Some(pad) = pad else { return Ok(Value::None) };
        let two = |(x, y): (f32, f32)| pair((x.into(), y.into()));
        let names = |names: &mut dyn Iterator<Item = &'static str>| Value::list(names.map(Value::str).collect());
        let fields = vec![two(pad.left), two(pad.right), two(pad.triggers), names(&mut pad.held()), names(&mut pad.pressed())];
        Ok(Value::Some(Arc::new(record("Gamepad", fields))))
    }

    pub(crate) fn image(&self, args: &[Value]) -> Result<Value, Error> {
        let (width, height) = sides(args, 0)?;
        let Some(Value::Bytes(bytes)) = args.get(2) else { return Err(wrong()) };
        let need = u64::from(width) * u64::from(height) * 4;
        if bytes.len() as u64 != need {
            let msg = format!("an image of {width} by {height} has {need} bytes, 4 for each pixel, and here are {}", bytes.len());
            return Err(Error::new("R004", msg));
        }
        let room = self.room((width, height))?;
        let image = Image::from_rgba(width, height, bytes.to_vec()).map_err(failed)?;
        self.keep("Image", Picture { image, texture: OnceLock::new(), _room: room })
    }

    /// A picture from the bytes of a file. It may be no bigger than what is left for this run, which is known before its pixels are made.
    pub(crate) fn picture(&self, args: &[Value]) -> Result<Value, Error> {
        let Some(Value::Bytes(bytes)) = args.first() else { return Err(wrong()) };
        let left = MAX_PIXELS.saturating_sub(self.pixels.load(Relaxed));
        let limits = tanda_image::Limits { pixels: left.min(tanda_image::MAX_PIXELS), ..tanda_image::Limits::default() };
        let picture = tanda_image::png::decode_with(bytes, &limits).map_err(|e| match e {
            tanda_image::Error::Limit(_) if left < tanda_image::MAX_PIXELS => full(),
            tanda_image::Error::Limit(_) => Error::new("R009", e.to_string()),
            _ => Error::new("R004", e.to_string()),
        })?;
        let size = (picture.width(), picture.height());
        let room = self.room(size)?;
        let image = Image::from_rgba(size.0, size.1, picture.into_rgba()).map_err(failed)?;
        self.keep("Image", Picture { image, texture: OnceLock::new(), _room: room })
    }

    /// What `gl_textured_mesh` lays on its triangles. It stays when the image is closed.
    pub(crate) fn texture(&self, value: Option<&Value>) -> Result<Arc<Texture>, Error> {
        let picture = value.and_then(|value| self.open.get::<Picture>(value)).ok_or_else(wrong)??;
        if let Some(texture) = picture.texture.get() {
            return Ok(texture.clone());
        }
        let texture = Texture::new(&picture.image).map_err(failed)?;
        Ok(picture.texture.get_or_init(|| texture).clone())
    }

    pub(crate) fn image_size(&self, args: &[Value]) -> Result<Value, Error> {
        let picture = args.first().and_then(|value| self.open.get::<Picture>(value)).ok_or_else(wrong)??;
        let side = |n: u32| Value::Int(i64::from(n));
        Ok(Value::Tuple(Arc::new(vec![side(picture.image.width()), side(picture.image.height())])))
    }

    /// The methods of a window
    pub(crate) fn pane(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        let pane = args.first().and_then(|value| self.windows.get::<Pane>(value)).ok_or_else(wrong)?;
        if name == "window.is_open" {
            // The only one that is no error after `close()`
            return Ok(Value::Bool(pane.is_ok_and(|pane| pane.is_open())));
        }
        let pane = pane?;
        let mut state = lock(&pane.state);
        let window = &mut state.window;
        let input = window.input();
        match name {
            "window.show" => return self.show(&mut state).map(Value::Float),
            "window.handle" => return self.handle(window),
            "window.held" => return Ok(Value::Bool(keys(args)?.iter().any(|key| input.held(*key)))),
            "window.pressed" => return Ok(Value::Bool(keys(args)?.iter().any(|key| input.pressed(*key)))),
            "window.typed" => return Ok(Value::str(input.text())),
            "window.mouse" => return Ok(pair(input.mouse())),
            "window.view" => {
                let (left, top, scale) = window.view();
                return Ok(Value::Tuple(Arc::new(vec![Value::Float(left), Value::Float(top), Value::Float(scale)])));
            }
            "window.text_width" => return Ok(Value::Float(tanda_window::text_size(float(args, 1)?, text(args, 2)?).0)),
            "window.wheel" => return Ok(Value::Float(input.wheel().1)),
            "window.clicked" => return Ok(Value::Bool(input.button_pressed(button(args)?))),
            "window.dragging" => return Ok(Value::Bool(input.button_held(button(args)?))),
            _ => {}
        }
        let canvas = window.canvas();
        match name {
            "window.clear" => canvas.clear(color(args, 1)?),
            "window.rect" => {
                let [x, y, width, height] = floats(args, 1)?;
                canvas.rect(Rect::new(x, y, width, height), color(args, 5)?);
            }
            "window.round_rect" => {
                let [x, y, width, height, radius] = floats(args, 1)?;
                canvas.round_rect(Rect::new(x, y, width, height), radius, color(args, 6)?);
            }
            "window.circle" => {
                let [x, y, radius] = floats(args, 1)?;
                canvas.circle(x, y, radius, color(args, 4)?);
            }
            "window.line" => {
                let [x1, y1, x2, y2, width] = floats(args, 1)?;
                canvas.line((x1, y1), (x2, y2), width, color(args, 6)?);
            }
            "window.polygon" => canvas.polygon(&corners(args.get(1))?, color(args, 2)?).map_err(failed)?,
            "window.text" => {
                let [x, y, size] = floats(args, 1)?;
                canvas.text(x, y, size, text(args, 4)?, color(args, 5)?);
            }
            "window.image" => {
                let picture = args.get(1).and_then(|value| self.open.get::<Picture>(value)).ok_or_else(wrong)??;
                let [x, y] = floats(args, 2)?;
                canvas.image(&picture.image, x, y);
            }
            "window.camera" => {
                let [x, y, zoom] = floats(args, 1)?;
                if !(x.is_finite() && y.is_finite() && zoom.is_finite() && zoom > 0.0) {
                    let msg = format!("a camera has a place and a zoom above 0, and not x {x}, y {y}, zoom {zoom}");
                    return Err(Error::new("R001", msg));
                }
                canvas.camera(x, y, zoom);
            }
            "window.sprite" => {
                let picture = args.get(1).and_then(|value| self.open.get::<Picture>(value)).ok_or_else(wrong)??;
                let (Some(Value::Bool(flip)), part, place) = (args.get(4), area(args, 2)?, area(args, 3)?) else { return Err(wrong()) };
                // Left out, it is 0: the checker puts it in. A host that is called by hand may leave it out too.
                let angle = if args.len() > 5 { float(args, 5)? } else { 0.0 };
                canvas.image_turned(&picture.image, part, place, *flip, angle);
            }
            _ => return Err(wrong()),
        }
        Ok(Value::Unit)
    }

    /// One frame. It never waits longer than that, so the end of the time and a stop are seen at once.
    fn show(&self, state: &mut State) -> Result<f64, Error> {
        self.left()?;
        if !state.window.is_open() {
            state.late += 1;
            if state.late > LATE {
                let msg = "the user has closed this window, and the program goes on: a loop with a window is while w.is_open() { ... }";
                return Err(Error::new("R010", msg));
            }
        }
        let first = state.frames == 0;
        state.frames += 1;
        let seconds = match state.test {
            true => state.window.show_now().map(|()| {
                let seconds = if first { 0.0 } else { FRAME };
                self.sounds_go_on(seconds);
                seconds
            }),
            false => state.window.show(),
        }
        .map_err(failed)?;
        self.left()?;
        Ok(seconds)
    }

    /// Only a library can do something with it.
    fn handle(&self, window: &Window) -> Result<Value, Error> {
        if self.allowed.lib == Scope::Nothing {
            let error = refused("cannot give the handle of a window: only a library can use it, and the user has allowed none".into());
            return Err(self.note(self.declared().lib.names(|_| true), error));
        }
        if self.declared().lib == Scope::Nothing {
            return Err(refused("the handle of a window is for a library: the program has to declare one with needs lib".into()));
        }
        Ok(Value::Ptr(window.handle().unwrap_or(0) as u64))
    }
}
