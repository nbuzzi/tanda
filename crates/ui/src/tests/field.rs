//! The text field, key by key.
use super::*;
use crate::MAX_TEXT;

/// A field that keeps its text as a program would
struct Form {
    desk: Desk,
    text: String,
}

fn form(text: &str) -> Form {
    let mut form = Form { desk: desk(), text: text.into() };
    // The field is at 100 to 200, and its text begins at 106. The click puts the cursor behind the text.
    form.after(&[to(190.0, 110.0), DOWN, UP]);
    form
}

impl Form {
    fn timed(&mut self, events: &[Event], seconds: f64) -> &str {
        let text = std::mem::take(&mut self.text);
        self.text = self
            .desk
            .timed(events, seconds, |ui, canvas| {
                ui.at(PLACE);
                ui.field(canvas, "name", &text)
            })
            .0;
        &self.text
    }

    fn after(&mut self, events: &[Event]) -> &str {
        self.timed(events, 0.0)
    }

    fn keys(&mut self, keys: &[Key]) -> &str {
        for k in keys {
            self.after(&key(*k));
        }
        &self.text
    }

    fn with(&mut self, held: Key, keys: &[Key]) -> &str {
        self.after(&[Event::KeyDown(held)]);
        self.keys(keys);
        self.after(&[Event::KeyUp(held)])
    }
}

#[test]
fn text_that_is_not_ascii_is_typed_and_deleted() {
    let mut f = form("");
    assert_eq!(f.after(&typed("a")), "a");
    assert_eq!(f.after(&typed("ñ")), "añ");
    assert_eq!(f.keys(&[Key::Backspace]), "a");
    assert_eq!(f.keys(&[Key::Backspace]), "");
    assert_eq!(f.keys(&[Key::Backspace, Key::Delete]), "");
    assert_eq!(f.after(&typed("日本語 €😀")), "日本語 €😀");
    assert_eq!(f.keys(&[Key::Left, Key::Backspace]), "日本語 😀");
    assert_eq!(f.keys(&[Key::Delete]), "日本語 ");
    assert_eq!(f.keys(&[Key::Delete]), "日本語 ");
}

#[test]
fn a_field_without_the_keyboard_ignores_what_is_typed() {
    let mut f = Form { desk: desk(), text: "x".into() };
    assert_eq!(f.after(&typed("abc")), "x");
    assert_eq!(f.keys(&[Key::Backspace, Key::Delete]), "x");
}

#[test]
fn the_arrows_home_and_end_move_the_cursor() {
    let mut f = form("abc");
    f.keys(&[Key::Left]);
    assert_eq!(f.after(&typed("1")), "ab1c");
    f.keys(&[Key::Home]);
    assert_eq!(f.after(&typed("2")), "2ab1c");
    f.keys(&[Key::Right, Key::Right]);
    assert_eq!(f.after(&typed("3")), "2ab31c");
    f.keys(&[Key::End, Key::Right, Key::Right]);
    assert_eq!(f.after(&typed("4")), "2ab31c4");
    f.keys(&[Key::Home, Key::Left]);
    assert_eq!(f.keys(&[Key::Backspace]), "2ab31c4");
    assert_eq!(f.keys(&[Key::Delete]), "ab31c4");
}

#[test]
fn shift_selects_and_what_is_typed_takes_the_place_of_the_selection() {
    let mut f = form("hello world");
    f.with(Key::ShiftLeft, &[Key::Left, Key::Left, Key::Left, Key::Left, Key::Left]);
    assert_eq!(f.after(&typed("ñu")), "hello ñu");
    f.with(Key::ShiftRight, &[Key::Home]);
    assert_eq!(f.keys(&[Key::Backspace]), "");
    f.after(&typed("abcdef"));
    f.keys(&[Key::Home, Key::Right]);
    f.with(Key::ShiftLeft, &[Key::Right, Key::Right, Key::Right, Key::Left]);
    assert_eq!(f.keys(&[Key::Delete]), "adef");
    // Without Shift an arrow goes to the end of the selection and selects nothing
    f.with(Key::ShiftLeft, &[Key::End]);
    f.keys(&[Key::Left]);
    assert_eq!(f.after(&typed("-")), "a-def");
    f.with(Key::ShiftLeft, &[Key::End]);
    f.keys(&[Key::Right]);
    assert_eq!(f.after(&typed("+")), "a-def+");
}

