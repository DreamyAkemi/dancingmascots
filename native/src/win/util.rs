//! Small helpers shared by the Windows code.

use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};

/// UTF-16, zero-terminated, ready to pass to a Windows call.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Like [`wide`], but doubles `&` so menu text shows it literally (a single `&` marks a shortcut key).
pub fn menu_text(s: &str) -> Vec<u16> {
    wide(&s.replace('&', "&&"))
}

/// Read a zero-terminated UTF-16 buffer into a `String`.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn loword(v: usize) -> u16 {
    (v & 0xffff) as u16
}

pub fn hiword(v: usize) -> u16 {
    ((v >> 16) & 0xffff) as u16
}

/// A plain information box (used for startup messages before any window exists).
pub fn message_box(text: &str, title: &str) {
    let text = wide(text);
    let title = wide(title);
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONINFORMATION);
    }
}
