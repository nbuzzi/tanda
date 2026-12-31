//! Draws a `Frame` with OpenGL 1.1 in a window of `win32_surface.rs`.
//!
//! No external C crates or OpenGL loaders are used. `opengl32.dll`, `user32.dll` and `gdi32.dll` are loaded exclusively from System32.
//! The thread of the window owns the `HDC` and the `HGLRC`, renders depth-buffered triangles, swaps buffers, and reports `glGetError()`.
#![allow(non_snake_case)]
use crate::gl::{Frame, Mat4};
use crate::skin::{self, Skins};
use crate::win32_surface::{load_system, proc_addr, system_fns};
use crate::Error;
use std::ffi::c_void;
use std::mem::{size_of, size_of_val};
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{GetLastError, BOOL, HWND};
use windows_sys::Win32::Graphics::Gdi::HDC;

#[allow(clippy::upper_case_acronyms)]
type HGLRC = *mut c_void;

const PFD_DRAW_TO_WINDOW: u32 = 0x0000_0004;
const PFD_SUPPORT_OPENGL: u32 = 0x0000_0020;
const PFD_DOUBLEBUFFER: u32 = 0x0000_0001;
const PFD_TYPE_RGBA: u8 = 0;
const PFD_MAIN_PLANE: u8 = 0;

const GL_COLOR_BUFFER_BIT: u32 = 0x0000_4000;
const GL_DEPTH_BUFFER_BIT: u32 = 0x0000_0100;
const GL_DEPTH_TEST: u32 = 0x0B71;
const GL_LEQUAL: u32 = 0x0203;
const GL_MODELVIEW: u32 = 0x1700;
const GL_PROJECTION: u32 = 0x1701;
const GL_TRIANGLES: u32 = 0x0004;
const GL_FLOAT: u32 = 0x1406;
const GL_VERTEX_ARRAY: u32 = 0x8074;
const GL_COLOR_ARRAY: u32 = 0x8076;

#[repr(C)]
struct PixelFormatDescriptor {
    n_size: u16,
    n_version: u16,
    dw_flags: u32,
    i_pixel_type: u8,
    c_color_bits: u8,
    c_red_bits: u8,
    c_red_shift: u8,
    c_green_bits: u8,
    c_green_shift: u8,
    c_blue_bits: u8,
    c_blue_shift: u8,
    c_alpha_bits: u8,
    c_alpha_shift: u8,
    c_accum_bits: u8,
    c_accum_red_bits: u8,
    c_accum_green_bits: u8,
    c_accum_blue_bits: u8,
    c_accum_alpha_bits: u8,
    c_depth_bits: u8,
    c_stencil_bits: u8,
    c_aux_buffers: u8,
    i_layer_type: u8,
    b_reserved: u8,
    dw_layer_mask: u32,
    dw_visible_mask: u32,
    dw_damage_mask: u32,
}

const _: () = assert!(size_of::<PixelFormatDescriptor>() == 40);

system_fns!(GlApi {
    wglCreateContext(HDC) -> HGLRC;
    wglMakeCurrent(HDC, HGLRC) -> BOOL;
    wglDeleteContext(HGLRC) -> BOOL;
    glClearColor(f32, f32, f32, f32) -> ();
    glClear(u32) -> ();
    glEnable(u32) -> ();
    glDepthFunc(u32) -> ();
    glViewport(i32, i32, i32, i32) -> ();
    glMatrixMode(u32) -> ();
    glLoadMatrixf(*const f32) -> ();
    glDisable(u32) -> ();
    glEnableClientState(u32) -> ();
    glVertexPointer(i32, u32, i32, *const c_void) -> ();
    glColorPointer(i32, u32, i32, *const c_void) -> ();
    glDrawArrays(u32, i32, i32) -> ();
    glGetError() -> u32;
    glFlush() -> ();
});

system_fns!(UserApi {
    GetDC(HWND) -> HDC;
    ReleaseDC(HWND, HDC) -> i32;
});

system_fns!(GdiApi {
    ChoosePixelFormat(HDC, *const PixelFormatDescriptor) -> i32;
    SetPixelFormat(HDC, i32, *const PixelFormatDescriptor) -> BOOL;
    SwapBuffers(HDC) -> BOOL;
});

struct Apis {
    gl: GlApi,
    skin: skin::Api,
    user: UserApi,
    gdi: GdiApi,
}

static APIS: OnceLock<Option<Apis>> = OnceLock::new();

fn apis() -> Result<&'static Apis, Error> {
    APIS.get_or_init(|| {
        let user = UserApi::load(load_system("user32.dll")?)?;
        let gdi = GdiApi::load(load_system("gdi32.dll")?)?;
        let opengl = load_system("opengl32.dll")?;
        let gl = GlApi::load(opengl)?;
        let skin = skin::Api::load(|name| proc_addr(opengl, name).map(|f| f as *mut c_void))?;
        Some(Apis { gl, skin, user, gdi })
    })
    .as_ref()
    .ok_or_else(|| Error::NoScreen("cannot load opengl32.dll or Win32 window libraries".into()))
}

