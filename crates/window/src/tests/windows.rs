//! A window that nobody sees gets events, and is asked what a program would ask.
use crate::input::push;
use crate::*;

fn window(width: u32, height: u32) -> (Window, Remote) {
    Window::without_screen(Options { rate: 1000, ..Options::new("Test", width, height) }).unwrap()
}

fn after(window: &mut Window, remote: &Remote, events: &[Event]) {
    events.iter().for_each(|e| remote.send(*e));
    window.pump().unwrap();
}

#[test]
fn keys_are_held_until_they_go_up() {
    let (mut w, r) = window(10, 10);
    after(&mut w, &r, &[Event::KeyDown(Key::Left)]);
    let state = |w: &Window, k| (w.input().held(k), w.input().pressed(k), w.input().released(k));
    assert_eq!(state(&w, Key::Left), (true, true, false));
    assert_eq!(state(&w, Key::Right), (false, false, false));
    // Repeating is not a new press.
    after(&mut w, &r, &[Event::KeyDown(Key::Left), Event::KeyDown(Key::Left)]);
    assert_eq!(state(&w, Key::Left), (true, false, false));
    after(&mut w, &r, &[Event::KeyUp(Key::Left)]);
    assert_eq!(state(&w, Key::Left), (false, false, true));
    after(&mut w, &r, &[Event::KeyUp(Key::Left)]);
    assert_eq!(state(&w, Key::Left), (false, false, false));
    // Shorter than a frame is still seen.
    after(&mut w, &r, &[Event::KeyDown(Key::Space), Event::KeyUp(Key::Space)]);
    assert_eq!(state(&w, Key::Space), (false, true, true));
}

#[test]
fn without_the_focus_nothing_is_held() {
    let (mut w, r) = window(10, 10);
    assert!(w.is_focused());
    after(&mut w, &r, &[Event::KeyDown(Key::A), Event::ButtonDown(Button::Left)]);
    after(&mut w, &r, &[Event::Focused(false)]);
    assert!(!w.is_focused());
    assert!(!w.input().held(Key::A) && w.input().released(Key::A));
    assert!(!w.input().button_held(Button::Left) && w.input().button_released(Button::Left));
    after(&mut w, &r, &[Event::Focused(true)]);
    assert!(w.is_focused() && !w.input().held(Key::A) && !w.input().pressed(Key::A));
}

#[test]
fn text_is_what_was_typed_in_this_frame() {
    let (mut w, r) = window(10, 10);
    after(&mut w, &r, &"añ\u{8}\r\n\t中😀\u{7f}\u{85}".chars().map(Event::Typed).collect::<Vec<_>>());
    assert_eq!(w.input().text(), "añ中😀");
    after(&mut w, &r, &[]);
    assert_eq!(w.input().text(), "");
    // Somebody holds a key while the program does not look.
    after(&mut w, &r, &vec![Event::Typed('ñ'); 9000]);
    assert_eq!(w.input().text().len(), 4096);
}

#[test]
fn the_mouse_is_in_pixels_of_the_canvas() {
    let (mut w, r) = window(100, 50);
    after(&mut w, &r, &[Event::MouseMoved { x: 10.0, y: 20.0 }]);
    assert_eq!(w.input().mouse(), (10.0, 20.0));
    // Twice as big, and 100 pixels of black above and below
    after(&mut w, &r, &[Event::Resized { width: 200, height: 300 }]);
    assert_eq!(w.input().mouse(), (5.0, -40.0));
    after(&mut w, &r, &[Event::MouseMoved { x: 200.0, y: 200.0 }, Event::ButtonDown(Button::Right), Event::Wheel { x: 0.0, y: 1.0 }]);
    assert_eq!(w.input().mouse(), (100.0, 50.0));
    assert!(w.input().button_pressed(Button::Right) && !w.input().button_pressed(Button::Left));
    after(&mut w, &r, &[Event::Wheel { x: 1.0, y: -1.0 }, Event::Wheel { x: 0.0, y: -0.5 }, Event::Wheel { x: f64::NAN, y: 0.0 }]);
    assert_eq!(w.input().wheel(), (1.0, -1.5));
    after(&mut w, &r, &[Event::MouseMoved { x: f64::NAN, y: 1.0 }]);
    assert_eq!((w.input().mouse(), w.input().wheel()), ((100.0, 50.0), (0.0, 0.0)));
}

