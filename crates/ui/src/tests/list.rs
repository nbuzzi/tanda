//! The list: what is selected, what is seen, and that a long one costs no more than a short one.
use super::*;
use crate::MAX_ROWS;
use std::cell::Cell;

/// The list lies here: six rows of 18 pixels from 51 on, between the lines at 50 and 159
const LIST: Rect = Rect::new(100.0, 50.0, 100.0, 110.0);

fn list<'a, S: AsRef<str>>(rows: &'a [S], selected: Option<usize>) -> impl FnOnce(&mut Ui, &mut Canvas) -> Option<usize> + 'a {
    move |ui, canvas| {
        ui.at(LIST);
        ui.list(canvas, "rows", rows, selected)
    }
}

/// A click on the row that is seen at this place, counted from the top
fn click(row: u32) -> [Event; 3] {
    [to(110.0, 55.0 + 18.0 * f64::from(row)), DOWN, UP]
}

fn names(count: usize) -> Vec<String> {
    (0..count).map(|i| format!("Row {i}")).collect()
}

/// A row that counts how often its text is asked for
struct Counted<'a>(&'a Cell<usize>);

impl AsRef<str> for Counted<'_> {
    fn as_ref(&self) -> &str {
        self.0.set(self.0.get() + 1);
        "a row"
    }
}

#[test]
fn a_list_of_ten_thousand_rows_looks_only_at_the_rows_that_are_seen() {
    let mut d = desk();
    let asked = Cell::new(0);
    let rows: Vec<Counted> = (0..10_000).map(|_| Counted(&asked)).collect();
    d.frame(&[], list(&rows, None));
    assert_eq!(asked.replace(0), 6);
    // In the middle, where the selection is brought into sight
    assert_eq!(d.frame(&[], list(&rows, Some(5000))), Some(5000));
    assert_eq!(asked.replace(0), 6);
    // Half a row further, a seventh one is seen in part
    d.frame(&[to(110.0, 60.0), Event::Wheel { x: 0.0, y: 0.5 / 3.0 }], list(&rows, Some(5000)));
    assert_eq!(asked.replace(0), 7);
    d.frame(&key(Key::End), list(&rows, Some(5000)));
    assert_eq!(asked.replace(0), 7);
}

#[test]
fn a_click_selects_the_row_under_the_mouse() {
    let (mut d, rows, t) = (desk(), names(4), light());
    assert_eq!(d.frame(&[], list(&rows, None)), None);
    assert_eq!(d.frame(&click(2), list(&rows, None)), Some(2));
    assert_eq!(d.frame(&click(0), list(&rows, Some(2))), Some(0));
    // Below the last row there is nothing to select
    assert_eq!(d.frame(&click(5), list(&rows, Some(0))), Some(0));
    // The selected row has the accent, the others the color behind text
    d.frame(&[], list(&rows, Some(1)));
    assert_eq!((d.pixel(102, 52), d.pixel(102, 70), d.pixel(197, 86), d.pixel(102, 88)), (t.surface, t.accent, t.accent, t.surface));
    assert_eq!((d.pixel(100, 50), d.pixel(199, 159), d.pixel(200, 100)), (t.line, t.line, t.accent));
    // A number that no row has is none
    assert_eq!(d.frame(&[], list(&rows, Some(4))), None);
    assert_eq!(d.frame(&[], list(&rows, Some(usize::MAX))), None);
}

