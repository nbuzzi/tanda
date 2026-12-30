//! Triangles with pictures, in OpenGL 1.1. The same code for WGL and GLX, which only differ in how the functions are found: what the
//! tests of one system see is what the other one draws. All calls happen on the thread that owns the context.
use crate::gl::Batch;
use crate::mesh::Texture;
use std::ffi::{c_void, CStr};
use std::sync::{Arc, Weak};

const GL_TRIANGLES: u32 = 0x0004;
const GL_LESS: u32 = 0x0201;
const GL_LEQUAL: u32 = 0x0203;
const GL_ONE: u32 = 1;
const GL_BLEND: u32 = 0x0BE2;
const GL_UNPACK_ALIGNMENT: u32 = 0x0CF5;
const GL_TEXTURE_2D: u32 = 0x0DE1;
const GL_UNSIGNED_BYTE: u32 = 0x1401;
const GL_FLOAT: u32 = 0x1406;
const GL_RGB: u32 = 0x1907;
const GL_NEAREST: i32 = 0x2600;
const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
const GL_POLYGON_OFFSET_FILL: u32 = 0x8037;
const GL_RGB8: i32 = 0x8051;
const GL_TEXTURE_COORD_ARRAY: u32 = 0x8078;

macro_rules! functions {
    ($($name:ident($($arg:ty),*);)*) => {
        /// `system` is the convention of C on every system that opens a window here, except Windows of 32 bits, where it is that of
        /// its OpenGL.
        #[allow(non_snake_case)]
        pub(crate) struct Api { $($name: unsafe extern "system" fn($($arg),*)),* }

        impl Api {
            /// `find` gives the address of a function of the library of OpenGL.
            pub fn load(find: impl Fn(&CStr) -> Option<*mut c_void>) -> Option<Api> {
                Some(Api { $($name: {
                    let name = CStr::from_bytes_with_nul(concat!(stringify!($name), "\0").as_bytes()).ok()?;
                    // SAFETY: the signatures are those of OpenGL 1.1.
                    unsafe { std::mem::transmute::<*mut c_void, unsafe extern "system" fn($($arg),*)>(find(name)?) }
                }),* })
            }
        }
    };
}

functions! {
    glEnable(u32);
    glDisable(u32);
    glDepthFunc(u32);
    glBlendFunc(u32, u32);
    glPolygonOffset(f32, f32);
    glPixelStorei(u32, i32);
    glGenTextures(i32, *mut u32);
    glDeleteTextures(i32, *const u32);
    glBindTexture(u32, u32);
    glTexParameteri(u32, u32, i32);
    glTexImage2D(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    glEnableClientState(u32);
    glDisableClientState(u32);
    glVertexPointer(i32, u32, i32, *const c_void);
    glColorPointer(i32, u32, i32, *const c_void);
    glTexCoordPointer(i32, u32, i32, *const c_void);
    glDrawArrays(u32, i32, i32);
}

/// The pictures that the card of one window has. They go with its context.
#[derive(Default)]
pub(crate) struct Skins(Vec<(u64, u32, Weak<Texture>)>);

impl Skins {
    /// The number of this picture in the context, which gets it when it is new.
    /// SAFETY: on the thread of the context.
    unsafe fn bind(&mut self, api: &Api, texture: &Arc<Texture>) {
        if let Some((_, name, _)) = self.0.iter().find(|(id, ..)| *id == texture.id) {
            (api.glBindTexture)(GL_TEXTURE_2D, *name);
            return;
        }
        let mut name = 0;
        (api.glGenTextures)(1, &mut name);
        (api.glBindTexture)(GL_TEXTURE_2D, name);
        // Without smoothing, as pictures are scaled elsewhere in Tanda. The first is also what makes a texture without smaller copies complete.
        (api.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
        (api.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
        // Rows of 3 bytes for each pixel follow each other without filling.
        (api.glPixelStorei)(GL_UNPACK_ALIGNMENT, 1);
        let (wide, high) = (texture.width as i32, texture.height as i32);
        (api.glTexImage2D)(GL_TEXTURE_2D, 0, GL_RGB8, wide, high, 0, GL_RGB, GL_UNSIGNED_BYTE, texture.rgb.as_ptr().cast());
        self.0.push((texture.id, name, Arc::downgrade(texture)));
    }

    /// Draws the triangles with pictures into the scene, with its matrices loaded, the depth test on and the arrays of places and colors
    /// enabled. It leaves all as it found it. SAFETY: on the thread of the context.
    pub unsafe fn draw(&mut self, api: &Api, batches: &[Batch]) {
        // The pictures that the program has no more
        self.0.retain(|(_, name, texture)| {
            let kept = texture.strong_count() > 0;
            if !kept {
                (api.glDeleteTextures)(1, name);
            }
            kept
        });
        if batches.is_empty() {
            return;
        }
        let count = |batch: &Batch| batch.verts.len().min(batch.colors.len()).min(batch.uvs.len()).min(batch.haze.len()) as i32;
        (api.glEnable)(GL_TEXTURE_2D);
        (api.glEnableClientState)(GL_TEXTURE_COORD_ARRAY);
        for batch in batches {
            self.bind(api, &batch.texture);
            (api.glVertexPointer)(3, GL_FLOAT, 0, batch.verts.as_ptr().cast());
            (api.glColorPointer)(3, GL_FLOAT, 0, batch.colors.as_ptr().cast());
            (api.glTexCoordPointer)(2, GL_FLOAT, 0, batch.uvs.as_ptr().cast());
            (api.glDrawArrays)(GL_TRIANGLES, 0, count(batch));
        }
        (api.glDisableClientState)(GL_TEXTURE_COORD_ARRAY);
        (api.glDisable)(GL_TEXTURE_2D);
        // The fog: its color is added to what is seen. The triangles are drawn again, a little closer, so that only the one in front
        // gets it, and only once where two lie on each other.
        if batches.iter().any(|batch| batch.hazy) {
            (api.glEnable)(GL_BLEND);
            (api.glBlendFunc)(GL_ONE, GL_ONE);
            (api.glEnable)(GL_POLYGON_OFFSET_FILL);
            (api.glPolygonOffset)(0.0, -2.0);
            (api.glDepthFunc)(GL_LESS);
            for batch in batches.iter().filter(|batch| batch.hazy) {
                (api.glVertexPointer)(3, GL_FLOAT, 0, batch.verts.as_ptr().cast());
                (api.glColorPointer)(3, GL_FLOAT, 0, batch.haze.as_ptr().cast());
                (api.glDrawArrays)(GL_TRIANGLES, 0, count(batch));
            }
            (api.glDepthFunc)(GL_LEQUAL);
            (api.glDisable)(GL_POLYGON_OFFSET_FILL);
            (api.glDisable)(GL_BLEND);
        }
    }
}
