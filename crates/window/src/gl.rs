//! Pure-Rust 3D math, validation, and high-level `GlWindow` API.
//!
//! No `unsafe` code lives here. On Windows, `win32_surface.rs` opens a native window, and `win32_gl.rs` draws in it
//! with `opengl32.dll`, loaded dynamically from System32. On Linux, `x11_gl.rs` dynamically loads `libX11.so.6` and
//! `libGL.so.1` (GLX). On other platforms, `GlWindow::open` returns `Error::NoScreen`.
//! With `Renderer::DirectX12`, `dx12.rs` draws in the window of Windows instead.
//! `GlWindow::without_screen` supports headless automated tests everywhere.
use crate::canvas::{MAX_PIXELS, MAX_SIDE};
use crate::input::{Button, Input};
use crate::mesh::{letters, Fog, Light, Look, Mesh, Texture};
use crate::pointer::Pointer;
use crate::window::Pace;
use crate::Renderer;
use crate::{Color, Error, Key};
use std::sync::Arc;
use std::time::Instant;

/// Maximum number of triangles drawn in a single frame.
pub const MAX_TRIANGLES: usize = 100_000;
/// Frames in a second that `show` keeps to
const RATE: u32 = 60;

/// A 3D vector with single-precision components (matches OpenGL).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3 { x, y, z }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn add(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    pub fn dot(self, other: Vec3) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Vec3) -> Vec3 {
        Vec3::new(self.y * other.z - self.z * other.y, self.z * other.x - self.x * other.z, self.x * other.y - self.y * other.x)
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    pub fn normalize(self) -> Option<Vec3> {
        let len = self.length();
        if !len.is_finite() || len <= 1e-6 {
            return None;
        }
        Some(Vec3::new(self.x / len, self.y / len, self.z / len))
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

/// A 4x4 column-major matrix matching OpenGL's `glLoadMatrixf` memory layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4(pub [f32; 16]);

impl Mat4 {
    pub const fn identity() -> Mat4 {
        Mat4([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0])
    }

    /// Multiplies `self * other`.
    pub fn multiply(&self, other: &Mat4) -> Mat4 {
        let mut out = [0.0f32; 16];
        for col in 0..4 {
            for row in 0..4 {
                let mut sum = 0.0f32;
                for k in 0..4 {
                    sum += self.0[k * 4 + row] * other.0[col * 4 + k];
                }
                out[col * 4 + row] = sum;
            }
        }
        Mat4(out)
    }

    pub fn translation(x: f32, y: f32, z: f32) -> Mat4 {
        let mut m = Mat4::identity();
        m.0[12] = x;
        m.0[13] = y;
        m.0[14] = z;
        m
    }

    pub fn scale(x: f32, y: f32, z: f32) -> Mat4 {
        Mat4([x, 0.0, 0.0, 0.0, 0.0, y, 0.0, 0.0, 0.0, 0.0, z, 0.0, 0.0, 0.0, 0.0, 1.0])
    }

    pub fn rotate_x(radians: f32) -> Mat4 {
        let (s, c) = radians.sin_cos();
        Mat4([1.0, 0.0, 0.0, 0.0, 0.0, c, s, 0.0, 0.0, -s, c, 0.0, 0.0, 0.0, 0.0, 1.0])
    }

    pub fn rotate_y(radians: f32) -> Mat4 {
        let (s, c) = radians.sin_cos();
        Mat4([c, 0.0, -s, 0.0, 0.0, 1.0, 0.0, 0.0, s, 0.0, c, 0.0, 0.0, 0.0, 0.0, 1.0])
    }

    pub fn rotate_z(radians: f32) -> Mat4 {
        let (s, c) = radians.sin_cos();
        Mat4([c, s, 0.0, 0.0, -s, c, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0])
    }

    /// Right-handed perspective projection matrix mapping z in `[-near, -far]` to NDC `[-1, 1]`.
    pub fn perspective(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> Result<Mat4, Error> {
        if !fov_y_rad.is_finite() || fov_y_rad <= 0.0 || fov_y_rad >= std::f32::consts::PI {
            return Err(Error::Limit(format!("field of view must be between 0 and 180 degrees, not {}", fov_y_rad.to_degrees())));
        }
        if !aspect.is_finite() || aspect <= 0.0 {
            return Err(Error::Limit(format!("aspect ratio must be positive, not {aspect}")));
        }
        if !near.is_finite() || !far.is_finite() || near <= 0.0 || far <= near {
            return Err(Error::Limit(format!("clip planes must satisfy 0 < near < far, not {near}..{far}")));
        }
        let f = 1.0 / (fov_y_rad * 0.5).tan();
        let nf = 1.0 / (near - far);
        Ok(Mat4([f / aspect, 0.0, 0.0, 0.0, 0.0, f, 0.0, 0.0, 0.0, 0.0, (far + near) * nf, -1.0, 0.0, 0.0, 2.0 * far * near * nf, 0.0]))
    }

    /// Right-handed view matrix looking from `eye` toward `target` with world-up hint `up`.
    pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Result<Mat4, Error> {
        if !eye.is_finite() || !target.is_finite() || !up.is_finite() {
            return Err(Error::Limit("camera vectors must be finite numbers".into()));
        }
        let f = target.sub(eye).normalize().ok_or_else(|| Error::Limit("camera position and target must differ".into()))?;
        let s = f.cross(up).normalize().ok_or_else(|| Error::Limit("camera direction cannot be parallel to up".into()))?;
        let u = s.cross(f);
        Ok(Mat4([s.x, u.x, -f.x, 0.0, s.y, u.y, -f.y, 0.0, s.z, u.z, -f.z, 0.0, -s.dot(eye), -u.dot(eye), f.dot(eye), 1.0]))
    }

    /// Transforms a 3D point with perspective divide.
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        let m = &self.0;
        let x = m[0] * p.x + m[4] * p.y + m[8] * p.z + m[12];
        let y = m[1] * p.x + m[5] * p.y + m[9] * p.z + m[13];
        let z = m[2] * p.x + m[6] * p.y + m[10] * p.z + m[14];
        let w = m[3] * p.x + m[7] * p.y + m[11] * p.z + m[15];
        if w != 0.0 && w != 1.0 {
            Vec3::new(x / w, y / w, z / w)
        } else {
            Vec3::new(x, y, z)
        }
    }
}

/// Validates window dimensions using the same limits as 2D windows.
pub fn validate_size(width: u32, height: u32) -> Result<(), Error> {
    if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
        return Err(Error::Limit(format!("the window sides are from 1 to {MAX_SIDE} pixels, not {width}x{height}")));
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(Error::Limit(format!("a window of {width} by {height} is too big: at most {MAX_PIXELS} pixels together")));
    }
    Ok(())
}

