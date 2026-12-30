//! Windows, all of them without a screen.
use super::*;
use crate::window::{Pane, MAX_WINDOWS};
use tanda_core::window::{BUTTONS, COLORS, KEYS};
use tanda_window::{Button, Color, Event, Key, Remote};

/// As in `tanda test`
fn held(change: impl FnOnce(&mut Options)) -> Project {
    Project::with(&[], |o| {
        (o.hold, o.window) = (true, true);
        change(o);
    })
}
fn call(p: &Project, name: &str, args: &[Value]) -> Result<Value, Error> {
    p.host.call(name, args, &[])
}
#[track_caller]
fn ok(p: &Project, name: &str, args: &[Value]) -> Value {
    call(p, name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
}
#[track_caller]
fn fails(p: &Project, wants: &str, name: &str, args: &[Value]) {
    let e = call(p, name, args).err().unwrap_or_else(|| panic!("{name} should fail"));
    assert!(e.to_string().contains(wants) && !e.msg.contains('\n'), "{name}: {e}");
}
fn s(text: &str) -> Value {
    Value::str(text)
}
fn f(x: f64) -> Value {
    Value::Float(x)
}
fn size(width: i64, height: i64) -> [Value; 3] {
    [s("Test"), Value::Int(width), Value::Int(height)]
}
fn window(p: &Project, width: i64, height: i64) -> (Value, Remote) {
    let w = ok(p, "window", &size(width, height));
    let remote = p.host.windows.get::<Pane>(&w).unwrap().unwrap().remote.clone().unwrap();
    (w, remote)
}
/// Calls a method of this window.
#[track_caller]
fn of(p: &Project, w: &Value, name: &str, args: &[Value]) -> Value {
    ok(p, &format!("window.{name}"), &[std::slice::from_ref(w), args].concat())
}
fn one(value: &Value) -> &[Value] {
    std::slice::from_ref(value)
}

#[test]
fn draws_and_shows() {
    let p = held(|_| {});
    let (w, r) = window(&p, 8, 4);
    let shown = |args: &[(&str, &[Value])]| {
        of(&p, &w, "clear", &[s("black")]);
        args.iter().for_each(|(name, args)| assert_eq!(of(&p, &w, name, args), Value::Unit));
        of(&p, &w, "show", &[]);
        let (pixels, width, height) = r.shown().unwrap();
        assert_eq!((width, height), (8, 4));
        pixels
    };
    let count = |pixels: &[u32], color: u32| pixels.iter().filter(|p| **p == color).count();
    let pixels = shown(&[("rect", &[f(1.0), f(2.0), f(3.0), f(1.0), s("#ff8800")])]);
    assert_eq!((pixels[2 * 8 + 1], pixels[2 * 8 + 3], count(&pixels, 0xFF8800)), (0xFF8800, 0xFF8800, 3));
    let pixels = shown(&[("round_rect", &[f(0.0), f(0.0), f(8.0), f(4.0), f(2.0), s("white")])]);
    assert_eq!((count(&pixels, 0xFFFFFF), count(&pixels, 0)), (20, 0), "each corner has three gray pixels");
    let pixels = shown(&[("circle", &[f(4.0), f(2.0), f(2.0), s("white")])]);
    assert_eq!((pixels[8 + 3], count(&pixels, 0xFFFFFF)), (0xFFFFFF, 4));
    let pixels = shown(&[("line", &[f(0.0), f(0.0), f(8.0), f(0.0), f(1.0), s("red")])]);
    assert_eq!((pixels[7], count(&pixels, 0xFF0000)), (0xFF0000, 8));
    let corner = |x: f64, y: f64| Value::Tuple(Arc::new(vec![f(x), f(y)]));
    let square = Value::list(vec![corner(0.0, 0.0), corner(2.0, 0.0), corner(2.0, 2.0), corner(0.0, 2.0)]);
    let pixels = shown(&[("polygon", &[square, s("blue")])]);
    assert_eq!((pixels[9], count(&pixels, 0x0000FF)), (0x0000FF, 4));
    let pixels = shown(&[("text", &[f(0.0), f(-4.0), f(12.0), s("H"), s("white")])]);
    assert!(count(&pixels, 0xFFFFFF) > 2);
    let image = ok(&p, "image", &[Value::Int(1), Value::Int(2), Value::Bytes(Arc::new(vec![1, 2, 3, 255, 9, 9, 9, 0]))]);
    let pixels = shown(&[("image", &[image.clone(), f(7.0), f(1.0)])]);
    assert_eq!((pixels[8 + 7], count(&pixels, 0)), (0x010203, 31));
    ok(&p, "open.close", one(&image));
    fails(&p, "R010 this Image is closed", "window.image", &[w.clone(), image, f(0.0), f(0.0)]);
    // Places that are no numbers draw nothing.
    let pixels = shown(&[("rect", &[f(f64::NAN), f(0.0), f(f64::INFINITY), f(1.0), s("red")])]);
    assert_eq!(count(&pixels, 0), 32);
    assert_eq!(r.frames(), 8);
}

#[test]
fn tells_what_the_user_did() {
    let p = held(|_| {});
    let (w, r) = window(&p, 100, 50);
    let is = |name: &str, what: &str| of(&p, &w, name, &[s(what)]) == Value::Bool(true);
    let show = || of(&p, &w, "show", &[]);
    assert_eq!((show(), show()), (f(0.0), f(1.0 / 60.0)), "time is the same in every test");
    for event in [
        Event::KeyDown(Key::Left),
        Event::KeyDown(Key::ShiftRight),
        Event::KeyDown(Key::A),
        Event::KeyUp(Key::A),
        Event::Typed('ñ'),
        Event::ButtonDown(Button::Right),
        Event::Wheel { x: 0.0, y: 2.0 },
        Event::Resized { width: 300, height: 100 },
        Event::MouseMoved { x: 150.0, y: 50.0 },
    ] {
        r.send(event);
    }
    assert!(!is("pressed", "left"), "only with the next frame");
    show();
    assert!(is("held", "left") && is("pressed", "left") && is("held", "shift") && is("pressed", "a") && !is("held", "a"));
    assert!(!is("held", "left_shift") && !is("held", "right"));
    assert!(is("clicked", "right") && is("dragging", "right") && !is("clicked", "left"));
    assert_eq!((of(&p, &w, "typed", &[]), of(&p, &w, "wheel", &[])), (s("ñ"), f(2.0)));
    // The canvas is in the middle, twice as big.
    assert_eq!(of(&p, &w, "mouse", &[]), Value::Tuple(Arc::new(vec![f(50.0), f(25.0)])));
    show();
    assert!(is("held", "left") && !is("pressed", "left") && !is("clicked", "right") && is("dragging", "right"));
    assert_eq!((of(&p, &w, "typed", &[]), of(&p, &w, "wheel", &[])), (s(""), f(0.0)));
}

#[test]
fn where_the_canvas_stands() {
    let p = held(|_| {});
    let (w, r) = window(&p, 100, 50);
    let view = || {
        of(&p, &w, "show", &[]);
        of(&p, &w, "view", &[])
    };
    let is = |left: f64, top: f64, scale: f64| Value::Tuple(Arc::new(vec![f(left), f(top), f(scale)]));
    assert_eq!(view(), is(0.0, 0.0, 1.0));
    r.send(Event::Resized { width: 300, height: 100 });
    assert_eq!(view(), is(50.0, 0.0, 2.0));
    r.send(Event::Resized { width: 50, height: 125 });
    assert_eq!(view(), is(0.0, 50.0, 0.5));
    // Made so small that nothing is seen
    r.send(Event::Resized { width: 0, height: 0 });
    assert_eq!(view(), is(0.0, 0.0, 0.0));
}

#[test]
fn how_wide_a_text_is() {
    let p = held(|_| {});
    let (w, _) = window(&p, 1, 1);
    let width = |size: f64, text: &str| match of(&p, &w, "text_width", &[f(size), s(text)]) {
        Value::Float(x) => x,
        other => panic!("{other:?}"),
    };
    assert_eq!(width(24.0, "Año"), tanda_window::text_size(24.0, "Año").0);
    assert!(width(24.0, "Año") > 24.0 && width(24.0, "ii") < width(24.0, "mm"));
    assert_eq!(width(24.0, "a\nabc"), width(24.0, "abc"), "the widest line");
    assert_eq!((width(24.0, ""), width(-1.0, "a"), width(f64::NAN, "a")), (0.0, 0.0, 0.0));
}

#[test]
fn the_words_are_those_of_the_crate() {
    let p = held(|_| {});
    let (w, _) = window(&p, 1, 1);
    for key in Key::ALL {
        assert!(KEYS.contains(&key.name()), "{key:?}");
    }
    let more = KEYS.iter().filter(|name| Key::named(name).unwrap().len() == 2).count();
    assert_eq!(KEYS.len(), Key::ALL.len() + more);
    assert!(COLORS.iter().all(|name| Color::parse(name).is_some()));
    for button in BUTTONS {
        of(&p, &w, "clicked", &[s(button)]);
    }
    fails(&p, "R004 there is no key \"Left\", did you mean \"left\"?", "window.held", &[w.clone(), s("Left")]);
    fails(&p, "R004 there is no button \"up\"", "window.clicked", &[w.clone(), s("up")]);
    fails(&p, "R004 there is no color \"#12\": write \"#ff8800\"", "window.clear", &[w, s("#12")]);
}

#[test]
fn the_user_closes_it_and_the_program_too() {
    let p = held(|o| o.seconds = None);
    let (w, r) = window(&p, 4, 4);
    let open = |w: &Value| of(&p, w, "is_open", &[]) == Value::Bool(true);
    assert!(open(&w));
    r.send(Event::Closed);
    assert!(open(&w), "until the next frame");
    of(&p, &w, "show", &[]);
    assert!(!open(&w));
    // There is time for a goodbye, and then a program that does not look is told.
    of(&p, &w, "clear", &[s("red")]);
    for _ in 0..600 {
        of(&p, &w, "show", &[]);
    }
    fails(&p, "R010 the user has closed this window", "window.show", one(&w));
    ok(&p, "open.close", one(&w));
    ok(&p, "open.close", one(&w));
    assert!(!open(&w), "no error");
    fails(&p, "R010 this Window is closed", "window.show", one(&w));
    fails(&p, "R010 this Window is closed", "window.held", &[w, s("a")]);
    assert!(p.host.windows.is_empty());
}

#[test]
fn sizes_have_limits() {
    let p = held(|_| {});
    fails(&p, "R001 the width is a number of pixels from 1 to 16384, and not 0", "window", &size(0, 5));
    fails(&p, "R001 the height is a number of pixels from 1 to 16384, and not -1", "window", &size(5, -1));
    fails(&p, "R001 the height", "window", &size(1, i64::MAX));
    fails(&p, "R001 a picture of 16384 by 16384 is too big", "window", &size(16384, 16384));
    let image = |width: i64, bytes: usize| [Value::Int(width), Value::Int(1), Value::Bytes(Arc::new(vec![0; bytes]))];
    fails(&p, "R004 an image of 2 by 1 has 8 bytes, 4 for each pixel, and here are 7", "image", &image(2, 7));
    fails(&p, "R001 the width", "image", &image(-2, 8));
    let (w, _) = window(&p, 1, 1);
    let corner = Value::Tuple(Arc::new(vec![f(0.0), f(0.0)]));
    let many = Value::list(vec![corner; 4097]);
    fails(&p, "R009 a polygon has at most 4096 corners, and this one has 4097", "window.polygon", &[w, many, s("red")]);
    // Three of 36 million pixels fit, and closing one gives its room back.
    let all: Vec<Value> = (0..3).map(|_| window(&p, 6000, 6000).0).collect();
    fails(&p, "R009 windows and images that are open have more than 128000000 pixels", "window", &size(6000, 6000));
    ok(&p, "open.close", &all[..1]);
    window(&p, 6000, 6000);
}

#[test]
fn there_are_not_many_windows() {
    let p = held(|_| {});
    let all: Vec<Value> = (0..MAX_WINDOWS).map(|_| window(&p, 1, 1).0).collect();
    fails(&p, "R009 more than 16 things are open", "window", &size(1, 1));
    ok(&p, "open.close", &all[..1]);
    window(&p, 1, 1);
}

#[test]
fn only_for_who_is_allowed() {
    let allowed = "R011 cannot open a window: the user has not allowed it; the option --allow-window allows it";
    let p = Project::new(&[]);
    fails(&p, allowed, "window", &size(1, 1));
    let e = p.host.declare(&[need(Effect::Window, &[])]).unwrap_err();
    assert_eq!(e.to_string(), "R011 needs window is more than what the user allowed; the option --allow-window allows it");
    let p = Project::with(&[], |o| (o.window, o.plan) = (true, true));
    fails(&p, "R011 cannot open a window: this is only a plan", "window", &size(1, 1));
    p.host.declare(&[need(Effect::Exec, &[])]).unwrap();
    fails(&p, "R011 a window is not declared: the program has to begin with needs window", "window", &size(1, 1));
    let p = held(|_| {});
    window(&p, 1, 1);
    p.host.declare(&[]).unwrap();
    fails(&p, "R011 a window is not declared", "window", &size(1, 1));
    // A test has no screen, and is refused all the same, at the use. The host remembers it, whatever a `try` does.
    let p = held(|o| (o.window, o.late) = (false, true));
    p.host.declare(&[]).unwrap();
    fails(&p, allowed, "window", &size(1, 1));
    assert_eq!(p.host.refused(), None, "it was not declared");
    p.host.declare(&[need(Effect::Window, &[])]).unwrap();
    assert_eq!(p.host.refused(), None, "to declare is not to use");
    fails(&p, allowed, "window", &size(1, 1));
    assert!(p.host.refused().is_some_and(|e| e.to_string() == allowed));
}

#[test]
fn the_handle_is_for_libraries() {
    let p = held(|_| {});
    let (w, _) = window(&p, 1, 1);
    assert_eq!(of(&p, &w, "handle", &[]), Value::Ptr(0), "there is none without a screen");
    p.host.declare(&[need(Effect::Window, &[])]).unwrap();
    fails(&p, "R011 the handle of a window is for a library", "window.handle", one(&w));
    let p = held(|o| o.lib = Allow::Nothing);
    let (w, _) = window(&p, 1, 1);
    fails(&p, "R011 cannot give the handle of a window", "window.handle", one(&w));
    let p = held(|o| (o.lib, o.late) = (Allow::Nothing, true));
    p.host.declare(&[need(Effect::Window, &[]), need(Effect::Lib, &[])]).unwrap();
    let (w, _) = window(&p, 1, 1);
    fails(&p, "R011 cannot give the handle of a window", "window.handle", one(&w));
    assert_eq!(p.host.refused(), None, "a program with needs lib starts without the option too");
    p.host.declare(&[need(Effect::Window, &[]), need(Effect::Lib, &["m"])]).unwrap();
    fails(&p, "R011 cannot give the handle of a window", "window.handle", one(&w));
    assert!(p.host.refused().is_some_and(|e| e.msg.contains("the handle of a window")));
}

#[test]
fn the_end_of_the_time_says_what_a_game_needs() {
    let p = held(|o| o.seconds = Some(1));
    let (w, _) = window(&p, 1, 1);
    let e = loop {
        if let Err(e) = call(&p, "window.show", one(&w)) {
            break e;
        }
    };
    let text =
        "R009 the program took more than 1 s: a program with a window needs as long as its user, and the option --seconds 0 is no limit";
    assert_eq!(e.to_string(), text);
    assert_eq!(p.host.going().unwrap_err(), e, "also between two frames");
    let p = held(|o| o.seconds = None);
    window(&p, 1, 1);
    assert_eq!(p.host.going(), Ok(()));
}

/// Notes whether the window was still there when this was closed.
struct Before(Arc<Pane>, Arc<Mutex<Option<bool>>>);
impl Thing for Before {
    fn close(&self) {
        *lock(&self.1) = Some(self.0.is_open());
    }
}

#[test]
fn windows_go_last() {
    for end in ["commit", "take_back", "stop"] {
        let p = held(|o| o.seconds = None);
        let (w, _) = window(&p, 1, 1);
        let pane = p.host.windows.get::<Pane>(&w).unwrap().unwrap();
        let there = Arc::new(Mutex::new(None));
        p.host.keep("Tcp", Before(pane, there.clone())).unwrap();
        match end {
            "commit" => drop(p.host.commit().unwrap()),
            "take_back" => p.host.take_back().unwrap(),
            _ => p.host.stop().unwrap(),
        }
        assert_eq!(*lock(&there), Some(true), "{end}");
        assert!(p.host.windows.is_empty() && of(&p, &w, "is_open", &[]) == Value::Bool(false), "{end}");
        if end == "stop" {
            fails(&p, "R009 stopped", "window", &size(1, 1));
        }
    }
}

/// A window is locked while `show` waits, so to close it can take a frame, and for each of the 16 windows that is at most 0.3 s together.
/// The end of a session on Windows gives a stop 3 s, and these are a part of them.
#[test]
fn a_stop_ends_a_loop_that_shows() {
    let p = held(|o| o.seconds = None);
    let (w, r) = window(&p, 1, 1);
    std::thread::scope(|scope| {
        let (p, w) = (&p, &w);
        let run = scope.spawn(move || loop {
            if let Err(e) = call(p, "window.show", one(w)) {
                return e;
            }
        });
        while r.frames() < 3 {
            std::thread::yield_now();
        }
        p.host.stop().unwrap();
        let e = run.join().unwrap().to_string();
        assert!(e == "R009 stopped" || e == "R010 this Window is closed", "{e}");
    });
}

#[test]
fn gl_window_builtins_headless() {
    let denied = Project::new(&[]);
    fails(
        &denied,
        "R011 cannot open a 3D window: the user has not allowed it",
        "gl_open",
        &[Value::str("g"), Value::Int(320), Value::Int(240)],
    );

    let p = held(|o| o.seconds = None);
    let w = ok(&p, "gl_open", &[Value::str("g"), Value::Int(320), Value::Int(240)]);
    assert_eq!(ok(&p, "gl_is_open", one(&w)), Value::Bool(true));
    ok(&p, "gl_clear", &[w.clone(), f(0.1), f(0.2), f(0.3)]);
    ok(&p, "gl_camera", &[w.clone(), f(0.0), f(1.5), f(4.0), f(0.0), f(0.0), f(0.0), f(60.0)]);
    ok(&p, "gl_cube", &[w.clone(), f(0.0), f(0.0), f(0.0), f(0.1), f(0.2), f(0.0), f(1.0), f(0.8), f(0.3), f(0.2)]);
    let v = Value::list(vec![
        Value::Tuple(Arc::new(vec![f(0.0), f(0.0), f(0.0)])),
        Value::Tuple(Arc::new(vec![f(1.0), f(0.0), f(0.0)])),
        Value::Tuple(Arc::new(vec![f(0.0), f(1.0), f(0.0)])),
    ]);
    let c = Value::list(vec![
        Value::Tuple(Arc::new(vec![f(1.0), f(0.0), f(0.0)])),
        Value::Tuple(Arc::new(vec![f(0.0), f(1.0), f(0.0)])),
        Value::Tuple(Arc::new(vec![f(0.0), f(0.0), f(1.0)])),
    ]);
    ok(&p, "gl_triangles", &[w.clone(), v, c]);
    assert_eq!(ok(&p, "gl_key_held", &[w.clone(), Value::str("left")]), Value::Bool(false));
    fails(&p, "R004 there is no key", "gl_key_held", &[w.clone(), Value::str("nope_key")]);
    fails(&p, "R001", "gl_clear", &[w.clone(), f(2.0), f(0.0), f(0.0)]);
    assert_eq!(ok(&p, "gl_show", one(&w)), Value::Float(0.0));
    ok(&p, "gl_close", one(&w));
    assert_eq!(ok(&p, "gl_is_open", one(&w)), Value::Bool(false));
    fails(&p, "R010 this GlWindow is closed", "gl_show", one(&w));
}

#[test]
fn a_mesh_is_made_once_and_drawn_with_light_fog_and_text() {
    let p = held(|o| o.seconds = None);
    let corner = |x: f64, y: f64, z: f64| Value::Tuple(Arc::new(vec![f(x), f(y), f(z)]));
    let points = Value::list(vec![corner(0.0, 0.0, 0.0), corner(1.0, 0.0, 0.0), corner(0.0, 1.0, 0.0)]);
    let colors = Value::list(vec![corner(1.0, 0.5, 0.0); 3]);
    // It needs no window.
    let mesh = ok(&p, "gl_mesh", &[points.clone(), colors.clone()]);
    fails(&p, "R001 triangles need the same number", "gl_mesh", &[points.clone(), Value::list(vec![corner(0.0, 0.0, 0.0)])]);
    fails(&p, "R001 the red color must be from 0 to 1", "gl_mesh", &[points, Value::list(vec![corner(2.0, 0.0, 0.0); 3])]);
    let many = Value::list(vec![corner(0.0, 0.0, 0.0); 300_003]);
    fails(&p, "R001 at most 100000 triangles in a mesh, not 100001", "gl_mesh", &[many.clone(), many]);

    let w = ok(&p, "gl_open", &[s("g"), Value::Int(320), Value::Int(240)]);
    let with = |args: &[Value]| [std::slice::from_ref(&w), args].concat();
    assert_eq!(ok(&p, "gl_light", &with(&[f(0.0), f(1.0), f(0.0), f(0.4)])), Value::Unit);
    assert_eq!(ok(&p, "gl_fog", &with(&[f(10.0), f(50.0)])), Value::Unit);
    let place = |size: f64| [vec![mesh.clone()], [0.0, 0.0, 0.0, 0.0, 0.5, 0.0, size].map(f).to_vec()].concat();
    assert_eq!(ok(&p, "gl_draw", &with(&place(2.0))), Value::Unit);
    fails(&p, "R001 mesh position and rotation must be finite and size must be positive", "gl_draw", &with(&place(0.0)));
    fails(&p, "R001 the light needs a direction", "gl_light", &with(&[f(0.0), f(0.0), f(0.0), f(0.4)]));
    fails(&p, "R001 fog must satisfy 0 <= from < to, not 5..5", "gl_fog", &with(&[f(5.0), f(5.0)]));
    let words = |size: f64, color: &str| with(&[f(8.0), f(8.0), f(size), s("Ñandú 12"), s(color)]);
    assert_eq!(ok(&p, "gl_text", &words(24.0, "white")), Value::Unit);
    fails(&p, "R004", "gl_text", &words(24.0, "whitish"));
    fails(&p, "R001 the place of a text must be finite", "gl_text", &words(0.0, "white"));
    assert_eq!(ok(&p, "gl_key_pressed", &with(&[s("enter")])), Value::Bool(false));
    fails(&p, "R004 there is no key", "gl_key_pressed", &with(&[s("nope_key")]));
    ok(&p, "gl_show", one(&w));
    ok(&p, "open.close", one(&mesh));
    fails(&p, "R010 this Mesh is closed", "gl_draw", &with(&place(1.0)));
}

/// A PNG file with these pixels
fn png(width: u32, height: u32, rgba: &[u8]) -> [Value; 1] {
    let picture = tanda_image::Picture::new(width, height, rgba.to_vec()).unwrap();
    [Value::Bytes(Arc::new(tanda_image::png::encode(&picture)))]
}

#[test]
fn draws_parts_of_a_picture_from_a_file() {
    let p = held(|_| {});
    let (w, r) = window(&p, 4, 2);
    // Red and blue, and below them nothing and green
    let sheet = ok(&p, "picture", &png(2, 2, &[255, 0, 0, 255, 0, 0, 255, 255, 9, 9, 9, 0, 0, 255, 0, 255]));
    assert_eq!(ok(&p, "image.size", one(&sheet)), Value::Tuple(Arc::new(vec![Value::Int(2), Value::Int(2)])));
    let area = |sides: [f64; 4]| Value::Tuple(Arc::new(sides.map(f).to_vec()));
    let shown = |part: [f64; 4], place: [f64; 4], flip: bool| {
        of(&p, &w, "clear", &[s("black")]);
        assert_eq!(of(&p, &w, "sprite", &[sheet.clone(), area(part), area(place), Value::Bool(flip)]), Value::Unit);
        of(&p, &w, "show", &[]);
        r.shown().unwrap().0
    };
    let (red, green, blue) = (0xFF0000, 0x00FF00, 0x0000FF);
    assert_eq!(shown([0.0, 0.0, 2.0, 2.0], [0.0, 0.0, 2.0, 2.0], false), [red, blue, 0, 0, 0, green, 0, 0]);
    assert_eq!(shown([0.0, 0.0, 2.0, 1.0], [0.0, 0.0, 4.0, 2.0], false), [red, red, blue, blue, red, red, blue, blue], "twice as big");
    assert_eq!(shown([0.0, 0.0, 2.0, 2.0], [1.0, 0.0, 2.0, 2.0], true), [0, blue, red, 0, 0, green, 0, 0], "mirrored");
    assert_eq!(shown([1.0, 1.0, 1.0, 1.0], [3.0, 1.0, 1.0, 1.0], false), [0, 0, 0, 0, 0, 0, 0, green], "one of a sheet");
    let nothing = [0; 8];
    for (part, place) in [
        ([5.0, 5.0, 2.0, 2.0], [0.0, 0.0, 4.0, 2.0]),
        ([0.0, 0.0, 2.0, 2.0], [0.0, 0.0, -2.0, 2.0]),
        ([0.0, 0.0, 0.0, 2.0], [0.0, 0.0, 4.0, 2.0]),
        ([f64::NAN, 0.0, 2.0, 2.0], [0.0, 0.0, 4.0, 2.0]),
        ([0.0, 0.0, 2.0, 2.0], [f64::INFINITY, 0.0, 4.0, 2.0]),
    ] {
        assert_eq!(shown(part, place, false), nothing, "{part:?} {place:?}");
    }
    ok(&p, "open.close", one(&sheet));
    fails(&p, "R010 this Image is closed", "image.size", one(&sheet));
}

#[test]
fn a_file_that_is_no_picture_is_refused() {
    let p = held(|_| {});
    let bytes = |bytes: &[u8]| [Value::Bytes(Arc::new(bytes.to_vec()))];
    fails(&p, "R004", "picture", &bytes(b""));
    fails(&p, "R004", "picture", &bytes(b"GIF89a"));
    let [Value::Bytes(good)] = png(1, 1, &[1, 2, 3, 255]) else { unreachable!() };
    fails(&p, "R004", "picture", &bytes(&good[..good.len() - 5]));
    // What it takes counts together with the windows, and is given back.
    (0..3).for_each(|_| drop(window(&p, 6000, 6000)));
    let last = window(&p, 6000, 3330).0;
    let more = vec![0; 200 * 200 * 4];
    fails(&p, "R009 windows and images that are open have more than 128000000 pixels", "picture", &png(200, 200, &more));
    ok(&p, "open.close", one(&last));
    ok(&p, "picture", &png(200, 200, &more));
}

#[test]
fn a_camera_and_a_turned_sprite() {
    let p = held(|_| {});
    let (w, r) = window(&p, 4, 2);
    let sheet = ok(&p, "picture", &png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]));
    let area = |sides: [f64; 4]| Value::Tuple(Arc::new(sides.map(f).to_vec()));
    let sprite = [sheet.clone(), area([0.0, 0.0, 2.0, 1.0]), area([0.0, 0.0, 2.0, 1.0]), Value::Bool(false)];
    let shown = || {
        of(&p, &w, "show", &[]);
        r.shown().unwrap().0
    };
    let (red, blue) = (0xFF0000, 0x0000FF);
    of(&p, &w, "sprite", &[sprite.to_vec(), vec![f(std::f64::consts::PI)]].concat());
    assert_eq!(shown(), [blue, red, 0, 0, 0, 0, 0, 0]);
    of(&p, &w, "clear", &[s("black")]);
    assert_eq!(of(&p, &w, "camera", &[f(-1.0), f(0.0), f(2.0)]), Value::Unit);
    of(&p, &w, "sprite", &sprite);
    assert_eq!(shown(), [0, 0, red, red, 0, 0, red, red]);
    for [x, y, zoom] in [[0.0, 0.0, 0.0], [0.0, 0.0, -2.0], [f64::NAN, 0.0, 1.0], [0.0, f64::INFINITY, 1.0]] {
        let args = [w.clone(), f(x), f(y), f(zoom)];
        fails(&p, "R001 a camera has a place and a zoom above 0", "window.camera", &args);
    }
}

