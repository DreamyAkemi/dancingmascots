//! The tempo history window: a small graph of the last three minutes, so you can see how well the
//! detector is tracking the music.
//!
//!  * the solid pink line is the tempo the mascots are using (paler where the beat was unclear and the
//!    last confident tempo was held)
//!  * grey dots are the detector's raw guesses
//!  * a light grey band marks silence

use super::app::{app, Sample};
use super::util::wide;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC, DeleteObject,
    EndPaint, FillRect, GetStockObject, InvalidateRect, LineTo, MoveToEx, SelectObject, SetBkMode,
    SetTextColor, TextOutW, DEFAULT_GUI_FONT, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS_NAME: PCWSTR = w!("DancingMascotsNativeGraph");
const SECONDS_SHOWN: f64 = 180.0;
const BPM_LOW: f64 = 60.0;
const BPM_HIGH: f64 = 200.0;

pub unsafe fn register_class(hinstance: HINSTANCE) -> Result<(), String> {
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wndproc),
        hInstance: hinstance,
        hCursor: LoadCursorW(None, IDC_ARROW).map_err(|e| e.to_string())?,
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    if RegisterClassExW(&wc) == 0 {
        return Err("Could not register the graph window class".into());
    }
    Ok(())
}

/// Open the window (or bring it forward if it is already open).
pub unsafe fn open(hinstance: HINSTANCE) {
    if let Some(h) = app().graph {
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
        return;
    }
    let scale = GetDpiForSystem() as f64 / 96.0;
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        CLASS_NAME,
        w!("Tempo history (last 3 minutes)"),
        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        (700.0 * scale) as i32,
        (360.0 * scale) as i32,
        None,
        None,
        hinstance,
        None,
    );
    if let Ok(h) = hwnd {
        app().graph = Some(h);
        let _ = SetTimer(h, 1, 1000, None); // repaint once a second even if nothing else asks
    }
}

/// Ask the window (if open) to redraw. Called whenever a new sample arrives.
pub fn refresh() {
    if let Some(h) = app().graph {
        unsafe {
            let _ = InvalidateRect(h, None, false);
        }
    }
}

fn colour(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

unsafe fn fill(dc: windows::Win32::Graphics::Gdi::HDC, r: &RECT, c: COLORREF) {
    let brush = CreateSolidBrush(c);
    FillRect(dc, r, brush);
    let _ = DeleteObject(brush);
}

unsafe fn text(dc: windows::Win32::Graphics::Gdi::HDC, x: i32, y: i32, s: &str) {
    let mut t = wide(s);
    t.pop(); // TextOutW takes a length, not a terminator
    let _ = TextOutW(dc, x, y, &t);
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let screen = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w > 0 && h > 0 {
        // Draw off-screen first and copy it over in one go, so the graph never flickers.
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bitmap);
        draw(dc, w, h);
        let _ = BitBlt(screen, 0, 0, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(dc);
    }
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn draw(dc: windows::Win32::Graphics::Gdi::HDC, w: i32, h: i32) {
    fill(dc, &RECT { left: 0, top: 0, right: w, bottom: h }, colour(255, 255, 255));
    SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
    SetBkMode(dc, TRANSPARENT);

    let (left, right, top, bottom) = (44, w - 12, 12, h - 44);
    let (plot_w, plot_h) = ((right - left).max(1) as f64, (bottom - top).max(1) as f64);
    let y_of = |bpm: f64| top + ((1.0 - (bpm.clamp(BPM_LOW, BPM_HIGH) - BPM_LOW) / (BPM_HIGH - BPM_LOW)) * plot_h) as i32;
    let now = std::time::Instant::now();
    let x_of = |s: &Sample| left + ((1.0 - now.duration_since(s.at).as_secs_f64() / SECONDS_SHOWN).clamp(0.0, 1.0) * plot_w) as i32;

    // Grid and labels.
    let grid = CreatePen(PS_SOLID, 1, colour(225, 225, 232));
    let old_pen = SelectObject(dc, grid);
    SetTextColor(dc, colour(120, 120, 135));
    let mut bpm = 80;
    while bpm <= 200 {
        let y = y_of(bpm as f64);
        let _ = MoveToEx(dc, left, y, None);
        let _ = LineTo(dc, right, y);
        text(dc, 6, y - 7, &bpm.to_string());
        bpm += 20;
    }
    text(dc, left, h - 42, "-3 min");
    text(dc, right - 24, h - 42, "now");

    let history: Vec<Sample> = app().history.iter().copied().collect();

    // Silence: a faint band.
    for s in history.iter().filter(|s| !s.playing) {
        let x = x_of(s);
        fill(dc, &RECT { left: x - 2, top, right: x + 2, bottom }, colour(238, 238, 242));
    }
    // Raw guesses: small grey squares.
    for s in history.iter().filter(|s| s.playing) {
        if let Some(raw) = s.raw {
            let (x, y) = (x_of(s), y_of(raw));
            fill(dc, &RECT { left: x - 1, top: y - 1, right: x + 2, bottom: y + 2 }, colour(150, 150, 165));
        }
    }
    // The tempo in use: solid pink, paler where the last confident tempo was being held.
    for pair in history.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let (Some(ta), Some(tb)) = (a.applied, b.applied) else { continue };
        if !a.playing || !b.playing {
            continue;
        }
        let pen = CreatePen(PS_SOLID, 2, if b.held { colour(255, 190, 220) } else { colour(255, 90, 170) });
        let prev = SelectObject(dc, pen);
        let _ = MoveToEx(dc, x_of(a), y_of(ta), None);
        let _ = LineTo(dc, x_of(b), y_of(tb));
        SelectObject(dc, prev);
        let _ = DeleteObject(pen);
    }

    SelectObject(dc, old_pen);
    let _ = DeleteObject(grid);
    SetTextColor(dc, colour(90, 90, 105));
    text(dc, left, h - 24, "Line: tempo in use (pale = beat unclear, last tempo held)   Dots: raw detections   Band: silence");
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1), // we paint everything ourselves
        WM_TIMER => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_SIZE => {
            let _ = InvalidateRect(hwnd, None, false);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, 1);
            app().graph = None;
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
