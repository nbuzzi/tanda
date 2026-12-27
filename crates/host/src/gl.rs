//! Native OpenGL 3D windows for programs. `tanda-window` owns the math, validation, and Win32 WGL backend;
//! here we enforce grants, limits, and map values and errors into the language runtime.
use crate::grants::{not_allowed_at_all, refused};
use crate::window::{float, Room};
use crate::{lock, text, wrong, LocalHost};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Mutex;
use tanda_core::open::Thing;
use tanda_core::window::Word;
use tanda_core::{Effect, Error, Value};
use tanda_window::{GlWindow, Key, MAX_PIXELS, MAX_SIDE};

struct GlPane {
    state: Mutex<GlState>,
    _room: Room,
}

struct GlState {
    window: GlWindow,
    frames: u64,
    late: u32,
}

/// Same safeguard as 2D windows against loops that never check `gl_is_open`.
const LATE: u32 = 600;

impl Thing for GlPane {
    fn close(&self) {
        lock(&self.state).window.close();
    }
}

fn f32_arg(args: &[Value], at: usize) -> Result<f32, Error> {
    Ok(float(args, at)? as f32)
}

fn sides(args: &[Value], from: usize) -> Result<(u32, u32), Error> {
    let side = |at: usize| match args.get(at) {
        Some(Value::Int(n)) => u32::try_from(*n).ok().filter(|n| (1..=MAX_SIDE).contains(n)).ok_or_else(|| {
            let what = if at == from { "width" } else { "height" };
            Error::new("R001", format!("the {what} is a number of pixels from 1 to {MAX_SIDE}, and not {n}"))
        }),
        _ => Err(wrong()),
    };
    let (width, height) = (side(from)?, side(from + 1)?);
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(Error::new("R001", format!("a window of {width} by {height} is too big: at most {MAX_PIXELS} pixels together")));
    }
    Ok((width, height))
}

fn vec3_list(value: Option<&Value>) -> Result<Vec<[f32; 3]>, Error> {
    let Some(Value::List(items)) = value else { return Err(wrong()) };
    let mut out = Vec::with_capacity(items.len());
    for item in items.iter() {
        match item {
            Value::Tuple(triple) if triple.len() == 3 => {
                out.push([f32_arg(triple, 0)?, f32_arg(triple, 1)?, f32_arg(triple, 2)?]);
            }
            _ => return Err(wrong()),
        }
    }
    Ok(out)
}

fn failed(e: tanda_window::Error) -> Error {
    let code = if matches!(e, tanda_window::Error::Limit(_)) { "R001" } else { "R012" };
    Error::new(code, e.to_string())
}

impl LocalHost {
    pub(crate) fn gl_open(&self, args: &[Value]) -> Result<Value, Error> {
        let (title, size) = (text(args, 0)?, sides(args, 1)?);
        let declared = self.declared().window;
        if !self.allowed.window {
            let error = not_allowed_at_all("cannot open a 3D window: the user has not allowed it", Effect::Window);
            return Err(self.note(declared, error));
        }
        if !declared {
            return Err(refused("a 3D window is not declared: the program has to begin with needs window".into()));
        }
        if self.options.plan {
            return Err(refused("cannot open a 3D window: this is only a plan".into()));
        }
        self.left()?;
        let room = self.room(size)?;
        let window = match self.options.hold {
            true => GlWindow::without_screen(title, size.0, size.1),
            false => GlWindow::open(title, size.0, size.1),
        }
        .map_err(failed)?;
        self.has_window.store(true, Relaxed);
        self.keep("GlWindow", GlPane { state: Mutex::new(GlState { window, frames: 0, late: 0 }), _room: room })
    }

    pub(crate) fn gl_call(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        if name == "gl_open" {
            return self.gl_open(args);
        }
        let pane = args.first().and_then(|value| self.windows.get::<GlPane>(value)).ok_or_else(wrong)?;
        if name == "gl_is_open" {
            return Ok(Value::Bool(pane.is_ok_and(|pane| lock(&pane.state).window.is_open())));
        }
        if name == "gl_close" {
            if let Some(value) = args.first() {
                self.windows.close(value);
            }
            return Ok(Value::Unit);
        }
        let pane = pane?;
        let mut state = lock(&pane.state);
        match name {
            "gl_clear" => {
                state.window.clear(f32_arg(args, 1)?, f32_arg(args, 2)?, f32_arg(args, 3)?).map_err(failed)?;
                Ok(Value::Unit)
            }
            "gl_camera" => {
                state
                    .window
                    .camera(
                        f32_arg(args, 1)?,
                        f32_arg(args, 2)?,
                        f32_arg(args, 3)?,
                        f32_arg(args, 4)?,
                        f32_arg(args, 5)?,
                        f32_arg(args, 6)?,
                        f32_arg(args, 7)?,
                    )
                    .map_err(failed)?;
                Ok(Value::Unit)
            }
            "gl_cube" => {
                state
                    .window
                    .cube(
                        f32_arg(args, 1)?,
                        f32_arg(args, 2)?,
                        f32_arg(args, 3)?,
                        f32_arg(args, 4)?,
                        f32_arg(args, 5)?,
                        f32_arg(args, 6)?,
                        f32_arg(args, 7)?,
                        f32_arg(args, 8)?,
                        f32_arg(args, 9)?,
                        f32_arg(args, 10)?,
                    )
                    .map_err(failed)?;
                Ok(Value::Unit)
            }
            "gl_triangles" => {
                let verts = vec3_list(args.get(1))?;
                let colors = vec3_list(args.get(2))?;
                state.window.triangles(&verts, &colors).map_err(failed)?;
                Ok(Value::Unit)
            }
            "gl_show" => {
                self.left()?;
                if !state.window.is_open() {
                    state.late += 1;
                    if state.late > LATE {
                        return Err(Error::new("R010", "the user has closed this 3D window, and the program goes on: check gl_is_open(w)"));
                    }
                }
                let first = state.frames == 0;
                state.frames += 1;
                let dt = state.window.show().map_err(failed)?;
                self.left()?;
                Ok(Value::Float(if first && self.options.hold { 0.0 } else { dt }))
            }
            "gl_key_held" => {
                let key_name = text(args, 1)?;
                let keys = Key::named(key_name).ok_or_else(|| Word::Key.error(key_name))?;
                Ok(Value::Bool(keys.iter().any(|k| state.window.key_held(*k))))
            }
            _ => Err(wrong()),
        }
    }
}
