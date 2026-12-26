//! How controls look: every size and color in one place, with a light and a dark default.
use tanda_window::Color;

/// Sizes are pixels of the canvas. A program may change any of them between two frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    /// The height of a line of text. The font of the canvas is sharpest at 12, 24 and 36.
    pub text_size: f64,
    /// Between the border of a control and what is inside, and inside of a panel
    pub padding: f64,
    /// Between two controls
    pub gap: f64,
    /// The width of a field, a slider, a list or a progress bar in a row, and of a column in a row
    pub width: f64,
    /// How many rows of a list are seen when no height was said
    pub rows: f64,
    /// The width of the line around a control
    pub border: f64,
    /// The width of the line around the control that has the keyboard
    pub ring: f64,
    /// The width of the bar at the right of a list
    pub bar: f64,
    /// The seconds for which the cursor of a field is seen, and then not seen
    pub blink: f64,
    /// What a program clears the canvas with
    pub background: Color,
    /// Behind text that can be changed: fields, lists, boxes
    pub surface: Color,
    /// A button, and the same under the mouse and pressed
    pub face: Color,
    pub face_hot: Color,
    pub face_down: Color,
    pub text: Color,
    /// Text and lines of a control that is disabled
    pub dim: Color,
    pub line: Color,
    /// The ring of the focus, what is selected, and what is filled in a slider or a progress bar
    pub accent: Color,
    /// Text on the accent
    pub on_accent: Color,
}

impl Theme {
    pub const fn light() -> Theme {
        Theme {
            text_size: 12.0,
            padding: 6.0,
            gap: 6.0,
            width: 180.0,
            rows: 6.0,
            border: 1.0,
            ring: 2.0,
            bar: 10.0,
            blink: 0.5,
            background: Color::rgb(240, 240, 240),
            surface: Color::rgb(255, 255, 255),
            face: Color::rgb(225, 225, 225),
            face_hot: Color::rgb(210, 225, 245),
            face_down: Color::rgb(170, 200, 240),
            text: Color::rgb(20, 20, 20),
            dim: Color::rgb(160, 160, 160),
            line: Color::rgb(120, 120, 120),
            accent: Color::rgb(0, 100, 210),
            on_accent: Color::rgb(255, 255, 255),
        }
    }

    pub const fn dark() -> Theme {
        Theme {
            background: Color::rgb(32, 32, 36),
            surface: Color::rgb(20, 20, 22),
            face: Color::rgb(60, 60, 66),
            face_hot: Color::rgb(70, 80, 100),
            face_down: Color::rgb(50, 90, 150),
            text: Color::rgb(235, 235, 235),
            dim: Color::rgb(110, 110, 116),
            line: Color::rgb(130, 130, 138),
            accent: Color::rgb(90, 160, 255),
            on_accent: Color::rgb(10, 10, 10),
            ..Theme::light()
        }
    }

    /// The same with every size that is no number, or outside of 0 to `MAX_SIZE`, taken from the light theme
    pub(crate) fn safe(self) -> Theme {
        let base = Theme::light();
        let good = |size: f64, or: f64, least: f64| if size.is_finite() && (least..=MAX_SIZE).contains(&size) { size } else { or };
        Theme {
            text_size: good(self.text_size, base.text_size, 1.0),
            padding: good(self.padding, base.padding, 0.0),
            gap: good(self.gap, base.gap, 0.0),
            width: good(self.width, base.width, 0.0),
            rows: good(self.rows, base.rows, 1.0),
            border: good(self.border, base.border, 0.0),
            ring: good(self.ring, base.ring, 0.0),
            bar: good(self.bar, base.bar, 0.0),
            blink: good(self.blink, base.blink, 0.0),
            ..self
        }
    }
}

impl Default for Theme {
    fn default() -> Theme {
        Theme::light()
    }
}

/// The biggest size of a theme
pub const MAX_SIZE: f64 = 1000.0;
