//! Where controls go, and what happens at the limits of a frame. A progress bar is a rectangle of 12 pixels with a line around it, so
//! its place can be read from the canvas.
use super::*;
use crate::{MAX_CONTROLS, MAX_DEPTH};

/// Is there a bar exactly here?
fn bar(d: &mut Desk, x: u32, y: u32, width: u32) -> bool {
    let (line, back) = (light().line, light().background);
    let corners = [(x, y), (x + width - 1, y), (x, y + 11), (x + width - 1, y + 11)];
    let around = [(x.wrapping_sub(1), y), (x + width, y), (x, y.wrapping_sub(1)), (x, y + 12)];
    corners.iter().all(|(x, y)| d.pixel(*x, *y) == line)
        && around.iter().all(|(x, y)| d.window.canvas().get(*x, *y).is_none_or(|c| c == back))
}

#[test]
fn a_column_puts_controls_below_each_other_as_wide_as_it_is() {
    let mut d = desk();
    d.frame(&[], |ui, canvas| {
        ui.progress(canvas, 0.0);
        ui.progress(canvas, 0.0);
        ui.space(10.0);
        ui.width(40.0);
        ui.progress(canvas, 0.0);
        ui.progress(canvas, 0.0);
    });
    assert!(bar(&mut d, 6, 6, 308) && bar(&mut d, 6, 24, 308) && bar(&mut d, 6, 52, 40) && bar(&mut d, 6, 70, 308));
}

#[test]
fn a_row_puts_controls_beside_each_other_and_is_as_high_as_the_highest() {
    let mut d = desk();
    d.frame(&[], |ui, canvas| {
        ui.row(canvas);
        ui.width(50.0);
        ui.progress(canvas, 0.0);
        ui.progress(canvas, 0.0);
        ui.button(canvas, "ñ");
        ui.end(canvas);
        ui.progress(canvas, 0.0);
    });
    // The letter is 6.2 wide, which counts as 7, with 12 on each side, and the button is 24 high
    assert!(bar(&mut d, 6, 6, 50) && bar(&mut d, 62, 6, 180) && bar(&mut d, 6, 36, 308));
    assert_eq!((d.pixel(248, 6), d.pixel(278, 29), d.pixel(279, 29)), (light().line, light().line, light().background));
}

#[test]
fn columns_in_a_row_have_the_width_of_the_theme_or_the_one_that_was_said() {
    let mut d = desk();
    d.frame(&[], |ui, canvas| {
        ui.row(canvas);
        ui.column(canvas);
        ui.progress(canvas, 0.0);
        ui.progress(canvas, 0.0);
        ui.end(canvas);
        ui.width(60.0);
        ui.column(canvas);
        ui.progress(canvas, 0.0);
        ui.end(canvas);
        ui.end(canvas);
        ui.progress(canvas, 0.0);
    });
    assert!(bar(&mut d, 6, 6, 180) && bar(&mut d, 6, 24, 180) && bar(&mut d, 192, 6, 60) && bar(&mut d, 6, 42, 308));
}

#[test]
fn a_place_that_the_program_says_does_not_move_the_others() {
    let mut d = desk();
    d.frame(&[], |ui, canvas| {
        ui.progress(canvas, 0.0);
        ui.at(Rect::new(200.0, 100.0, 30.0, 12.0));
        ui.progress(canvas, 0.0);
        ui.height(12.0);
        ui.width(20.0);
        ui.progress(canvas, 0.0);
        // A row at a place, with its controls
        ui.at(Rect::new(20.0, 200.0, 0.0, 0.0));
        ui.row(canvas);
        ui.width(10.0);
        ui.progress(canvas, 0.0);
        ui.width(10.0);
        ui.progress(canvas, 0.0);
        ui.end(canvas);
        ui.progress(canvas, 0.0);
    });
    assert!(bar(&mut d, 6, 6, 308) && bar(&mut d, 200, 100, 30) && bar(&mut d, 6, 24, 20));
    assert!(bar(&mut d, 20, 200, 10) && bar(&mut d, 36, 200, 10) && bar(&mut d, 6, 42, 308));
}

