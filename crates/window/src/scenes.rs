//! Pictures that every renderer of 3D has to draw, for the tests: what is in the frame, and what is seen at some places of it. The places
//! lie inside of shapes, because each card may decide about edges by itself.
use crate::{Color, GlWindow, Image, Mesh, Texture};

/// The sides of the window
pub(crate) const SIDE: u32 = 64;

const RED: u32 = 0xFF0000;
const GREEN: u32 = 0x00FF00;
const BLUE: u32 = 0x0000FF;
const WHITE: u32 = 0xFFFFFF;

pub(crate) struct Scene {
    pub what: &'static str,
    pub draw: Box<dyn Fn(&mut GlWindow)>,
    /// To the right and down
    pub places: Vec<(i32, i32)>,
    /// As 0xRRGGBB
    pub wanted: Vec<u32>,
}

impl Scene {
    fn new(what: &'static str, places: &[(i32, i32)], wanted: &[u32], draw: impl Fn(&mut GlWindow) + 'static) -> Scene {
        assert_eq!(places.len(), wanted.len());
        Scene { what, draw: Box::new(draw), places: places.to_vec(), wanted: wanted.to_vec() }
    }

    /// Puts the scene into a frame that was just begun, in front of blue. At a distance of 1 with 90 degrees, a square from -1 to 1 fills
    /// the window.
    pub fn put(&self, window: &mut GlWindow) {
        window.clear(0.0, 0.0, 1.0).unwrap();
        window.camera(0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 90.0).unwrap();
        // Light and fog stay until they are changed, and these do nothing.
        window.light(0.0, 0.0, 1.0, 1.0).unwrap();
        window.fog(999.0, 1000.0).unwrap();
        (self.draw)(window);
    }

    /// Nothing, or what is wrong with what is seen
    pub fn compare(&self, seen: &[u32]) -> Result<(), String> {
        if seen.len() == self.wanted.len() && seen.iter().zip(&self.wanted).all(|(a, b)| like(*a, *b)) {
            return Ok(());
        }
        Err(format!("{}: seen {seen:06x?}, wanted {:06x?}", self.what, self.wanted))
    }
}

/// Whether two colors differ by no more than what a card may round away
fn like(a: u32, b: u32) -> bool {
    [16, 8, 0].iter().all(|at| (a >> at & 255).abs_diff(b >> at & 255) <= 3)
}

/// Two triangles for four corners
fn both<T: Copy>(corners: [T; 4]) -> Vec<T> {
    [0, 1, 2, 0, 2, 3].map(|i| corners[i]).to_vec()
}

/// A square that fills the window from corner to corner, with these places in a picture
pub(crate) fn square(image: &Image, to: f32) -> Mesh {
    let points = both([[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]]);
    Mesh::textured(points, both([[0.0, 0.0], [to, 0.0], [to, to], [0.0, to]]), Texture::new(image).unwrap()).unwrap()
}

/// Red and green above, blue and white below
pub(crate) fn four_colors() -> Image {
    let rgba = [RED, GREEN, BLUE, WHITE].iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8, 255]).collect();
    Image::from_rgba(2, 2, rgba).unwrap()
}

fn draw(window: &mut GlWindow, mesh: &Mesh, z: f32, size: f32) {
    window.draw(mesh, 0.0, 0.0, z, 0.0, 0.0, 0.0, size).unwrap();
}

/// An upright rectangle of colored triangles, whose left and right sides are at two depths
fn wall(window: &mut GlWindow, (left, right): (f32, f32), (below, above): (f32, f32), z: (f32, f32), colors: [[f32; 3]; 2]) {
    let corners = [[left, below, z.0], [right, below, z.1], [right, above, z.1], [left, above, z.0]];
    window.triangles(&both(corners), &both([colors[0], colors[1], colors[1], colors[0]])).unwrap();
}

