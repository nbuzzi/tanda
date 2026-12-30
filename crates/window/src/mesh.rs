//! Shapes that are made once and drawn many times in 3D, with light and fog, pictures for their surfaces, and text as triangles. Only numbers: no `unsafe` code, and
//! nothing of a system, so what a program sees is the same everywhere and is tested without a screen.
use crate::canvas::Image;
use crate::font;
use crate::gl::{validate_triangles, Mat4, Vec3, MAX_TRIANGLES};
use crate::Error;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

/// The longest side of a picture on a shape: what every OpenGL takes, also the one of Windows without a driver for its card.
pub const MAX_TEXTURE_SIDE: u32 = 1024;

/// A picture as it is laid on shapes: without transparency, and its lowest row first, so that places in it go to the right and up.
#[derive(Debug, PartialEq)]
pub struct Texture {
    /// By which the thread of a window knows one that it has seen before
    pub(crate) id: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Three bytes for each pixel
    pub(crate) rgb: Vec<u8>,
}

impl Texture {
    /// The sides of the picture have to be powers of two: OpenGL 1.1 takes no others, and nothing is made bigger or smaller unasked.
    pub fn new(image: &Image) -> Result<Arc<Texture>, Error> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let (width, height) = (image.width(), image.height());
        let fits = |side: u32| side.is_power_of_two() && side <= MAX_TEXTURE_SIDE;
        if !(fits(width) && fits(height)) {
            return Err(Error::Limit(format!(
                "a picture on a shape has sides that are powers of two from 1 to {MAX_TEXTURE_SIDE}, such as 64 or 256, and this one is {width} by {height}"
            )));
        }
        let rows = image.rgba().chunks_exact(width as usize * 4).rev();
        let rgb = rows.flat_map(|row| row.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, _]| [r, g, b])).collect();
        Ok(Arc::new(Texture { id: NEXT.fetch_add(1, Relaxed), width, height, rgb }))
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

/// Triangles with a color at each corner. Their light is worked out from the side that they show: the one where the corners go against
/// the clock.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    pub(crate) points: Vec<[f32; 3]>,
    pub(crate) colors: Vec<[f32; 3]>,
    /// One for each triangle, of length 1, or 0 for one without a surface
    pub(crate) normals: Vec<Vec3>,
    /// The picture on it, and where in it each corner lies
    pub(crate) skin: Option<(Arc<Texture>, Vec<[f32; 2]>)>,
}

impl Mesh {
    pub fn new(points: Vec<[f32; 3]>, colors: Vec<[f32; 3]>) -> Result<Mesh, Error> {
        validate_triangles(&points, &colors)?;
        let corner = |p: &[f32; 3]| Vec3::new(p[0], p[1], p[2]);
        let normals = points
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let (a, b, c) = (corner(&t[0]), corner(&t[1]), corner(&t[2]));
                let across = b.sub(a).cross(c.sub(a));
                let long = across.length();
                // Not `normalize`: a very small triangle has light too.
                if long > 0.0 && long.is_finite() {
                    Vec3::new(across.x / long, across.y / long, across.z / long)
                } else {
                    Vec3::default()
                }
            })
            .collect();
        Ok(Mesh { points, colors, normals, skin: None })
    }

    /// A shape with a picture on it: for each corner a place in the picture, with (0, 0) left and below and (1, 1) right and above.
    /// Outside of that the picture begins again.
    pub fn textured(points: Vec<[f32; 3]>, uvs: Vec<[f32; 2]>, texture: Arc<Texture>) -> Result<Mesh, Error> {
        if points.len() != uvs.len() {
            let (points, uvs) = (points.len(), uvs.len());
            return Err(Error::Limit(format!(
                "triangles with a picture need the same number of points ({points}) and places in the picture ({uvs})"
            )));
        }
        if points.len() > MAX_TRIANGLES * 3 {
            return Err(Error::Limit(format!("at most {MAX_TRIANGLES} triangles in a mesh, not {}", points.len().div_ceil(3))));
        }
        if !uvs.iter().flatten().all(|v| v.is_finite()) {
            return Err(Error::Limit("places in a picture must be finite numbers".into()));
        }
        // White: a color of the mesh is what the picture is multiplied with.
        let white = vec![[1.0; 3]; points.len()];
        let mut mesh = Mesh::new(points, white)?;
        mesh.skin = Some((texture, uvs));
        Ok(mesh)
    }

    pub fn triangles(&self) -> usize {
        self.normals.len()
    }
}

/// The sun of a scene
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Light {
    /// Where it stands, of length 1
    pub to: Vec3,
    /// The part of a color that is seen without it
    pub rest: f32,
}

