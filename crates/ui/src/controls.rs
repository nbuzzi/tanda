//! The simple controls: label, button, checkbox, choice of one, slider, progress bar and panel. Each one is called once in a frame,
//! draws itself, and gives back the value that the program keeps.
use crate::{cut, Kind, Ui, MAX_LABEL, MAX_OPTIONS};
use tanda_window::{text_size, Canvas, Color, Key, Rect};

/// A line of this width along the inside of the border of a rectangle
pub(crate) fn outline(canvas: &mut Canvas, r: Rect, width: f64, color: Color) {
    let width = width.min(r.width / 2.0).min(r.height / 2.0);
    if width <= 0.0 {
        return;
    }
    canvas.rect(Rect::new(r.x, r.y, r.width, width), color);
    canvas.rect(Rect::new(r.x, r.y + r.height - width, r.width, width), color);
    canvas.rect(Rect::new(r.x, r.y + width, width, r.height - 2.0 * width), color);
    canvas.rect(Rect::new(r.x + r.width - width, r.y + width, width, r.height - 2.0 * width), color);
}

/// Text that is cut at the borders of a rectangle. After it the whole canvas can be painted again.
pub(crate) fn text_in(canvas: &mut Canvas, part: Rect, x: f64, y: f64, size: f64, text: &str, color: Color) {
    canvas.clip(Some(part));
    canvas.text(x, y, size, text, color);
    canvas.clip(None);
}

impl Ui {
    /// The line around the control that has the keyboard, just outside of it
    pub(crate) fn ring(&self, canvas: &mut Canvas, r: Rect) {
        let width = self.theme.ring;
        outline(canvas, Rect::new(r.x - width, r.y - width, r.width + 2.0 * width, r.height + 2.0 * width), width, self.theme.accent);
    }

    /// The height of a control with one line of text
    pub(crate) fn line_height(&self) -> f64 {
        self.theme.text_size + 2.0 * self.theme.padding
    }

    /// The color of text and of lines, pale when disabled
    pub(crate) fn inks(&self) -> (Color, Color) {
        if self.enabled {
            (self.theme.text, self.theme.line)
        } else {
            (self.theme.dim, self.theme.dim)
        }
    }

    /// Text that the user cannot change. It may have several lines.
    pub fn label(&mut self, canvas: &mut Canvas, text: &str) {
        if !self.enter(canvas) {
            return;
        }
        let (text, t) = (cut(text, MAX_LABEL), self.theme);
        let (width, height) = text_size(t.text_size, text);
        let Some(rect) = self.layout.place(width, height + 2.0 * t.padding) else { return };
        text_in(canvas, rect, rect.x, rect.y + t.padding, t.text_size, text, self.inks().0);
    }

    /// `true` in the frame in which the user pressed it: the mouse went down and came up on it, or it has the keyboard and Enter or
    /// Space went down. The label is its id.
    pub fn button(&mut self, canvas: &mut Canvas, label: &str) -> bool {
        if !self.enter(canvas) {
            return false;
        }
        let (label, t) = (cut(label, MAX_LABEL), self.theme);
        let id = self.id(Kind::Button, label);
        let (width, _) = text_size(t.text_size, label);
        let Some(rect) = self.layout.place(width + 4.0 * t.padding, self.line_height()) else { return false };
        let touch = self.touch(id, rect, true);
        let face = match (self.enabled, touch.held && touch.hot, touch.hot) {
            (false, ..) => t.background,
            (_, true, _) => t.face_down,
            (_, _, true) => t.face_hot,
            _ => t.face,
        };
        let (ink, line) = self.inks();
        canvas.rect(rect, face);
        outline(canvas, rect, t.border, line);
        let left = rect.x + ((rect.width - width) / 2.0).max(t.padding).floor();
        text_in(canvas, rect, left, rect.y + t.padding, t.text_size, label, ink);
        if touch.focused {
            self.ring(canvas, rect);
        }
        touch.clicked || touch.focused && self.pressing()
    }

