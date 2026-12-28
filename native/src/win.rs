//! The Windows part of stage 2: one transparent, always-on-top mascot window.
//!
//! The window is a plain Win32 "layered" window. Every frame is handed to Windows as a finished
//! picture with per-pixel transparency (`UpdateLayeredWindow`), so there is no browser, no
//! compositor guesswork and no white box: what is transparent in the picture is transparent on
//! screen, and clicks pass through the transparent parts.
//!
//! Controls: drag to move, scroll to resize, right-click for the menu (tempo, pause, flip, quit).

use crate::audio::{default_output_name, list_output_devices, Capture, Reading};
use mascots_core::gifload::{gif_size, load_scaled, Animation, Player};
use mascots_core::tempo::folded_rate;
use std::path::PathBuf;
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

const TIMER_FRAME: usize = 1; // drives the animation
const TIMER_RESIZE: usize = 2; // waits for the scroll wheel to settle before re-scaling the frames
const TIMER_AUDIO: usize = 3; // reads the tempo from the audio listener twice a second

const CMD_FASTER: usize = 1;
const CMD_SLOWER: usize = 2;
const CMD_PAUSE: usize = 3;
const CMD_FLIP: usize = 4;
const CMD_QUIT: usize = 5;
const CMD_AUTO: usize = 6; // switch between detected and manual tempo
const CMD_DEFAULT_DEVICE: usize = 7; // follow the Windows default output
const CMD_DEVICE_BASE: usize = 100; // 100 + n = the n-th output device in the list

/// What the command line asked for.
pub struct Options {
    pub path: PathBuf,
    /// Tempo to dance to when not following the music (`--bpm`, or the menu's manual mode).
    pub bpm: f64,
    /// Follow the tempo detected from the audio (default; giving `--bpm` turns it off).
    pub auto: bool,
    /// Output device to listen to (`--device`); `None` follows the Windows default output.
    pub device: Option<String>,
    /// The tempo at which the GIF looks right at normal speed.
    pub base_bpm: f64,
    /// Starting width in 96-dpi pixels.
    pub width: usize,
}

struct State {
    path: PathBuf,
    anim: Animation,
    player: Player,
    bpm: f64,
    auto: bool,
    capture: Capture,
    reading: Option<Reading>,
    base_bpm: f64,
    paused: bool,
    flip: bool,
    x: i32,
    y: i32,
    hwnd: HWND,
    mem_dc: HDC,
    bitmap: HBITMAP,
    original_object: HGDIOBJ, // what the memory DC held before our bitmap (put back before deleting ours)
    bits: *mut u8,
    bitmap_size: (usize, usize),
    last_tick: Instant,
    drag_offset: Option<(i32, i32)>, // cursor position relative to the window's top-left while dragging
    pending_width: Option<usize>,
}

impl State {
    /// Make sure the off-screen bitmap matches the animation's size.
    fn ensure_bitmap(&mut self) -> Result<(), String> {
        let size = (self.anim.width, self.anim.height);
        if self.bitmap_size == size && !self.bits.is_null() {
            return Ok(());
        }
        unsafe {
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
                self.original_object = previous; // remember the DC's original object once
            }
            self.bitmap = bitmap;
            self.bits = bits as *mut u8;
            self.bitmap_size = size;
        }
        Ok(())
    }

    /// Show the current frame (and the current position/size) on screen.
    fn present(&mut self) {
        if self.ensure_bitmap().is_err() {
            return;
        }
        let frame = &self.anim.frames[self.player.current()];
        unsafe {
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
            let _ = UpdateLayeredWindow(
                self.hwnd,
                screen,
                Some(&pos),
                Some(&size),
                self.mem_dc,
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            ReleaseDC(None, screen);
        }
    }

    /// Re-scale the animation to a new width, keeping the mascot centred where it was.
    fn resize(&mut self, new_width: usize) {
        let Ok(anim) = load_scaled(&self.path, new_width, self.flip) else { return };
        let (old_w, old_h) = (self.anim.width as i32, self.anim.height as i32);
        let cx = self.x + old_w / 2;
        let cy = self.y + old_h / 2;
        let idx = self.player.current();
        self.anim = anim;
        self.player = Player::new(&self.anim);
        self.player.set_current(idx);
        self.x = cx - self.anim.width as i32 / 2;
        self.y = cy - self.anim.height as i32 / 2;
        self.present();
    }

    /// The tempo the mascot is dancing to right now, if any.
    fn tempo(&self) -> Option<f64> {
        if self.auto {
            self.reading.as_ref().and_then(|r| r.state.bpm)
        } else {
            Some(self.bpm)
        }
    }

    /// Playback speed for the current tempo (0 = frozen).
    fn rate(&self) -> f64 {
        if self.paused {
            return 0.0;
        }
        if self.auto {
            let Some(r) = &self.reading else { return 0.0 };
            if !r.state.playing {
                return 0.0; // nothing playing: freeze
            }
            // No tempo found yet (e.g. a beatless intro): dance at the GIF's natural speed.
            return r.state.bpm.map_or(1.0, |b| folded_rate(b, self.base_bpm, false));
        }
        if self.bpm <= 0.0 {
            0.0
        } else {
            folded_rate(self.bpm, self.base_bpm, false)
        }
    }
}

