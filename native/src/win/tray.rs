//! The notification-area (tray) icon.

use super::util::wide;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW};
use windows::Win32::UI::WindowsAndMessaging::{HICON, WM_APP};

/// The message Windows sends to our hidden window when the tray icon is clicked.
pub const WM_TRAY: u32 = WM_APP + 1;

fn data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    let tip = wide("Dancing Mascots");
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    nid
}

/// Show the icon. Safe to call again (for example after Explorer restarts) to bring it back.
pub unsafe fn add(hwnd: HWND, icon: HICON) {
    let nid = data(hwnd, icon);
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid); // remove a stale one first, if any
    let _ = Shell_NotifyIconW(NIM_ADD, &nid);
}

pub unsafe fn remove(hwnd: HWND, icon: HICON) {
    let nid = data(hwnd, icon);
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

/// Which mouse event a `WM_TRAY` message carries (it is in the low word of `lparam`).
pub fn event(lparam: LPARAM) -> u32 {
    (lparam.0 as usize & 0xffff) as u32
}

