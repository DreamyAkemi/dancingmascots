//! Facts about the screens: the connected monitors, and whether another app is fullscreen on one.

use mascots_core::fullscreen::{fullscreen_monitor, Rect};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};

/// `MONITORINFOF_PRIMARY` (not exported by the `windows` crate).
const MONITORINFOF_PRIMARY: u32 = 1;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    GWL_EXSTYLE, GWL_STYLE, WS_EX_TOOLWINDOW,
};

/// One connected monitor.
#[derive(Debug, Clone, Copy)]
pub struct Monitor {
    /// The whole monitor, in screen pixels.
    pub rect: Rect,
    /// The part not covered by the taskbar.
    pub work: Rect,
    pub primary: bool,
}

fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

unsafe extern "system" fn collect(monitor: HMONITOR, _dc: HDC, _r: *mut RECT, data: LPARAM) -> BOOL {
    let list = &mut *(data.0 as *mut Vec<Monitor>);
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetMonitorInfoW(monitor, &mut info).as_bool() {
        list.push(Monitor { rect: rect(info.rcMonitor), work: rect(info.rcWork), primary: info.dwFlags & MONITORINFOF_PRIMARY != 0 });
    }
    BOOL(1) // keep going
}

/// All connected monitors, the primary one first.
pub fn monitors() -> Vec<Monitor> {
    let mut list: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut list as *mut Vec<Monitor> as isize));
    }
    list.sort_by_key(|m| !m.primary); // false (primary) sorts first
    list
}

/// What `EnumWindows` hands our callback.
struct Scan {
    monitors: Vec<Rect>,
    found: Vec<bool>,
    own_pid: u32,
}

unsafe extern "system" fn each_window(hwnd: HWND, data: LPARAM) -> BOOL {
    let scan = &mut *(data.0 as *mut Scan);
    // Only real, visible, on-screen windows: not minimized, not hidden by Windows ("cloaked", which is
    // how suspended apps stay in the list), and not tool windows (overlays, helper panels).
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return BOOL(1);
    }
    if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
        return BOOL(1);
    }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut std::ffi::c_void, 4);
    if cloaked != 0 {
        return BOOL(1);
    }
    let mut r = RECT::default();
    if GetWindowRect(hwnd, &mut r).is_err() {
        return BOOL(1);
    }
    let mut class = [0u16; 256];
    let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
    let class = String::from_utf16_lossy(&class[..n]);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    if let Some(i) = fullscreen_monitor(rect(r), &scan.monitors, style, &class, pid == scan.own_pid) {
        scan.found[i] = true;
    }
    BOOL(1)
}

/// For each monitor: is some other app fullscreen on it right now?
///
/// This looks at EVERY window, not just the one you are using. A game that is still running
/// fullscreen behind a window you just raised (alt-tab to Explorer, say) still counts, so the mascots
/// stay paused until the game is really gone.
pub fn fullscreen_monitors(monitors: &[Monitor]) -> Vec<bool> {
    let mut scan = Scan { monitors: monitors.iter().map(|m| m.rect).collect(), found: vec![false; monitors.len()], own_pid: 0 };
    unsafe {
        scan.own_pid = GetCurrentProcessId();
        let _ = EnumWindows(Some(each_window), LPARAM(&mut scan as *mut Scan as isize));
    }
    scan.found
}
