//! Where the window was the last time, and how large. The file is only a convenience: when it cannot be read, the window opens in the usual way.
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::{PhysicalPosition, PhysicalSize, WebviewWindow};

/// In points of the screen. The place and size are those of the window when it is not maximized.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
}

const FILE: &str = "window.json";
/// So much of the title has to be on a screen that somebody can take it with the mouse.
const GRIP: i32 = 80;

impl Frame {
    pub fn read(folder: &Path) -> Option<Frame> {
        serde_json::from_slice(&std::fs::read(folder.join(FILE)).ok()?).ok()
    }

    pub fn write(&self, folder: &Path) {
        let _ = std::fs::create_dir_all(folder);
        let _ = std::fs::write(folder.join(FILE), serde_json::json!(self).to_string());
    }

    /// As the window is now. `old` keeps the size for later while it is maximized or hidden behind its icon.
    pub fn now(window: &WebviewWindow, old: Option<Frame>) -> Option<Frame> {
        let maximized = window.is_maximized().ok()?;
        if maximized || window.is_minimized().ok()? || window.is_fullscreen().ok()? {
            return old.map(|frame| Frame { maximized, ..frame });
        }
        let (at, size) = (window.outer_position().ok()?, window.inner_size().ok()?);
        Some(Frame { x: at.x, y: at.y, width: size.width, height: size.height, maximized })
    }

    /// Is the title on one of these screens? They may be others than the last time.
    fn seen(&self, screens: &[(PhysicalPosition<i32>, PhysicalSize<u32>)]) -> bool {
        let (left, right) = (self.x, self.x.saturating_add_unsigned(self.width));
        screens.iter().any(|(at, size)| {
            let (end, bottom) = (at.x.saturating_add_unsigned(size.width), at.y.saturating_add_unsigned(size.height));
            right.min(end) - left.max(at.x) >= GRIP && self.y >= at.y - 10 && self.y < bottom - GRIP
        })
    }

    pub fn apply(&self, window: &WebviewWindow) {
        let screens: Vec<_> = window.available_monitors().unwrap_or_default().iter().map(|m| (*m.position(), *m.size())).collect();
        if self.width >= 200 && self.height >= 200 && self.seen(&screens) {
            let _ = window.set_position(PhysicalPosition::new(self.x, self.y));
            let _ = window.set_size(PhysicalSize::new(self.width, self.height));
        }
        if self.maximized {
            let _ = window.maximize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_does_not_open_where_nobody_sees_it() {
        let frame = |x, y| Frame { x, y, width: 1000, height: 700, maximized: false };
        let one = [(PhysicalPosition::new(0, 0), PhysicalSize::new(1920, 1080))];
        let two = [one[0], (PhysicalPosition::new(1920, -200), PhysicalSize::new(1280, 1024))];
        assert!(frame(100, 100).seen(&one) && frame(-900, 0).seen(&one) && frame(-8, -8).seen(&one));
        assert!(!frame(-990, 0).seen(&one) && !frame(2000, 0).seen(&one) && !frame(0, 1070).seen(&one) && !frame(0, -300).seen(&one));
        assert!(frame(2000, 0).seen(&two) && !frame(2000, 900).seen(&two));
        assert!(!frame(i32::MAX, i32::MAX).seen(&two) && !frame(0, 0).seen(&[]));
    }

    #[test]
    fn a_broken_file_is_no_frame() {
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(Frame::read(temp.path()), None);
        let frame = Frame { x: -5, y: 7, width: 900, height: 600, maximized: true };
        frame.write(&temp.path().join("new"));
        assert_eq!(Frame::read(&temp.path().join("new")), Some(frame));
        std::fs::write(temp.path().join(FILE), "{\"x\": 1").unwrap();
        assert_eq!(Frame::read(temp.path()), None);
    }
}
