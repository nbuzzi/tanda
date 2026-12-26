//! Buttons, boxes, choices, sliders, bars and panels: what the mouse and the keyboard do, event by event, and what is seen.
use super::*;

fn one(ui: &mut Ui, canvas: &mut Canvas) -> bool {
    ui.at(PLACE);
    ui.button(canvas, "Save")
}

#[test]
fn a_button_is_pressed_when_the_mouse_goes_down_and_up_on_it() {
    let mut d = desk();
    assert!(!d.frame(&[to(110.0, 110.0)], one));
    assert!(!d.frame(&[DOWN], one));
    assert!(!d.frame(&[to(190.0, 120.0)], one));
    assert!(d.frame(&[UP], one));
    assert!(!d.frame(&[], one));
    // Shorter than a frame
    assert!(d.frame(&[DOWN, UP], one));
    assert!(!d.frame(&[], one));
}

#[test]
fn a_click_that_begins_on_a_button_and_ends_outside_does_not_press_it() {
    let mut d = desk();
    assert!(!d.frame(&[to(110.0, 110.0), DOWN], one));
    assert!(!d.frame(&[to(99.0, 110.0)], one));
    assert!(!d.frame(&[UP], one));
    // And back over it without the button: nothing is left of the click
    assert!(!d.frame(&[to(110.0, 110.0)], one));
}

#[test]
fn a_click_that_begins_outside_and_ends_on_a_button_does_not_press_it() {
    let mut d = desk();
    assert!(!d.frame(&[to(50.0, 50.0), DOWN], one));
    assert!(!d.frame(&[to(110.0, 110.0)], one));
    assert!(!d.frame(&[UP], one));
}

#[test]
fn a_button_shows_the_mouse_over_it_and_the_press() {
    let (mut d, t) = (desk(), light());
    d.frame(&[], one);
    assert_eq!(d.pixel(102, 102), t.face);
    assert_eq!(d.pixel(100, 100), t.line);
    assert_eq!(d.pixel(99, 110), t.background);
    d.frame(&[to(110.0, 110.0)], one);
    assert_eq!(d.pixel(102, 102), t.face_hot);
    d.frame(&[DOWN], one);
    assert_eq!(d.pixel(102, 102), t.face_down);
    // Held, but no longer over it: it would not be pressed, and does not look pressed
    d.frame(&[to(10.0, 10.0)], one);
    assert_eq!(d.pixel(102, 102), t.face);
    // Its label is drawn in the color of text, somewhere in the middle
    let inked = (100..200).any(|x| (106..118).any(|y| d.pixel(x, y) == t.text));
    assert!(inked);
}

fn three(ui: &mut Ui, canvas: &mut Canvas) -> [bool; 3] {
    [ui.button(canvas, "One"), ui.button(canvas, "Two"), ui.button(canvas, "Three")]
}

/// Which of the three buttons has the ring: they lie at 6, 36 and 66, and the ring is the two pixels left of each
fn ringed(d: &mut Desk) -> Vec<usize> {
    let accent = light().accent;
    (0..3).filter(|i| d.pixel(5, 16 + 30 * *i as u32) == accent && d.pixel(4, 16 + 30 * *i as u32) == accent).collect()
}

#[test]
fn tab_goes_round_and_shift_tab_goes_back() {
    let mut d = desk();
    d.frame(&[], three);
    assert_eq!(ringed(&mut d), []);
    assert!(!d.ui.has_focus());
    let mut seen = vec![];
    for _ in 0..4 {
        d.frame(&key(Key::Tab), three);
        seen.extend(ringed(&mut d));
    }
    assert_eq!(seen, [0, 1, 2, 0]);
    assert!(d.ui.has_focus());
    let back = [Event::KeyDown(Key::ShiftLeft), Event::KeyDown(Key::Tab), Event::KeyUp(Key::Tab), Event::KeyUp(Key::ShiftLeft)];
    d.frame(&back, three);
    assert_eq!(ringed(&mut d), [2]);
    d.frame(&back, three);
    assert_eq!(ringed(&mut d), [1]);
    // With nothing focused, Shift+Tab begins at the end
    let mut d = desk();
    d.frame(&[], three);
    d.frame(&back, three);
    assert_eq!(ringed(&mut d), [2]);
}