/// The context of one window, which is current on its thread
pub(crate) struct Gl {
    api: &'static Apis,
    hwnd: HWND,
    hdc: HDC,
    hglrc: HGLRC,
    skins: Skins,
}

impl Gl {
    /// SAFETY: on the thread of `hwnd`, which is a window of this program that lives longer than what this gives.
    pub unsafe fn open(hwnd: HWND) -> Result<Gl, Error> {
        let api = apis()?;
        let hdc = (api.user.GetDC)(hwnd);
        if hdc.is_null() {
            return Err(Error::NoScreen("cannot acquire device context for OpenGL window".into()));
        }
        // From here on, dropping it gives back what there is.
        let mut this = Gl { api, hwnd, hdc, hglrc: null_mut(), skins: Skins::default() };
        let pfd = PixelFormatDescriptor {
            n_size: size_of::<PixelFormatDescriptor>() as u16,
            n_version: 1,
            dw_flags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
            i_pixel_type: PFD_TYPE_RGBA,
            c_color_bits: 32,
            c_red_bits: 0,
            c_red_shift: 0,
            c_green_bits: 0,
            c_green_shift: 0,
            c_blue_bits: 0,
            c_blue_shift: 0,
            c_alpha_bits: 0,
            c_alpha_shift: 0,
            c_accum_bits: 0,
            c_accum_red_bits: 0,
            c_accum_green_bits: 0,
            c_accum_blue_bits: 0,
            c_accum_alpha_bits: 0,
            c_depth_bits: 24,
            c_stencil_bits: 8,
            c_aux_buffers: 0,
            i_layer_type: PFD_MAIN_PLANE,
            b_reserved: 0,
            dw_layer_mask: 0,
            dw_visible_mask: 0,
            dw_damage_mask: 0,
        };
        let format = (api.gdi.ChoosePixelFormat)(hdc, &pfd);
        if format == 0 || (api.gdi.SetPixelFormat)(hdc, format, &pfd) == 0 {
            return Err(Error::NoScreen(format!("cannot set OpenGL pixel format: Windows error {}", GetLastError())));
        }
        this.hglrc = (api.gl.wglCreateContext)(hdc);
        if this.hglrc.is_null() || (api.gl.wglMakeCurrent)(hdc, this.hglrc) == 0 {
            return Err(Error::NoScreen(format!("cannot create OpenGL context: Windows error {}", GetLastError())));
        }
        (api.gl.glEnable)(GL_DEPTH_TEST);
        (api.gl.glDepthFunc)(GL_LEQUAL);
        Ok(this)
    }

    /// Draws and shows a frame, and gives the error of OpenGL, which is 0 for none. SAFETY: as `open`.
    pub unsafe fn draw(&mut self, frame: &Frame, size: (u32, u32)) -> Result<u32, Error> {
        let err = self.paint(frame, size);
        (self.api.gdi.SwapBuffers)(self.hdc);
        Ok(err)
    }

