//! What is painted, pixel by pixel
use crate::*;

const W: Color = Color::WHITE;

/// The canvas as text: `#` is white, `.` is black, anything else `?`
fn shape(canvas: &Canvas) -> String {
    let row = |row: &[u32]| {
        row.iter()
            .map(|p| match p {
                0 => '.',
                0xFF_FFFF => '#',
                _ => '?',
            })
            .collect::<String>()
    };
    canvas.pixels().chunks(canvas.width() as usize).map(row).collect::<Vec<_>>().join("\n")
}

fn draw(width: u32, height: u32, with: impl Fn(&mut Canvas)) -> String {
    let mut canvas = Canvas::new(width, height).unwrap();
    with(&mut canvas);
    shape(&canvas)
}

/// The brightness of each pixel
fn grays(width: u32, height: u32, with: impl Fn(&mut Canvas)) -> Vec<u32> {
    let mut canvas = Canvas::new(width, height).unwrap();
    with(&mut canvas);
    canvas.pixels().iter().map(|p| p & 255).collect()
}

/// How many pixels are full, where one that is half full counts as a half
fn area(canvas: &Canvas) -> f64 {
    canvas.pixels().iter().map(|p| f64::from(p & 255) / 255.0).sum()
}

fn painted(canvas: &Canvas) -> usize {
    canvas.pixels().iter().filter(|p| **p != 0).count()
}

#[test]
fn a_pixel_on_an_edge_gets_its_part() {
    assert_eq!(draw(4, 3, |c| c.rect(Rect::new(1.0, 1.0, 2.0, 1.0), W)), "....\n.##.\n....");
    assert_eq!(grays(4, 1, |c| c.rect(Rect::new(0.5, 0.0, 2.0, 1.0), W)), [128, 255, 128, 0]);
    assert_eq!(grays(2, 2, |c| c.rect(Rect::new(0.0, 0.0, 1.5, 1.5), W)), [255, 128, 128, 64]);
    // Smaller than a pixel
    assert_eq!(grays(2, 1, |c| c.rect(Rect::new(0.2, 0.0, 0.2, 1.0), W)), [51, 0]);
    // Two that touch at whole numbers paint each pixel once.
    let mut canvas = Canvas::new(7, 1).unwrap();
    let half = Color::rgba(255, 255, 255, 100);
    canvas.rect(Rect::new(0.0, 0.0, 3.0, 1.0), half);
    canvas.rect(Rect::new(3.0, 0.0, 4.0, 1.0), half);
    assert!(canvas.pixels().iter().all(|p| *p == 0x64_6464), "{:x?}", canvas.pixels());
}

#[test]
fn a_shape_covers_its_area_wherever_it_is() {
    for (x, y) in [(20.0, 20.0), (20.25, 20.5), (19.9, 20.7)] {
        let area_of = |with: &dyn Fn(&mut Canvas)| {
            let mut canvas = Canvas::new(40, 40).unwrap();
            with(&mut canvas);
            area(&canvas)
        };
        let near = |is: f64, expected: f64, wrong: f64| assert!((is - expected).abs() < wrong, "{is} and not {expected} at {x} {y}");
        near(area_of(&|c| c.rect(Rect::new(x, y, 10.3, 5.2), W)), 10.3 * 5.2, 0.1);
        near(area_of(&|c| c.polygon(&[(x, y), (x + 12.0, y + 3.0), (x + 5.0, y + 14.0)], W).unwrap()), 76.5, 0.2);
        near(area_of(&|c| c.line((x - 9.0, y - 7.0), (x + 9.0, y + 7.0), 3.0, W)), (520f64.sqrt() + 3.0) * 3.0, 0.3);
        near(area_of(&|c| c.circle(x, y, 10.0, W)), std::f64::consts::PI * 100.0, 1.0);
        let corners = (4.0 - std::f64::consts::PI) * 16.0;
        near(area_of(&|c| c.round_rect(Rect::new(x - 10.0, y - 6.0, 20.0, 12.0), 4.0, W)), 240.0 - corners, 1.0);
    }
}

