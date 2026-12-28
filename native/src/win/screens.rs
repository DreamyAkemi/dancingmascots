//! Facts about the screens: the connected monitors, and whether another app is fullscreen on one.

use mascots_core::fullscreen::{fullscreen_monitor, Rect};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};

/// `MONITORINFOF_PRIMARY` (not exported by the `windows` crate).
const MONITORINFOF_PRIMARY: u32 = 1;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, GWL_STYLE,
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

/// Index (into `monitors`) of the monitor another app is fullscreen on right now, if any.
pub fn foreground_fullscreen(monitors: &[Monitor]) -> Option<usize> {
    unsafe {
        let hwnd: HWND = GetForegroundWindow();
        if hwnd.is_invalid() {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let mut class = [0u16; 256];
        let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let rects: Vec<Rect> = monitors.iter().map(|m| m.rect).collect();
        fullscreen_monitor(rect(r), &rects, style, &class, pid == GetCurrentProcessId())
    }
}