/// Validates an RGB color with components in `0.0..=1.0`.
pub fn validate_color(r: f32, g: f32, b: f32) -> Result<[f32; 3], Error> {
    for (name, c) in [("red", r), ("green", g), ("blue", b)] {
        if !c.is_finite() || !(0.0..=1.0).contains(&c) {
            return Err(Error::Limit(format!("the {name} color must be from 0 to 1, not {c}")));
        }
    }
    Ok([r, g, b])
}

/// Validates triangle vertices and per-vertex RGB colors. Returns the number of triangles.
pub fn validate_triangles(verts: &[[f32; 3]], colors: &[[f32; 3]]) -> Result<usize, Error> {
    if verts.len() != colors.len() {
        return Err(Error::Limit(format!("triangles need the same number of vertices ({}) and colors ({})", verts.len(), colors.len())));
    }
    if !verts.len().is_multiple_of(3) {
        return Err(Error::Limit(format!("triangles need a multiple of 3 vertices, not {}", verts.len())));
    }
    let count = verts.len() / 3;
    if count > MAX_TRIANGLES {
        return Err(Error::Limit(format!("at most {MAX_TRIANGLES} triangles per frame, not {count}")));
    }
    for (v, c) in verts.iter().zip(colors) {
        if !v[0].is_finite() || !v[1].is_finite() || !v[2].is_finite() {
            return Err(Error::Limit("triangle vertex coordinates must be finite numbers".into()));
        }
        validate_color(c[0], c[1], c[2])?;
    }
    Ok(count)
}

/// Unit cube centered at the origin (12 triangles, 36 vertices) with per-face shading factors.
pub fn unit_cube_shaded(base: [f32; 3]) -> ([[f32; 3]; 36], [[f32; 3]; 36]) {
    let h = 0.5f32;
    let faces: [([[f32; 3]; 4], f32); 6] = [
        // Front (+Z)
        ([[-h, -h, h], [h, -h, h], [h, h, h], [-h, h, h]], 1.00),
        // Back (-Z)
        ([[h, -h, -h], [-h, -h, -h], [-h, h, -h], [h, h, -h]], 0.60),
        // Right (+X)
        ([[h, -h, h], [h, -h, -h], [h, h, -h], [h, h, h]], 0.85),
        // Left (-X)
        ([[-h, -h, -h], [-h, -h, h], [-h, h, h], [-h, h, -h]], 0.72),
        // Top (+Y)
        ([[-h, h, h], [h, h, h], [h, h, -h], [-h, h, -h]], 0.95),
        // Bottom (-Y)
        ([[-h, -h, -h], [h, -h, -h], [h, -h, h], [-h, -h, h]], 0.45),
    ];
    let mut verts = [[0.0f32; 3]; 36];
    let mut colors = [[0.0f32; 3]; 36];
    let mut out = 0;
    for (quad, shade) in faces {
        let color = [base[0] * shade, base[1] * shade, base[2] * shade];
        for idx in [0, 1, 2, 0, 2, 3] {
            verts[out] = quad[idx];
            colors[out] = color;
            out += 1;
        }
    }
    (verts, colors)
}