fn message_box(text: &str, title: &str) {
    let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONINFORMATION);
    }
}

/// Parse the command line. A GIF path is required (drag a GIF onto the .exe to open it).
fn parse_args() -> Result<Options, String> {
    let mut args = std::env::args().skip(1);
    let (mut path, mut bpm, mut base_bpm, mut width) = (None, 120.0, 120.0, 260usize);
    let (mut auto, mut device) = (true, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--bpm" => {
                bpm = args.next().and_then(|v| v.parse().ok()).ok_or("--bpm needs a number")?;
                auto = false;
            }
            "--device" => device = Some(args.next().ok_or("--device needs a name")?),
            "--list-devices" => {
                let default = default_output_name().unwrap_or_default();
                let mut text = String::from("Output devices you can listen to:\n\n");
                for d in list_output_devices() {
                    text += &format!("  {}{}\n", d, if d == default { "   (Windows default)" } else { "" });
                }
                text += "\nUse one with:  --device \"name\"";
                return Err(text);
            }
            "--base-bpm" => base_bpm = args.next().and_then(|v| v.parse().ok()).ok_or("--base-bpm needs a number")?,
            "--width" => width = args.next().and_then(|v| v.parse().ok()).ok_or("--width needs a number")?,
            _ => path = Some(PathBuf::from(a)),
        }
    }
    let path = path.ok_or(
        "Drag a .gif file onto dancing-mascots-native.exe, or run it from a terminal:\n\n  dancing-mascots-native.exe file.gif [--device \"name\"] [--bpm 128] [--base-bpm 120] [--width 260]\n  dancing-mascots-native.exe --list-devices\n\nIt follows the tempo of the music playing on your Windows default output (or the device you pick). --bpm sets a fixed tempo instead.\nDrag to move, scroll to resize, right-click for the menu.",
    )?;
    Ok(Options { path, bpm, auto, device, base_bpm: if base_bpm > 0.0 { base_bpm } else { 120.0 }, width })
}

/// Entry point for Windows.
pub fn main() {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            // Usage and the device list are information, not errors.
            message_box(&e, "Dancing Mascots (native)");
            return;
        }
    };
    if let Err(e) = run(opts) {
        message_box(&e, "Dancing Mascots (native): problem");
    }
}