#[test]
fn enter_and_space_press_the_button_that_has_the_keyboard() {
    let mut d = desk();
    d.frame(&[], three);
    assert_eq!(d.frame(&key(Key::Enter), three), [false; 3]);
    d.frame(&key(Key::Tab), three);
    d.frame(&key(Key::Tab), three);
    assert_eq!(d.frame(&key(Key::Enter), three), [false, true, false]);
    assert_eq!(d.frame(&key(Key::Space), three), [false, true, false]);
    assert_eq!(d.frame(&key(Key::PadEnter), three), [false, true, false]);
    assert_eq!(d.frame(&[], three), [false; 3]);
    // Held is not pressed again
    assert_eq!(d.frame(&[Event::KeyDown(Key::Enter)], three), [false, true, false]);
    assert_eq!(d.frame(&[Event::KeyDown(Key::Enter)], three), [false; 3]);
}

#[test]
fn a_click_gives_the_keyboard_and_a_click_on_nothing_takes_it() {
    let mut d = desk();
    d.frame(&[to(20.0, 40.0), DOWN, UP], three);
    assert_eq!(ringed(&mut d), [1]);
    d.frame(&[to(20.0, 200.0), DOWN, UP], three);
    d.frame(&[], three);
    assert_eq!(ringed(&mut d), []);
    assert!(!d.ui.has_focus());
}

#[test]
fn a_checkbox_gives_back_the_other_value_when_it_is_pressed() {
    let mut d = desk();
    let form = |on: bool| {
        move |ui: &mut Ui, canvas: &mut Canvas| {
            ui.at(PLACE);
            ui.checkbox(canvas, "Loud ñ", on)
        }
    };
    assert!(!d.frame(&[], form(false)));
    assert!(d.frame(&[], form(true)));
    assert!(d.frame(&[to(104.0, 112.0), DOWN, UP], form(false)));
    assert!(!d.frame(&[DOWN, UP], form(true)));
    // The click gave it the keyboard
    assert!(d.frame(&key(Key::Space), form(false)));
    assert!(!d.frame(&key(Key::Enter), form(true)));
    // The tick is seen in the middle of the box
    let t = light();
    d.frame(&[], form(true));
    assert_eq!(d.pixel(106, 112), t.accent);
    d.frame(&[], form(false));
    assert_ne!(d.pixel(106, 112), t.accent);
}

#[test]
fn a_choice_gives_the_option_that_was_clicked_or_reached_with_the_arrows() {
    let mut d = desk();
    let sizes = ["Small", "Medium", "Large"];
    let form = |chosen: usize| move |ui: &mut Ui, canvas: &mut Canvas| ui.choice(canvas, "size", &sizes, chosen);
    assert_eq!(d.frame(&[], form(1)), 1);
    // The third option lies at 66
    assert_eq!(d.frame(&[to(12.0, 70.0), DOWN, UP], form(1)), 2);
    assert_eq!(d.frame(&key(Key::Up), form(2)), 1);
    assert_eq!(d.frame(&key(Key::Left), form(1)), 0);
    assert_eq!(d.frame(&key(Key::Up), form(0)), 0);
    assert_eq!(d.frame(&key(Key::Down), form(0)), 1);
    assert_eq!(d.frame(&key(Key::Right), form(2)), 2);
    // A number that no option has comes back as it is, until the user chooses
    assert_eq!(d.frame(&[], form(7)), 7);
    assert_eq!(d.frame(&key(Key::Space), form(7)), 0);
    assert_eq!(d.frame(&key(Key::Down), form(usize::MAX)), 0);
    // The dot of the chosen one
    let t = light();
    d.frame(&[], form(1));
    assert_eq!(d.pixel(12, 48), t.accent);
    assert_ne!(d.pixel(12, 18), t.accent);
    // Tab stops once at all of them
    let two = |ui: &mut Ui, canvas: &mut Canvas| {
        ui.choice(canvas, "size", &sizes, 0);
        ui.button(canvas, "Go") as usize
    };
    let mut d = desk();
    d.frame(&[], two);
    d.frame(&key(Key::Tab), two);
    d.frame(&key(Key::Tab), two);
    assert_eq!(d.frame(&key(Key::Enter), two), 1);
}

