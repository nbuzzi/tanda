//! A picture in a window of another size
use crate::fit::{place, scale, Place};
use crate::window::{at_scale, Pace};
use crate::{Options, MAX_SIDE};
use std::time::{Duration, Instant};

#[test]
fn as_big_as_possible_and_in_the_middle() {
    assert_eq!(place((320, 200), (320, 200)), Place { x: 0, y: 0, width: 320, height: 200 });
    assert_eq!(place((320, 200), (640, 480)), Place { x: 0, y: 40, width: 640, height: 400 });
    assert_eq!(place((320, 200), (1000, 200)), Place { x: 340, y: 0, width: 320, height: 200 });
    assert_eq!(place((300, 10), (3, 30)), Place { x: 0, y: 14, width: 3, height: 1 });
    assert_eq!(place((5, 5), (0, 9)).width, 0);
    // Never bigger than the window, whatever is rounded
    for (w, h) in (1..40).flat_map(|w| (1..40).map(move |h| (w, h))) {
        let p = place((7, 5), (w, h));
        assert!(p.width >= 1 && p.height >= 1 && p.x + p.width <= w && p.y + p.height <= h, "{w} {h} {p:?}");
        assert!(p.width == w || p.height == h, "{w} {h} {p:?}");
    }
    place((MAX_SIDE, 1), (1, MAX_SIDE));
}

fn scaled(picture: &[u32], size: (u32, u32), window: (u32, u32)) -> Vec<u32> {
    // What was in it before does not matter.
    let mut out = vec![7; 3];
    scale(picture, size, window, &mut out);
    assert_eq!(out.len(), window.0 as usize * window.1 as usize);
    out
}

#[test]
fn pixels_get_bigger() {
    let picture = [1, 2, 3, 4];
    assert_eq!(scaled(&picture, (2, 2), (2, 2)), picture);
    assert_eq!(scaled(&picture, (2, 2), (4, 4)), [1, 1, 2, 2, 1, 1, 2, 2, 3, 3, 4, 4, 3, 3, 4, 4]);
    // Black beside it
    assert_eq!(scaled(&picture, (2, 2), (4, 2)), [0, 1, 2, 0, 0, 3, 4, 0]);
    assert_eq!(scaled(&picture, (2, 2), (2, 4)), [0, 0, 1, 2, 3, 4, 0, 0]);
    // One and a half: the pixel in the middle is half of each.
    let cross = scaled(&[0xFF_0000, 0, 0, 0xFF_0000], (2, 2), (3, 3));
    assert_eq!(cross, [0xFF_0000, 0x7F_0000, 0, 0x7F_0000, 0x7F_0000, 0x7F_0000, 0, 0x7F_0000, 0xFF_0000]);
    // Each row that is mixed takes the one below it, and not one from before.
    let rows = scaled(&[0, 0, 0x10, 0x10, 0x20, 0x20, 0x80, 0x80], (2, 4), (3, 6));
    assert_eq!(rows.iter().step_by(3).copied().collect::<Vec<_>>(), [0, 0x08, 0x10, 0x20, 0x50, 0x80]);
}

#[test]
fn one_color_stays_that_color_at_every_size() {
    for (w, h) in (1..30).flat_map(|w| (1..30).map(move |h| (w, h))) {
        let out = scaled(&[0xFF_80FF; 35], (7, 5), (w, h));
        let p = place((7, 5), (w, h));
        let inside = out.iter().filter(|c| **c != 0).count();
        assert_eq!(inside, p.width as usize * p.height as usize);
        assert!(out.iter().all(|c| matches!(*c, 0 | 0xFF_80FF | 0xFE_7FFE | 0xFE_80FE | 0xFF_7FFF)), "{w} {h} {out:x?}");
    }
}

#[test]
fn a_new_window_has_the_density_and_the_room_of_the_screen() {
    let room = (1920, 1040);
    assert_eq!(at_scale(&Options::new("", 640, 480), 1.0, room), (640, 480));
    assert_eq!(at_scale(&Options::new("", 640, 480), 1.5, room), (960, 720));
    assert_eq!(at_scale(&Options::new("", 1280, 720), 2.0, room), (1849, 1040));
    assert_eq!(at_scale(&Options::new("", 10, 10), 1.0, (0, 0)), (1, 1));
    assert_eq!(at_scale(&Options::new("", 1, 1), 0.01, room), (1, 1));
}

#[test]
fn frames_keep_their_distance() {
    let start = Instant::now();
    let ms = Duration::from_millis;
    let mut pace = Pace::new(100);
    assert_eq!(pace.wait(start), ms(0));
    assert_eq!(pace.wait(start + ms(3)), ms(7));
    // A little late: the next one is still at its place.
    assert_eq!(pace.wait(start + ms(24)), ms(0));
    assert_eq!(pace.wait(start + ms(25)), ms(5));
    // Much too late: it goes on from there, and does not hurry.
    assert_eq!(pace.wait(start + ms(500)), ms(0));
    assert_eq!(pace.wait(start + ms(501)), ms(9));
    // No rate is too long or too short.
    let mut slow = Pace::new(0);
    slow.wait(start);
    assert_eq!(slow.wait(start), Duration::from_secs(1));
    let mut fast = Pace::new(u32::MAX);
    fast.wait(start);
    assert_eq!(fast.wait(start), ms(1));
}