pub fn run(opts: Options) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDPIAware(); // we work in real pixels, so no blurry scaling by Windows
        let dpi_scale = GetDpiForSystem() as f64 / 96.0;
        let target_w = ((opts.width as f64) * dpi_scale).round() as usize;

        // Check the file early so the user gets a clear message instead of an invisible window.
        gif_size(&opts.path).map_err(|e| format!("{}: {e}", opts.path.display()))?;
        let anim = load_scaled(&opts.path, target_w, false).map_err(|e| format!("{}: {e}", opts.path.display()))?;

        let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let hinstance: HINSTANCE = module.into();
        let class_name = w!("DancingMascotsNativeMascot");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance,
            hCursor: LoadCursorW(None, IDC_ARROW).map_err(|e| e.to_string())?,
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err("Could not register the window class".into());
        }

        let screen_dc = GetDC(None);
        let mem_dc = CreateCompatibleDC(screen_dc);
        ReleaseDC(None, screen_dc);

        let player = Player::new(&anim);
        let state = Box::new(State {
            path: opts.path.clone(),
            anim,
            player,
            bpm: opts.bpm,
            auto: opts.auto,
            capture: Capture::new(opts.device.clone()),
            reading: None,
            base_bpm: opts.base_bpm,
            paused: false,
            flip: false,
            x: (200.0 * dpi_scale) as i32,
            y: (200.0 * dpi_scale) as i32,
            hwnd: HWND::default(),
            mem_dc,
            bitmap: HBITMAP::default(),
            original_object: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            bitmap_size: (0, 0),
            last_tick: Instant::now(),
            drag_offset: None,
            pending_width: None,
        });
        let state_ptr = Box::into_raw(state);

        // Layered (per-pixel transparency) + topmost + no taskbar button + never takes focus.
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            w!("Dancing Mascots"),
            WS_POPUP,
            (*state_ptr).x,
            (*state_ptr).y,
            (*state_ptr).anim.width as i32,
            (*state_ptr).anim.height as i32,
            None,
            None,
            hinstance,
            Some(state_ptr as *const std::ffi::c_void),
        )
        .map_err(|e| format!("Could not create the window: {e}"))?;

        (*state_ptr).hwnd = hwnd;
        (*state_ptr).present();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(hwnd, TIMER_FRAME, 15, None);
        SetTimer(hwnd, TIMER_AUDIO, 500, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Clean up.
        let state = Box::from_raw(state_ptr);
        if !state.bitmap.is_invalid() {
            SelectObject(state.mem_dc, state.original_object);
            let _ = DeleteObject(state.bitmap);
        }
        let _ = DeleteDC(state.mem_dc);
    }
    Ok(())
}

unsafe fn state_of(hwnd: HWND) -> Option<&'static mut State> {
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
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

/// UTF-16, zero-terminated, for Windows calls. `&` is doubled so menu text shows it literally.
fn wide(s: &str) -> Vec<u16> {
    s.replace('&', "&&").encode_utf16().chain(std::iter::once(0)).collect()
}

