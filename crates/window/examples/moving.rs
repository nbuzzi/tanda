//! A window to look at: a ball that the arrows move, a square under the mouse, and what is typed. Escape or the button of the window
//! ends it.
//!
//! `--frames 120` ends by itself after so many frames, checks what a program can check without eyes, and prints one line for each check.
//! It ends with an error when one of them fails. For a computer with a screen:
//!
//! ```sh
//! cargo run -p tanda-window --example moving -- --frames 120
//! ```
use std::process::ExitCode;
use std::time::Instant;
use tanda_window::{Button, Canvas, Color, Error, Image, Key, Options, Rect, Window};

const WIDTH: u32 = 480;
const HEIGHT: u32 = 320;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let frames = match (args.next().as_deref(), args.next().map(|n| n.parse::<u32>())) {
        (None, _) => None,
        (Some("--frames"), Some(Ok(n))) if n >= 10 => Some(n),
        _ => {
            eprintln!("usage: moving [--frames N], with N at least 10");
            return ExitCode::from(2);
        }
    };
    match run(frames) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// A round spot that gets thinner to its border
fn spot() -> Result<Image, Error> {
    let pixel = |i: i32| {
        let (x, y) = (i % 32 - 16, i / 32 - 16);
        [255, 200, 80, (255 - (x * x + y * y)).clamp(0, 255) as u8]
    };
    Image::from_rgba(32, 32, (0..32 * 32).flat_map(pixel).collect())
}

fn draw(canvas: &mut Canvas, ball: (f64, f64), mouse: (f64, f64), down: bool, text: &str, spot: &Image) {
    canvas.clear(Color::rgb(20, 24, 40));
    for i in 0..10 {
        let x = f64::from(i) * 48.0;
        canvas.line((x, 0.0), (f64::from(WIDTH) - x, f64::from(HEIGHT)), 1.0, Color::rgb(40, 48, 80));
    }
    // A frame of one pixel. All four sides have to be seen, also after a change of the size.
    let (right, bottom) = (f64::from(WIDTH - 1), f64::from(HEIGHT - 1));
    let corners = [(0.0, 0.0), (right, 0.0), (right, bottom), (0.0, bottom)];
    (0..4).for_each(|i| canvas.line(corners[i], corners[(i + 1) % 4], 1.0, Color::WHITE));
    let _ = canvas.polygon(&[(240.0, 40.0), (280.0, 110.0), (200.0, 110.0)], Color::rgba(80, 200, 120, 160));
    canvas.circle(ball.0, ball.1, 14.0, Color::rgb(230, 80, 70));
    canvas.image(spot, ball.0 - 40.0, ball.1 - 40.0);
    let size = if down { 20.0 } else { 10.0 };
    canvas.rect(Rect::new(mouse.0 - size / 2.0, mouse.1 - size / 2.0, size, size), Color::rgba(255, 255, 255, 120));
    canvas.text(12.0, 12.0, 24.0, "¡Hola! Arrows, mouse, ñ á €", Color::WHITE);
    canvas.text(12.0, 280.0, 24.0, text, Color::rgb(160, 220, 255));
}

fn run(frames: Option<u32>) -> Result<bool, Error> {
    let spot = spot()?;
    let mut window = Window::open(Options::new("Moving", WIDTH, HEIGHT))?;
    let (mut ball, mut text) = ((100.0, 160.0), String::new());
    let (mut count, mut seconds) = (0, 0.0);
    let start = Instant::now();
    while window.is_open() && frames.is_none_or(|n| count < n) {
        let input = window.input();
        let way = |less, more| f64::from(input.held(more) as i8 - input.held(less) as i8);
        ball.0 += way(Key::Left, Key::Right) * 200.0 * seconds;
        ball.1 += way(Key::Up, Key::Down) * 200.0 * seconds;
        text.push_str(input.text());
        if input.pressed(Key::Backspace) {
            text.pop();
        }
        let (mouse, down) = (input.mouse(), input.button_held(Button::Left));
        if input.pressed(Key::Escape) {
            window.close();
        }
        if frames.is_some() {
            ball.0 = 40.0 + f64::from(count % 400);
        }
        draw(window.canvas(), ball, mouse, down, &text, &spot);
        seconds = window.show()?;
        count += 1;
        if count == 5 {
            window.set_title("Moving: ñ €")?;
        }
    }
    let Some(frames) = frames else { return Ok(true) };

    let took = start.elapsed().as_secs_f64();
    let expected = f64::from(frames - 1) / 60.0;
    let checks = [
        (format!("{count} of {frames} frames were shown"), count == frames),
        (format!("they took {took:.2} s, and at 60 a second it is {expected:.2} s"), took >= expected * 0.95),
        (format!("the density of the screen is {}", window.scale()), window.scale() >= 0.5),
        ("the window is open until the program closes it".into(), window.is_open()),
        ("the system knows it by a number".into(), window.handle().is_some_and(|h| h != 0)),
        ("it is closed after that, and showing is no error".into(), {
            window.close();
            !window.is_open() && window.handle().is_none() && window.show().is_ok()
        }),
        ("a second window can be opened after the first one".into(), {
            let mut second = Window::open(Options { resizable: false, ..Options::new("Second", 100, 100) })?;
            second.show()?;
            second.show()?;
            second.is_open()
        }),
    ];
    checks.iter().for_each(|(what, good)| println!("{} {what}", if *good { "ok    " } else { "FAILED" }));
    Ok(checks.iter().all(|(_, good)| *good))
}