    /// A box with a tick. Gives the new value: the other one in the frame in which the user pressed it. The label is its id.
    pub fn checkbox(&mut self, canvas: &mut Canvas, label: &str, on: bool) -> bool {
        if !self.enter(canvas) {
            return on;
        }
        let (label, t) = (cut(label, MAX_LABEL), self.theme);
        let id = self.id(Kind::Checkbox, label);
        let (width, _) = text_size(t.text_size, label);
        let Some(rect) = self.layout.place(t.text_size + t.padding + width, self.line_height()) else { return on };
        let touch = self.touch(id, rect, true);
        let on = on ^ (touch.clicked || touch.focused && self.pressing());
        let (ink, line) = self.inks();
        let mark = Rect::new(rect.x, rect.y + t.padding, t.text_size, t.text_size);
        canvas.rect(
            mark,
            if !self.enabled {
                t.background
            } else if touch.hot {
                t.face_hot
            } else {
                t.surface
            },
        );
        outline(canvas, mark, t.border, line);
        if on {
            let room = (t.text_size / 4.0).floor();
            let color = if self.enabled { t.accent } else { t.dim };
            canvas.rect(Rect::new(mark.x + room, mark.y + room, mark.width - 2.0 * room, mark.height - 2.0 * room), color);
        }
        text_in(canvas, rect, rect.x + t.text_size + t.padding, rect.y + t.padding, t.text_size, label, ink);
        if touch.focused {
            self.ring(canvas, rect);
        }
        on
    }

    /// One of several: a round mark for each option, below each other in a column and beside each other in a row. Gives the number of
    /// the option that is chosen now, counted from 0. A number that no option has shows none as chosen and comes back as it is. Tab stops
    /// once at all of them, and the arrows move the choice.
    pub fn choice<S: AsRef<str>>(&mut self, canvas: &mut Canvas, id: &str, options: &[S], chosen: usize) -> usize {
        if options.len() > MAX_OPTIONS {
            self.note(format!("a choice has {} options, and at most {MAX_OPTIONS} are shown", options.len()));
        }
        let options = &options[..options.len().min(MAX_OPTIONS)];
        if options.is_empty() || !self.enter(canvas) {
            return chosen;
        }
        let (t, id) = (self.theme, self.id(Kind::Choice, id));
        let focused = self.enabled && self.stop(id);
        let mut chosen = chosen;
        if focused {
            let at = chosen.min(options.len());
            if self.stroke(Key::Up) || self.stroke(Key::Left) {
                chosen = at.saturating_sub(1).min(options.len() - 1);
            } else if self.stroke(Key::Down) || self.stroke(Key::Right) {
                chosen = if chosen < options.len() { (chosen + 1).min(options.len() - 1) } else { 0 };
            } else if self.pressing() && chosen >= options.len() {
                chosen = 0;
            }
        }
        let (ink, line) = self.inks();
        for (number, option) in options.iter().enumerate() {
            let label = cut(option.as_ref(), MAX_LABEL);
            let (width, _) = text_size(t.text_size, label);
            let Some(rect) = self.layout.place(t.text_size + t.padding + width, self.line_height()) else { continue };
            let touch = self.touch(crate::hash(id, &number.to_le_bytes()), rect, false);
            if touch.began {
                self.focus = Some(id);
                self.focus_seen = true;
            }
            if touch.clicked {
                chosen = number;
            }
            let (middle, radius) = ((rect.x + t.text_size / 2.0, rect.y + rect.height / 2.0), t.text_size / 2.0);
            canvas.circle(middle.0, middle.1, radius, line);
            let back = if !self.enabled {
                t.background
            } else if touch.hot {
                t.face_hot
            } else {
                t.surface
            };
            canvas.circle(middle.0, middle.1, radius - t.border, back);
            if chosen == number {
                canvas.circle(middle.0, middle.1, radius / 2.0, if self.enabled { t.accent } else { t.dim });
            }
            text_in(canvas, rect, rect.x + t.text_size + t.padding, rect.y + t.padding, t.text_size, label, ink);
            if self.focus == Some(id) && self.enabled && (chosen == number || chosen >= options.len() && number == 0) {
                self.ring(canvas, rect);
            }
        }
        chosen
    }