/// The triangles of a frame that have the same picture
pub(crate) struct Batch {
    pub texture: Arc<Texture>,
    pub verts: Vec<[f32; 3]>,
    /// What each corner of the picture is multiplied with
    pub colors: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// What the fog adds afterwards, at each corner
    pub haze: Vec<[f32; 3]>,
    /// Whether any of it is more than nothing
    pub hazy: bool,
}

/// Complete scene description submitted for one frame.
pub(crate) struct Frame {
    pub clear_color: [f32; 3],
    pub projection: Mat4,
    pub view: Mat4,
    pub verts: Vec<[f32; 3]>,
    pub colors: Vec<[f32; 3]>,
    /// The triangles with pictures
    pub textured: Vec<Batch>,
    /// Corners of triangles in front of everything, from -1 to 1 to the right and up, each with its color
    pub flat: Vec<([f32; 2], [f32; 3])>,
}

#[cfg(windows)]
use crate::win32_surface::Surface as NativeGlBackend;
#[cfg(target_os = "linux")]
use crate::x11_gl::GlBackend as NativeGlBackend;

enum Backend {
    #[cfg(any(windows, target_os = "linux"))]
    Native(NativeGlBackend),
    Headless {
        open: bool,
        input: Input,
    },
}

/// A native 3D window: OpenGL (WGL on Windows, GLX on Linux), or another `Renderer` for who asks for it.
pub struct GlWindow {
    backend: Backend,
    width: u32,
    height: u32,
    clear_color: [f32; 3],
    projection: Mat4,
    view: Mat4,
    verts: Vec<[f32; 3]>,
    colors: Vec<[f32; 3]>,
    textured: Vec<Batch>,
    /// The texts of this frame, in pixels of the size that the window was opened with
    flat: Vec<((f64, f64), [f32; 3])>,
    eye: Vec3,
    light: Option<Light>,
    fog: Option<Fog>,
    /// The keys that went down before the last `show`
    pressed: u128,
    /// What the mouse did before the last `show`
    pointer: Pointer,
    pace: Pace,
    /// When the last frame was shown, once there was one
    shown: Option<Instant>,
    last_gl_error: u32,
}

impl GlWindow {
    /// Opens a native OpenGL 3D window.
    pub fn open(title: &str, width: u32, height: u32) -> Result<GlWindow, Error> {
        GlWindow::open_with(title, width, height, Renderer::OpenGl)
    }