#[test]
fn sizes_and_places_that_are_no_numbers_are_not_used() {
    let mut d = desk();
    let pressed = d.frame(&[to(10.0, 10.0), DOWN, UP], |ui, canvas| {
        for bad in [f64::NAN, f64::INFINITY, -1.0, f64::NEG_INFINITY] {
            ui.width(bad);
            ui.height(bad);
            ui.space(bad);
        }
        ui.progress(canvas, 0.0);
        let mut pressed = false;
        for bad in [
            Rect::new(f64::NAN, 0.0, 400.0, 400.0),
            Rect::new(0.0, 0.0, f64::INFINITY, 400.0),
            Rect::new(0.0, 0.0, 400.0, -1.0),
            Rect::new(-1e300, 0.0, f64::MAX, 400.0),
        ] {
            ui.at(bad);
            pressed |= ui.button(canvas, "Everywhere");
            ui.at(bad);
            assert_eq!(ui.field(canvas, "f", "kept"), "kept");
            ui.at(bad);
            assert_eq!(ui.list(canvas, "l", &["a"], Some(0)), Some(0));
        }
        // A size beyond every canvas is cut and draws what is inside
        ui.width(1e300);
        ui.height(f64::MAX);
        ui.progress(canvas, 1.0);
        pressed
    });
    assert!(!pressed);
    assert!(bar(&mut d, 6, 6, 308));
    assert_eq!((d.pixel(6, 24), d.pixel(100, 200), d.pixel(319, 239)), (light().line, light().accent, light().accent));
}

fn limit(text: &str) -> Result<(), Error> {
    Err(Error::Limit(text.into()))
}

#[test]
fn one_control_more_than_the_limit_is_not_drawn_and_the_frame_says_so() {
    let mut d = desk();
    let many = |count: usize| {
        move |ui: &mut Ui, canvas: &mut Canvas| {
            let mut pressed = 0;
            for _ in 0..count {
                ui.at(PLACE);
                pressed += usize::from(ui.button(canvas, "Same"));
                let _ = ui.limit_met().is_some();
            }
            ui.at(PLACE);
            (pressed, ui.field(canvas, "last", "kept\n"), ui.checkbox(canvas, "x", true), ui.limit_met().cloned())
        }
    };
    let click = [to(110.0, 110.0), DOWN, UP];
    // The first of all those at the same place takes the click
    let ((pressed, text, on, met), result) = d.timed(&click, 0.0, many(MAX_CONTROLS - 2));
    assert_eq!((pressed, text.as_str(), on, met, result), (1, "kept", true, None, Ok(())));
    assert_eq!(d.ui.remembered(), 1);
    let said = "a frame has more than 4096 controls: the rest is not drawn";
    let ((pressed, text, on, met), result) = d.timed(&click, 0.0, many(MAX_CONTROLS));
    assert_eq!((pressed, text.as_str(), on, result), (1, "kept", true, limit(said)));
    assert_eq!(met, Some(Error::Limit(said.into())));
    assert_eq!(d.ui.remembered(), 0);
    // The next frame is a new one
    assert_eq!(d.timed(&[], 0.0, many(1)).1, Ok(()));
}

#[test]
fn groups_that_lie_too_deep_are_not_opened_and_their_ends_close_nothing() {
    let mut d = desk();
    let nested = |depth: usize| {
        move |ui: &mut Ui, canvas: &mut Canvas| {
            for i in 0..depth {
                match i % 3 {
                    0 => ui.column(canvas),
                    1 => ui.panel(canvas, ""),
                    _ => ui.row(canvas),
                }
            }
            for _ in 0..depth {
                ui.end(canvas);
            }
            ui.progress(canvas, 0.0);
        }
    };
    assert_eq!(d.timed(&[], 0.0, nested(MAX_DEPTH)).1, Ok(()));
    let said = "rows, columns and panels lie more than 32 deep: the rest is not drawn as asked";
    assert_eq!(d.timed(&[], 0.0, nested(MAX_DEPTH + 1)).1, limit(said));
    assert_eq!(d.timed(&[], 0.0, nested(MAX_DEPTH + 50)).1, limit(said));
    // Empty rows and columns take no room, so the bar is at the top
    d.frame(&[], |ui, canvas| {
        for _ in 0..3 {
            ui.row(canvas);
            ui.column(canvas);
            ui.end(canvas);
            ui.end(canvas);
        }
        ui.progress(canvas, 0.0);
    });
    assert!(bar(&mut d, 6, 6, 308));
}

