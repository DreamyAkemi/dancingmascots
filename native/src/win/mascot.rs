//! One mascot window: a transparent, always-on-top Win32 "layered" window showing a GIF.
//!
//! Every frame is handed to Windows as a finished picture with per-pixel transparency
//! (`UpdateLayeredWindow`), so there is no browser and no compositor guesswork: what is transparent
//! in the picture is transparent on screen, and clicks pass through the transparent parts.
//!
//! Drag to move, scroll to resize, right-click for a small menu.

use super::app::{app, CMD_HIDE, CMD_OPEN_PANEL, CMD_QUIT};
use super::screens::monitors;
use super::util::menu_text;
use mascots_core::config::{MascotConfig, Stacking};
use mascots_core::gifload::{gif_size, load_scaled, Animation, Player};
use std::path::PathBuf;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateDIBSection, DeleteObject, GetDC, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS_NAME: PCWSTR = w!("DancingMascotsNativeMascot");
const TIMER_RESIZE: usize = 2;
const CMD_FLIP: usize = 4;
const CMD_LOCK: usize = 8;
const CMD_MONITOR_BASE: usize = 200; // + index of the monitor to move to

pub struct Mascot {
    pub id: u64,
    pub hwnd: HWND,
    path: PathBuf,
    pub anim: Animation,
    pub player: Player,
    flip: bool,
    x: i32,
    y: i32,
    mem_dc: HDC,
    bitmap: HBITMAP,
    original_object: HGDIOBJ, // what the memory DC held before our bitmap (put back before deleting ours)
    bits: *mut u8,
    bitmap_size: (usize, usize),
    drag_offset: Option<(i32, i32)>, // cursor position relative to the window's top-left while dragging
    pending_width: Option<usize>,
    hidden: bool, // hidden (and not animating) because another app is fullscreen on this monitor
}

impl Mascot {
    /// Create the window for `cfg`. The returned box must stay alive as long as the window does (the
    /// window keeps a pointer to it).
    pub unsafe fn create(hinstance: HINSTANCE, mem_dc: HDC, cfg: &MascotConfig, stacking: Stacking, click_through: bool) -> Result<Box<Mascot>, String> {
        let path = PathBuf::from(&cfg.path);
        let dpi = GetDpiForSystem() as f64 / 96.0;
        // A new mascot starts about 260 px wide (scaled for the display), but never larger than its GIF.
        let target_w = if cfg.width > 0 {
            cfg.width as usize
        } else {
            let native = gif_size(&path).map(|(w, _)| w as usize).unwrap_or(260);
            ((260.0 * dpi).round() as usize).min(native)
        };
        let anim = load_scaled(&path, target_w, cfg.flip).map_err(|e| format!("{}: {e}", cfg.path))?;
        let player = Player::new(&anim);

        let mut boxed = Box::new(Mascot {
            id: cfg.id,
            hwnd: HWND::default(),
            path,
            anim,
            player,
            flip: cfg.flip,
            x: cfg.x,
            y: cfg.y,
            mem_dc,
            bitmap: HBITMAP::default(),
            original_object: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            bitmap_size: (0, 0),
            drag_offset: None,
            pending_width: None,
            hidden: false,
        });
        let ptr: *mut Mascot = &mut *boxed;

        // Layered (per-pixel transparency) + no taskbar button + never takes focus; topmost if wanted.
        let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if stacking == Stacking::Above {
            ex |= WS_EX_TOPMOST;
        }
        if click_through {
            ex |= WS_EX_TRANSPARENT;
        }
        let hwnd = CreateWindowExW(
            ex,
            CLASS_NAME,
            w!("Dancing Mascot"),
            WS_POPUP,
            boxed.x,
            boxed.y,
            boxed.anim.width as i32,
            boxed.anim.height as i32,
            None,
            None,
            hinstance,
            Some(ptr as *const std::ffi::c_void),
        )
        .map_err(|e| format!("Could not create the window: {e}"))?;
        boxed.hwnd = hwnd;
        boxed.present();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        boxed.set_stacking(stacking);
        Ok(boxed)
    }

    pub fn width(&self) -> usize {
        self.anim.width
    }