#[test]
fn corners_are_round() {
    let look = |radius: f64| draw(8, 6, |c| c.round_rect(Rect::new(0.0, 0.0, 8.0, 6.0), radius, W));
    let full = "########\n########\n########\n########\n########\n########";
    assert_eq!(look(0.0), full);
    assert_eq!(look(-1.0), full);
    assert_eq!(look(2.0), "??####??\n?######?\n########\n########\n?######?\n??####??");
    // More than half of the shorter side is half of it.
    assert_eq!(look(3.0), look(99.0));
    assert_eq!(look(f64::INFINITY), look(3.0));
    assert_eq!(look(f64::NAN), draw(8, 6, |_| ()));
    let circle = grays(6, 6, |c| c.circle(3.0, 3.0, 3.0, W));
    assert_eq!(grays(6, 6, |c| c.round_rect(Rect::new(0.0, 0.0, 6.0, 6.0), 3.0, W)), circle, "a circle");
}

/// `sin`, `hypot` and the like may give another last bit on another system, and then a pixel can be another one too.
#[test]
fn the_same_picture_on_every_computer() {
    for (name, code) in [("canvas.rs", include_str!("../canvas.rs")), ("font.rs", include_str!("../font.rs"))] {
        for word in ["sin", "cos", "tan", "atan2", "hypot", "powf", "powi", "exp", "ln", "cbrt", "mul_add", "to_radians"] {
            assert!(!code.contains(&format!(".{word}(")), "{word} in {name}");
        }
    }
    let mut canvas = Canvas::new(200, 120).unwrap();
    canvas.clear(Color::rgb(20, 24, 40));
    for i in 0..12 {
        let at = f64::from(i);
        canvas.circle(17.3 * at, 11.1 + at * 7.7, 3.3 + at, Color::rgba(200, 30, 90, 160));
        canvas.line((at * 13.7, 119.2), (200.0 - at * 9.1, 3.3), 0.7 + at / 3.0, Color::rgba(90, 200, 30, 120));
        canvas.polygon(&[(at * 3.3, 7.7), (190.1, at * 9.9), (77.7, 111.1)], Color::rgba(30, 90, 200, 20)).unwrap();
        canvas.round_rect(Rect::new(at * 15.1, at * 8.3, 31.7, 17.9), at, Color::rgba(250, 250, 0, 60));
        canvas.text(at * 5.3, at * 9.1, 9.0 + at * 2.3, "Ñandú 0123 ¿ß?", Color::WHITE);
    }
    let sum = canvas.pixels().iter().fold(0xcbf2_9ce4_8422_2325u64, |sum, p| (sum ^ u64::from(*p)).wrapping_mul(0x100_0000_01b3));
    assert_eq!(sum, 7412770544588771923, "what is drawn has changed");
}

#[test]
fn shapes_end_at_the_edges() {
    assert_eq!(draw(3, 3, |c| c.rect(Rect::new(-5.0, -5.0, 7.0, 6.0), W)), "##.\n...\n...");
    assert_eq!(draw(3, 3, |c| c.rect(Rect::new(2.0, 2.0, 50.0, 50.0), W)), "...\n...\n..#");
    assert_eq!(draw(3, 3, |c| c.rect(Rect::new(3.0, 0.0, 5.0, 5.0), W)), "...\n...\n...");
    assert_eq!(draw(3, 3, |c| c.circle(0.0, 0.0, 2.0, W)), "#?.\n??.\n...");
    assert_eq!(draw(3, 3, |c| c.line((-10.0, 1.0), (10.0, 1.0), 1.0, W)), "...\n###\n...");
}

#[test]
fn circles_are_round() {
    assert_eq!(draw(6, 6, |c| c.circle(3.0, 3.0, 3.0, W)), ".????.\n?####?\n?####?\n?####?\n?####?\n.????.");
    assert_eq!(draw(3, 3, |c| c.circle(1.5, 1.5, 0.5, W)), "...\n.#.\n...");
}

#[test]
fn lines_have_both_ends_and_no_gaps() {
    assert_eq!(draw(5, 3, |c| c.line((1.0, 1.0), (3.0, 1.0), 1.0, W)), ".....\n.###.\n.....");
    assert_eq!(draw(3, 4, |c| c.line((0.0, 3.0), (0.0, 0.0), 1.0, W)), "#..\n#..\n#..\n#..");
    assert_eq!(draw(3, 3, |c| c.line((1.0, 1.0), (1.0, 1.0), 1.0, W)), "...\n.#.\n...");
    // Thinner than a pixel is a pixel.
    assert_eq!(draw(3, 1, |c| c.line((0.0, 0.0), (2.0, 0.0), 0.0, W)), "###");
    assert_eq!(draw(5, 5, |c| c.line((0.0, 2.0), (4.0, 2.0), 3.0, W)), ".....\n#####\n#####\n#####\n.....");
    for (x, y) in [(39.0, 0.0), (39.0, 7.0), (39.0, 20.0), (39.0, 39.0), (13.0, 39.0), (0.0, 39.0)] {
        let mut canvas = Canvas::new(40, 40).unwrap();
        canvas.line((0.0, 0.0), (x, y), 1.0, W);
        let on = |at: u32, along_x: bool| {
            let get = |other| canvas.get(if along_x { at } else { other }, if along_x { other } else { at }).unwrap().r;
            (0..40).map(|other| u32::from(get(other))).sum::<u32>() > 200
        };
        let length = x.max(y) as u32;
        assert!((0..=length).all(|at| on(at, x >= y)), "a gap in the line to {x}, {y}\n{}", shape(&canvas));
    }
}