#[test]
fn a_choice_with_too_many_options_shows_the_first_ones_and_says_so() {
    let mut d = desk();
    let many: Vec<String> = (0..crate::MAX_OPTIONS + 1).map(|i| i.to_string()).collect();
    let (chosen, met) = d.timed(&[], 0.0, |ui, canvas| ui.choice(canvas, "n", &many, 3));
    assert_eq!(chosen, 3);
    assert_eq!(met, Err(Error::Limit("a choice has 65 options, and at most 64 are shown".into())));
    let none: [&str; 0] = [];
    assert_eq!(d.frame(&[], |ui, canvas| ui.choice(canvas, "n", &none, 3)), 3);
}

fn slide(value: f64, step: f64) -> impl FnOnce(&mut Ui, &mut Canvas) -> f64 {
    move |ui, canvas| {
        // The middle of the handle goes from 106 to 194
        ui.at(PLACE);
        ui.slider(canvas, "volume", value, 0.0, 10.0, step)
    }
}

#[test]
fn a_slider_follows_the_mouse_while_it_holds_it() {
    let mut d = desk();
    assert_eq!(d.frame(&[], slide(3.0, 0.0)), 3.0);
    assert_eq!(d.frame(&[to(150.0, 110.0), DOWN], slide(3.0, 0.0)), 5.0);
    // Also outside of it, to both ends
    assert_eq!(d.frame(&[to(500.0, 0.0)], slide(5.0, 0.0)), 10.0);
    assert_eq!(d.frame(&[to(-50.0, 300.0)], slide(10.0, 0.0)), 0.0);
    assert_eq!(d.frame(&[to(128.0, 110.0)], slide(0.0, 0.0)), 2.5);
    assert_eq!(d.frame(&[UP], slide(2.5, 0.0)), 2.5);
    assert_eq!(d.frame(&[to(150.0, 110.0)], slide(2.5, 0.0)), 2.5);
    // In whole steps
    assert_eq!(d.frame(&[to(141.0, 110.0), DOWN, UP], slide(2.5, 1.0)), 4.0);
}

#[test]
fn the_arrows_move_a_slider_that_has_the_keyboard() {
    let mut d = desk();
    d.frame(&[], slide(5.0, 0.0));
    assert_eq!(d.frame(&key(Key::Right), slide(5.0, 0.0)), 5.0);
    d.frame(&key(Key::Tab), slide(5.0, 0.0));
    assert_eq!(d.frame(&key(Key::Right), slide(5.0, 0.0)), 5.1);
    assert_eq!(d.frame(&key(Key::Up), slide(4.0, 2.0)), 6.0);
    assert_eq!(d.frame(&key(Key::Left), slide(4.0, 2.0)), 2.0);
    // From a value between two steps, to the step that is nearest to one step further
    assert_eq!(d.frame(&key(Key::Right), slide(4.5, 2.0)), 6.0);
    assert_eq!(d.frame(&key(Key::Down), slide(0.5, 2.0)), 0.0);
    assert_eq!(d.frame(&key(Key::PageUp), slide(5.0, 0.0)), 6.0);
    assert_eq!(d.frame(&key(Key::PageDown), slide(0.5, 0.0)), 0.0);
    assert_eq!(d.frame(&key(Key::Home), slide(5.0, 0.0)), 0.0);
    assert_eq!(d.frame(&key(Key::End), slide(5.0, 0.0)), 10.0);
}