    /// Make sure the off-screen bitmap matches the animation's size.
    unsafe fn ensure_bitmap(&mut self) -> Result<(), String> {
        let size = (self.anim.width, self.anim.height);
        if self.bitmap_size == size && !self.bits.is_null() {
            return Ok(());
        }
        if !self.bitmap.is_invalid() {
            // A bitmap can't be deleted while it is selected into a DC, so swap it out first.
            SelectObject(self.mem_dc, self.original_object);
            let _ = DeleteObject(self.bitmap);
        }
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.0 as i32,
            biHeight: -(size.1 as i32), // negative = top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(self.mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|e| format!("CreateDIBSection failed: {e}"))?;
        let previous = SelectObject(self.mem_dc, bitmap);
        if self.original_object.is_invalid() {
            self.original_object = previous;
        }
        self.bitmap = bitmap;
        self.bits = bits as *mut u8;
        self.bitmap_size = size;
        Ok(())
    }

    /// Show the current frame (at the current position and size) on screen.
    pub fn present(&mut self) {
        unsafe {
            if self.ensure_bitmap().is_err() {
                return;
            }
            let frame = &self.anim.frames[self.player.current()];
            std::ptr::copy_nonoverlapping(frame.bgra.as_ptr(), self.bits, frame.bgra.len());
            let screen = GetDC(None);
            let pos = POINT { x: self.x, y: self.y };
            let size = SIZE { cx: self.anim.width as i32, cy: self.anim.height as i32 };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8, // the pixels carry their own (premultiplied) alpha
            };
            let _ = UpdateLayeredWindow(self.hwnd, screen, Some(&pos), Some(&size), self.mem_dc, Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
            ReleaseDC(None, screen);
        }
    }

    /// Re-scale the animation to a new width, keeping the mascot centred where it was.
    pub fn resize(&mut self, new_width: usize) {
        let Ok(anim) = load_scaled(&self.path, new_width, self.flip) else { return };
        let (old_w, old_h) = (self.anim.width as i32, self.anim.height as i32);
        let (cx, cy) = (self.x + old_w / 2, self.y + old_h / 2);
        let idx = self.player.current();
        self.anim = anim;
        self.player = Player::new(&self.anim);
        self.player.set_current(idx);
        self.x = cx - self.anim.width as i32 / 2;
        self.y = cy - self.anim.height as i32 / 2;
        self.present();
    }

    /// Mirror (or un-mirror) the picture.
    pub fn set_flip(&mut self, flip: bool) {
        if self.flip != flip {
            self.flip = flip;
            let w = self.anim.width;
            self.resize(w);
        }
    }

    /// Where the window sits relative to other windows.
    pub fn set_stacking(&self, stacking: Stacking) {
        unsafe {
            let after = match stacking {
                Stacking::Above => HWND_TOPMOST,
                Stacking::Normal => HWND_NOTOPMOST,
                Stacking::Behind => HWND_BOTTOM, // also drops "topmost" if it had it
            };
            let _ = SetWindowPos(self.hwnd, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// Hide the window (and stop animating it) or bring it back.
    pub fn set_hidden(&mut self, hidden: bool) {
        if self.hidden == hidden {
            return;
        }
        self.hidden = hidden;
        unsafe {
            let _ = ShowWindow(self.hwnd, if hidden { SW_HIDE } else { SW_SHOWNOACTIVATE });
        }
        if !hidden {
            self.present();
        }
    }

    /// The middle of the window, used to tell which monitor it is on.
    pub fn center(&self) -> (i32, i32) {
        (self.x + self.anim.width as i32 / 2, self.y + self.anim.height as i32 / 2)
    }

    /// Locked = clicks pass straight through the mascot to whatever is underneath.
    pub fn set_click_through(&self, on: bool) {
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let flag = WS_EX_TRANSPARENT.0 as isize;
            let new = if on { ex | flag } else { ex & !flag };
            if new != ex {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, new);
            }
        }
    }

    /// The current picture width in pixels.
    pub fn current_width(&self) -> usize {
        self.anim.width
    }

    /// The current top-left corner on screen.
    pub fn position(&self) -> (i32, i32) {
        (self.x, self.y)
    }

    pub fn move_to(&mut self, x: i32, y: i32) {
        self.x = x;
        self.y = y;
        self.present();
    }

    /// Free the drawing resources. Call after the window has been destroyed.
    pub unsafe fn release(&mut self) {
        if !self.bitmap.is_invalid() {
            SelectObject(self.mem_dc, self.original_object);
            let _ = DeleteObject(self.bitmap);
            self.bitmap = HBITMAP::default();
        }
    }
}

/// Register the window class (once).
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
        return Err("Could not register the mascot window class".into());
    }
    Ok(())
}

