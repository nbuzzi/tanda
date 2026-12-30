//! A field for one line of text. The program keeps the text. The cursor, the selection and how far the text is moved are kept here.
//!
//! Places in the text are counted in characters, never in bytes, so every text can be cut there.
use crate::controls::outline;
use crate::{Kind, Ui, MAX_TEXT};
use tanda_window::{text_size, Canvas, Key, Rect};

/// The byte at which a character begins, or the end
fn byte(text: &str, character: usize) -> usize {
    text.char_indices().nth(character).map_or(text.len(), |(at, _)| at)
}

/// How wide the first characters are when they are drawn
fn before(text: &str, size: f64, characters: usize) -> f64 {
    text_size(size, &text[..byte(text, characters)]).0
}

/// The place between two characters that is nearest to so many pixels from the start
fn nearest(text: &str, size: f64, x: f64) -> usize {
    let (mut low, mut high) = (0, text.chars().count());
    // The last place that does not lie right of x
    while low < high {
        let middle = (low + high).div_ceil(2);
        if before(text, size, middle) <= x {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    let here = before(text, size, low);
    let next = before(text, size, low + 1);
    if next > here && x - here > next - x {
        low + 1
    } else {
        low
    }
}

impl Ui {
    /// Gives the text as it is after what the user typed in this frame. `id` names the field and is not shown. Characters that cannot be
    /// seen in one line, such as line ends and tabs, are taken out of `text`, and what lies behind `MAX_TEXT` characters is cut.
    ///
    /// With the keyboard: typed text, Left, Right, Home, End, Backspace and Delete, all of them again while held, Shift with the first
    /// four to select, and Ctrl+A to select everything. The mouse puts the cursor and drags a selection.
    pub fn field(&mut self, canvas: &mut Canvas, id: &str, text: &str) -> String {
        let mut value: String = text.chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect();
        if !self.enter(canvas) {
            return value;
        }
        let (t, id) = (self.theme, self.id(Kind::Field, id));
        let Some(rect) = self.layout.place(t.width, self.line_height()) else { return value };
        let touch = self.touch(id, rect, true);
        let mut s = self.state(id);
        let mut count = value.chars().count();
        (s.cursor, s.anchor) = (s.cursor.min(count), s.anchor.min(count));
        let inner = Rect::new(rect.x + t.padding, rect.y, (rect.width - 2.0 * t.padding).max(0.0), rect.height);
        if touch.focused {
            let (before_cursor, before_anchor, length) = (s.cursor, s.anchor, value.len());
            let shift = self.shift();
            // Ctrl and Alt together are AltGr, which types letters
            let control = self.with([Key::ControlLeft, Key::ControlRight]) && !self.with([Key::AltLeft, Key::AltRight]);
            if touch.began || touch.held {
                s.cursor = nearest(&value, t.text_size, self.input.mouse().0 - inner.x + s.scroll);
                if touch.began && !shift {
                    s.anchor = s.cursor;
                }
            } else if !s.flag {
                // The keyboard came with Tab: everything is selected, as fields do it elsewhere
                (s.anchor, s.cursor) = (0, count);
            }
            if control && self.input.pressed(Key::A) {
                (s.anchor, s.cursor) = (0, count);
            }
            let go = |s: &mut crate::State, to: usize| {
                s.cursor = to;
                if !shift {
                    s.anchor = to;
                }
            };
            // Without Shift an arrow leaves a selection at its end, and with nothing selected it moves by one
            let ends = |s: &crate::State| (s.cursor.min(s.anchor), s.cursor.max(s.anchor), s.cursor == s.anchor || shift);
            if self.stroke(Key::Left) {
                let (first, _, step) = ends(&s);
                let to = if step { s.cursor.saturating_sub(1) } else { first };
                go(&mut s, to);
            }
            if self.stroke(Key::Right) {
                let (_, last, step) = ends(&s);
                let to = if step { (s.cursor + 1).min(count) } else { last };
                go(&mut s, to);
            }
            if self.stroke(Key::Home) {
                go(&mut s, 0);
            }
            if self.stroke(Key::End) {
                go(&mut s, count);
            }
            let remove = |s: &mut crate::State, value: &mut String, from: usize, to: usize| {
                value.replace_range(byte(value, from)..byte(value, to), "");
                (s.cursor, s.anchor) = (from, from);
            };
            let (first, last) = (s.cursor.min(s.anchor), s.cursor.max(s.anchor));
            if self.stroke(Key::Backspace) {
                remove(&mut s, &mut value, if first == last { first.saturating_sub(1) } else { first }, last);
            } else if self.stroke(Key::Delete) {
                remove(&mut s, &mut value, first, if first == last { (last + 1).min(count) } else { last });
            }
            let typed = self.input.text();
            if typed.chars().any(|c| !c.is_control()) {
                let (first, last) = (s.cursor.min(s.anchor), s.cursor.max(s.anchor));
                remove(&mut s, &mut value, first, last);
                let room = MAX_TEXT.saturating_sub(value.chars().count());
                let new: String = typed.chars().filter(|c| !c.is_control()).take(room).collect();
                value.insert_str(byte(&value, first), &new);
                s.cursor = first + new.chars().count();
                s.anchor = s.cursor;
            }
            count = value.chars().count();
            if (s.cursor, s.anchor, value.len()) != (before_cursor, before_anchor, length) {
                s.blink = 0.0;
            } else {
                s.blink = (s.blink + self.seconds) % (2.0 * t.blink).max(f64::MIN_POSITIVE);
            }
        }
        s.flag = touch.focused;
        (s.cursor, s.anchor) = (s.cursor.min(count), s.anchor.min(count));

        // The cursor stays inside, and no room is left empty at the right while text hides at the left
        let at = before(&value, t.text_size, s.cursor);
        let whole = text_size(t.text_size, &value).0;
        s.scroll = s.scroll.min((whole - inner.width).max(0.0)).max(at - inner.width).min(at).max(0.0);
        self.keep(id, s);

        let (ink, line) = self.inks();
        canvas.rect(rect, if self.enabled { t.surface } else { t.background });
        outline(canvas, rect, t.border, line);
        let (left, top) = (inner.x - s.scroll, rect.y + t.padding);
        // One pixel more, for a cursor behind the last letter that fits
        canvas.clip(Some(Rect::new(inner.x, rect.y + t.border, inner.width + 1.0, rect.height - 2.0 * t.border)));
        canvas.text(left, top, t.text_size, &value, ink);
        // Letters have widths of any fraction, and a cursor between two pixels would be two pale ones.
        let pixel = |x: f64| (left + x).round();
        if touch.focused {
            let (first, last) = (s.cursor.min(s.anchor), s.cursor.max(s.anchor));
            if first != last {
                let (from, to) = (pixel(before(&value, t.text_size, first)), pixel(before(&value, t.text_size, last)));
                let from = from.max(inner.x);
                let to = to.min(inner.x + inner.width + 1.0);
                canvas.rect(Rect::new(from, top - 2.0, to - from, t.text_size + 4.0), t.accent);
                canvas.clip(Some(Rect::new(from, rect.y + t.border, to - from, rect.height - 2.0 * t.border)));
                canvas.text(left, top, t.text_size, &value, t.on_accent);
            } else if s.blink < t.blink {
                canvas.rect(Rect::new(pixel(at), top - 2.0, 1.0, t.text_size + 4.0), ink);
            }
        }
        canvas.clip(None);
        if touch.focused {
            self.ring(canvas, rect);
        }
        value
    }
}