#[test]
fn a_slider_gives_a_number_between_its_ends_or_is_not_there() {
    let mut d = desk();
    assert_eq!(d.frame(&[], slide(f64::NAN, 0.0)), 0.0);
    assert_eq!(d.frame(&[], slide(f64::INFINITY, f64::NAN)), 10.0);
    assert_eq!(d.frame(&[], slide(-3.0, -1.0)), 0.0);
    for (low, high) in [(1.0, 1.0), (2.0, 1.0), (f64::NAN, 1.0), (0.0, f64::INFINITY), (-f64::MAX, f64::MAX)] {
        let (value, met) = d.timed(&[], 0.0, |ui, canvas| ui.slider(canvas, "s", 0.5, low, high, 0.0));
        assert_eq!(value, 0.5);
        assert_eq!(met, Err(Error::Limit("a slider needs two numbers, the first one below the second".into())));
    }
}

#[test]
fn a_progress_bar_is_filled_as_far_as_the_part_says() {
    let (mut d, t) = (desk(), light());
    let bar = |part: f64| {
        move |ui: &mut Ui, canvas: &mut Canvas| {
            ui.at(PLACE);
            ui.progress(canvas, part);
        }
    };
    d.frame(&[], bar(0.5));
    assert_eq!((d.pixel(149, 110), d.pixel(150, 110)), (t.accent, t.surface));
    assert_eq!(d.pixel(100, 110), t.line);
    for (part, filled) in [(0.0, false), (1.0, true), (-4.0, false), (9.0, true), (f64::NAN, false), (f64::INFINITY, true)] {
        d.frame(&[], bar(part));
        assert_eq!(d.pixel(150, 110) == t.accent, filled, "{part}");
    }
}

#[test]
fn a_panel_has_a_line_around_what_is_inside_and_ids_of_its_own() {
    let (mut d, t) = (desk(), light());
    let form = |ui: &mut Ui, canvas: &mut Canvas| {
        ui.panel(canvas, "Left");
        let first = ui.button(canvas, "Reset");
        ui.end(canvas);
        ui.panel(canvas, "Right");
        let second = ui.button(canvas, "Reset");
        ui.end(canvas);
        (first, second)
    };
    d.frame(&[], form);
    // The first panel: 6 around, a title of 18, a button of 24. So its line runs from 6 to 59, and the next one begins at 66.
    assert_eq!((d.pixel(6, 6), d.pixel(313, 59), d.pixel(6, 60)), (t.line, t.line, t.background));
    assert_eq!(d.pixel(6, 66), t.line);
    // The button of the first lies at 12, 30 and the one of the second 60 lower
    assert_eq!(d.frame(&[to(20.0, 40.0), DOWN, UP], form), (true, false));
    assert_eq!(d.frame(&[to(20.0, 100.0), DOWN, UP], form), (false, true));
    assert_eq!(d.frame(&key(Key::Enter), form), (false, true));
}

#[test]
fn a_disabled_control_ignores_everything() {
    let (mut d, t) = (desk(), light());
    let form = |ui: &mut Ui, canvas: &mut Canvas| {
        ui.enable(false);
        let pressed = ui.button(canvas, "Save");
        let on = ui.checkbox(canvas, "Loud", false);
        let chosen = ui.choice(canvas, "size", &["a", "b"], 0);
        let text = ui.field(canvas, "name", "Ana");
        let value = ui.slider(canvas, "volume", 5.0, 0.0, 10.0, 0.0);
        let row = ui.list(canvas, "rows", &["x", "y", "z"], Some(1));
        ui.enable(true);
        (pressed, on, chosen, text, value, row, ui.button(canvas, "Other"))
    };
    let same = (false, false, 0, "Ana".to_string(), 5.0, Some(1), false);
    assert_eq!(d.frame(&[], form), same);
    // The button is at 6, the box at 36, the choice at 66 and 96, the field at 126, the slider at 156, the list from 186
    for y in [16.0, 46.0, 106.0, 136.0, 166.0, 190.0] {
        assert_eq!(d.frame(&[to(12.0, y), DOWN, UP], form), same, "{y}");
        assert!(!d.ui.has_focus());
        let mut events = typed("zz");
        events.extend([Key::Enter, Key::Space, Key::Down, Key::Right, Key::Backspace, Key::End].map(key).concat());
        events.push(Event::Wheel { x: 0.0, y: -3.0 });
        assert_eq!(d.frame(&events, form), same, "{y}");
    }
    // Tab does not stop at them: the only one left gets the keyboard
    d.frame(&key(Key::Tab), form);
    assert!(d.frame(&key(Key::Enter), form).6);
    // They are drawn pale: the border of the button, and the back of the field
    assert_eq!((d.pixel(6, 6), d.pixel(8, 128)), (t.dim, t.background));
    // One that is disabled while it has the keyboard loses it
    let mut d = desk();
    let turn = |on: bool| {
        move |ui: &mut Ui, canvas: &mut Canvas| {
            ui.enable(on);
            ui.button(canvas, "Save")
        }
    };
    d.frame(&[], turn(true));
    d.frame(&key(Key::Tab), turn(true));
    assert!(d.ui.has_focus());
    assert!(!d.frame(&key(Key::Enter), turn(false)));
    assert!(!d.ui.has_focus());
}