pub(crate) fn all() -> Vec<Scene> {
    let quarters = [(16, 16), (48, 16), (16, 48), (48, 48)];
    let once = || square(&four_colors(), 1.0);
    let white = Image::from_rgba(1, 1, vec![255; 4]).unwrap();
    let (red, green, black) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3]);
    // The corners of the square are the root of 3 away, so half of this fog is over them: half of the picture and half of the blue behind.
    let far = 2.0 * 3f32.sqrt();
    let foggy = [0x800080, 0x008080, 0x0000FF, 0x8080FF];
    let half = Mesh::new(both([[-1.0, -1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 1.0, 0.0]]), vec![red; 6]).unwrap();
    let letters = crate::mesh::letters(0.0, 0.0, 60.0, "I");
    let middle = |of: fn(&(f64, f64)) -> f64| (letters.iter().map(of).sum::<f64>() / letters.len() as f64) as i32;
    let on_letter = (middle(|c| c.0), middle(|c| c.1));

    let mesh = once();
    let mut scenes = vec![Scene::new("nothing", &quarters, &[BLUE; 4], |_| {})];
    let mut scene = |what, places: &[(i32, i32)], wanted: &[u32], draw: Box<dyn Fn(&mut GlWindow)>| {
        scenes.push(Scene::new(what, places, wanted, draw));
    };
    scene("as the picture is", &quarters, &[RED, GREEN, BLUE, WHITE], Box::new(move |w| draw(w, &mesh, 0.0, 1.0)));
    // From 0 to 2, the picture is there twice in each direction.
    let mesh = square(&four_colors(), 2.0);
    let eighths = [(8, 8), (24, 8), (40, 8), (8, 24), (56, 56)];
    scene("again", &eighths, &[RED, GREEN, RED, BLUE, WHITE], Box::new(move |w| draw(w, &mesh, 0.0, 1.0)));
    let mesh = once();
    scene(
        "with the light from the side",
        &quarters,
        &[0x800000, 0x008000, 0x000080, 0x808080],
        Box::new(move |w| {
            w.light(1.0, 0.0, 0.0, 0.5).unwrap();
            draw(w, &mesh, 0.0, 1.0);
        }),
    );
    let mesh = once();
    scene(
        "in the fog",
        &quarters,
        &foggy,
        Box::new(move |w| {
            w.fog(0.0, far).unwrap();
            draw(w, &mesh, 0.0, 1.0);
        }),
    );
    let mesh = once();
    scene(
        "twice at the same place, and the fog only once",
        &quarters,
        &foggy,
        Box::new(move |w| {
            w.fog(0.0, far).unwrap();
            draw(w, &mesh, 0.0, 1.0);
            draw(w, &mesh, 0.0, 1.0);
        }),
    );
    // The left half is a red shape in front, the right half the picture: what is hidden gets no fog on what hides it.
    let mesh = once();
    scene(
        "behind a colored shape",
        &[(24, 24), (48, 16)],
        &[RED, GREEN],
        Box::new(move |w| {
            w.fog(0.0, 1000.0).unwrap();
            draw(w, &mesh, 0.0, 1.0);
            w.fog(999.0, 1000.0).unwrap();
            draw(w, &half, 0.5, 0.5);
            w.fog(0.0, 1000.0).unwrap();
        }),
    );
    // Text is in front, in its own color, also of what is drawn after it.
    let (mesh, plain) = (once(), square(&white, 1.0));
    scene(
        "under a text",
        &[(48, 48), on_letter],
        &[WHITE, GREEN],
        Box::new(move |w| {
            draw(w, &mesh, 0.0, 1.0);
            w.text(0.0, 0.0, 60.0, "I", Color::parse("#00ff00").unwrap()).unwrap();
            draw(w, &plain, -1.0, 0.1);
        }),
    );
    // Whatever the order, the nearest is seen: green on the left before the red behind it, and white on the upper right after it.
    scene(
        "in front of and behind each other",
        &quarters,
        &[GREEN, WHITE, GREEN, RED],
        Box::new(move |w| {
            wall(w, (-0.5, 0.0), (-0.5, 0.5), (0.5, 0.5), [green; 2]);
            wall(w, (-2.0, 2.0), (-2.0, 2.0), (-1.0, -1.0), [red; 2]);
            wall(w, (0.0, 0.8), (0.0, 0.8), (0.2, 0.2), [[1.0; 3]; 2]);
        }),
    );
    // The green wall is nearer than the red one on its left side and farther on its right side. They meet at two thirds of the window.
    scene(
        "through each other",
        &[(8, 32), (38, 32), (47, 32), (60, 32)],
        &[GREEN, GREEN, RED, RED],
        Box::new(move |w| {
            wall(w, (-0.5, 2.0), (-2.0, 2.0), (0.5, -1.0), [green; 2]);
            wall(w, (-1.0, 1.0), (-1.0, 1.0), (0.0, 0.0), [red; 2]);
        }),
    );
    // The camera sees from a distance of 0.1 on. With depth from -1 to 1 taken for depth from 0 to 1, that would be 0.2.
    scene(
        "close to the eye",
        &[(16, 32), (48, 32)],
        &[GREEN, BLUE],
        Box::new(move |w| {
            wall(w, (-0.15, 0.0), (-0.15, 0.15), (0.85, 0.85), [green; 2]);
            wall(w, (0.0, 0.05), (-0.05, 0.05), (0.95, 0.95), [red; 2]);
        }),
    );
    // The middle of a pixel is half a pixel from its side: 16.5 of 64 from the left, a quarter of the green is there.
    scene(
        "from one color to another",
        &[(16, 10), (48, 50)],
        &[0xBD4200, 0x3EC100],
        Box::new(move |w| wall(w, (-1.0, 1.0), (-1.0, 1.0), (0.0, 0.0), [red, green])),
    );
    scene("in black", &quarters, &[0; 4], Box::new(move |w| wall(w, (-1.0, 1.0), (-1.0, 1.0), (0.0, 0.0), [black; 2])));
    scenes
}
