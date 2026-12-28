//! The mouse of a 3D window: where it is, how far it went, and its buttons, between two frames.
use crate::input::Button;

fn bit(button: Button) -> u8 {
    1 << button as u8
}

/// What the thread of a window writes, and a program takes once for each frame
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Pointer {
    /// In pixels, from the left upper corner of the inside
    pub at: (f32, f32),
    /// How far it went since the last frame. Only counted while it is held.
    pub moved: (f32, f32),
    down: u8,
    clicked: u8,
}

impl Pointer {
    pub fn button(&mut self, button: Button, down: bool) {
        if down {
            self.clicked |= bit(button);
            self.down |= bit(button);
        } else {
            self.down &= !bit(button);
        }
    }

    pub fn is_down(&self, button: Button) -> bool {
        self.down & bit(button) != 0
    }

    pub fn is_clicked(&self, button: Button) -> bool {
        self.clicked & bit(button) != 0
    }

    #[cfg(any(windows, test))]
    pub fn is_any_down(&self) -> bool {
        self.down != 0
    }

    /// All buttons are up: the window does not hear of them any more.
    pub fn let_go(&mut self) {
        self.down = 0;
    }

    /// The system says that the mouse is here. While it is held, `middle` is where the window puts it back to, so that it never comes to an
    /// edge. The answer says whether that is due. The system tells about a mouse that was put back as about any other, so arriving in the
    /// middle is no movement.
    pub fn go(&mut self, x: f32, y: f32, middle: Option<(f32, f32)>) -> bool {
        let before = std::mem::replace(&mut self.at, (x, y));
        let Some(middle) = middle else { return false };
        if (x, y) == middle {
            return false;
        }
        self.moved.0 += x - before.0;
        self.moved.1 += y - before.1;
        (x - middle.0).abs() > middle.0 / 2.0 || (y - middle.1).abs() > middle.1 / 2.0
    }

    /// For one frame. What was counted begins again.
    pub fn take(&mut self) -> Pointer {
        let now = *self;
        self.moved = (0.0, 0.0);
        self.clicked = 0;
        now
    }
}

/// The pixel in the middle of a window, where a held mouse is put
pub(crate) fn middle(width: u32, height: u32) -> (f32, f32) {
    ((width / 2) as f32, (height / 2) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_mouse_goes_on_beyond_the_edge() {
        let mut p = Pointer::default();
        assert!(!p.go(30.0, 40.0, None));
        assert_eq!((p.at, p.moved), ((30.0, 40.0), (0.0, 0.0)), "free: only its place counts");
        let middle = middle(201, 100);
        assert_eq!(middle, (100.0, 50.0));
        // It is put into the middle, and that is no movement.
        assert!(!p.go(100.0, 50.0, Some(middle)));
        assert!(!p.go(120.0, 45.0, Some(middle)));
        assert!(!p.go(140.0, 45.0, Some(middle)));
        assert_eq!(p.moved, (40.0, -5.0));
        // Far from the middle, so the window puts it back. One more movement comes before that is done.
        assert!(p.go(160.0, 45.0, Some(middle)));
        assert!(p.go(165.0, 45.0, Some(middle)));
        assert!(!p.go(100.0, 50.0, Some(middle)));
        assert!(!p.go(110.0, 50.0, Some(middle)));
        assert_eq!(p.take().moved, (75.0, -5.0));
        assert_eq!(p.take().moved, (0.0, 0.0));
    }

    #[test]
    fn a_click_between_two_frames_is_not_lost() {
        let mut p = Pointer::default();
        p.button(Button::Left, true);
        p.button(Button::Left, false);
        p.button(Button::Right, true);
        let frame = p.take();
        assert!(frame.is_clicked(Button::Left) && !frame.is_down(Button::Left));
        assert!(frame.is_clicked(Button::Right) && frame.is_down(Button::Right) && !frame.is_down(Button::Middle));
        let next = p.take();
        assert!(!next.is_clicked(Button::Right) && next.is_down(Button::Right));
        p.let_go();
        assert!(!p.is_any_down());
    }
}
