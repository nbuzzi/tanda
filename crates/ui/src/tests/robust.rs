//! Random events and random calls for many frames. Nothing may panic, hang, or grow beyond a limit, whatever comes in.
use super::*;
use crate::{MAX_CONTROLS, MAX_TEXT};

/// Xorshift: the same numbers in every run
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    /// Often a number that makes trouble
    fn number(&mut self) -> f64 {
        const BAD: [f64; 10] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, f64::MIN, -0.0, 0.0, -1.0, 1e-300, 1e17];
        match self.below(3) {
            0 => BAD[self.below(BAD.len())],
            1 => self.below(400) as f64 - 40.0,
            _ => self.below(10_000) as f64 / 1000.0,
        }
    }

    fn text(&mut self) -> String {
        const PARTS: [&str; 10] = ["", "a", "Save", "ñandú €", "日本語", "e\u{301}\u{301}", "\t\r\n", "\u{0}\u{7f}\u{202e}", "😀", " "];
        match self.below(12) {
            0 => "ñ".repeat(MAX_TEXT + self.below(3)),
            1 => "W\n".repeat(3000),
            _ => (0..self.below(4)).map(|_| PARTS[self.below(PARTS.len())]).collect(),
        }
    }

    fn event(&mut self) -> Event {
        let button = [Button::Left, Button::Middle, Button::Right][self.below(3)];
        let keys = [Key::Tab, Key::Enter, Key::Space, Key::Left, Key::Right, Key::Up, Key::Down, Key::Home, Key::End, Key::Backspace];
        let key = if self.below(3) == 0 { Key::ALL[self.below(Key::ALL.len())] } else { keys[self.below(keys.len())] };
        match self.below(14) {
            0 | 1 => Event::KeyDown(key),
            2 | 3 => Event::KeyUp(key),
            4 => Event::Typed(char::from_u32(self.below(0x11_0000) as u32).unwrap_or('ñ')),
            5 => Event::Typed(['a', 'ñ', '\u{301}', '\n', '€'][self.below(5)]),
            6 | 7 => Event::MouseMoved { x: self.below(340) as f64 - 10.0, y: self.below(260) as f64 - 10.0 },
            8 => Event::MouseMoved { x: self.number(), y: self.number() },
            9 | 10 => Event::ButtonDown(button),
            11 => Event::ButtonUp(button),
            12 => Event::Wheel { x: self.number(), y: self.number() },
            _ => {
                [Event::Focused(false), Event::Focused(true), Event::Resized { width: 100, height: 900 }, Event::Scaled(2.0)][self.below(4)]
            }
        }
    }
}

/// What a program would keep
#[derive(Default)]
struct Kept {
    text: String,
    on: bool,
    chosen: usize,
    value: f64,
    row: Option<usize>,
}

fn call(random: &mut Random, kept: &mut Kept, ui: &mut Ui, canvas: &mut Canvas) {
    let rows = ["one", "two", "ñ", "", "five", "six", "seven", "eight", "nine"];
    match random.below(22) {
        0 => ui.label(canvas, &random.text()),
        1 | 2 => kept.on ^= ui.button(canvas, &random.text()),
        3 => kept.on = ui.checkbox(canvas, &random.text(), kept.on),
        4 => {
            let options = &rows[..random.below(rows.len() + 1)];
            let chosen = ui.choice(canvas, "choice", options, kept.chosen);
            assert!(chosen == kept.chosen || chosen < options.len());
            kept.chosen = if random.below(9) == 0 { random.next() as usize } else { chosen };
        }
        5..=7 => {
            let id = ["name", "", "ñ"][random.below(3)];
            let given = if random.below(6) == 0 { random.text() } else { std::mem::take(&mut kept.text) };
            kept.text = ui.field(canvas, id, &given);
            assert!(kept.text.chars().count() <= MAX_TEXT && !kept.text.chars().any(char::is_control));
        }
        8 | 9 => {
            let (given, low, high, step) = (random.number(), random.number(), random.number(), random.number());
            let given = if random.below(3) == 0 { given } else { kept.value };
            let value = ui.slider(canvas, "slider", given, low, high, step);
            if low < high && (high - low).is_finite() {
                assert!((low..=high).contains(&value), "{value} of {low} to {high}");
                kept.value = value;
            } else {
                assert!(value == given || value.is_nan() && given.is_nan());
            }
        }
        10 | 11 => {
            let count = [0, 1, 3, rows.len()][random.below(4)];
            let given = if random.below(5) == 0 { Some(random.below(12)) } else { kept.row };
            kept.row = ui.list(canvas, "list", &rows[..count], given);
            assert!(kept.row.is_none_or(|row| row < count));
        }
        12 => ui.progress(canvas, random.number()),
        13 => ui.panel(canvas, &random.text()),
        14 => ui.row(canvas),
        15 => ui.column(canvas),
        16 | 17 => ui.end(canvas),
        18 => ui.width(random.number()),
        19 => ui.height(random.number()),
        20 => ui.at(Rect::new(random.number(), random.number(), random.number(), random.number())),
        _ => match random.below(4) {
            0 => ui.enable(random.below(2) == 0),
            1 => ui.space(random.number()),
            2 => ui.set_theme(Theme { text_size: random.number(), padding: random.number(), bar: random.number(), ..Theme::dark() }),
            _ => ui.set_theme(Theme { width: random.number(), rows: random.number(), blink: random.number(), ..Theme::light() }),
        },
    }
}

#[test]
fn random_events_and_calls_never_panic_and_stay_inside_of_the_limits() {
    let (mut d, mut random, mut kept) = (desk(), Random(0x1234_5678_9abc_def1), Kept::default());
    let mut met = 0;
    for _ in 0..3000 {
        let events: Vec<Event> = (0..random.below(6)).map(|_| random.event()).collect();
        let (seconds, calls) = (random.number(), random.below(40));
        let ((), result) = d.timed(&events, seconds, |ui, canvas| {
            for _ in 0..calls {
                call(&mut random, &mut kept, ui, canvas);
            }
        });
        assert!(d.ui.remembered() <= MAX_CONTROLS.min(calls));
        if let Err(Error::Limit(text)) = result {
            assert!(!text.is_empty() && !text.contains('\n'));
            met += 1;
        }
    }
    // Both kinds of frames were seen: those that meet a limit and those that do not
    assert!(met > 100 && met < 2900, "{met}");
}

#[test]
fn a_frame_with_far_too_many_controls_keeps_no_more_than_the_limit() {
    let mut d = desk();
    let many = |ui: &mut Ui, canvas: &mut Canvas| {
        let mut all = 0;
        for i in 0..MAX_CONTROLS * 2 {
            all += ui.field(canvas, &i.to_string(), "ñ").len();
            ui.row(canvas);
        }
        all
    };
    let (all, met) = d.timed(&typed("x"), 0.0, many);
    assert_eq!(all, MAX_CONTROLS * 4);
    assert!(met.is_err());
    assert_eq!(d.ui.remembered(), MAX_CONTROLS / 2);
    assert!(d.timed(&key(Key::Tab), 0.0, many).1.is_err());
    assert_eq!(d.ui.remembered(), MAX_CONTROLS / 2);
    assert_eq!(d.frame(&[], |_, _| ()), ());
    assert_eq!(d.ui.remembered(), 0);
}