#[test]
fn polygons_fill_their_inside() {
    let square = [(1.0, 1.0), (3.0, 1.0), (3.0, 3.0), (1.0, 3.0)];
    assert_eq!(draw(4, 4, |c| c.polygon(&square, W).unwrap()), "....\n.##.\n.##.\n....");
    let turned: Vec<_> = square.into_iter().rev().collect();
    assert_eq!(draw(4, 4, |c| c.polygon(&turned, W).unwrap()), "....\n.##.\n.##.\n....");
    assert_eq!(draw(4, 4, |c| c.polygon(&[(0.0, 0.0), (4.0, 0.0), (0.0, 4.0)], W).unwrap()), "###?\n##?.\n#?..\n?...");
    // Two parts of a row
    let gate = [(0.0, 0.0), (5.0, 0.0), (5.0, 2.0), (3.0, 2.0), (3.0, 1.0), (2.0, 1.0), (2.0, 2.0), (0.0, 2.0)];
    assert_eq!(draw(5, 2, |c| c.polygon(&gate, W).unwrap()), "#####\n##.##");
    // The middle of a star that is drawn with one line is inside.
    let turn = |i: i32| f64::from(i * 2) * std::f64::consts::TAU / 5.0;
    let star: Vec<_> = (0..5).map(turn).map(|a| (20.0 + 20.0 * a.sin(), 20.0 - 20.0 * a.cos())).collect();
    let mut canvas = Canvas::new(40, 40).unwrap();
    canvas.polygon(&star, W).unwrap();
    assert_eq!(canvas.get(20, 20), Some(W));
    for few in [&star[..0], &star[..1], &star[..2]] {
        assert_eq!(draw(40, 40, |c| c.polygon(few, W).unwrap()).matches('.').count(), 1600);
    }
    assert!(matches!(canvas.polygon(&vec![(0.0, 0.0); MAX_CORNERS + 1], W), Err(Error::Limit(_))));
    assert!(canvas.polygon(&vec![(0.0, 0.0); MAX_CORNERS], W).is_ok());
}

#[test]
fn alpha_mixes() {
    let mut canvas = Canvas::new(1, 1).unwrap();
    canvas.clear(Color::rgb(100, 0, 200));
    canvas.rect(Rect::new(0.0, 0.0, 1.0, 1.0), Color::rgba(200, 100, 0, 0));
    assert_eq!(canvas.get(0, 0), Some(Color::rgb(100, 0, 200)));
    canvas.rect(Rect::new(0.0, 0.0, 1.0, 1.0), Color::rgba(200, 100, 0, 51));
    assert_eq!(canvas.get(0, 0), Some(Color::rgb(120, 20, 160)));
    canvas.rect(Rect::new(0.0, 0.0, 1.0, 1.0), Color::rgba(1, 2, 3, 255));
    assert_eq!(canvas.get(0, 0), Some(Color::rgb(1, 2, 3)));
    // 50.6 is 51.
    canvas.clear(Color::BLACK);
    canvas.clear(Color::rgba(100, 100, 100, 129));
    assert_eq!(canvas.get(0, 0), Some(Color::rgb(51, 51, 51)));
    assert_eq!(canvas.get(1, 0), None);
    assert_eq!(canvas.get(0, u32::MAX), None);
}