    /// Opens a native 3D window in which this renderer draws. Where it cannot, that is an error, and no other one is taken.
    pub fn open_with(title: &str, width: u32, height: u32, renderer: Renderer) -> Result<GlWindow, Error> {
        validate_size(width, height)?;
        renderer.here()?;
        let aspect = width as f32 / height as f32;
        let projection = Mat4::perspective(60f32.to_radians(), aspect, 0.1, 100.0)?;
        let view = Mat4::look_at(Vec3::new(0.0, 0.0, 4.0), Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0))?;
        #[cfg(windows)]
        let backend = Backend::Native(NativeGlBackend::open(title, width, height, renderer)?);
        #[cfg(target_os = "linux")]
        let backend = Backend::Native(NativeGlBackend::open(title, width, height)?);
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = title;
            return Err(Error::NoScreen("OpenGL is not implemented on this platform yet".into()));
        }
        #[cfg(any(windows, target_os = "linux"))]
        Ok(GlWindow {
            backend,
            width,
            height,
            clear_color: [0.05, 0.06, 0.1],
            projection,
            view,
            verts: Vec::new(),
            colors: Vec::new(),
            textured: Vec::new(),
            flat: Vec::new(),
            eye: Vec3::new(0.0, 0.0, 4.0),
            light: None,
            fog: None,
            pressed: 0,
            pointer: Pointer::default(),
            pace: Pace::new(RATE),
            shown: None,
            last_gl_error: 0,
        })
    }

    /// Creates a headless 3D window for automated tests (never touches a display or GPU).
    pub fn without_screen(_title: &str, width: u32, height: u32) -> Result<GlWindow, Error> {
        validate_size(width, height)?;
        let aspect = width as f32 / height as f32;
        let projection = Mat4::perspective(60f32.to_radians(), aspect, 0.1, 100.0)?;
        let view = Mat4::look_at(Vec3::new(0.0, 0.0, 4.0), Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0))?;
        Ok(GlWindow {
            backend: Backend::Headless { open: true, input: Input::default() },
            width,
            height,
            clear_color: [0.05, 0.06, 0.1],
            projection,
            view,
            verts: Vec::new(),
            colors: Vec::new(),
            textured: Vec::new(),
            flat: Vec::new(),
            eye: Vec3::new(0.0, 0.0, 4.0),
            light: None,
            fog: None,
            pressed: 0,
            pointer: Pointer::default(),
            pace: Pace::new(RATE),
            shown: None,
            last_gl_error: 0,
        })
    }

    pub fn is_open(&self) -> bool {
        match &self.backend {
            #[cfg(any(windows, target_os = "linux"))]
            Backend::Native(native) => native.is_open(),
            Backend::Headless { open, .. } => *open,
        }
    }

    /// Sets the clear color and empties the frame's triangle buffer.
    pub fn clear(&mut self, r: f32, g: f32, b: f32) -> Result<(), Error> {
        self.clear_color = validate_color(r, g, b)?;
        self.verts.clear();
        self.colors.clear();
        self.textured.clear();
        self.flat.clear();
        Ok(())
    }

    /// Sets the camera position, look-at target, and vertical field of view in degrees.
    #[allow(clippy::too_many_arguments)]
    pub fn camera(&mut self, px: f32, py: f32, pz: f32, tx: f32, ty: f32, tz: f32, fov_deg: f32) -> Result<(), Error> {
        let aspect = match &self.backend {
            #[cfg(any(windows, target_os = "linux"))]
            Backend::Native(native) => {
                let (w, h) = native.size();
                if h > 0 {
                    w as f32 / h as f32
                } else {
                    self.width as f32 / self.height as f32
                }
            }
            Backend::Headless { .. } => self.width as f32 / self.height as f32,
        };
        let eye = Vec3::new(px, py, pz);
        let target = Vec3::new(tx, ty, tz);
        let up = Vec3::new(0.0, 1.0, 0.0);
        let projection = Mat4::perspective(fov_deg.to_radians(), aspect, 0.1, 1000.0)?;
        let view = Mat4::look_at(eye, target, up)?;
        self.projection = projection;
        self.view = view;
        self.eye = eye;
        Ok(())
    }

    /// The sun for meshes: the direction in which it stands, and the part of each color that is seen without it. It stays until it is changed.
    pub fn light(&mut self, x: f32, y: f32, z: f32, rest: f32) -> Result<(), Error> {
        let to =
            Vec3::new(x, y, z).normalize().ok_or_else(|| Error::Limit("the light needs a direction: x, y and z cannot all be 0".into()))?;
        if !(0.0..=1.0).contains(&rest) {
            return Err(Error::Limit(format!("the light that is everywhere must be from 0 to 1, not {rest}")));
        }
        self.light = Some(Light { to, rest });
        Ok(())
    }

    /// From one distance to the other, meshes take the color of the background. It stays until it is changed.
    pub fn fog(&mut self, from: f32, to: f32) -> Result<(), Error> {
        if !from.is_finite() || !to.is_finite() || from < 0.0 || to <= from {
            return Err(Error::Limit(format!("fog must satisfy 0 <= from < to, not {from}..{to}")));
        }
        self.fog = Some(Fog { from, to });
        Ok(())
    }

    /// Adds a mesh to the frame, as `cube` does with a cube. Its fog is that of the camera that was set before.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, mesh: &Mesh, x: f32, y: f32, z: f32, rx: f32, ry: f32, rz: f32, size: f32) -> Result<(), Error> {
        if ![x, y, z, rx, ry, rz, size].iter().all(|v| v.is_finite()) || size <= 0.0 {
            return Err(Error::Limit("mesh position and rotation must be finite and size must be positive".into()));
        }
        let all = self.pending_triangles() + mesh.triangles();
        if all > MAX_TRIANGLES {
            return Err(Error::Limit(format!("at most {MAX_TRIANGLES} triangles per frame, not {all}")));
        }
        let turn = Mat4::rotate_y(ry).multiply(&Mat4::rotate_x(rx)).multiply(&Mat4::rotate_z(rz));
        let look = Look { light: self.light, fog: self.fog, eye: self.eye, sky: self.clear_color };
        let at = Vec3::new(x, y, z);
        let Some((texture, uvs)) = &mesh.skin else {
            look.add(mesh, at, &turn, size, &mut self.verts, &mut self.colors);
            return Ok(());
        };
        let found = self.textured.iter().position(|batch| batch.texture.id == texture.id);
        let found = found.unwrap_or_else(|| {
            let (texture, verts, colors, uvs, haze) = (texture.clone(), vec![], vec![], vec![], vec![]);
            self.textured.push(Batch { texture, verts, colors, uvs, haze, hazy: false });
            self.textured.len() - 1
        });
        let batch = &mut self.textured[found];
        let first = batch.haze.len();
        look.add_textured(mesh, at, &turn, size, &mut batch.verts, &mut batch.colors, &mut batch.haze);
        batch.uvs.extend_from_slice(uvs);
        batch.hazy |= batch.haze[first..].iter().flatten().any(|c| *c > 0.0);
        Ok(())
    }

    /// Adds a text in front of the scene. Its place and size are in pixels of the size that the window was opened with, which is shown as
    /// big as it fits, in the middle. Transparency is not used.
    pub fn text(&mut self, x: f64, y: f64, size: f64, text: &str, color: Color) -> Result<(), Error> {
        if !(x.is_finite() && y.is_finite()) || !(1.0..=1000.0).contains(&size) {
            return Err(Error::Limit("the place of a text must be finite and its size from 1 to 1000".into()));
        }
        let corners = letters(x, y, size, text);
        if (self.flat.len() + corners.len()) / 3 > MAX_TRIANGLES {
            return Err(Error::Limit(format!("at most {MAX_TRIANGLES} triangles of text per frame")));
        }
        let color = [color.r, color.g, color.b].map(|c| f32::from(c) / 255.0);
        self.flat.extend(corners.into_iter().map(|at| (at, color)));
        Ok(())
    }

    /// How big the size that the window was opened with is shown in a window of this size, and where its left upper corner is
    fn fit(&self, size: (u32, u32)) -> (f64, f64, f64) {
        let (wide, high) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
        let (own_wide, own_high) = (f64::from(self.width), f64::from(self.height));
        let scale = (wide / own_wide).min(high / own_high);
        (scale, (wide - own_wide * scale) / 2.0, (high - own_high * scale) / 2.0)
    }

    /// The texts of this frame for a window of this size
    fn glass(&mut self, size: (u32, u32)) -> Vec<([f32; 2], [f32; 3])> {
        let (wide, high) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
        let (scale, left, top) = self.fit(size);
        let place = |(x, y): (f64, f64)| [((left + x * scale) / wide * 2.0 - 1.0) as f32, (1.0 - (top + y * scale) / high * 2.0) as f32];
        self.flat.drain(..).map(|(at, color)| (place(at), color)).collect()
    }

    /// The size of the inside of the window now
    fn size(&self) -> (u32, u32) {
        match &self.backend {
            #[cfg(any(windows, target_os = "linux"))]
            Backend::Native(native) => native.size(),
            Backend::Headless { .. } => (self.width, self.height),
        }
    }

    /// Appends a rotated, scaled colored cube (12 triangles) to the current frame.
    #[allow(clippy::too_many_arguments)]
    pub fn cube(&mut self, x: f32, y: f32, z: f32, rx: f32, ry: f32, rz: f32, size: f32, r: f32, g: f32, b: f32) -> Result<(), Error> {
        if ![x, y, z, rx, ry, rz, size].iter().all(|v| v.is_finite()) || size <= 0.0 {
            return Err(Error::Limit("cube position and rotation must be finite and size must be positive".into()));
        }
        let color = validate_color(r, g, b)?;
        let current = self.pending_triangles();
        if current + 12 > MAX_TRIANGLES {
            return Err(Error::Limit(format!("at most {MAX_TRIANGLES} triangles per frame")));
        }
        let model = Mat4::translation(x, y, z)
            .multiply(&Mat4::rotate_y(ry))
            .multiply(&Mat4::rotate_x(rx))
            .multiply(&Mat4::rotate_z(rz))
            .multiply(&Mat4::scale(size, size, size));
        let (local_verts, local_colors) = unit_cube_shaded(color);
        for (v, c) in local_verts.into_iter().zip(local_colors) {
            let p = model.transform_point(Vec3::new(v[0], v[1], v[2]));
            self.verts.push([p.x, p.y, p.z]);
            self.colors.push(c);
        }
        Ok(())
    }

    /// Appends raw colored triangles to the current frame.
    pub fn triangles(&mut self, verts: &[[f32; 3]], colors: &[[f32; 3]]) -> Result<(), Error> {
        let added = validate_triangles(verts, colors)?;
        let current = self.pending_triangles();
        if current + added > MAX_TRIANGLES {
            return Err(Error::Limit(format!("at most {MAX_TRIANGLES} triangles per frame, not {}", current + added)));
        }
        self.verts.extend_from_slice(verts);
        self.colors.extend_from_slice(colors);
        Ok(())
    }

    /// Takes all that was drawn since the last frame.
    pub(crate) fn frame(&mut self) -> Frame {
        // The next frame has about as much as this one: its place is made at once.
        let (corners, size) = (self.verts.len(), self.size());
        Frame {
            clear_color: self.clear_color,
            projection: self.projection,
            view: self.view,
            verts: std::mem::replace(&mut self.verts, Vec::with_capacity(corners)),
            colors: std::mem::replace(&mut self.colors, Vec::with_capacity(corners)),
            textured: std::mem::take(&mut self.textured),
            flat: self.glass(size),
        }
    }

    /// Renders and swaps the current frame, returning elapsed seconds since the previous frame, 0 at the first one.
    pub fn show(&mut self) -> Result<f64, Error> {
        let frame = self.frame();
        match &mut self.backend {
            #[cfg(any(windows, target_os = "linux"))]
            Backend::Native(native) => {
                self.last_gl_error = native.present(frame)?;
                std::thread::sleep(self.pace.wait(Instant::now()));
                self.pressed = native.take_pressed();
                self.pointer = native.take_pointer();
                let now = Instant::now();
                Ok(self.shown.replace(now).map_or(0.0, |last| now.duration_since(last).as_secs_f64()))
            }
            Backend::Headless { .. } => {
                let _ = frame;
                self.last_gl_error = 0;
                Ok(self.shown.replace(Instant::now()).map_or(0.0, |_| 1.0 / f64::from(RATE)))
            }
        }
    }

    /// Returns whether any of the given keys is currently held down.
    pub fn key_held(&self, key: Key) -> bool {
        match &self.backend {
            #[cfg(any(windows, target_os = "linux"))]
            Backend::Native(native) => native.key_held(key),
            Backend::Headless { input, .. } => input.held(key),
        }
    }

    /// Returns whether a key went down before the last `show` and after the one before it, also when it is up again.
    pub fn key_pressed(&self, key: Key) -> bool {
        self.pressed & key.bit() != 0
    }

    /// Where the mouse is, in pixels of the size that the window was opened with, as the places of `text`.
    pub fn mouse(&self) -> (f64, f64) {
        let (scale, left, top) = self.fit(self.size());
        ((f64::from(self.pointer.at.0) - left) / scale, (f64::from(self.pointer.at.1) - top) / scale)
    }

    /// Holds the mouse in the window, where nobody sees it, or lets it go. Gives how far it went between the last two frames, in pixels of
    /// the screen, to the right and down. A window that does not have the keyboard lets it go too, until it has it again.
    pub fn look(&mut self, on: bool) -> (f64, f64) {
        #[cfg(any(windows, target_os = "linux"))]
        if let Backend::Native(native) = &self.backend {
            native.look(on);
        }
        if on {
            (f64::from(self.pointer.moved.0), f64::from(self.pointer.moved.1))
        } else {
            (0.0, 0.0)
        }
    }

    /// Whether a button of the mouse went down before the last `show` and after the one before it.
    pub fn clicked(&self, button: Button) -> bool {
        self.pointer.is_clicked(button)
    }

    pub fn dragging(&self, button: Button) -> bool {
        self.pointer.is_down(button)
    }

    /// Returns the OpenGL error code recorded during the last `show()` (0 means no error). With DirectX 12 it is always 0: there, `show`
    /// itself gives the error.
    pub fn last_error(&self) -> u32 {
        self.last_gl_error
    }

    /// Number of triangles currently queued for the next `show()`.
    pub fn pending_triangles(&self) -> usize {
        (self.verts.len() + self.textured.iter().map(|batch| batch.verts.len()).sum::<usize>()) / 3
    }

    /// The number of the window on the screen, by which a test finds it
    #[cfg(all(test, any(windows, target_os = "linux")))]
    pub(crate) fn number(&self) -> usize {
        match &self.backend {
            Backend::Native(native) => native.number(),
            Backend::Headless { .. } => 0,
        }
    }

    /// Closes the window and releases what drew in it.
    pub fn close(&mut self) {
        match &mut self.backend {
            #[cfg(any(windows, target_os = "linux"))]
            Backend::Native(native) => native.close(),
            Backend::Headless { open, .. } => *open = false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn vec3_operations() {
        let a = Vec3::new(1.0, 2.0, 3.0);
        let b = Vec3::new(4.0, -5.0, 6.0);
        assert_eq!(a.add(b), Vec3::new(5.0, -3.0, 9.0));
        assert_eq!(a.sub(b), Vec3::new(-3.0, 7.0, -3.0));
        assert!(approx(a.dot(b), 12.0));
        let cx = Vec3::new(1.0, 0.0, 0.0).cross(Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(cx, Vec3::new(0.0, 0.0, 1.0));
        let n = Vec3::new(3.0, 4.0, 0.0).normalize().unwrap();
        assert!(approx(n.length(), 1.0));
        assert!(Vec3::new(0.0, 0.0, 0.0).normalize().is_none());
    }

    #[test]
    fn mat4_transforms_and_camera() {
        let id = Mat4::identity();
        let p = Vec3::new(1.5, -2.0, 3.0);
        assert_eq!(id.transform_point(p), p);

        let t = Mat4::translation(10.0, -5.0, 2.0);
        let tp = t.transform_point(Vec3::new(1.0, 2.0, 3.0));
        assert!(approx(tp.x, 11.0) && approx(tp.y, -3.0) && approx(tp.z, 5.0));

        let ry = Mat4::rotate_y(std::f32::consts::FRAC_PI_2);
        let rp = ry.transform_point(Vec3::new(1.0, 0.0, 0.0));
        assert!(approx(rp.x, 0.0) && approx(rp.y, 0.0) && approx(rp.z, -1.0));

        let rx = Mat4::rotate_x(std::f32::consts::FRAC_PI_2);
        let rp = rx.transform_point(Vec3::new(0.0, 1.0, 0.0));
        assert!(approx(rp.x, 0.0) && approx(rp.y, 0.0) && approx(rp.z, 1.0));

        let rz = Mat4::rotate_z(std::f32::consts::FRAC_PI_2);
        let rp = rz.transform_point(Vec3::new(1.0, 0.0, 0.0));
        assert!(approx(rp.x, 0.0) && approx(rp.y, 1.0) && approx(rp.z, 0.0));

        let view = Mat4::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)).unwrap();
        let proj = Mat4::perspective(60f32.to_radians(), 16.0 / 9.0, 0.1, 100.0).unwrap();
        let clip = proj.multiply(&view).transform_point(Vec3::new(0.0, 0.0, 0.0));
        assert!(approx(clip.x, 0.0) && approx(clip.y, 0.0) && clip.z > 0.0 && clip.z < 1.0);
    }

    #[test]
    fn validation_catches_bad_inputs() {
        assert!(validate_color(0.0, 0.5, 1.0).is_ok());
        assert!(validate_color(-0.1, 0.0, 0.0).is_err());
        assert!(validate_color(0.0, 1.1, 0.0).is_err());
        assert!(validate_color(f32::NAN, 0.0, 0.0).is_err());
        assert!(Mat4::perspective(0.0, 1.0, 0.1, 10.0).is_err());
        assert!(Mat4::perspective(std::f32::consts::PI, 1.0, 0.1, 10.0).is_err());
        assert!(Mat4::perspective(1.0, 0.0, 0.1, 10.0).is_err());
        assert!(Mat4::perspective(1.0, 1.0, 5.0, 2.0).is_err());
        assert!(Mat4::look_at(Vec3::new(1.0, 1.0, 1.0), Vec3::new(1.0, 1.0, 1.0), Vec3::new(0.0, 1.0, 0.0)).is_err());

        let v = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let c = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        assert_eq!(validate_triangles(&v, &c).unwrap(), 1);
        assert!(validate_triangles(&v[..2], &c[..2]).is_err());
        assert!(validate_triangles(&v, &c[..2]).is_err());
        assert!(validate_triangles(&[[f32::INFINITY, 0.0, 0.0]; 3], &c).is_err());
    }

    #[test]
    fn headless_gl_window_lifecycle() {
        let mut w = GlWindow::without_screen("test", 640, 480).unwrap();
        assert!(w.is_open());
        w.clear(0.1, 0.2, 0.3).unwrap();
        w.camera(0.0, 1.5, 4.0, 0.0, 0.0, 0.0, 60.0).unwrap();
        w.cube(0.0, 0.0, 0.0, 0.3, 0.6, 0.0, 1.0, 0.9, 0.4, 0.2).unwrap();
        assert_eq!(w.pending_triangles(), 12);
        // As a window in 2D: nothing has passed before the first frame, however long the program took to get there.
        assert_eq!(w.show().unwrap(), 0.0);
        assert_eq!(w.pending_triangles(), 0);
        assert!(w.show().unwrap() > 0.0);
        assert_eq!(w.last_error(), 0);
        assert!(!w.key_held(Key::Left));
        assert!(!w.key_pressed(Key::Left));
        w.close();
        assert!(!w.is_open());
    }

    #[test]
    fn meshes_and_texts_belong_to_a_frame() {
        let mut w = GlWindow::without_screen("test", 200, 100).unwrap();
        let mesh = Mesh::new(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], vec![[1.0; 3]; 3]).unwrap();
        w.light(0.0, 2.0, 0.0, 0.3).unwrap();
        w.fog(10.0, 20.0).unwrap();
        w.draw(&mesh, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0).unwrap();
        w.text(10.0, 10.0, 12.0, "7", Color::parse("white").unwrap()).unwrap();
        assert_eq!(w.pending_triangles(), 1);
        assert!(!w.flat.is_empty());
        w.show().unwrap();
        assert_eq!((w.pending_triangles(), w.flat.len()), (0, 0));

        assert!(w.light(0.0, 0.0, 0.0, 0.3).is_err());
        assert!(w.light(0.0, 1.0, 0.0, 1.1).is_err());
        assert!(w.fog(5.0, 5.0).is_err());
        assert!(w.fog(-1.0, 5.0).is_err());
        assert!(w.draw(&mesh, f32::NAN, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0).is_err());
        assert!(w.draw(&mesh, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0).is_err());
        assert!(w.text(0.0, 0.0, 0.5, "a", Color::parse("white").unwrap()).is_err());
        let big = Mesh::new(vec![[0.0; 3]; MAX_TRIANGLES * 3], vec![[0.0; 3]; MAX_TRIANGLES * 3]).unwrap();
        w.draw(&big, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0).unwrap();
        assert!(w.draw(&mesh, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0).is_err());
    }

    #[test]
    fn shapes_with_the_same_picture_are_drawn_together() {
        let mut w = GlWindow::without_screen("test", 200, 100).unwrap();
        let image = crate::Image::from_rgba(1, 1, vec![255; 4]).unwrap();
        let points = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let textured = |texture| Mesh::textured(points.clone(), vec![[0.0; 2]; 3], texture).unwrap();
        let (one, other) = (Texture::new(&image).unwrap(), Texture::new(&image).unwrap());
        let (a, b, c) = (textured(one.clone()), textured(other), textured(one));
        for mesh in [&a, &b, &c] {
            w.draw(mesh, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0).unwrap();
        }
        assert_eq!(w.textured.iter().map(|batch| (batch.uvs.len(), batch.hazy)).collect::<Vec<_>>(), [(6, false), (3, false)]);
        assert_eq!(w.pending_triangles(), 3);
        // With fog there is something to add, and `clear` begins again.
        w.fog(0.0, 100.0).unwrap();
        w.clear(0.0, 0.0, 1.0).unwrap();
        assert_eq!(w.pending_triangles(), 0);
        w.draw(&a, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0).unwrap();
        assert!(w.textured[0].hazy);
        w.show().unwrap();
        assert!(w.textured.is_empty());

        // They count for the triangles of a frame, whatever else is in it.
        let big = vec![[0.0; 3]; MAX_TRIANGLES * 3];
        let big = Mesh::textured(big, vec![[0.0; 2]; MAX_TRIANGLES * 3], Texture::new(&image).unwrap()).unwrap();
        w.draw(&big, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0).unwrap();
        assert!(w.cube(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0).is_err());
        assert!(w.triangles(&points, &[[0.0; 3]; 3]).is_err());
        assert!(w.draw(&a, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0).is_err());
    }

    #[test]
    fn a_text_stays_in_the_middle_of_a_window_with_another_shape() {
        let mut w = GlWindow::without_screen("test", 200, 100).unwrap();
        let mut at = |place: (f64, f64), size: (u32, u32)| {
            w.flat = vec![(place, [1.0; 3])];
            w.glass(size)[0].0
        };
        assert_eq!(at((0.0, 0.0), (200, 100)), [-1.0, 1.0]);
        assert_eq!(at((100.0, 50.0), (400, 200)), [0.0, 0.0]);
        // Twice as high: a quarter stays free above and below.
        assert_eq!(at((0.0, 0.0), (200, 200)), [-1.0, 0.5]);
        assert_eq!(at((200.0, 100.0), (200, 200)), [1.0, -0.5]);
    }
}