    /// A value between `low` and `high` that the mouse drags and the arrows move. With a `step` above 0 the user only reaches `low`
    /// and whole steps from it, and an arrow moves by one; with 0 an arrow moves by a hundredth of the way. Page Up and Page Down move
    /// ten times as far, Home and End go to the ends. Gives the new value, which always lies from `low` to `high`. Without `low` below
    /// `high` there is no slider, and the value comes back as it is.
    pub fn slider(&mut self, canvas: &mut Canvas, id: &str, value: f64, low: f64, high: f64, step: f64) -> f64 {
        if !(low < high && (high - low).is_finite()) {
            self.note("a slider needs two numbers, the first one below the second".into());
            return value;
        }
        let mut value = if value.is_nan() { low } else { value.clamp(low, high) };
        if !self.enter(canvas) {
            return value;
        }
        let (t, id) = (self.theme, self.id(Kind::Slider, id));
        let Some(rect) = self.layout.place(t.width, self.line_height()) else { return value };
        let touch = self.touch(id, rect, true);
        let step = if step.is_finite() && step > 0.0 { step } else { 0.0 };
        let snap = |v: f64| if step > 0.0 { (low + ((v - low) / step).round() * step).clamp(low, high) } else { v.clamp(low, high) };
        // The middle of the handle goes from one end of this to the other
        let handle = t.text_size.min(rect.width);
        let (left, way) = (rect.x + handle / 2.0, (rect.width - handle).max(1.0));
        if touch.began || touch.held {
            value = snap(low + ((self.input.mouse().0 - left) / way).clamp(0.0, 1.0) * (high - low));
        }
        if touch.focused {
            let small = if step > 0.0 { step } else { (high - low) / 100.0 };
            let moves = [
                (Key::Right, small),
                (Key::Up, small),
                (Key::Left, -small),
                (Key::Down, -small),
                (Key::PageUp, small * 10.0),
                (Key::PageDown, -small * 10.0),
            ];
            for (key, by) in moves {
                if self.stroke(key) {
                    value = snap(value + by);
                }
            }
            if self.stroke(Key::Home) {
                value = low;
            }
            if self.stroke(Key::End) {
                value = high;
            }
        }
        let (_, line) = self.inks();
        let at = left + (value - low) / (high - low) * way;
        let track = Rect::new(rect.x, rect.y + rect.height / 2.0 - 2.0, rect.width, 4.0);
        canvas.rect(track, if self.enabled { t.surface } else { t.background });
        canvas.rect(Rect::new(track.x, track.y, at - track.x, track.height), if self.enabled { t.accent } else { t.dim });
        outline(canvas, track, t.border, line);
        let knob = Rect::new(at - handle / 2.0, rect.y + t.padding / 2.0, handle, rect.height - t.padding);
        canvas.rect(
            knob,
            if !self.enabled {
                t.background
            } else if touch.held {
                t.face_down
            } else if touch.hot {
                t.face_hot
            } else {
                t.face
            },
        );
        outline(canvas, knob, t.border, line);
        if touch.focused {
            self.ring(canvas, rect);
        }
        value
    }

    /// How far something is, from 0 to 1. Anything else counts as the nearer end, and what is no number as 0.
    pub fn progress(&mut self, canvas: &mut Canvas, part: f64) {
        if !self.enter(canvas) {
            return;
        }
        let t = self.theme;
        let Some(rect) = self.layout.place(t.width, t.text_size) else { return };
        let part = if part.is_nan() { 0.0 } else { part.clamp(0.0, 1.0) };
        canvas.rect(rect, if self.enabled { t.surface } else { t.background });
        canvas.rect(Rect::new(rect.x, rect.y, rect.width * part, rect.height), if self.enabled { t.accent } else { t.dim });
        outline(canvas, rect, t.border, self.inks().1);
    }

    /// A column with a line around it and a title, until `end`. Controls inside have ids of their own: the same label in two panels
    /// is two controls.
    pub fn panel(&mut self, canvas: &mut Canvas, title: &str) {
        if !self.group(canvas) {
            return;
        }
        let (title, t) = (cut(title, MAX_LABEL), self.theme);
        let id = self.id(Kind::Panel, title);
        let head = if title.is_empty() { 0.0 } else { t.text_size + t.padding };
        self.layout.open(false, (t.padding, t.padding + head, t.padding), t.width, true);
        self.scopes.push(id);
        if let Some(g) = self.layout.groups.last() {
            let (x, y, width) = g.inside();
            text_in(canvas, Rect::new(x, y - head, width, head), x, y - head, t.text_size, title, self.inks().0);
        }
    }
}