#[test]
fn two_controls_with_the_same_label_are_two_controls() {
    let mut d = desk();
    let form =
        |ui: &mut Ui, canvas: &mut Canvas| [ui.button(canvas, "Delete"), ui.button(canvas, "Delete"), ui.checkbox(canvas, "Delete", false)];
    d.frame(&[], form);
    assert_eq!(d.frame(&[to(12.0, 40.0), DOWN, UP], form), [false, true, false]);
    assert_eq!(d.frame(&key(Key::Enter), form), [false, true, false]);
    assert_eq!(d.frame(&[to(12.0, 16.0), DOWN, UP], form), [true, false, false]);
    assert_eq!(d.frame(&key(Key::Tab), form), [false; 3]);
    assert_eq!(d.frame(&key(Key::Tab), form), [false; 3]);
    assert_eq!(d.frame(&key(Key::Space), form), [false, false, true]);
}

#[test]
fn a_control_that_is_not_called_in_a_frame_is_forgotten() {
    let mut d = desk();
    let form = |with: bool| {
        move |ui: &mut Ui, canvas: &mut Canvas| {
            let pressed = with && ui.button(canvas, "Save");
            let text = if with { ui.field(canvas, "name", "abc") } else { String::new() };
            (pressed, text, ui.remembered())
        }
    };
    d.frame(&[], form(true));
    d.frame(&key(Key::Tab), form(true));
    assert_eq!(d.frame(&key(Key::Enter), form(true)), (true, "abc".into(), 1));
    assert!(d.ui.has_focus());
    // One frame without them: at its end they are gone
    assert_eq!(d.frame(&[], form(false)), (false, String::new(), 1));
    assert!(!d.ui.has_focus());
    assert_eq!(d.ui.remembered(), 0);
    assert!(!d.frame(&key(Key::Enter), form(true)).0);
}

#[test]
fn the_dark_theme_draws_with_its_own_colors_and_bad_sizes_are_replaced() {
    let mut d = desk();
    d.ui.set_theme(Theme::dark());
    d.frame(&[], one);
    assert_eq!(d.pixel(102, 102), Theme::dark().face);
    assert_eq!(d.pixel(0, 0), Theme::dark().background);
    assert_eq!(Theme::default(), Theme::light());
    let bad = Theme { text_size: f64::NAN, padding: -1.0, gap: f64::INFINITY, width: 1e9, rows: 0.0, blink: -0.0, ..Theme::dark() };
    let mut ui = Ui::with_theme(bad);
    let t = *ui.theme();
    assert_eq!((t.text_size, t.padding, t.gap, t.width, t.rows, t.blink), (12.0, 6.0, 6.0, 180.0, 6.0, 0.0));
    assert_eq!(t.face, Theme::dark().face);
    ui.set_theme(Theme { ring: crate::MAX_SIZE + 1.0, border: crate::MAX_SIZE, ..Theme::light() });
    assert_eq!((ui.theme().ring, ui.theme().border), (2.0, crate::MAX_SIZE));
}
