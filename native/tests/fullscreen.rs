use mascots_core::fullscreen::{fullscreen_monitor, monitor_of_point, Rect, WS_CAPTION};

fn monitors() -> Vec<Rect> {
    vec![Rect::new(0, 0, 2560, 1440), Rect::new(2560, 0, 4480, 1080)]
}
const NO_TITLEBAR: u32 = 0x8000_0000; // WS_POPUP
const GAME: &str = "UnityWndClass";

#[test]
fn a_borderless_window_covering_the_second_monitor_is_fullscreen_there() {
    let w = Rect::new(2560, 0, 4480, 1080);
    assert_eq!(fullscreen_monitor(w, &monitors(), NO_TITLEBAR, GAME, false), Some(1));
}

#[test]
fn a_maximized_window_with_a_title_bar_is_not_fullscreen() {
    let w = Rect::new(0, 0, 2560, 1440);
    assert_eq!(fullscreen_monitor(w, &monitors(), WS_CAPTION | 0x0100_0000, GAME, false), None);
}

#[test]
fn smaller_windows_are_not_fullscreen() {
    assert_eq!(fullscreen_monitor(Rect::new(100, 100, 900, 700), &monitors(), NO_TITLEBAR, GAME, false), None);
}

#[test]
fn the_desktop_the_taskbar_and_our_own_windows_never_count() {
    let full = Rect::new(0, 0, 2560, 1440);
    for class in ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
        assert_eq!(fullscreen_monitor(full, &monitors(), NO_TITLEBAR, class, false), None, "{class}");
    }
    assert_eq!(fullscreen_monitor(full, &monitors(), NO_TITLEBAR, GAME, true), None);
}

#[test]
fn a_couple_of_pixels_of_rounding_is_tolerated() {
    let w = Rect::new(1, 1, 2559, 1439);
    assert_eq!(fullscreen_monitor(w, &monitors(), NO_TITLEBAR, GAME, false), Some(0));
}

#[test]
fn finds_the_monitor_a_point_is_on() {
    let m = monitors();
    assert_eq!(monitor_of_point(&m, 100, 100), 0);
    assert_eq!(monitor_of_point(&m, 3000, 500), 1);
    assert_eq!(monitor_of_point(&m, -500, -500), 0, "off every monitor falls back to the first");
}
