//! Native OpenGL 3D windows for programs. `tanda-window` owns the math, validation, and what draws;
//! here we enforce grants, limits, and map values and errors into the language runtime.
use crate::grants::{not_allowed_at_all, refused};
use crate::window::{button, float, pair, Room};
use crate::{lock, text, wrong, LocalHost};
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use tanda_core::open::Thing;
use tanda_core::window::Word;
use tanda_core::{Effect, Error, Value};
use tanda_window::{Color, GlWindow, Key, Mesh, Renderer, MAX_PIXELS, MAX_SIDE, MAX_TRIANGLES};

struct GlPane {
    state: Mutex<GlState>,
    _room: Room,
}

struct GlState {
    window: GlWindow,
    late: u32,
    /// The memory of the pictures in the frame, by the mesh that brought each: the frame keeps them when that mesh is closed.
    pictures: HashMap<usize, Arc<Room>>,
}

/// Same safeguard as 2D windows against loops that never check `gl_is_open`.
const LATE: u32 = 600;

impl Thing for GlPane {
    fn close(&self) {
        lock(&self.state).window.close();
    }
}

struct Shape {
    mesh: Mesh,
    /// For its corners, and for the picture on them
    _room: Room,
    picture: Option<Arc<Room>>,
}

impl Thing for Shape {}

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

fn uv_list(value: Option<&Value>) -> Result<Vec<[f32; 2]>, Error> {
    let Some(Value::List(items)) = value else { return Err(wrong()) };
    let place = |item: &Value| match item {
        Value::Tuple(two) if two.len() == 2 => Ok([f32_arg(two, 0)?, f32_arg(two, 1)?]),
        _ => Err(wrong()),
    };
    items.iter().map(place).collect()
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
            false => {
                // Who starts the program says what draws, and the program does not know.
                let wanted = std::env::var_os(Renderer::VARIABLE).unwrap_or_default();
                Renderer::named(&wanted.to_string_lossy()).and_then(|renderer| GlWindow::open_with(title, size.0, size.1, renderer))
            }
        }
        .map_err(failed)?;
        self.has_window.store(true, Relaxed);
        self.keep("GlWindow", GlPane { state: Mutex::new(GlState { window, late: 0, pictures: HashMap::new() }), _room: room })
    }

    /// It takes a part of the memory that windows and images have: 7 numbers of 4 bytes for each corner.
    fn gl_mesh(&self, args: &[Value]) -> Result<Value, Error> {
        if let Some(Value::List(points)) = args.first() {
            if points.len() > MAX_TRIANGLES * 3 {
                return Err(Error::new("R001", format!("at most {MAX_TRIANGLES} triangles in a mesh, not {}", points.len().div_ceil(3))));
            }
        }
        let mesh = Mesh::new(vec3_list(args.first())?, vec3_list(args.get(1))?).map_err(failed)?;
        let room = self.room((mesh.triangles() as u32 * 3, 7))?;
        self.keep("Mesh", Shape { mesh, _room: room, picture: None })
    }

    /// As `gl_mesh`, with 8 numbers for each corner, and the pixels of the picture once more for each mesh.
    fn gl_textured_mesh(&self, args: &[Value]) -> Result<Value, Error> {
        if let Some(Value::List(points)) = args.first() {
            if points.len() > MAX_TRIANGLES * 3 {
                return Err(Error::new("R001", format!("at most {MAX_TRIANGLES} triangles in a mesh, not {}", points.len().div_ceil(3))));
            }
        }
        let (points, uvs) = (vec3_list(args.first())?, uv_list(args.get(1))?);
        let texture = self.texture(args.get(2))?;
        let picture = Arc::new(self.room(texture.size())?);
        let mesh = Mesh::textured(points, uvs, texture).map_err(failed)?;
        let room = self.room((mesh.triangles() as u32 * 3, 8))?;
        self.keep("Mesh", Shape { mesh, _room: room, picture: Some(picture) })
    }

    pub(crate) fn gl_call(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        if name == "gl_open" {
            return self.gl_open(args);
        }
        if name == "gl_mesh" {
            return self.gl_mesh(args);
        }
        if name == "gl_textured_mesh" {
            return self.gl_textured_mesh(args);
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
                state.pictures.clear();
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
            "gl_draw" => {
                let shape = args.get(1).and_then(|value| self.open.get::<Shape>(value)).ok_or_else(wrong)??;
                let mut n = [0.0; 7];
                for (i, n) in n.iter_mut().enumerate() {
                    *n = f32_arg(args, 2 + i)?;
                }
                let [x, y, z, rx, ry, rz, size] = n;
                state.window.draw(&shape.mesh, x, y, z, rx, ry, rz, size).map_err(failed)?;
                if let Some(picture) = &shape.picture {
                    state.pictures.insert(Arc::as_ptr(picture) as usize, picture.clone());
                }
                Ok(Value::Unit)
            }
            "gl_light" => {
                state.window.light(f32_arg(args, 1)?, f32_arg(args, 2)?, f32_arg(args, 3)?, f32_arg(args, 4)?).map_err(failed)?;
                Ok(Value::Unit)
            }
            "gl_fog" => {
                state.window.fog(f32_arg(args, 1)?, f32_arg(args, 2)?).map_err(failed)?;
                Ok(Value::Unit)
            }
            "gl_text" => {
                let color = text(args, 5)?;
                let color = Color::parse(color).ok_or_else(|| Word::Color.error(color))?;
                state.window.text(float(args, 1)?, float(args, 2)?, float(args, 3)?, text(args, 4)?, color).map_err(failed)?;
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
                let dt = state.window.show();
                // The frame is gone, also when it could not be shown.
                state.pictures.clear();
                let dt = dt.map_err(failed)?;
                self.left()?;
                Ok(Value::Float(dt))
            }
            "gl_key_held" => {
                let key_name = text(args, 1)?;
                let keys = Key::named(key_name).ok_or_else(|| Word::Key.error(key_name))?;
                Ok(Value::Bool(keys.iter().any(|k| state.window.key_held(*k))))
            }
            "gl_key_pressed" => {
                let key_name = text(args, 1)?;
                let keys = Key::named(key_name).ok_or_else(|| Word::Key.error(key_name))?;
                Ok(Value::Bool(keys.iter().any(|k| state.window.key_pressed(*k))))
            }
            "gl_mouse" => Ok(pair(state.window.mouse())),
            "gl_look" => match args.get(1) {
                Some(Value::Bool(on)) => Ok(pair(state.window.look(*on))),
                _ => Err(wrong()),
            },
            "gl_clicked" | "gl_dragging" => {
                let button = button(args)?;
                Ok(Value::Bool(if name == "gl_clicked" { state.window.clicked(button) } else { state.window.dragging(button) }))
            }
            _ => Err(wrong()),
        }
    }
}
