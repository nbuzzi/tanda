//! A form to look at: two fields, a box, a choice, a slider, a list, a bar and buttons. Escape or the button of the window ends it.
//!
//! `--frames 120` ends by itself after so many frames. `--no-screen` uses a window that nobody sees, sends it the keys of a user who
//! types a name and presses Save, and prints one line for each check. It ends with an error when one of them fails.
//!
//! ```sh
//! cargo run -p tanda-ui --example form
//! cargo run -p tanda-ui --example form -- --frames 40 --no-screen
//! ```
use std::process::ExitCode;
use tanda_ui::{Theme, Ui};
use tanda_window::{Canvas, Event, Key, Options, Remote, Window};

const COLORS: [&str; 9] = ["Red", "Orange", "Yellow", "Green", "Cyan", "Blue", "Purple", "Pink", "Brown"];

/// Everything that the program cares about
#[derive(Default)]
struct Form {
    name: String,
    mail: String,
    news: bool,
    size: usize,
    volume: f64,
    color: Option<usize>,
    dark: bool,
    saved: u32,
    said: String,
}

fn draw(ui: &mut Ui, canvas: &mut Canvas, f: &mut Form) {
    canvas.clear(ui.theme().background);
    ui.panel(canvas, "Person");
    for (label, id, text) in [("Name", "name", &mut f.name), ("E-mail", "mail", &mut f.mail)] {
        ui.row(canvas);
        ui.width(60.0);
        ui.label(canvas, label);
        ui.width(240.0);
        *text = ui.field(canvas, id, text);
        ui.end(canvas);
    }
    f.news = ui.checkbox(canvas, "Send me the news", f.news);
    ui.end(canvas);

    ui.row(canvas);
    ui.width(120.0);
    ui.column(canvas);
    ui.label(canvas, "Size");
    f.size = ui.choice(canvas, "size", &["Small", "Medium", "Large"], f.size);
    ui.end(canvas);
    ui.width(202.0);
    ui.column(canvas);
    ui.label(canvas, &format!("Volume: {:.0}", f.volume));
    f.volume = ui.slider(canvas, "volume", f.volume, 0.0, 10.0, 1.0);
    ui.label(canvas, "Color");
    ui.height(80.0);
    f.color = ui.list(canvas, "color", &COLORS, f.color);
    ui.end(canvas);
    ui.end(canvas);

    let filled = [!f.name.is_empty(), !f.mail.is_empty(), f.color.is_some()].iter().filter(|done| **done).count();
    ui.progress(canvas, filled as f64 / 3.0);
    ui.row(canvas);
    ui.enable(!f.name.is_empty());
    if ui.button(canvas, "Save") {
        f.saved += 1;
        f.said = format!("Saved {} ({})", f.name, f.color.map_or("no color", |row| COLORS[row]));
    }
    ui.enable(true);
    if ui.button(canvas, "Clear") {
        *f = Form { dark: f.dark, ..Form::default() };
    }
    if ui.button(canvas, if f.dark { "Light" } else { "Dark" }) {
        f.dark = !f.dark;
        ui.set_theme(if f.dark { Theme::dark() } else { Theme::light() });
    }
    ui.end(canvas);
    ui.label(canvas, &f.said);
}

/// What a user does in each frame: Tab to the name, a name, six times Tab to Save, and Enter
fn script(remote: &Remote, frame: u32) {
    let press = |key: Key| [Event::KeyDown(key), Event::KeyUp(key)].into_iter().for_each(|event| remote.send(event));
    match frame {
        3 => press(Key::Tab),
        4 => "Añá".chars().for_each(|c| remote.send(Event::Typed(c))),
        5..=10 => press(Key::Tab),
        11 => press(Key::Enter),
        _ => {}
    }
}

fn run(frames: Option<u32>, no_screen: bool) -> Result<bool, Box<dyn std::error::Error>> {
    let options = Options::new("Form", 340, 400);
    let (mut window, remote) = if no_screen {
        let (window, remote) = Window::without_screen(options)?;
        (window, Some(remote))
    } else {
        (Window::open(options)?, None)
    };
    let (mut ui, mut form) = (Ui::new(), Form { volume: 5.0, ..Form::default() });
    let (mut count, mut seconds, mut limits) = (0, 0.0, 0);
    while window.is_open() && frames.is_none_or(|n| count < n) {
        if window.input().pressed(Key::Escape) {
            window.close();
        }
        ui.begin(window.input(), seconds);
        draw(&mut ui, window.canvas(), &mut form);
        if let Err(limit) = ui.finish(window.canvas()) {
            eprintln!("{limit}");
            limits += 1;
        }
        if let Some(remote) = &remote {
            script(remote, count);
        }
        seconds = window.show()?;
        count += 1;
    }
    if !no_screen {
        return Ok(limits == 0);
    }
    let back = ui.theme().background;
    let other =
        window.canvas().pixels().iter().filter(|p| **p != (u32::from(back.r) << 16 | u32::from(back.g) << 8 | u32::from(back.b))).count();
    let checks = [
        (format!("{count} frames were drawn"), Some(count) == frames),
        (format!("no frame met a limit ({limits} did)"), limits == 0),
        (format!("the name that was typed is {:?}", form.name), form.name == "Añá"),
        (format!("Save was pressed once with the keyboard ({} times), and the form says {:?}", form.saved, form.said), form.saved == 1),
        (format!("{other} pixels of the canvas are not its background"), other > 5000),
    ];
    checks.iter().for_each(|(what, good)| println!("{} {what}", if *good { "ok    " } else { "FAILED" }));
    Ok(checks.iter().all(|(_, good)| *good))
}

fn main() -> ExitCode {
    let (mut frames, mut no_screen) = (None, false);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match (arg.as_str(), frames) {
            ("--no-screen", _) => no_screen = true,
            ("--frames", None) => frames = args.next().and_then(|n| n.parse::<u32>().ok()).filter(|n| *n >= 20),
            _ => frames = None,
        }
        if arg != "--no-screen" && frames.is_none() {
            eprintln!("usage: form [--frames N] [--no-screen], with N at least 20");
            return ExitCode::from(2);
        }
    }
    if no_screen && frames.is_none() {
        eprintln!("--no-screen needs --frames N, or it would never end");
        return ExitCode::from(2);
    }
    match run(frames, no_screen) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