#[test]
fn a_mesh_wears_a_picture() {
    let p = held(|o| o.seconds = None);
    let tuple = |of: &[f64]| Value::Tuple(Arc::new(of.iter().map(|x| f(*x)).collect()));
    let points = Value::list(vec![tuple(&[0.0, 0.0, 0.0]), tuple(&[1.0, 0.0, 0.0]), tuple(&[0.0, 1.0, 0.0])]);
    let uvs = Value::list(vec![tuple(&[0.0, 0.0]), tuple(&[1.0, 0.0]), tuple(&[0.0, 1.0])]);
    let image = |width: i64| {
        let bytes = Value::Bytes(vec![255; width as usize * 8].into());
        ok(&p, "image", &[Value::Int(width), Value::Int(2), bytes])
    };
    let picture = image(2);
    let mesh = ok(&p, "gl_textured_mesh", &[points.clone(), uvs.clone(), picture.clone()]);
    let w = ok(&p, "gl_open", &[s("g"), Value::Int(320), Value::Int(240)]);
    let draw = [w.clone(), mesh, f(0.0), f(0.0), f(0.0), f(0.0), f(0.0), f(0.0), f(1.0)];
    assert_eq!(ok(&p, "gl_draw", &draw), Value::Unit);
    ok(&p, "gl_show", one(&w));
    let none = Value::list(vec![]);
    fails(&p, "R001 triangles with a picture need the same number", "gl_textured_mesh", &[points.clone(), none, picture]);
    let wrong = "R001 a picture on a shape has sides that are powers of two from 1 to 1024";
    fails(&p, wrong, "gl_textured_mesh", &[points.clone(), uvs.clone(), image(3)]);
    let corners = Value::list(vec![tuple(&[0.0, 0.0, 0.0]); 300_003]);
    let many = "R001 at most 100000 triangles in a mesh, not 100001";
    fails(&p, many, "gl_textured_mesh", &[corners, uvs, image(2)]);
}