#[test]
fn colors_from_text() {
    assert_eq!(Color::parse("#f80"), Some(Color::rgb(255, 136, 0)));
    assert_eq!(Color::parse("#FF8001"), Some(Color::rgb(255, 128, 1)));
    assert_eq!(Color::parse("#ff800140"), Some(Color::rgba(255, 128, 1, 64)));
    assert_eq!(Color::parse("orange"), Some(Color::rgb(255, 165, 0)));
    for wrong in ["", "#", "#ff", "#ffff", "#+12", "#fffffff", "#ñññ", "#ññ", "#1234567890", "ff8800", "Orange", " red"] {
        assert_eq!(Color::parse(wrong), None, "{wrong}");
    }
}

#[test]
fn clip_limits_everything() {
    let all = |c: &mut Canvas| {
        c.clear(W);
        c.rect(Rect::new(-9.0, -9.0, 99.0, 99.0), W);
        c.circle(2.0, 2.0, 50.0, W);
        c.round_rect(Rect::new(-9.0, -9.0, 99.0, 99.0), 5.0, W);
        c.line((-9.0, 2.0), (9.0, 2.0), 40.0, W);
        c.polygon(&[(-9.0, -9.0), (99.0, -9.0), (99.0, 99.0), (-9.0, 99.0)], W).unwrap();
        c.image(&Image::from_rgba(4, 4, vec![255; 64]).unwrap(), 0.0, 0.0);
        c.text(0.0, 0.0, 12.0, "###", W);
    };
    let part = |r: Rect| {
        draw(4, 4, |c| {
            c.clip(Some(r));
            all(c)
        })
    };
    assert_eq!(part(Rect::new(1.0, 1.0, 2.0, 1.0)), "....\n.##.\n....\n....");
    assert_eq!(part(Rect::new(3.0, 3.0, 9.0, 9.0)), "....\n....\n....\n...#");
    let nothing = "....\n....\n....\n....";
    for empty in [
        Rect::new(2.0, 2.0, -1.0, 3.0),
        Rect::new(9.0, 9.0, 1.0, 1.0),
        Rect::new(f64::NAN, 0.0, 4.0, 4.0),
        Rect::new(3.0, 3.0, f64::NEG_INFINITY, 1.0),
        Rect::new(0.0, 0.0, 0.0, 4.0),
    ] {
        assert_eq!(part(empty), nothing, "{empty:?}");
    }
    let again = draw(4, 4, |c| {
        c.clip(Some(Rect::new(0.0, 0.0, 0.0, 0.0)));
        c.clip(None);
        c.clear(W);
    });
    assert_eq!(again, "####\n####\n####\n####");
}

fn four() -> Image {
    // Red, green / blue, half white
    Image::from_rgba(2, 2, vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128]).unwrap()
}

#[test]
fn images_with_alpha() {
    let mut canvas = Canvas::new(3, 3).unwrap();
    canvas.image(&four(), 1.0, 1.0);
    assert_eq!(canvas.pixels(), [0, 0, 0, 0, 0xFF0000, 0x00FF00, 0, 0x0000FF, 0x808080]);
    let mut canvas = Canvas::new(2, 2).unwrap();
    canvas.image(&four(), -1.0, -1.0);
    assert_eq!(canvas.pixels(), [0x808080, 0, 0, 0]);
    canvas.image(&four(), 1.0, 1.0);
    assert_eq!(canvas.pixels(), [0x808080, 0, 0, 0xFF0000]);
}

#[test]
fn parts_of_images_bigger_and_mirrored() {
    let mut canvas = Canvas::new(4, 1).unwrap();
    canvas.image_part(&four(), Rect::new(0.0, 0.0, 2.0, 1.0), Rect::new(0.0, 0.0, 4.0, 1.0), false);
    assert_eq!(canvas.pixels(), [0xFF0000, 0xFF0000, 0x00FF00, 0x00FF00]);
    canvas.image_part(&four(), Rect::new(0.0, 0.0, 2.0, 1.0), Rect::new(0.0, 0.0, 2.0, 1.0), true);
    assert_eq!(canvas.pixels()[..2], [0x00FF00, 0xFF0000]);
    // What the part has outside of the image stays as it was.
    let mut canvas = Canvas::new(4, 1).unwrap();
    canvas.image_part(&four(), Rect::new(-1.0, 1.0, 4.0, 1.0), Rect::new(0.0, 0.0, 4.0, 1.0), false);
    assert_eq!(canvas.pixels(), [0, 0x0000FF, 0x808080, 0]);
}