/// Where things begin to take the color of the background, and where nothing else is left of them
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Fog {
    pub from: f32,
    pub to: f32,
}

/// What a frame knows about how things look
pub(crate) struct Look {
    pub light: Option<Light>,
    pub fog: Option<Fog>,
    pub eye: Vec3,
    pub sky: [f32; 3],
}

impl Look {
    /// Adds the triangles of a mesh, turned by `turn` (without a size or a place), `size` times as big, at `at`.
    pub fn add(&self, mesh: &Mesh, at: Vec3, turn: &Mat4, size: f32, points: &mut Vec<[f32; 3]>, colors: &mut Vec<[f32; 3]>) {
        self.place(mesh, at, turn, size, points, colors, |lit, haze, color| {
            *color = match haze {
                None => lit.map(|c| c.clamp(0.0, 1.0)),
                Some(haze) => std::array::from_fn(|k| (lit[k] + (self.sky[k] - lit[k]) * haze).clamp(0.0, 1.0)),
            };
        });
    }

    /// The same for a mesh with a picture. The card multiplies the picture with a color, so the haze cannot be a part of it: `colors`
    /// gets what is left of the picture, and `haze` what is added to it afterwards. Together they are what `add` does with a color.
    #[allow(clippy::too_many_arguments)]
    pub fn add_textured(
        &self,
        mesh: &Mesh,
        at: Vec3,
        turn: &Mat4,
        size: f32,
        points: &mut Vec<[f32; 3]>,
        colors: &mut Vec<[f32; 3]>,
        haze: &mut Vec<[f32; 3]>,
    ) {
        self.place(mesh, at, turn, size, points, colors, |lit, far, color| {
            let far = far.unwrap_or(0.0);
            *color = lit.map(|c| (c * (1.0 - far)).clamp(0.0, 1.0));
            haze.push(self.sky.map(|c| c * far));
        });
    }

    /// Puts the corners in their places, and calls `paint` for each with its color in this light and how much of the fog hides it.
    #[allow(clippy::too_many_arguments)]
    fn place(
        &self,
        mesh: &Mesh,
        at: Vec3,
        turn: &Mat4,
        size: f32,
        points: &mut Vec<[f32; 3]>,
        colors: &mut Vec<[f32; 3]>,
        mut paint: impl FnMut([f32; 3], Option<f32>, &mut [f32; 3]),
    ) {
        // A turn has no place and no perspective: nine products are all of it.
        let m = &turn.0;
        let turned = |[x, y, z]: [f32; 3]| {
            Vec3::new(m[0] * x + m[4] * y + m[8] * z, m[1] * x + m[5] * y + m[9] * z, m[2] * x + m[6] * y + m[10] * z)
        };
        let first = points.len();
        points.resize(first + mesh.points.len(), [0.0; 3]);
        colors.resize(first + mesh.points.len(), [0.0; 3]);
        let to = points[first..].as_chunks_mut::<3>().0.iter_mut().zip(colors[first..].as_chunks_mut::<3>().0);
        let from = mesh.points.as_chunks::<3>().0.iter().zip(mesh.colors.as_chunks::<3>().0).zip(&mesh.normals);
        for ((to_points, to_colors), ((corners, own), normal)) in to.zip(from) {
            let shine = self
                .light
                .map_or(1.0, |sun| sun.rest + (1.0 - sun.rest) * turned([normal.x, normal.y, normal.z]).dot(sun.to).clamp(0.0, 1.0));
            for i in 0..3 {
                let p = corners[i];
                let p = turned([p[0] * size, p[1] * size, p[2] * size]).add(at);
                to_points[i] = [p.x, p.y, p.z];
                let far = self.fog.map(|fog| ((p.sub(self.eye).length() - fog.from) / (fog.to - fog.from)).clamp(0.0, 1.0));
                paint(own[i].map(|c| c * shine), far, &mut to_colors[i]);
            }
        }
    }
}