#[test]
fn ctrl_a_selects_everything_and_so_does_coming_with_tab() {
    let mut f = form("one two");
    f.with(Key::ControlLeft, &[Key::A]);
    assert_eq!(f.after(&typed("x")), "x");
    // AltGr is Ctrl and Alt together, and types letters
    f.after(&[Event::KeyDown(Key::ControlLeft), Event::KeyDown(Key::AltRight)]);
    assert_eq!(f.after(&[Event::KeyDown(Key::A), Event::Typed('€')]), "x€");
    f.after(&[Event::KeyUp(Key::ControlLeft), Event::KeyUp(Key::AltRight), Event::KeyUp(Key::A)]);
    assert_eq!(f.after(&typed("y")), "x€y");

    let mut f = Form { desk: desk(), text: "old".into() };
    f.after(&[]);
    f.keys(&[Key::Tab]);
    assert_eq!(f.after(&typed("new")), "new");
}

#[test]
fn the_mouse_puts_the_cursor_and_drags_a_selection() {
    // Each letter is 6 wide, from 106 on
    let mut f = form("abcdef");
    f.after(&[to(119.0, 110.0), DOWN, UP]);
    assert_eq!(f.after(&typed("1")), "ab1cdef");
    // Nearer to the next place
    f.after(&[to(110.0, 110.0), DOWN, UP]);
    assert_eq!(f.after(&typed("2")), "a2b1cdef");
    // Left of the text, and right of it
    f.after(&[to(101.0, 110.0), DOWN, UP]);
    assert_eq!(f.after(&typed("3")), "3a2b1cdef");
    f.after(&[to(199.0, 110.0), DOWN, UP]);
    assert_eq!(f.after(&typed("4")), "3a2b1cdef4");
    // Down behind the first letter, and up behind the third, also outside of the field
    f.after(&[to(112.0, 110.0), DOWN]);
    f.after(&[to(124.0, 300.0)]);
    f.after(&[UP]);
    assert_eq!(f.after(&typed("-")), "3-b1cdef4");
}

#[test]
fn a_field_takes_no_more_than_its_limit_and_no_characters_that_cannot_be_seen() {
    let mut f = form("");
    assert_eq!(f.after(&typed("a\tb\nc\u{7f}\u{1b}")), "abc");
    f.text = "one\r\ntwo\tthree\u{0}".into();
    assert_eq!(f.after(&[]), "onetwothree");

    f.text = "ñ".repeat(MAX_TEXT + 1);
    assert_eq!(f.after(&[]).chars().count(), MAX_TEXT);
    f.keys(&[Key::End]);
    assert_eq!(f.after(&typed("abc")).chars().count(), MAX_TEXT);
    assert!(f.text.ends_with('ñ'));
    f.keys(&[Key::Backspace, Key::Backspace]);
    assert_eq!(f.after(&typed("abc")).chars().count(), MAX_TEXT);
    assert!(f.text.ends_with("ñab"));
    // A text that the program makes shorter does not leave the cursor outside
    f.text = "é".into();
    assert_eq!(f.after(&typed("!")), "é!");
    f.text = String::new();
    assert_eq!(f.keys(&[Key::Backspace, Key::Left, Key::Delete]), "");
}