#[test]
fn sizes_that_are_not_possible() {
    assert!(matches!(Image::from_rgba(2, 2, vec![0; 15]), Err(Error::Limit(_))));
    assert!(matches!(Image::from_rgba(0, 2, vec![]), Err(Error::Limit(_))));
    assert!(matches!(Image::from_rgba(u32::MAX, u32::MAX, vec![]), Err(Error::Limit(_))));
    for (width, height) in [(0, 1), (1, 0), (MAX_SIDE + 1, 1), (1, MAX_SIDE + 1), (MAX_SIDE, MAX_SIDE), (u32::MAX, u32::MAX)] {
        assert!(matches!(Canvas::new(width, height), Err(Error::Limit(_))), "{width} {height}");
    }
    assert!(Canvas::new(MAX_SIDE, 1).is_ok());
}

/// How dark each row of a text is
fn rows(size: f64, text: &str) -> Vec<bool> {
    let high = size as u32 + 4;
    grays(200, high, |c| c.text(2.0, 0.0, size, text, W)).chunks(200).map(|row| row.iter().any(|p| *p > 100)).collect()
}

#[test]
fn text_stands_on_whole_pixels() {
    // Capitals are 7 of 12 high, small letters 5, and both end at 10.
    for size in [12.0, 13.0, 16.0, 17.0, 20.0, 24.0, 31.0, 48.0] {
        let end = (size * 10.0 / 12.0 + 0.5) as usize;
        for (text, high) in [("H", 7.0), ("E", 7.0), ("x", 5.0), ("z", 5.0)] {
            let start = end - (size * high / 12.0 + 0.5) as usize;
            let expected: Vec<bool> = (0..size as usize + 4).map(|y| (start..end).contains(&y)).collect();
            assert_eq!(rows(size, text), expected, "{text} {size}");
        }
    }
    // Straight strokes have no gray above and below.
    let e = grays(8, 12, |c| c.text(0.0, 0.0, 12.0, "E", W));
    assert_eq!(e.chunks(8).filter(|row| row.iter().any(|p| *p > 0)).count(), 7);
}

#[test]
fn text_on_several_lines() {
    let one = grays(40, 60, |c| c.text(0.0, 24.0, 24.0, "ab", W));
    assert_eq!(grays(40, 60, |c| c.text(0.0, 0.0, 24.0, "\nab", W)), one);
    // It moves with its place, and the clip does not change it.
    let moved = grays(40, 60, |c| c.text(3.0, 26.0, 24.0, "ab", W));
    assert!((0..34 * 40 - 3).all(|i| one[24 * 40 + i] == moved[26 * 40 + i + 3] || i % 40 > 36));
    let clipped = grays(40, 60, |c| {
        c.clip(Some(Rect::new(0.0, 0.0, 40.0, 36.0)));
        c.text(0.0, 24.0, 24.0, "ab", W);
    });
    assert_eq!(clipped[..36 * 40], one[..36 * 40]);
    assert!(clipped[36 * 40..].iter().all(|p| *p == 0));
    // So big that letters are not kept
    let big = |part: Rect| {
        grays(150, 150, |c| {
            c.clip(Some(part));
            c.text(-40.0, -90.0, 400.0, "ñ", W);
        })
    };
    let (all, part) = (big(Rect::new(0.0, 0.0, 150.0, 150.0)), big(Rect::new(70.0, 0.0, 80.0, 150.0)));
    assert!(all.iter().zip(&part).enumerate().all(|(i, (all, part))| *part == if i % 150 < 70 { 0 } else { *all }));
}

#[test]
fn the_size_of_text() {
    let width = |text: &str| text_size(12.0, text).0;
    assert_eq!(text_size(24.0, "ab\nabc"), (width("abc") * 2.0, 48.0));
    assert_eq!(text_size(12.0, ""), (0.0, 12.0));
    assert_eq!(width("\ta"), 24.0 + width("a"));
    assert_eq!(width("a\tb"), width("\tb"));
    assert_eq!(text_size(f64::NAN, "a"), (0.0, 0.0));
    assert_eq!(text_size(-3.0, "a"), (0.0, 0.0));
    assert!(width("i") < width("n") && width("n") < width("m"));
    // A number that counts does not move.
    assert!((0..10).all(|n| width(&n.to_string()) == width("0")));
    // Nothing is painted right of it, but for the thickness of a stroke.
    for text in ["Wjf", "Ñandú", "0123", "¿Qué?", "|_~"] {
        let wide = (text_size(40.0, text).0 + 40.0 / 12.0) as usize;
        let seen = grays(200, 60, |c| c.text(0.0, 5.0, 40.0, text, W));
        assert!(seen.iter().enumerate().all(|(i, p)| *p == 0 || i % 200 <= wide), "{text}");
    }
}