/// The corners of the triangles of a text, in pixels, with its left upper corner at `x` and `y`. Each piece of a stroke is a rectangle,
/// and a disc of eight corners stands at each of its ends.
pub(crate) fn letters(x: f64, y: f64, size: f64, text: &str) -> Vec<(f64, f64)> {
    let unit = size / font::HEIGHT;
    // Thinner than a pixel it would fall between two of them.
    let half = unit.max(1.0) / 2.0;
    let mut out = vec![];
    let (mut left, mut top) = (x, y);
    for c in text.chars() {
        if c == '\n' {
            (left, top) = (x, top + size);
            continue;
        }
        for stroke in font::strokes(c) {
            let points: Vec<(f64, f64)> = stroke.iter().map(|p| (left + p.0 * unit, top + p.1 * unit)).collect();
            // A dot is a little bigger than the pen.
            let pen = if points.len() == 1 { half * 1.24 } else { half };
            for (cx, cy) in &points {
                // Half of the root of 2, for the corners between
                let d = pen * 0.707;
                let ring = [(pen, 0.0), (d, d), (0.0, pen), (-d, d), (-pen, 0.0), (-d, -d), (0.0, -pen), (d, -d)];
                for i in 1..7 {
                    out.extend([ring[0], ring[i], ring[i + 1]].map(|(dx, dy)| (cx + dx, cy + dy)));
                }
            }
            for pair in points.windows(2) {
                let [(ax, ay), (bx, by)] = [pair[0], pair[1]];
                let long = ((bx - ax) * (bx - ax) + (by - ay) * (by - ay)).sqrt();
                if long <= 0.0 {
                    continue;
                }
                let (dx, dy) = ((by - ay) / long * pen, (ax - bx) / long * pen);
                let corners = [(ax + dx, ay + dy), (bx + dx, by + dy), (bx - dx, by - dy), (ax - dx, ay - dy)];
                out.extend([0, 1, 2, 0, 2, 3].map(|i| corners[i]));
            }
        }
        left += font::advance(c) * unit;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// Lies on the ground and looks up
    fn floor() -> Mesh {
        Mesh::new(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, -1.0]], vec![[1.0, 0.5, 0.0]; 3]).unwrap()
    }

    fn seen(look: &Look, turn: &Mat4, size: f32) -> (Vec<[f32; 3]>, Vec<[f32; 3]>) {
        let (mut points, mut colors) = (vec![], vec![]);
        look.add(&floor(), Vec3::new(10.0, 0.0, 0.0), turn, size, &mut points, &mut colors);
        (points, colors)
    }

    const PLAIN: Look = Look { light: None, fog: None, eye: Vec3::new(0.0, 0.0, 0.0), sky: [0.0, 0.0, 1.0] };

    #[test]
    fn a_mesh_knows_where_it_looks() {
        assert_eq!(floor().normals, [Vec3::new(0.0, 1.0, 0.0)]);
        let tiny = Mesh::new(vec![[0.0, 0.0, 0.0], [1e-5, 0.0, 0.0], [1e-5, 0.0, -1e-5]], vec![[1.0; 3]; 3]).unwrap();
        assert_eq!(tiny.normals, [Vec3::new(0.0, 1.0, 0.0)]);
        let line = Mesh::new(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]], vec![[1.0; 3]; 3]).unwrap();
        assert_eq!(line.normals, [Vec3::default()]);
        assert!(Mesh::new(vec![[0.0; 3]; 2], vec![[0.0; 3]; 2]).is_err());
        assert!(Mesh::new(vec![[f32::NAN; 3]; 3], vec![[0.0; 3]; 3]).is_err());
        assert!(Mesh::new(vec![[0.0; 3]; 3], vec![[2.0; 3]; 3]).is_err());
    }

    #[test]
    fn it_is_put_somewhere_turned_and_made_bigger() {
        let (points, colors) = seen(&PLAIN, &Mat4::identity(), 2.0);
        assert_eq!(points, [[10.0, 0.0, 0.0], [12.0, 0.0, 0.0], [12.0, 0.0, -2.0]]);
        assert_eq!(colors, [[1.0, 0.5, 0.0]; 3]);
        let (points, _) = seen(&PLAIN, &Mat4::rotate_y(std::f32::consts::FRAC_PI_2), 1.0);
        assert!(near(points[1][0], 10.0) && near(points[1][2], -1.0), "{points:?}");
    }

    #[test]
    fn light_comes_from_the_sun_and_the_rest_stays() {
        let above = Light { to: Vec3::new(0.0, 1.0, 0.0), rest: 0.4 };
        let look = Look { light: Some(above), ..PLAIN };
        assert_eq!(seen(&look, &Mat4::identity(), 1.0).1[0], [1.0, 0.5, 0.0]);
        // Turned over, only the rest is left, and halfway a part of both.
        let c = seen(&look, &Mat4::rotate_x(std::f32::consts::PI), 1.0).1[0];
        assert!(near(c[0], 0.4) && near(c[1], 0.2), "{c:?}");
        let c = seen(&look, &Mat4::rotate_x(std::f32::consts::FRAC_PI_3), 1.0).1[0];
        assert!(near(c[0], 0.7), "{c:?}");
    }

    #[test]
    fn fog_hides_what_is_far() {
        let look = |from: f32, to: f32| Look { fog: Some(Fog { from, to }), ..PLAIN };
        assert_eq!(seen(&look(20.0, 30.0), &Mat4::identity(), 1.0).1[0], [1.0, 0.5, 0.0]);
        assert_eq!(seen(&look(1.0, 9.0), &Mat4::identity(), 1.0).1[0], [0.0, 0.0, 1.0]);
        let c = seen(&look(5.0, 15.0), &Mat4::identity(), 1.0).1[0];
        assert!(near(c[0], 0.5) && near(c[1], 0.25) && near(c[2], 0.5), "{c:?}");
    }

    fn picture(width: u32, height: u32) -> Image {
        Image::from_rgba(width, height, vec![255; (width * height * 4) as usize]).unwrap()
    }

    #[test]
    fn a_picture_for_a_shape_has_sides_that_are_powers_of_two() {
        for (width, height) in [(1, 1), (2, 8), (1024, 1)] {
            assert_eq!(Texture::new(&picture(width, height)).unwrap().size(), (width, height));
        }
        for (width, height) in [(3, 4), (4, 100), (2048, 2)] {
            let wrong = Texture::new(&picture(width, height)).unwrap_err().to_string();
            assert!(wrong.contains("powers of two from 1 to 1024") && wrong.ends_with(&format!("{width} by {height}")), "{wrong}");
        }
        // The lowest row first, and no transparency
        let two = Image::from_rgba(1, 2, vec![1, 2, 3, 0, 4, 5, 6, 0]).unwrap();
        assert_eq!(Texture::new(&two).unwrap().rgb, [4, 5, 6, 1, 2, 3]);
        assert_ne!(Texture::new(&two).unwrap().id, Texture::new(&two).unwrap().id);
    }

    #[test]
    fn a_shape_with_a_picture_has_a_place_in_it_for_each_corner() {
        let texture = Texture::new(&picture(2, 2)).unwrap();
        let points = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, -1.0]];
        let textured = |uvs: Vec<[f32; 2]>| Mesh::textured(points.clone(), uvs, texture.clone());
        assert_eq!(textured(vec![[0.0, 0.0], [5.0, 0.0], [-1.0, 1.0]]).unwrap().triangles(), 1);
        let wrong = textured(vec![]).unwrap_err().to_string();
        assert!(wrong.contains("points (3) and places in the picture (0)"), "{wrong}");
        assert!(textured(vec![[f32::NAN, 0.0]; 3]).is_err());
        assert!(Mesh::textured(vec![[0.0; 3]; 2], vec![[0.0; 2]; 2], texture.clone()).is_err());
    }

    #[test]
    fn fog_and_light_over_a_picture_add_up_to_those_over_a_color() {
        let sun = Light { to: Vec3::new(0.0, 1.0, 0.0), rest: 0.4 };
        let look = Look { light: Some(sun), fog: Some(Fog { from: 5.0, to: 15.0 }), ..PLAIN };
        let turn = Mat4::rotate_x(std::f32::consts::FRAC_PI_3);
        let white = Mesh::new(floor().points, vec![[1.0; 3]; 3]).unwrap();
        let (mut points, mut colors) = (vec![], vec![]);
        look.add(&white, Vec3::new(10.0, 0.0, 0.0), &turn, 1.0, &mut points, &mut colors);
        let (mut same, mut left, mut haze) = (vec![], vec![], vec![]);
        look.add_textured(&white, Vec3::new(10.0, 0.0, 0.0), &turn, 1.0, &mut same, &mut left, &mut haze);
        assert_eq!(same, points);
        for ((color, left), haze) in colors.iter().zip(&left).zip(&haze) {
            // Over a white picture, what is left of it and what is added give the color
            assert!((0..3).all(|k| near(color[k], left[k] + haze[k])), "{color:?} {left:?} {haze:?}");
        }
        assert!(haze[0][2] > 0.0 && haze[0][0] == 0.0, "{haze:?}");
    }

    #[test]
    fn letters_lie_in_their_line() {
        let all = letters(100.0, 50.0, 24.0, "Hg1");
        assert!(!all.is_empty() && all.len().is_multiple_of(3));
        let wide = crate::text_size(24.0, "Hg1").0;
        assert!(all.iter().all(|(x, y)| (99.0..101.0 + wide).contains(x) && (50.0..75.0).contains(y)), "{all:?}");
        assert!(letters(0.0, 0.0, 24.0, " ").is_empty());
        // A second line begins below the first one, again on the left.
        let (first, both) = (letters(0.0, 0.0, 12.0, "l"), letters(0.0, 0.0, 12.0, "l\nl"));
        assert_eq!(both.len(), first.len() * 2);
        assert!(both[first.len()..].iter().zip(&first).all(|(b, a)| (b.0 - a.0).abs() < 1e-9 && (b.1 - a.1 - 12.0).abs() < 1e-9));
    }
}
