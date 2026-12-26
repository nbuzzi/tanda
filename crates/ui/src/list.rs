//! A list of rows with one that is selected. Only the rows that are seen are looked at, so a list may be long.
use crate::controls::outline;
use crate::{cut, inside, Kind, Ui, MAX_LABEL, MAX_ROWS};
use tanda_window::{Canvas, Key, Rect};

/// Where a key brings the selection: from this row, with so many rows on a page, and this last row
type Move = fn(usize, usize, usize) -> usize;

/// Rows that one step of the wheel moves
const WHEEL: f64 = 3.0;

impl Ui {
    /// Gives the row that is selected now, counted from 0. `id` names the list and is not shown. A number that no row has counts as
    /// none. The mouse selects a row, the wheel and the bar at the right move the rows, and with the keyboard Up, Down, Page Up, Page
    /// Down, Home and End move the selection, which always stays in sight when it changes. With none selected, End takes the last row and
    /// the others the first. Rows behind `MAX_ROWS` are not there.
    pub fn list<S: AsRef<str>>(&mut self, canvas: &mut Canvas, id: &str, rows: &[S], selected: Option<usize>) -> Option<usize> {
        if rows.len() > MAX_ROWS {
            self.note(format!("a list has {} rows, and at most {MAX_ROWS} are shown", rows.len()));
        }
        let rows = &rows[..rows.len().min(MAX_ROWS)];
        let mut selected = selected.filter(|row| *row < rows.len());
        if !self.enter(canvas) {
            return selected;
        }
        let (t, id) = (self.theme, self.id(Kind::List, id));
        let tall = t.text_size + t.padding;
        let Some(rect) = self.layout.place(t.width, t.rows * tall + 2.0 * t.border) else { return selected };
        let touch = self.touch(id, rect, true);
        let mut s = self.state(id);
        let view = Rect::new(rect.x + t.border, rect.y + t.border, rect.width - 2.0 * t.border, (rect.height - 2.0 * t.border).max(0.0));
        let most = (rows.len() as f64 * tall - view.height).max(0.0);
        let bar = Rect::new(view.x + view.width - t.bar, view.y, if most > 0.0 { t.bar } else { 0.0 }, view.height);
        let handle = (view.height * view.height / (most + view.height).max(1.0)).max(t.bar).min(view.height);
        let mouse = self.input.mouse();

        if touch.began {
            s.flag = inside(bar, mouse);
            if !s.flag {
                let row = ((mouse.1 - view.y + s.scroll) / tall).floor();
                if row >= 0.0 && (row as usize) < rows.len() {
                    selected = Some(row as usize);
                }
            }
        }
        if s.flag && (touch.began || touch.held) && view.height > handle {
            s.scroll = (mouse.1 - bar.y - handle / 2.0) / (view.height - handle) * most;
        }
        if !touch.held && !touch.began {
            s.flag = false;
        }
        if touch.hot {
            s.scroll -= self.input.wheel().1 * WHEEL * tall;
        }
        if touch.focused && !rows.is_empty() {
            let (last, page) = (rows.len() - 1, ((view.height / tall).floor() as usize).max(1));
            let moves: [(Key, Move); 6] = [
                (Key::Up, |at, _, _| at.saturating_sub(1)),
                (Key::Down, |at, _, last| (at + 1).min(last)),
                (Key::PageUp, |at, page, _| at.saturating_sub(page)),
                (Key::PageDown, |at, page, last| at.saturating_add(page).min(last)),
                (Key::Home, |_, _, _| 0),
                (Key::End, |_, _, last| last),
            ];
            for (key, to) in moves {
                if self.stroke(key) {
                    selected = Some(match selected {
                        Some(at) => to(at, page, last),
                        None if key == Key::End => last,
                        None => 0,
                    });
                }
            }
        }
        if let (true, Some(row)) = (selected != s.last, selected) {
            let top = row as f64 * tall;
            s.scroll = s.scroll.max(top + tall - view.height).min(top);
        }
        s.last = selected;
        s.scroll = if s.scroll.is_finite() { s.scroll.clamp(0.0, most) } else { 0.0 };
        self.keep(id, s);

        let (ink, line) = self.inks();
        canvas.rect(rect, if self.enabled { t.surface } else { t.background });
        let wide = view.width - bar.width;
        let first = (s.scroll / tall).floor() as usize;
        for (row, text) in rows.iter().enumerate().skip(first) {
            let top = view.y + row as f64 * tall - s.scroll;
            if top >= view.y + view.height {
                break;
            }
            canvas.clip(Some(Rect::new(view.x, top.max(view.y), wide, (top + tall).min(view.y + view.height) - top.max(view.y))));
            let chosen = selected == Some(row);
            if chosen {
                canvas.clear(if self.enabled { t.accent } else { t.dim });
            }
            let color = if chosen { t.on_accent } else { ink };
            canvas.text(view.x + t.padding, top + t.padding / 2.0, t.text_size, cut(text.as_ref(), MAX_LABEL), color);
        }
        canvas.clip(None);
        if most > 0.0 {
            canvas.rect(bar, t.background);
            let top = bar.y + s.scroll / most * (view.height - handle);
            canvas.rect(Rect::new(bar.x, top, bar.width, handle), if s.flag { t.face_down } else { line });
        }
        outline(canvas, rect, t.border, line);
        if touch.focused {
            self.ring(canvas, rect);
        }
        selected
    }
}