    /// Draws a frame that is not shown yet. SAFETY: as `open`.
    unsafe fn paint(&mut self, frame: &Frame, (width, height): (u32, u32)) -> u32 {
        let api = self.api;
        (api.gl.glViewport)(0, 0, width as i32, height as i32);
        (api.gl.glClearColor)(frame.clear_color[0], frame.clear_color[1], frame.clear_color[2], 1.0);
        (api.gl.glClear)(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
        (api.gl.glMatrixMode)(GL_PROJECTION);
        (api.gl.glLoadMatrixf)(frame.projection.0.as_ptr());
        (api.gl.glMatrixMode)(GL_MODELVIEW);
        (api.gl.glLoadMatrixf)(frame.view.0.as_ptr());
        draw(api, frame);
        self.skins.draw(&api.skin, &frame.textured);
        if !frame.flat.is_empty() {
            glass(api, frame);
        }
        (api.gl.glFlush)();
        (api.gl.glGetError)()
    }
}

impl Drop for Gl {
    fn drop(&mut self) {
        // SAFETY: on the thread of the window, which made all of this.
        unsafe {
            if !self.hglrc.is_null() {
                (self.api.gl.wglMakeCurrent)(null_mut(), null_mut());
                (self.api.gl.wglDeleteContext)(self.hglrc);
            }
            (self.api.user.ReleaseDC)(self.hwnd, self.hdc);
        }
    }
}

/// The triangles of the scene that have only colors, as one array: two calls for each corner would be most of the time of a big
/// scene. SAFETY: on the thread of the context, with the matrices of the scene loaded.
unsafe fn draw(api: &Apis, frame: &Frame) {
    let floats = |p: *const f32| p.cast::<c_void>();
    (api.gl.glEnableClientState)(GL_VERTEX_ARRAY);
    (api.gl.glEnableClientState)(GL_COLOR_ARRAY);
    let corners = frame.verts.len().min(frame.colors.len());
    if corners > 0 {
        (api.gl.glVertexPointer)(3, GL_FLOAT, 0, floats(frame.verts.as_ptr().cast()));
        (api.gl.glColorPointer)(3, GL_FLOAT, 0, floats(frame.colors.as_ptr().cast()));
        (api.gl.glDrawArrays)(GL_TRIANGLES, 0, corners as i32);
    }
}

/// Text lies on the glass: its places are those of the screen already, and nothing hides it. SAFETY: as `draw`.
unsafe fn glass(api: &Apis, frame: &Frame) {
    type Flat = ([f32; 2], [f32; 3]);
    let floats = |p: *const f32| p.cast::<c_void>();
    let all = frame.flat.as_ptr().cast::<u8>();
    let as_it_is = Mat4::identity();
    (api.gl.glLoadMatrixf)(as_it_is.0.as_ptr());
    (api.gl.glMatrixMode)(GL_PROJECTION);
    (api.gl.glLoadMatrixf)(as_it_is.0.as_ptr());
    let step = size_of_val(&frame.flat[0]) as i32;
    let place = all.add(std::mem::offset_of!(Flat, 0)).cast();
    let color = all.add(std::mem::offset_of!(Flat, 1)).cast();
    (api.gl.glVertexPointer)(2, GL_FLOAT, step, floats(place));
    (api.gl.glColorPointer)(3, GL_FLOAT, step, floats(color));
    (api.gl.glDisable)(GL_DEPTH_TEST);
    (api.gl.glDrawArrays)(GL_TRIANGLES, 0, frame.flat.len() as i32);
    (api.gl.glEnable)(GL_DEPTH_TEST);
}

#[cfg(test)]
mod tests {
    use super::{load_system, proc_addr, Gl};
    use crate::gl::GlWindow;
    use crate::scenes::{self, SIDE};
    use crate::{Error, Key};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};

    /// The same list as for DirectX 12, so that both show the same.
    #[test]
    #[ignore = "reads what is drawn in a window that nobody sees, which a driver need not allow"]
    fn the_scenes_are_seen_with_opengl() {
        type ReadPixels = unsafe extern "system" fn(i32, i32, i32, i32, u32, u32, *mut u8);
        const RGBA: u32 = 0x1908;
        const BYTES: u32 = 0x1401;
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a window and a context of this thread, and a pixel has 4 bytes.
        unsafe {
            let side = SIDE as i32;
            let hwnd = CreateWindowExW(0, class.as_ptr(), null(), WS_POPUP, 0, 0, side, side, null_mut(), null_mut(), null_mut(), null());
            assert!(!hwnd.is_null());
            let mut gl = Gl::open(hwnd).unwrap();
            let read = load_system("opengl32.dll").and_then(|gl| proc_addr(gl, c"glReadPixels")).unwrap();
            let read = std::mem::transmute::<unsafe extern "system" fn() -> isize, ReadPixels>(read);
            let mut window = GlWindow::without_screen("scenes", SIDE, SIDE).unwrap();
            for scene in scenes::all() {
                scene.put(&mut window);
                assert_eq!(gl.paint(&window.frame(), (SIDE, SIDE)), 0, "{}", scene.what);
                let pixel = |(x, y): &(i32, i32)| {
                    let mut rgba = [0u8; 4];
                    // Its rows go up.
                    read(*x, side - 1 - *y, 1, 1, RGBA, BYTES, rgba.as_mut_ptr());
                    u32::from_be_bytes([0, rgba[0], rgba[1], rgba[2]])
                };
                scene.compare(&scene.places.iter().map(pixel).collect::<Vec<_>>()).unwrap();
            }
            drop(gl);
            DestroyWindow(hwnd);
        }
    }

    #[test]
    fn wgl_smoke_test() {
        let mut w = match GlWindow::open("Tanda GL Smoke", 320, 240) {
            Ok(w) => w,
            Err(Error::NoScreen(msg)) => {
                eprintln!("skipping WGL smoke test (headless environment): {msg}");
                return;
            }
            Err(err) => panic!("unexpected OpenGL error: {err}"),
        };
        assert!(w.is_open());
        w.clear(0.1, 0.2, 0.35).unwrap();
        w.camera(0.0, 1.5, 4.0, 0.0, 0.0, 0.0, 60.0).unwrap();
        w.cube(0.0, 0.0, 0.0, 0.4, 0.7, 0.0, 1.0, 0.9, 0.35, 0.2).unwrap();
        assert_eq!(w.show().unwrap(), 0.0, "no time has passed before the first frame");
        assert!(w.show().unwrap() > 0.0);
        assert_eq!(w.last_error(), 0, "glGetError() must be 0");
        let _ = w.key_held(Key::Escape);
        w.close();
        assert!(!w.is_open());
    }
}
