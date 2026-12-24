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

fn painted(canvas: &Canvas) -> usize {
    canvas.pixels().iter().filter(|p| **p != 0).count()
}

#[test]
fn a_pixel_is_painted_when_its_middle_is_inside() {
    assert_eq!(draw(4, 3, |c| c.rect(Rect::new(1.0, 1.0, 2.0, 1.0), W)), "....\n.##.\n....");
    assert_eq!(draw(4, 1, |c| c.rect(Rect::new(0.4, 0.0, 1.0, 1.0), W)), "#...");
    assert_eq!(draw(4, 1, |c| c.rect(Rect::new(0.6, 0.0, 1.0, 1.0), W)), ".#..");
    // Two that touch paint each pixel once, also with half pixels.
    let mut canvas = Canvas::new(7, 1).unwrap();
    let half = Color::rgba(255, 255, 255, 100);
    canvas.rect(Rect::new(0.0, 0.0, 3.3, 1.0), half);
    canvas.rect(Rect::new(3.3, 0.0, 3.7, 1.0), half);
    assert!(canvas.pixels().iter().all(|p| *p == 0x64_6464), "{:x?}", canvas.pixels());
}

#[test]
fn shapes_end_at_the_edges() {
    assert_eq!(draw(3, 3, |c| c.rect(Rect::new(-5.0, -5.0, 7.0, 6.0), W)), "##.\n...\n...");
    assert_eq!(draw(3, 3, |c| c.rect(Rect::new(2.0, 2.0, 50.0, 50.0), W)), "...\n...\n..#");
    assert_eq!(draw(3, 3, |c| c.rect(Rect::new(3.0, 0.0, 5.0, 5.0), W)), "...\n...\n...");
    assert_eq!(draw(3, 3, |c| c.circle(0.0, 0.0, 2.0, W)), "##.\n#..\n...");
    assert_eq!(draw(3, 3, |c| c.line((-10.0, 1.0), (10.0, 1.0), 1.0, W)), "...\n###\n...");
}

#[test]
fn circles_are_round() {
    assert_eq!(draw(6, 6, |c| c.circle(3.0, 3.0, 3.0, W)), ".####.\n######\n######\n######\n######\n.####.");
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
            (0..40).any(|other| canvas.get(if along_x { at } else { other }, if along_x { other } else { at }) == Some(W))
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
    assert_eq!(draw(4, 4, |c| c.polygon(&[(0.0, 0.0), (4.0, 0.0), (0.0, 4.0)], W).unwrap()), "###.\n##..\n#...\n....");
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
        assert_eq!(draw(40, 40, |c| c.polygon(few, W).unwrap()).matches('#').count(), 0);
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

#[test]
fn text_is_drawn() {
    let expected = "\
............
............
............
.###.....#..
#...#.......
#...#...##..
#####....#..
#...#....#..
#...#....#..
#...#....#..
......#..#..
.......##...";
    assert_eq!(draw(12, 12, |c| c.text(0.0, 0.0, 12.0, "Aj", W)), expected);
}

#[test]
fn text_bigger_and_on_several_lines() {
    let mut canvas = Canvas::new(40, 60).unwrap();
    canvas.text(0.0, 0.0, 24.0, "|\n|", W);
    // The third column of five, two pixels wide, seven rows of two pixels, twice
    assert_eq!(painted(&canvas), 2 * 2 * 14);
    assert_eq!(canvas.get(4, 6), Some(W));
    assert_eq!(canvas.get(4, 24 + 6), Some(W));
    assert_eq!(canvas.get(4, 24), Some(Color::BLACK));
    assert_eq!(text_size(24.0, "ab\nabc"), (36.0, 48.0));
    assert_eq!(text_size(12.0, ""), (0.0, 12.0));
    assert_eq!(text_size(12.0, "\ta"), (30.0, 12.0));
    assert_eq!(text_size(f64::NAN, "a"), (0.0, 0.0));
    assert_eq!(text_size(-3.0, "a"), (0.0, 0.0));
}

#[test]
fn letters_of_other_languages() {
    let look = |text: &str| draw(12, 12, |c| c.text(0.0, 0.0, 12.0, text, W));
    let box_ = look("\u{4e2d}");
    assert_eq!(box_.matches('#').count(), 20);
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
    assert_eq!(text_size(12.0, "e\u{301}\u{301}x"), (12.0, 12.0));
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
    let diagonal = "#..\n.#.\n..#";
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
    assert_eq!(painted(&canvas), 5);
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