/// A frame keeps the pictures of the meshes that it has, so they count until it is shown, also when the program has closed them.
#[test]
fn a_closed_mesh_in_a_frame_still_counts_its_picture() {
    let p = held(|o| o.seconds = None);
    let w = ok(&p, "gl_open", &[s("g"), Value::Int(32), Value::Int(32)]);
    // Windows without a screen take memory and cost nothing: they leave room for a few pictures only, so that the test is quick.
    for _ in 0..3 {
        ok(&p, "gl_open", &size(6000, 6000));
    }
    let none = Value::list(vec![]);
    let pixels = Value::Bytes(vec![255; 1024 * 1024 * 4].into());
    let make = || -> Result<Value, Error> {
        let image = call(&p, "image", &[Value::Int(1024), Value::Int(1024), pixels.clone()])?;
        let mesh = call(&p, "gl_textured_mesh", &[none.clone(), none.clone(), image.clone()]);
        ok(&p, "open.close", one(&image));
        mesh
    };
    let draw = |mesh: &Value| {
        let draw = [w.clone(), mesh.clone(), f(0.0), f(0.0), f(0.0), f(0.0), f(0.0), f(0.0), f(1.0)];
        ok(&p, "gl_draw", &draw);
    };
    for end in ["gl_show", "gl_clear"] {
        let full = (0..200).find_map(|_| match make() {
            Ok(mesh) => {
                draw(&mesh);
                draw(&mesh);
                ok(&p, "open.close", one(&mesh));
                None
            }
            Err(error) => Some(error),
        });
        assert_eq!(full.expect("the memory of pictures has an end").code, "R009");
        match end {
            "gl_show" => ok(&p, end, one(&w)),
            _ => ok(&p, end, &[w.clone(), f(0.0), f(0.0), f(0.0)]),
        };
        let mesh = make().unwrap();
        ok(&p, "open.close", one(&mesh));
    }
}