#[test]
fn a_fixed_canvas_is_shown_as_big_as_the_window() {
    let (mut w, r) = window(2, 1);
    w.canvas().rect(Rect::new(0.0, 0.0, 1.0, 1.0), Color::WHITE);
    assert_eq!(w.show().unwrap(), 0.0);
    assert_eq!(r.shown(), Some((vec![0xFF_FFFF, 0], 2, 1)));
    after(&mut w, &r, &[Event::Resized { width: 4, height: 2 }]);
    assert_eq!((w.canvas().width(), w.canvas().height()), (2, 1));
    assert!(w.show().unwrap() > 0.0);
    assert_eq!(r.shown(), Some((vec![0xFF_FFFF, 0xFF_FFFF, 0, 0, 0xFF_FFFF, 0xFF_FFFF, 0, 0], 4, 2)));
    // A window without an inside shows nothing, and is no error.
    after(&mut w, &r, &[Event::Resized { width: 0, height: 0 }]);
    w.show().unwrap();
    assert_eq!(r.frames(), 2);
}

#[test]
fn a_canvas_can_follow_the_window() {
    let options = Options { size: Size::Follow, rate: 1000, ..Options::new("", 4, 4) };
    let (mut w, r) = Window::without_screen(options).unwrap();
    let size = |w: &mut Window| (w.canvas().width(), w.canvas().height());
    after(&mut w, &r, &[Event::Scaled(1.5), Event::Resized { width: 6, height: 3 }]);
    assert_eq!((size(&mut w), w.scale()), ((6, 3), 1.5));
    after(&mut w, &r, &[Event::Resized { width: 0, height: 0 }, Event::Scaled(f64::NAN), Event::Scaled(-1.0)]);
    assert_eq!((size(&mut w), w.scale()), ((6, 3), 1.5));
    after(&mut w, &r, &[Event::Resized { width: u32::MAX, height: u32::MAX }]);
    let (width, height) = size(&mut w);
    assert!(width == MAX_SIDE && u64::from(width) * u64::from(height) <= MAX_PIXELS);
}

#[test]
fn closing() {
    let (mut w, r) = window(4, 4);
    after(&mut w, &r, &[Event::KeyDown(Key::A)]);
    after(&mut w, &r, &[Event::Closed]);
    assert!(!w.is_open() && !w.is_focused() && !w.input().held(Key::A));
    // What comes later in the turn of the loop is no error.
    w.canvas().clear(Color::WHITE);
    w.show().unwrap();
    w.set_title("x").unwrap();
    assert_eq!(r.frames(), 0);

    let (mut w, r) = window(4, 4);
    assert_eq!(w.handle(), None, "nobody sees this one");
    w.set_title("Señal").unwrap();
    assert_eq!(r.title().as_deref(), Some("Señal"));
    w.close();
    w.close();
    assert!(!w.is_open());
    w.set_title("y").unwrap();
    w.show().unwrap();
    assert_eq!((r.title().as_deref(), r.frames()), (Some("Señal"), 0));
}

#[test]
fn a_wrong_size_is_an_error_before_anything_opens() {
    for (width, height) in [(0, 10), (10, 0), (u32::MAX, 10)] {
        assert!(matches!(Window::open(Options::new("", width, height)), Err(Error::Limit(_))));
    }
}

#[test]
fn too_many_events_lose_only_what_is_old() {
    let mut events = vec![];
    push(&mut events, Event::Closed);
    push(&mut events, Event::KeyDown(Key::A));
    push(&mut events, Event::Resized { width: 9, height: 8 });
    for _ in 0..30_000 {
        push(&mut events, Event::Typed('a'));
    }
    assert!(events.len() <= 10_000);
    let (mut w, r) = window(4, 4);
    events.iter().for_each(|e| r.send(*e));
    w.pump().unwrap();
    assert!(!w.is_open() && !w.input().held(Key::A));
    // Movement and size take one place.
    let mut events = vec![];
    (0..50_000).for_each(|i| push(&mut events, Event::MouseMoved { x: f64::from(i), y: 0.0 }));
    assert_eq!(events, [Event::MouseMoved { x: 49_999.0, y: 0.0 }]);
}

#[test]
fn every_key_has_one_name_and_one_place() {
    for (i, key) in Key::ALL.iter().enumerate() {
        assert_eq!(*key as usize, i);
        assert_eq!(Key::named(key.name()), Some(&[*key][..]), "{key:?}");
        assert_eq!((0..512).filter(|c| Key::from_linux(*c) == Some(*key)).count(), 1, "{key:?}");
        assert_eq!((0..512).filter(|c| Key::from_windows(*c) == Some(*key)).count(), 1, "{key:?}");
    }
    assert!(Key::ALL.len() <= 128);
    assert_eq!(Key::named("shift"), Some(&[Key::ShiftLeft, Key::ShiftRight][..]));
    assert_eq!(Key::named("Left"), None);
    // The main block has the same numbers in both systems.
    assert!((1..=83).filter(|c| ![69, 70].contains(c)).all(|c| Key::from_linux(c) == Key::from_windows(c)));
}

#[test]
fn a_window_may_go_to_another_thread() {
    fn may<T: Send>() {}
    may::<Window>();
}