#[test]
fn every_letter_can_be_seen() {
    let mut known = 0;
    for (c, strokes) in crate::font::known() {
        known += 1;
        assert!(strokes > 0 || c == ' ', "{c} has no strokes");
        if !('\u{300}'..='\u{36f}').contains(&c) {
            let mut canvas = Canvas::new(60, 60).unwrap();
            canvas.text(5.0, 5.0, 48.0, &c.to_string(), W);
            assert_eq!(painted(&canvas) > 5, c != ' ', "{c}");
        }
    }
    assert!(known > 170, "{known}");
    assert!((' '..='~').all(|c| crate::font::known().any(|(k, _)| k == c)), "a sign of the keyboard is missing");
}

#[test]
fn letters_of_other_languages() {
    let look = |text: &str| grays(24, 24, |c| c.text(0.0, 0.0, 24.0, text, W));
    let box_ = look("\u{4e2d}");
    assert_ne!(box_, look(" "));
    assert_eq!(box_, look("\u{1f600}"));
    for c in "áéíóúüñÁÉÍÓÚÜÑ¿¡çÇãõâêôàèìòùäöåßæøłŁœŒ€°«»“”‘’–—…←→↑↓♥ışŞğĞčžűőąę´¨§©²½µșțȘȚ".chars()
    {
        assert_ne!(look(&c.to_string()), box_, "{c} is not there");
    }
    // Each has another look than the letter without its mark.
    for (a, b) in [("á", "a"), ("ñ", "n"), ("Ñ", "N"), ("ç", "c"), ("í", "i"), ("ü", "ú"), ("à", "á"), ("â", "ä"), ("ș", "ş"), ("´", "¨")]
    {
        assert_ne!(look(a), look(b), "{a} {b}");
    }
    assert_eq!(look("e\u{301}"), look("é"), "a letter and its mark in two characters");
    assert_eq!(look("\u{301}a\r\u{0}"), look("a"), "what cannot be seen takes no place");
    assert_eq!(text_size(12.0, "e\u{301}\u{301}x"), text_size(12.0, "ex"));
}

#[test]
fn no_number_is_dangerous() {
    let mut numbers = vec![0.0, -0.0, 0.5, 1.0, -1.0, 7.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, f64::MIN];
    numbers.extend([f64::MIN_POSITIVE, 5e-324, 1e9, -1e9, 1e15, -1e18, 1e300, -1e300, 2147483647.5, -2147483648.5, 4294967296.0]);
    let image = four();
    let mut canvas = Canvas::new(8, 8).unwrap();
    let color = Color::rgba(200, 100, 50, 128);
    // Numbers that are easy to repeat and mixed well enough
    let mut seed = 1u64;
    let mut any = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        numbers[(seed >> 33) as usize % numbers.len()]
    };
    for round in 0..60_000 {
        let n: [f64; 8] = std::array::from_fn(|_| any());
        let (one, two) = (Rect::new(n[0], n[1], n[2], n[3]), Rect::new(n[4], n[5], n[6], n[7]));
        if round % 3 == 0 {
            canvas.clip(Some(two));
        } else {
            canvas.clip(None);
        }
        canvas.rect(one, color);
        canvas.circle(n[0], n[1], n[2], color);
        canvas.round_rect(one, n[4], color);
        canvas.line((n[0], n[1]), (n[2], n[3]), n[4], color);
        canvas.polygon(&[(n[0], n[1]), (n[2], n[3]), (n[4], n[5]), (n[6], n[7])], color).unwrap();
        canvas.image(&image, n[0], n[1]);
        canvas.image_part(&image, one, two, round % 2 == 0);
        canvas.text(n[0], n[1], n[2], "añ\n\t|", color);
        text_size(n[0], "añ\n\t|");
    }
}