#[test]
fn a_key_that_is_held_counts_again_after_a_while() {
    let mut f = form("abcdefgh");
    assert_eq!(f.timed(&[Event::KeyDown(Key::Backspace)], 0.0), "abcdefg");
    assert_eq!(f.timed(&[], 0.3), "abcdefg");
    assert_eq!(f.timed(&[], 0.2), "abcdef");
    assert_eq!(f.timed(&[], 0.01), "abcdef");
    assert_eq!(f.timed(&[], 0.05), "abcde");
    // A long frame is one more, not many
    assert_eq!(f.timed(&[], 30.0), "abcd");
    assert_eq!(f.timed(&[Event::KeyUp(Key::Backspace)], 1.0), "abcd");
    assert_eq!(f.timed(&[], 1.0), "abcd");
    // Time that is no number does not count
    f.timed(&[Event::KeyDown(Key::Backspace)], f64::NAN);
    assert_eq!(f.timed(&[], f64::NAN), "abc");
    assert_eq!(f.timed(&[], -5.0), "abc");
    assert_eq!(f.timed(&[], f64::INFINITY), "abc");
}

/// Is the cursor drawn in this column? It is one pixel wide and higher than the letters.
fn cursor(f: &mut Form, x: u32) -> bool {
    let ink = light().text;
    (104..120).all(|y| f.desk.pixel(x, y) == ink)
}

/// The columns behind "a" and behind "ab": the text begins at 106, "a" is 5.7 wide and "b" 6.2.
const BEHIND_A: u32 = 112;
const BEHIND_AB: u32 = 118;

#[test]
fn the_cursor_blinks_with_the_time_that_comes_in_and_is_seen_after_each_key() {
    let mut f = form("ab");
    assert!(cursor(&mut f, BEHIND_AB));
    f.timed(&[], 0.4);
    assert!(cursor(&mut f, BEHIND_AB));
    f.timed(&[], 0.2);
    assert!(!cursor(&mut f, BEHIND_AB));
    f.timed(&[], 0.5);
    assert!(cursor(&mut f, BEHIND_AB));
    f.timed(&[], 0.5);
    assert!(!cursor(&mut f, BEHIND_AB));
    f.timed(&key(Key::Left), 0.1);
    assert!(cursor(&mut f, BEHIND_A) && !cursor(&mut f, BEHIND_AB));
    // Without the keyboard there is none
    f.timed(&[to(10.0, 10.0), DOWN, UP], 0.0);
    f.timed(&[], 0.0);
    assert!(!cursor(&mut f, BEHIND_A));
}

#[test]
fn the_field_with_the_keyboard_has_a_ring_and_what_is_selected_has_the_accent() {
    let (mut f, t) = (form("abcd"), light());
    assert_eq!((f.desk.pixel(99, 110), f.desk.pixel(98, 99), f.desk.pixel(201, 125)), (t.accent, t.accent, t.accent));
    assert_eq!((f.desk.pixel(97, 110), f.desk.pixel(101, 101)), (t.background, t.surface));
    f.with(Key::ShiftLeft, &[Key::Left, Key::Left]);
    // The last two letters, from 118 to 129
    assert_eq!(
        (f.desk.pixel(117, 105), f.desk.pixel(118, 105), f.desk.pixel(128, 105), f.desk.pixel(129, 105)),
        (t.surface, t.accent, t.accent, t.surface)
    );
    f.after(&[to(10.0, 10.0), DOWN, UP]);
    f.after(&[]);
    assert_eq!((f.desk.pixel(99, 110), f.desk.pixel(118, 105)), (t.background, t.surface));
}

#[test]
fn a_text_that_is_longer_than_the_field_moves_so_that_the_cursor_is_seen() {
    // 88 pixels inside: 14 letters fit, and 30 are there
    let mut f = form(&"m".repeat(30));
    f.keys(&[Key::End]);
    let t = light();
    // Nothing is drawn over the border or outside
    assert_eq!((f.desk.pixel(100, 110), f.desk.pixel(199, 110), f.desk.pixel(203, 110)), (t.line, t.line, t.background));
    // The cursor is at the right end, and at the left one after Home
    assert!((104..120).all(|y| f.desk.pixel(194, y) == t.text));
    f.keys(&[Key::Home]);
    assert!(cursor(&mut f, 106));
    assert_eq!(f.after(&typed("x")), format!("x{}", "m".repeat(30)));
}