#[test]
fn an_end_too_many_and_a_control_outside_of_a_frame_are_said_and_do_nothing() {
    let mut d = desk();
    let said = "end() was called without a row, a column or a panel that is open";
    assert_eq!(d.timed(&[], 0.0, |ui, canvas| ui.end(canvas)).1, limit(said));
    let (_, met) = d.timed(&[], 0.0, |ui, canvas| {
        ui.row(canvas);
        ui.end(canvas);
        ui.end(canvas);
        ui.end(canvas);
        ui.progress(canvas, 0.0);
    });
    assert_eq!(met, limit(said));
    assert!(bar(&mut d, 6, 6, 308));

    let (mut ui, mut canvas) = (Ui::new(), Canvas::new(50, 50).unwrap());
    let outside = "a control was called before begin() or after finish()";
    assert!(!ui.button(&mut canvas, "Early"));
    assert_eq!(ui.field(&mut canvas, "f", "a\tb"), "ab");
    assert!(ui.checkbox(&mut canvas, "c", true));
    assert_eq!((ui.choice(&mut canvas, "c", &["a"], 5), ui.slider(&mut canvas, "s", 2.0, 0.0, 1.0, 0.0)), (5, 1.0));
    assert_eq!(ui.list(&mut canvas, "l", &["a"], Some(0)), Some(0));
    ui.label(&mut canvas, "l");
    ui.progress(&mut canvas, 0.5);
    ui.panel(&mut canvas, "p");
    ui.row(&canvas);
    ui.column(&canvas);
    assert!(canvas.pixels().iter().all(|p| *p == 0));
    assert_eq!(ui.limit_met(), Some(&Error::Limit(outside.into())));
    assert_eq!(ui.finish(&mut canvas), limit(outside));
    assert_eq!(ui.finish(&mut canvas), Ok(()));
    ui.end(&mut canvas);
    assert_eq!(ui.finish(&mut canvas), limit(said));
}

#[test]
fn a_frame_that_is_not_finished_is_ended_by_the_next_one() {
    let mut d = desk();
    let input = d.window.input().clone();
    d.ui.begin(&input, 0.0);
    d.ui.panel(d.window.canvas(), "Open");
    assert_eq!(d.ui.field(d.window.canvas(), "name", "x"), "x");
    assert_eq!(d.ui.remembered(), 1);
    d.ui.begin(&input, 0.0);
    assert_eq!(d.ui.remembered(), 1);
    d.ui.begin(&input, 0.0);
    assert_eq!(d.ui.remembered(), 0);
    // And finish closes what is open: the line of the panel is drawn
    d.ui.panel(d.window.canvas(), "Open");
    d.ui.progress(d.window.canvas(), 0.0);
    assert_ne!(d.pixel(6, 6), light().line);
    assert_eq!(d.ui.finish(d.window.canvas()), Ok(()));
    assert_eq!((d.pixel(6, 6), d.pixel(313, 47)), (light().line, light().line));
}

#[test]
fn a_label_is_drawn_in_the_color_of_text_and_cut_at_its_place() {
    let (mut d, t) = (desk(), light());
    let inked = |d: &mut Desk, xs: std::ops::Range<u32>, ys: std::ops::Range<u32>, color: Color| {
        xs.clone().any(|x| ys.clone().any(|y| d.pixel(x, y) == color))
    };
    d.frame(&[], |ui, canvas| {
        ui.label(canvas, "¡Año!\nsecond line");
        ui.enable(false);
        ui.label(canvas, "pale");
        ui.enable(true);
        ui.at(Rect::new(100.0, 100.0, 12.0, 24.0));
        ui.label(canvas, &"H".repeat(1_000_000));
    });
    // Two lines of 12 from 12 on, then the next label at 48 with its text from 54 on
    assert!(inked(&mut d, 6..40, 12..24, t.text) && inked(&mut d, 6..80, 24..36, t.text));
    assert!(inked(&mut d, 6..40, 54..66, t.dim) && !inked(&mut d, 6..40, 54..66, t.text));
    assert!(inked(&mut d, 100..112, 106..118, t.text));
    // Not even the pale edge of a letter is behind the place
    assert!((112..320).all(|x| (100..124).all(|y| d.pixel(x, y) == t.background)));
}
