//! Where the next control goes: rows and columns inside of each other, so that a program computes no pixels.
//!
//! A column puts controls below each other, each as wide as the column. A row puts them beside each other, each as wide as it needs.
//! Nothing is measured ahead: a control gets its place when it is called, and a group knows its size when it ends.
use tanda_window::Rect;

/// A side that a program may say. No canvas is bigger.
pub(crate) const FAR: f64 = 100_000.0;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Group {
    row: bool,
    /// Where its first control goes, and how wide a column is
    x: f64,
    y: f64,
    width: f64,
    /// How far it is filled in its direction, and the biggest size across
    along: f64,
    across: f64,
    /// Room around the inside: left and right, above, below. For a panel.
    inset: (f64, f64, f64),
    /// At a place that the program said: the group around it does not move on
    free: bool,
    pub panel: bool,
}

impl Group {
    /// Where its inside begins, and how wide it is
    pub fn inside(&self) -> (f64, f64, f64) {
        (self.x, self.y, self.width)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Layout {
    pub groups: Vec<Group>,
    pub gap: f64,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub at: Option<Rect>,
}

/// A length that can be used: a number from 0 to `FAR`
pub(crate) fn length(value: f64) -> Option<f64> {
    (value.is_finite() && value >= 0.0).then(|| value.min(FAR))
}

impl Layout {
    /// A new frame: one column over the whole canvas
    pub fn start(&mut self, width: f64, padding: f64, gap: f64) {
        self.groups.clear();
        self.gap = gap;
        let inside = (width - 2.0 * padding).max(0.0);
        self.groups.push(Group {
            row: false,
            x: padding,
            y: padding,
            width: inside,
            along: 0.0,
            across: 0.0,
            inset: (0.0, 0.0, 0.0),
            free: true,
            panel: false,
        });
    }

    fn next(&self) -> (f64, f64, bool, f64) {
        match self.groups.last() {
            Some(g) if g.row => (g.x + g.along, g.y, true, (g.width - g.along).max(0.0)),
            Some(g) => (g.x, g.y + g.along, false, g.width),
            None => (0.0, 0.0, false, 0.0),
        }
    }

    fn advance(&mut self, width: f64, height: f64) {
        let gap = self.gap;
        if let Some(g) = self.groups.last_mut() {
            let (along, across) = if g.row { (width, height) } else { (height, width) };
            g.along += along + gap;
            g.across = g.across.max(across);
        }
    }

    /// The place of the next control, which would like this size. `None` when the program said a place that is no rectangle.
    /// A width that comes from the letters of a text is made whole, so that the borders of what follows stay sharp.
    pub fn place(&mut self, width: f64, height: f64) -> Option<Rect> {
        let (said_width, said_height) = (self.width.take(), self.height.take());
        if let Some(at) = self.at.take() {
            let good = at.x.is_finite() && at.y.is_finite() && at.x.abs() <= FAR && at.y.abs() <= FAR;
            return (good && length(at.width).is_some() && length(at.height).is_some()).then_some(at);
        }
        let (x, y, row, room) = self.next();
        let width = said_width.unwrap_or(if row { width.ceil() } else { room });
        let height = said_height.unwrap_or(height);
        self.advance(width, height);
        Some(Rect::new(x, y, width, height))
    }

    /// So much more room before the next control, in the direction of the group
    pub fn space(&mut self, length: f64) {
        if let Some(g) = self.groups.last_mut() {
            g.along += length;
        }
    }

    /// Opens a row or a column where the next control would go. `inset` is the room that a panel wants around its inside.
    pub fn open(&mut self, row: bool, inset: (f64, f64, f64), column_width: f64, panel: bool) {
        let (said, _) = (self.width.take(), self.height.take());
        let at = self.at.take().filter(|at| at.x.is_finite() && at.y.is_finite() && at.x.abs() <= FAR && at.y.abs() <= FAR);
        let (x, y, in_row, room) = self.next();
        let mut width = said.unwrap_or(if in_row && !row { column_width } else { room });
        let (mut x, mut y) = (x, y);
        if let Some(at) = at {
            (x, y) = (at.x, at.y);
            width = length(at.width).unwrap_or(width);
        }
        self.groups.push(Group {
            row,
            x: x + inset.0,
            y: y + inset.1,
            width: (width - 2.0 * inset.0).max(0.0),
            along: 0.0,
            across: 0.0,
            inset,
            free: at.is_some(),
            panel,
        });
    }

    /// Closes the innermost group and gives all that it took, when one is open. The first column of a frame stays.
    pub fn close(&mut self) -> Option<(Rect, bool)> {
        if self.groups.len() < 2 {
            return None;
        }
        let g = self.groups.pop()?;
        let along = (g.along - self.gap).max(0.0);
        let (width, height) = if g.row { (along, g.across) } else { (g.width, along) };
        let (width, height) = (width + 2.0 * g.inset.0, height + g.inset.1 + g.inset.2);
        // A row or column with nothing in it takes no room
        if !g.free && (g.along > 0.0 || g.panel) {
            self.advance(width, height);
        }
        Some((Rect::new(g.x - g.inset.0, g.y - g.inset.1, width, height), g.panel))
    }
}