unsafe fn mascot_of(hwnd: HWND) -> Option<&'static mut Mascot> {
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Mascot;
    if p.is_null() {
        None
    } else {
        Some(&mut *p)
    }
}

fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// The right-click menu. It runs its own message loop, so no reference into the app may be held
/// while it is open: read what is needed first, show the menu, then look everything up again.
unsafe fn show_menu(hwnd: HWND) {
    let (id, flip) = match mascot_of(hwnd) {
        Some(m) => (m.id, m.flip),
        None => return,
    };
    let Ok(menu) = CreatePopupMenu() else { return };
    let flip_flags = if flip { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, flip_flags, CMD_FLIP, w!("Flip horizontally"));
    let _ = AppendMenuW(menu, MF_STRING, CMD_LOCK, w!("Lock all mascots (click-through)"));
    let screens = monitors();
    let labels: Vec<Vec<u16>> = screens
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let (w, h) = (m.rect.right - m.rect.left, m.rect.bottom - m.rect.top);
            menu_text(&format!("Monitor {}{}: {}x{}", i + 1, if m.primary { " (main)" } else { "" }, w, h))
        })
        .collect();
    if screens.len() > 1 {
        if let Ok(sub) = CreatePopupMenu() {
            for (i, l) in labels.iter().enumerate() {
                let _ = AppendMenuW(sub, MF_STRING, CMD_MONITOR_BASE + i, PCWSTR(l.as_ptr()));
            }
            let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Move to monitor"));
        }
    }
    let _ = AppendMenuW(menu, MF_STRING, CMD_HIDE, w!("Hide this mascot"));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN_PANEL, w!("Open control panel"));
    let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit"));
    let (x, y) = cursor_pos();
    let _ = SetForegroundWindow(hwnd); // needed so the menu closes when you click elsewhere
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, hwnd, None).0 as usize;
    let _ = DestroyMenu(menu);

    match cmd {
        CMD_FLIP => app().set_flip(id, !flip),
        CMD_LOCK => app().set_locked(true),
        CMD_HIDE => app().set_enabled(id, false),
        CMD_OPEN_PANEL => app().open_panel(),
        CMD_QUIT => app().quit(),
        c if c >= CMD_MONITOR_BASE => app().move_to_monitor(id, c - CMD_MONITOR_BASE),
        _ => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            // Stash the pointer passed to CreateWindowExW.
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            if let Some(m) = mascot_of(hwnd) {
                let (cx, cy) = cursor_pos();
                m.drag_offset = Some((cx - m.x, cy - m.y));
                SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(m) = mascot_of(hwnd) {
                if let Some((ox, oy)) = m.drag_offset {
                    let (cx, cy) = cursor_pos();
                    m.move_to(cx - ox, cy - oy);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(m) = mascot_of(hwnd) {
                if m.drag_offset.take().is_some() {
                    let _ = ReleaseCapture();
                    let (id, x, y) = (m.id, m.x, m.y);
                    app().remember_position(id, x, y);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(m) = mascot_of(hwnd) {
                let notches = ((wparam.0 >> 16) as u16 as i16) as f64 / 120.0;
                let base = m.pending_width.unwrap_or(m.anim.width) as f64;
                m.pending_width = Some((base * 1.1_f64.powf(notches)).round().clamp(60.0, 1600.0) as usize);
                SetTimer(hwnd, TIMER_RESIZE, 150, None); // re-scale once the wheel stops
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_RESIZE => {
            let _ = KillTimer(hwnd, TIMER_RESIZE);
            if let Some(m) = mascot_of(hwnd) {
                if let Some(wd) = m.pending_width.take() {
                    m.resize(wd);
                    let (id, x, y, width) = (m.id, m.x, m.y, m.anim.width);
                    app().remember_geometry(id, x, y, width);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            show_menu(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