#[test]
fn far_away_is_still_right() {
    // The line goes through the canvas, though both ends are far outside.
    let diagonal = draw(3, 3, |c| c.line((-1.0, -1.0), (3.0, 3.0), 1.0, W));
    assert_eq!(diagonal, "??.\n???\n.??");
    for far in [1e6, 1e9, 1e12, 1e14] {
        assert_eq!(draw(3, 3, |c| c.line((-far, -far), (far, far), 1.0, W)), diagonal, "{far}");
    }
    assert_eq!(draw(3, 3, |c| c.rect(Rect::new(-1e300, 1.0, f64::MAX, 1.0), W)), "...\n###\n...");
    assert_eq!(draw(3, 3, |c| c.circle(1.0, 1.0, 1e200, W)), "###\n###\n###");
    // An endless text costs only what is seen, and its many lines are not drawn.
    let long = "|".repeat(1_000_000) + &"\n|".repeat(1_000_000);
    let mut canvas = Canvas::new(8, 8).unwrap();
    canvas.text(0.0, 0.0, 12.0, &long, W);
    canvas.text(0.0, 0.0, 1e-9, &long, W);
    canvas.text(0.0, 0.0, 1e300, &long, W);
    assert_eq!(shape(&canvas).lines().next(), Some("........"));
}

#[test]
fn an_image_in_its_own_size_is_the_same_as_a_part_with_all_of_it() {
    let rgba: Vec<u8> = (0..7 * 5 * 4).map(|i| (i * 37 % 256) as u8).collect();
    let image = Image::from_rgba(7, 5, rgba).unwrap();
    for (x, y) in
        [(0.0, 0.0), (3.25, 2.75), (-2.25, -1.75), (8.0, 9.0), (-7.0, 0.0), (1e300, 0.0), (f64::NAN, 0.0), (0.0, f64::NEG_INFINITY)]
    {
        for clip in [None, Some(Rect::new(2.0, 1.0, 5.0, 6.0))] {
            let mut two = [Canvas::new(11, 10).unwrap(), Canvas::new(11, 10).unwrap()];
            two.iter_mut().for_each(|c| {
                c.clear(Color::rgb(9, 99, 199));
                c.clip(clip);
            });
            two[0].image(&image, x, y);
            two[1].image_part(&image, Rect::new(0.0, 0.0, 7.0, 5.0), Rect::new(x, y, 7.0, 5.0), false);
            assert_eq!(two[0], two[1], "{x} {y} {clip:?}");
        }
    }
}

/// Two pixels beside each other on white and gray, and below them black and white: `#`, `?`, nothing, `#`
fn corners_picture() -> Image {
    Image::from_rgba(2, 2, vec![255, 255, 255, 255, 128, 128, 128, 255, 0, 0, 0, 0, 255, 255, 255, 255]).unwrap()
}

#[test]
fn a_part_of_a_picture_turns_around_its_middle() {
    use std::f64::consts::{FRAC_PI_2, PI, TAU};
    let image = corners_picture();
    let all = Rect::new(0.0, 0.0, 2.0, 2.0);
    let turned = |angle: f64, flip: bool| draw(2, 2, |c| c.image_turned(&image, all, all, flip, angle));
    assert_eq!(turned(0.0, false), "#?\n.#");
    // Clockwise, and quarters keep every pixel
    assert_eq!(turned(FRAC_PI_2, false), ".#\n#?");
    assert_eq!(turned(PI, false), "#.\n?#");
    assert_eq!(turned(-FRAC_PI_2, false), "?#\n#.");
    assert_eq!(turned(3.0 * FRAC_PI_2, false), "?#\n#.");
    assert_eq!(turned(TAU, false), "#?\n.#");
    // Mirrored it is `?#` over `#.`, and that turned a quarter is the picture again.
    assert_eq!(turned(FRAC_PI_2, true), "#?\n.#", "mirrored first and turned then");
    for never in [f64::NAN, f64::INFINITY] {
        assert_eq!(turned(never, false), "..\n..");
    }
}

#[test]
fn a_turned_picture_covers_what_it_should() {
    let white = Image::from_rgba(1, 1, vec![255; 4]).unwrap();
    let one = Rect::new(0.0, 0.0, 1.0, 1.0);
    // A bar that lies flat stands after a quarter of a turn, around the same middle.
    let bar = |angle: f64| draw(5, 5, |c| c.image_turned(&white, one, Rect::new(0.0, 2.0, 5.0, 1.0), false, angle));
    assert_eq!(bar(std::f64::consts::FRAC_PI_2), "..#..\n..#..\n..#..\n..#..\n..#..");
    // An eighth: the diagonal from the left upper corner, as clockwise on a screen is
    assert_eq!(bar(std::f64::consts::FRAC_PI_4), ".....\n.#...\n..#..\n...#.\n.....");
    // A square that stands on its corner: its area stays, however far outside of the canvas parts of it are.
    let mut canvas = Canvas::new(100, 100).unwrap();
    canvas.image_turned(&white, one, Rect::new(30.0, 30.0, 40.0, 40.0), false, 0.7);
    assert!((area(&canvas) - 1600.0).abs() < 20.0, "{}", area(&canvas));
    canvas.clear(Color::BLACK);
    canvas.image_turned(&white, one, Rect::new(-1e12, -1e12, 2e12, 2e12), false, 0.7);
    assert_eq!(painted(&canvas), 10_000);
}