#[test]
fn the_keys_move_the_selection_and_keep_it_in_sight() {
    let (mut d, rows) = (desk(), names(100));
    let mut at = d.frame(&click(4), list(&rows, None));
    let press = |d: &mut Desk, k: Key, at: Option<usize>| d.frame(&key(k), list(&rows, at));
    for (k, expected) in [
        (Key::Down, 5),
        (Key::Down, 6),
        (Key::Up, 5),
        (Key::PageDown, 11),
        (Key::PageUp, 5),
        (Key::PageUp, 0),
        (Key::Up, 0),
        (Key::End, 99),
        (Key::Down, 99),
        (Key::PageDown, 99),
        (Key::Home, 0),
    ] {
        at = press(&mut d, k, at);
        assert_eq!(at, Some(expected), "{k:?}");
    }
    // After End the last rows are seen: the one at the bottom is the last
    press(&mut d, Key::End, at);
    assert_eq!(d.frame(&click(5), list(&rows, Some(99))), Some(99));
    assert_eq!(d.frame(&click(0), list(&rows, Some(99))), Some(94));
    // With nothing selected, Down takes the first row
    let mut d = desk();
    d.frame(&[], list(&rows, None));
    d.frame(&key(Key::Tab), list(&rows, None));
    assert_eq!(d.frame(&key(Key::Down), list(&rows, None)), Some(0));
    // A held key goes on
    assert_eq!(d.timed(&[Event::KeyDown(Key::Down)], 0.0, list(&rows, Some(0))).0, Some(1));
    assert_eq!(d.timed(&[], 0.5, list(&rows, Some(1))).0, Some(2));
    // An empty list has nothing to select
    let none: [&str; 0] = [];
    assert_eq!(d.frame(&key(Key::Down), list(&none, None)), None);
    assert_eq!(d.frame(&click(0), list(&none, Some(0))), None);
}

#[test]
fn the_wheel_and_the_bar_move_the_rows_and_not_the_selection() {
    let (mut d, rows) = (desk(), names(10_000));
    d.frame(&[], list(&rows, None));
    // One step down are three rows
    assert_eq!(d.frame(&[to(110.0, 60.0), Event::Wheel { x: 0.0, y: -1.0 }], list(&rows, None)), None);
    assert_eq!(d.frame(&click(0), list(&rows, None)), Some(3));
    // Never above the first row, and not while the mouse is somewhere else
    d.frame(&[to(110.0, 60.0), Event::Wheel { x: 0.0, y: 50.0 }], list(&rows, Some(3)));
    assert_eq!(d.frame(&click(0), list(&rows, Some(3))), Some(0));
    d.frame(&[to(10.0, 10.0), Event::Wheel { x: 0.0, y: -5.0 }], list(&rows, Some(0)));
    assert_eq!(d.frame(&click(0), list(&rows, Some(0))), Some(0));
    // The bar, dragged to its end and to its middle. It selects nothing.
    assert_eq!(d.frame(&[to(195.0, 60.0), DOWN], list(&rows, Some(0))), Some(0));
    assert_eq!(d.frame(&[to(300.0, 900.0)], list(&rows, Some(0))), Some(0));
    assert_eq!(d.frame(&[UP], list(&rows, Some(0))), Some(0));
    assert_eq!(d.frame(&click(5), list(&rows, Some(0))), Some(9999));
    d.frame(&[to(195.0, 105.0), DOWN, UP], list(&rows, Some(9999)));
    assert_eq!(d.frame(&click(0), list(&rows, Some(9999))), Some(4997));
}

#[test]
fn a_selection_that_the_program_changes_is_brought_into_sight() {
    let (mut d, rows) = (desk(), names(100));
    d.frame(&[], list(&rows, Some(50)));
    assert_eq!(d.frame(&click(5), list(&rows, Some(50))), Some(50));
    d.frame(&[], list(&rows, Some(10)));
    assert_eq!(d.frame(&click(0), list(&rows, Some(10))), Some(10));
}

#[test]
fn rows_behind_the_limit_are_not_there() {
    let mut d = desk();
    let rows = vec!["ñ"; MAX_ROWS + 1];
    let (selected, met) = d.timed(&[], 0.0, list(&rows, Some(MAX_ROWS)));
    assert_eq!(selected, None);
    assert_eq!(met, Err(Error::Limit("a list has 1000001 rows, and at most 1000000 are shown".into())));
    let _ = d.timed(&key(Key::Tab), 0.0, list(&rows, None));
    assert_eq!(d.timed(&key(Key::End), 0.0, list(&rows, None)).0, Some(MAX_ROWS - 1));
    assert_eq!(d.timed(&click(5), 0.0, list(&rows, Some(MAX_ROWS - 1))).0, Some(MAX_ROWS - 1));
    // A row of any length is drawn inside of the list only
    let long = ["W".repeat(100_000)];
    d.frame(&[], list(&long, None));
    assert_eq!((d.pixel(199, 55), d.pixel(203, 60), d.pixel(96, 60)), (light().line, light().background, light().background));
}
