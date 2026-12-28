//! Deciding whether some *other* app is fullscreen on a monitor, so the mascots there can pause and
//! hide (saving CPU and staying out of a game's way).
//!
//! This is only the decision. The Windows code asks the system about the foreground window and the
//! monitors and passes the facts in, which keeps the rule itself testable anywhere.
//!
//! "Fullscreen" means: the window covers a whole monitor AND has no title bar. The title-bar check
//! stops an ordinarily maximized window (which has one) from counting. The desktop, the taskbar and
//! our own windows never count.

/// A rectangle in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    /// Does `self` cover all of `other` (give or take 2 px of rounding)?
    pub fn covers(&self, other: &Rect) -> bool {
        self.left <= other.left + 2 && self.top <= other.top + 2 && self.right >= other.right - 2 && self.bottom >= other.bottom - 2
    }

    pub fn contains_point(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

/// The window style bits that make up a title bar (`WS_CAPTION`).
pub const WS_CAPTION: u32 = 0x00C0_0000;

/// Window classes of the desktop and taskbar: they cover whole monitors but are not "apps".
const SHELL_CLASSES: [&str; 4] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

/// Index (into `monitors`) of the monitor a foreground window is fullscreen on, if any.
pub fn fullscreen_monitor(window: Rect, monitors: &[Rect], style: u32, class_name: &str, own_window: bool) -> Option<usize> {
    if own_window || SHELL_CLASSES.contains(&class_name) {
        return None;
    }
    if style & WS_CAPTION == WS_CAPTION {
        return None; // has a title bar: an ordinary (maybe maximized) window
    }
    monitors.iter().position(|m| window.covers(m))
}

/// Index of the monitor containing the point, or the first monitor if none does.
pub fn monitor_of_point(monitors: &[Rect], x: i32, y: i32) -> usize {
    monitors.iter().position(|m| m.contains_point(x, y)).unwrap_or(0)
}