#[test]
fn a_camera_moves_and_zooms_what_is_drawn() {
    let seen = |with: &dyn Fn(&mut Canvas)| {
        draw(6, 4, |c| {
            c.camera(10.0, 20.0, 2.0);
            with(c);
        })
    };
    let block = "......\n..##..\n..##..\n......";
    assert_eq!(seen(&|c| c.rect(Rect::new(11.0, 20.5, 1.0, 1.0), W)), block);
    assert_eq!(seen(&|c| c.round_rect(Rect::new(11.0, 20.5, 1.0, 1.0), 0.0, W)), block);
    let square = [(11.0, 20.5), (12.0, 20.5), (12.0, 21.5), (11.0, 21.5)];
    assert_eq!(seen(&|c| c.polygon(&square, W).unwrap()), block);
    // A line of one step is two pixels thick, over the same pixels as its two ends.
    assert_eq!(seen(&|c| c.line((10.0, 20.0), (12.0, 20.0), 1.0, W)), "######\n######\n......\n......");
    let white = Image::from_rgba(1, 1, vec![255; 4]).unwrap();
    let one = Rect::new(0.0, 0.0, 1.0, 1.0);
    assert_eq!(seen(&|c| c.image(&white, 11.0, 20.5)), block);
    assert_eq!(seen(&|c| c.image_part(&white, one, Rect::new(11.0, 20.5, 1.0, 1.0), false)), block);
    assert_eq!(seen(&|c| c.image_turned(&white, one, Rect::new(11.0, 20.5, 1.0, 1.0), false, std::f64::consts::PI)), block);
}

#[test]
fn what_a_camera_shows_is_what_would_be_drawn_there() {
    let scene = |c: &mut Canvas, x: f64, y: f64, zoom: f64| {
        let at = |v: f64, from: f64| (v - from) * zoom;
        c.circle(at(20.0, x), at(15.0, y), 6.0 * zoom, W);
        c.text(at(8.0, x), at(22.0, y), 12.0 * zoom, "Ab", W);
    };
    let mut by_hand = Canvas::new(80, 80).unwrap();
    scene(&mut by_hand, 4.0, 2.0, 1.5);
    let mut by_camera = Canvas::new(80, 80).unwrap();
    by_camera.camera(4.0, 2.0, 1.5);
    scene(&mut by_camera, 0.0, 0.0, 1.0);
    assert_eq!(by_camera, by_hand);
    // It ends, `clear` and `clip` are places of the canvas, and what is no camera changes nothing.
    by_camera.camera(0.0, 0.0, 1.0);
    for wrong in [(f64::NAN, 0.0, 1.0), (0.0, 0.0, 0.0), (0.0, 0.0, -1.0), (0.0, f64::INFINITY, 1.0)] {
        by_camera.camera(wrong.0, wrong.1, wrong.2);
    }
    by_camera.clear(Color::BLACK);
    by_camera.rect(Rect::new(0.0, 0.0, 2.0, 1.0), W);
    assert_eq!(painted(&by_camera), 2);
    by_camera.camera(100.0, 100.0, 3.0);
    by_camera.clear(W);
    assert_eq!(painted(&by_camera), 6400);
}

#[test]
fn a_mirrored_part_does_not_show_its_neighbour_in_the_sheet() {
    // A sheet of two pictures side by side: the part is the left one, all white, and the right one is gray.
    let sheet = Image::from_rgba(2, 1, vec![255, 255, 255, 255, 128, 128, 128, 255]).unwrap();
    let part = Rect::new(0.0, 0.0, 1.0, 1.0);
    // The middle of the first pixel lies on the left edge of the place.
    let place = Rect::new(0.5, 0.0, 2.0, 1.0);
    assert_eq!(draw(3, 1, |c| c.image_part(&sheet, part, place, true)), "##.");
    // A whole turn leaves it as it is, and takes the other way through the code.
    assert_eq!(draw(3, 1, |c| c.image_turned(&sheet, part, place, true, std::f64::consts::TAU)), "##.");
}