/// The right-click menu. The menu runs its own message loop (timers keep firing while it is open),
/// so we must not hold a reference to the state across `TrackPopupMenu`: read what we need first,
/// show the menu, then look the state up again to apply the choice.
unsafe fn show_menu(hwnd: HWND) {
    let (tempo, auto, paused, flip, status, selected, manual_bpm) = match state_of(hwnd) {
        Some(st) => (
            st.tempo(),
            st.auto,
            st.paused,
            st.flip,
            st.reading.as_ref().map(|r| r.status.clone()).unwrap_or_else(|| "Starting...".into()),
            st.capture.selected().map(str::to_string),
            st.bpm,
        ),
        None => return,
    };
    let devices = list_output_devices();
    let Ok(menu) = CreatePopupMenu() else { return };

    // Header: what we hear and what tempo we are using.
    let tempo_text = match (auto, tempo) {
        (true, Some(b)) => format!("Tempo: {b:.0} BPM (detected)"),
        (true, None) => "Tempo: listening...".to_string(),
        (false, _) => format!("Tempo: {manual_bpm:.0} BPM (manual)"),
    };
    let header = [wide(&status), wide(&tempo_text)];
    for h in &header {
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(h.as_ptr()));
    }
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

    // Audio source submenu.
    let mut wide_names: Vec<Vec<u16>> = Vec::new(); // keep the strings alive until the menu is shown
    if let Ok(sub) = CreatePopupMenu() {
        let default_label = wide(&format!("Follow Windows default output ({})", default_output_name().unwrap_or_default()));
        let flags = if selected.is_none() { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(sub, flags, CMD_DEFAULT_DEVICE, PCWSTR(default_label.as_ptr()));
        let _ = AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null());
        for (i, name) in devices.iter().enumerate() {
            wide_names.push(wide(name));
            let flags = if selected.as_deref() == Some(name.as_str()) { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(sub, flags, CMD_DEVICE_BASE + i, PCWSTR(wide_names[i].as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Listen to"));
    }
    let auto_flags = if auto { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, auto_flags, CMD_AUTO, w!("Follow the music's tempo"));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, CMD_FASTER, w!("Manual tempo: faster (+10 BPM)"));
    let _ = AppendMenuW(menu, MF_STRING, CMD_SLOWER, w!("Manual tempo: slower (-10 BPM)"));
    let pause_label = if paused { w!("Resume") } else { w!("Pause") };
    let _ = AppendMenuW(menu, MF_STRING, CMD_PAUSE, pause_label);
    let flip_flags = if flip { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, flip_flags, CMD_FLIP, w!("Flip horizontally"));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit"));

    let (x, y) = cursor_pos();
    let _ = SetForegroundWindow(hwnd); // needed so the menu closes when you click elsewhere
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, hwnd, None).0 as usize;
    let _ = DestroyMenu(menu); // also destroys the submenu

    if cmd == CMD_QUIT {
        let _ = DestroyWindow(hwnd);
        return;
    }
    let Some(st) = state_of(hwnd) else { return };
    match cmd {
        CMD_FASTER => {
            st.auto = false;
            st.bpm = (st.bpm + 10.0).min(300.0);
        }
        CMD_SLOWER => {
            st.auto = false;
            st.bpm = (st.bpm - 10.0).max(30.0);
        }
        CMD_AUTO => st.auto = !st.auto,
        CMD_PAUSE => st.paused = !st.paused,
        CMD_FLIP => {
            st.flip = !st.flip;
            let w = st.anim.width;
            st.resize(w);
        }
        CMD_DEFAULT_DEVICE => {
            st.capture.select(None);
            st.reading = Some(st.capture.poll());
        }
        c if c >= CMD_DEVICE_BASE => {
            if let Some(name) = devices.get(c - CMD_DEVICE_BASE) {
                st.capture.select(Some(name.clone()));
                st.reading = Some(st.capture.poll());
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            // Stash the state pointer passed to CreateWindowExW.
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_TIMER => {
            if let Some(st) = state_of(hwnd) {
                match wparam.0 {
                    TIMER_FRAME => {
                        let now = Instant::now();
                        let dt = now.duration_since(st.last_tick).as_secs_f64() * 1000.0;
                        st.last_tick = now;
                        if st.player.advance(dt.min(100.0), st.rate()) {
                            st.present();
                        }
                    }
                    TIMER_AUDIO => {
                        st.reading = Some(st.capture.poll());
                    }
                    TIMER_RESIZE => {
                        let _ = KillTimer(hwnd, TIMER_RESIZE);
                        if let Some(w) = st.pending_width.take() {
                            st.resize(w);
                        }
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(st) = state_of(hwnd) {
                let (cx, cy) = cursor_pos();
                st.drag_offset = Some((cx - st.x, cy - st.y));
                SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(st) = state_of(hwnd) {
                if let Some((ox, oy)) = st.drag_offset {
                    let (cx, cy) = cursor_pos();
                    st.x = cx - ox;
                    st.y = cy - oy;
                    st.present();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(st) = state_of(hwnd) {
                st.drag_offset = None;
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(st) = state_of(hwnd) {
                let notches = ((wparam.0 >> 16) as u16 as i16) as f64 / 120.0;
                let base = st.pending_width.unwrap_or(st.anim.width) as f64;
                let new_w = (base * 1.1_f64.powf(notches)).round().clamp(60.0, 1600.0) as usize;
                st.pending_width = Some(new_w);
                SetTimer(hwnd, TIMER_RESIZE, 150, None); // re-scale once the wheel stops
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            show_menu(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
