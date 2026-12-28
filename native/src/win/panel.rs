//! The control panel: a normal Windows window with standard controls.
//!
//! It only exists while it is open. Closing it destroys the window and frees its memory; the mascots
//! keep dancing and the tray icon brings the panel back.
//!
//! Layout is in 96-dpi "design pixels", scaled to the screen's actual DPI.

use super::app::app;
use super::util::{from_wide, hiword, loword, wide};
use crate::audio::{default_output_name, list_output_devices};
use mascots_core::config::Stacking;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DeleteObject, GetSysColorBrush, HBRUSH, HFONT, COLOR_BTNFACE,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, TBM_SETPOS, TBM_SETRANGE, TBS_HORZ, TBS_NOTICKS,
};

/// Not exported by the `windows` crate: it is simply WM_USER.
const TBM_GETPOS: u32 = 1024;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, SystemParametersInfoForDpi};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS_NAME: PCWSTR = w!("DancingMascotsNativePanel");

// Control ids.
const IDC_STATUS: i32 = 101;
const IDC_DEVICE: i32 = 102;
const IDC_AUTO: i32 = 103;
const IDC_MANUAL: i32 = 104;
const IDC_BPM: i32 = 105;
const IDC_CORR_HALF: i32 = 106;
const IDC_CORR_ONE: i32 = 107;
const IDC_CORR_DOUBLE: i32 = 108;
const IDC_GSPEED: i32 = 109;
const IDC_GSPEED_LABEL: i32 = 110;
const IDC_STACK: i32 = 111;
const IDC_FAST: i32 = 112;
const IDC_LOCK: i32 = 113;
const IDC_FULLSCREEN: i32 = 114;
const IDC_STARTUP: i32 = 115;
const IDC_LIST: i32 = 120;
const IDC_ADD: i32 = 121;
const IDC_REMOVE: i32 = 122;
const IDC_RESET: i32 = 123;
const IDC_HISTORY: i32 = 124;
const IDC_SHOW: i32 = 130;
const IDC_FLIP: i32 = 131;
const IDC_MSPEED: i32 = 132;
const IDC_MSPEED_LABEL: i32 = 133;
const IDC_BASEBPM: i32 = 134;
const IDC_SMALLER: i32 = 135;
const IDC_BIGGER: i32 = 136;
const IDC_LAYER: i32 = 137;

// Notification codes (the high word of WM_COMMAND's wparam).
const BN_CLICKED: u16 = 0;
const EN_CHANGE: u16 = 0x0300;
const LBN_SELCHANGE: u16 = 1;
const CBN_SELCHANGE: u16 = 1;
const CBN_DROPDOWN: u16 = 7;

pub struct Panel {
    pub hwnd: HWND,
    font: HFONT,
    ids: Vec<u64>,        // mascot ids, in the order of the list box
    devices: Vec<String>, // output device names in the drop-down (after the "follow default" entry)
    populating: bool,     // true while we change controls ourselves, so their notifications are ignored
    last_status: String,
}

impl Drop for Panel {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.font);
        }
    }
}

pub fn init_common_controls() {
    let icc = INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_BAR_CLASSES };
    unsafe {
        let _ = InitCommonControlsEx(&icc);
    }
}

pub unsafe fn register_class(hinstance: HINSTANCE) -> Result<(), String> {
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wndproc),
        hInstance: hinstance,
        hCursor: LoadCursorW(None, IDC_ARROW).map_err(|e| e.to_string())?,
        hbrBackground: HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
        hIcon: LoadIconW(hinstance, PCWSTR(1 as *const u16)).unwrap_or_default(),
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    if RegisterClassExW(&wc) == 0 {
        return Err("Could not register the panel window class".into());
    }
    Ok(())
}

// ---------- small control helpers ----------

unsafe fn child(hwnd: HWND, id: i32) -> HWND {
    GetDlgItem(hwnd, id).unwrap_or_default()
}

unsafe fn send(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    SendMessageW(h, msg, WPARAM(w), LPARAM(l)).0
}

unsafe fn set_text(h: HWND, text: &str) {
    let t = wide(text);
    let _ = SetWindowTextW(h, PCWSTR(t.as_ptr()));
}

unsafe fn get_text(h: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = GetWindowTextW(h, &mut buf);
    from_wide(&buf[..n.max(0) as usize])
}

unsafe fn set_check(h: HWND, on: bool) {
    send(h, BM_SETCHECK, if on { 1 } else { 0 }, 0);
}

unsafe fn is_checked(h: HWND) -> bool {
    send(h, BM_GETCHECK, 0, 0) == 1
}

unsafe fn enable(h: HWND, on: bool) {
    let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(h, on);
}

/// Creates child controls at design-pixel positions.
struct Builder {
    parent: HWND,
    hinstance: HINSTANCE,
    font: HFONT,
    scale: f64,
}

impl Builder {
    #[allow(clippy::too_many_arguments)]
    unsafe fn add(&self, class: PCWSTR, text: &str, style: u32, ex: u32, id: i32, x: i32, y: i32, wd: i32, ht: i32) -> HWND {
        let s = |v: i32| (v as f64 * self.scale).round() as i32;
        let t = wide(text);
        let h = CreateWindowExW(
            WINDOW_EX_STYLE(ex),
            class,
            PCWSTR(t.as_ptr()),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
            s(x),
            s(y),
            s(wd),
            s(ht),
            self.parent,
            HMENU(id as isize as *mut std::ffi::c_void),
            self.hinstance,
            None,
        )
        .unwrap_or_default();
        send(h, WM_SETFONT, self.font.0 as usize, 1);
        h
    }

    unsafe fn label(&self, text: &str, id: i32, x: i32, y: i32, wd: i32, ht: i32) -> HWND {
        self.add(w!("STATIC"), text, 0, 0, id, x, y, wd, ht)
    }
    unsafe fn button(&self, text: &str, id: i32, x: i32, y: i32, wd: i32) -> HWND {
        self.add(w!("BUTTON"), text, WS_TABSTOP.0 | BS_PUSHBUTTON as u32, 0, id, x, y, wd, 26)
    }
    unsafe fn checkbox(&self, text: &str, id: i32, x: i32, y: i32, wd: i32) -> HWND {
        self.add(w!("BUTTON"), text, WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32, 0, id, x, y, wd, 22)
    }
    unsafe fn radio(&self, text: &str, id: i32, x: i32, y: i32, wd: i32, first_in_group: bool) -> HWND {
        let group = if first_in_group { WS_GROUP.0 } else { 0 };
        self.add(w!("BUTTON"), text, WS_TABSTOP.0 | group | BS_AUTORADIOBUTTON as u32, 0, id, x, y, wd, 22)
    }
    unsafe fn number_edit(&self, id: i32, x: i32, y: i32, wd: i32) -> HWND {
        self.add(w!("EDIT"), "", WS_TABSTOP.0 | ES_NUMBER as u32 | ES_CENTER as u32 | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE.0, id, x, y, wd, 24)
    }
    unsafe fn slider(&self, id: i32, x: i32, y: i32, wd: i32, min: i32, max: i32, group: bool) -> HWND {
        let g = if group { WS_GROUP.0 } else { 0 };
        let h = self.add(w!("msctls_trackbar32"), "", WS_TABSTOP.0 | g | TBS_HORZ as u32 | TBS_NOTICKS as u32, 0, id, x, y, wd, 28);
        send(h, TBM_SETRANGE, 1, ((max << 16) | (min & 0xffff)) as isize);
        h
    }
}

/// Open the panel window. Returns `None` if it could not be created.
pub unsafe fn open(hinstance: HINSTANCE) -> Option<Panel> {
    let dpi = GetDpiForSystem();
    let scale = dpi as f64 / 96.0;

    // Font: the same one Windows uses for message boxes.
    let mut ncm = NONCLIENTMETRICSW { cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
    let _ = SystemParametersInfoForDpi(
        SPI_GETNONCLIENTMETRICS.0,
        ncm.cbSize,
        Some(&mut ncm as *mut _ as *mut std::ffi::c_void),
        0,
        dpi,
    );
    let font = CreateFontIndirectW(&ncm.lfMessageFont);

    // Size the window so its CLIENT area is 470 x 556 design pixels.
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let ex = WS_EX_CONTROLPARENT;
    let mut rc = RECT { left: 0, top: 0, right: (470.0 * scale) as i32, bottom: (630.0 * scale) as i32 };
    let _ = AdjustWindowRectExForDpi(&mut rc, style, false, ex, dpi);

    let hwnd = CreateWindowExW(
        ex,
        CLASS_NAME,
        w!("Dancing Mascots"),
        style | WS_VISIBLE,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        rc.right - rc.left,
        rc.bottom - rc.top,
        None,
        None,
        hinstance,
        None,
    )
    .ok()?;
    DragAcceptFiles(hwnd, true);

    let b = Builder { parent: hwnd, hinstance, font, scale };
    const L: i32 = 14; // left margin
    b.label("", IDC_STATUS, L, 10, 330, 36);
    b.button("Tempo history...", IDC_HISTORY, 350, 10, 106);

    b.label("Listen to:", 0, L, 54, 70, 20);
    b.add(w!("COMBOBOX"), "", WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32, 0, IDC_DEVICE, 90, 50, 366, 240);

    b.radio("Follow the music's tempo", IDC_AUTO, L, 82, 200, true);
    b.radio("Manual:", IDC_MANUAL, 226, 82, 74, false);
    b.number_edit(IDC_BPM, 304, 80, 52);
    b.label("BPM", 0, 362, 84, 40, 20);

    b.label("If the tempo looks wrong:", 0, L, 110, 160, 20);
    b.radio("\u{00bd}\u{00d7}", IDC_CORR_HALF, 180, 108, 50, true);
    b.radio("1\u{00d7}", IDC_CORR_ONE, 236, 108, 50, false);
    b.radio("2\u{00d7}", IDC_CORR_DOUBLE, 292, 108, 50, false);
    b.checkbox("Prefer the faster tempo for fast music (drum & bass, hardstyle...)", IDC_FAST, L, 134, 442);

    b.label("All mascots' speed:", 0, L, 168, 130, 20);
    b.slider(IDC_GSPEED, 150, 162, 250, 10, 400, true);
    b.label("", IDC_GSPEED_LABEL, 408, 168, 50, 20);

    b.label("Mascots stay:", 0, L, 200, 90, 20);
    b.add(w!("COMBOBOX"), "", WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32, 0, IDC_STACK, 110, 196, 346, 140);
    let stack = child(hwnd, IDC_STACK);
    for label in ["Above other windows", "Like a normal window (others can cover them)", "Behind all windows (just above the desktop)"] {
        let l = wide(label);
        send(stack, CB_ADDSTRING, 0, l.as_ptr() as isize);
    }
    b.checkbox("Lock mascots (clicks pass through them)", IDC_LOCK, L, 226, 340);
    b.checkbox("Pause and hide mascots while an app is fullscreen on their monitor", IDC_FULLSCREEN, L, 250, 442);
    b.checkbox("Start with Windows (hidden in the tray)", IDC_STARTUP, L, 274, 340);

    b.label("Mascots (drop .gif files here to add them):", 0, L, 306, 380, 20);
    b.add(w!("LISTBOX"), "", WS_TABSTOP.0 | WS_VSCROLL.0 | LBS_NOTIFY as u32 | LBS_NOINTEGRALHEIGHT as u32, WS_EX_CLIENTEDGE.0, IDC_LIST, L, 328, 442, 92);
    b.button("Add GIFs...", IDC_ADD, L, 426, 100);
    b.button("Remove", IDC_REMOVE, 122, 426, 80);
    b.button("Bring all to the main screen", IDC_RESET, 210, 426, 246);

    b.label("Selected mascot", 0, L, 462, 200, 20);
    b.checkbox("Show on desktop", IDC_SHOW, L, 484, 140);
    b.checkbox("Flip", IDC_FLIP, 160, 484, 60);
    b.button("Smaller", IDC_SMALLER, 250, 482, 94);
    b.button("Bigger", IDC_BIGGER, 350, 482, 94);
    b.label("Layer:", 0, L, 518, 50, 20);
    b.add(w!("COMBOBOX"), "", WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST as u32, 0, IDC_LAYER, 66, 514, 390, 140);
    let layer = child(hwnd, IDC_LAYER);
    for label in ["Same as all mascots", "Above other windows", "Like a normal window", "Behind all windows"] {
        let l = wide(label);
        send(layer, CB_ADDSTRING, 0, l.as_ptr() as isize);
    }
    b.label("Speed:", 0, L, 548, 50, 20);
    b.slider(IDC_MSPEED, 66, 542, 300, 10, 400, true);
    b.label("", IDC_MSPEED_LABEL, 372, 548, 60, 20);
    b.label("Loop looks right at:", 0, L, 582, 130, 20);
    b.number_edit(IDC_BASEBPM, 148, 579, 52);
    b.label("BPM", 0, 206, 582, 40, 20);
    b.label("Closing this window keeps the mascots dancing. The tray icon (near the clock) brings it back.", 0, L, 608, 442, 20);

    Some(Panel { hwnd, font, ids: Vec::new(), devices: Vec::new(), populating: false, last_status: String::new() })
}

// ---------- refreshing the controls from the app's state ----------

/// Everything (used when the panel opens).
pub fn refresh_all() {
    refresh_settings();
    refresh_devices();
    refresh_mascots();
    refresh_status();
}

/// The mascot list and the "selected mascot" controls.
pub fn refresh_mascots() {
    refresh_list();
    refresh_selected();
}

/// Update only the status text (called twice a second).
pub fn refresh_status() {
    let a = app();
    let text = a.status_text();
    let Some(p) = a.panel.as_mut() else { return };
    if p.last_status != text {
        unsafe { set_text(child(p.hwnd, IDC_STATUS), &text) };
        p.last_status = text;
    }
}

pub fn refresh_settings() {
    let a = app();
    let (s, Some(p)) = (&a.cfg.settings, a.panel.as_mut()) else { return };
    unsafe {
        p.populating = true;
        let h = p.hwnd;
        set_check(child(h, IDC_AUTO), s.auto_tempo);
        set_check(child(h, IDC_MANUAL), !s.auto_tempo);
        set_text(child(h, IDC_BPM), &format!("{:.0}", s.manual_bpm));
        enable(child(h, IDC_BPM), !s.auto_tempo);
        set_check(child(h, IDC_CORR_HALF), s.correction == 0.5);
        set_check(child(h, IDC_CORR_ONE), s.correction == 1.0);
        set_check(child(h, IDC_CORR_DOUBLE), s.correction == 2.0);
        send(child(h, IDC_GSPEED), TBM_SETPOS, 1, (s.global_speed * 100.0).round() as isize);
        set_text(child(h, IDC_GSPEED_LABEL), &format!("\u{00d7}{:.2}", s.global_speed));
        send(child(h, IDC_STACK), CB_SETCURSEL, s.stacking.index(), 0);
        set_check(child(h, IDC_FAST), s.prefer_fast);
        set_check(child(h, IDC_LOCK), s.locked);
        set_check(child(h, IDC_FULLSCREEN), s.pause_on_fullscreen);
        set_check(child(h, IDC_STARTUP), s.launch_at_startup);
        p.populating = false;
    }
}

/// Fill the "Listen to" drop-down with the output devices and select the current choice.
unsafe fn fill_devices(p: &mut Panel, selected: Option<&str>) {
    let combo = child(p.hwnd, IDC_DEVICE);
    send(combo, CB_RESETCONTENT, 0, 0);
    let default_label = wide(&format!("Follow the Windows default output ({})", default_output_name().unwrap_or_default()));
    send(combo, CB_ADDSTRING, 0, default_label.as_ptr() as isize);

    let connected = list_output_devices();
    p.devices = connected.clone();
    if let Some(sel) = selected {
        if !connected.iter().any(|d| d == sel) {
            p.devices.push(sel.to_string()); // chosen earlier but not connected right now: keep it visible
        }
    }
    for d in &p.devices {
        let label = if connected.contains(d) { d.clone() } else { format!("{d} (not connected)") };
        let label = wide(&label);
        send(combo, CB_ADDSTRING, 0, label.as_ptr() as isize);
    }
    let index = match selected {
        None => 0,
        Some(sel) => p.devices.iter().position(|d| d == sel).map_or(0, |i| i + 1),
    };
    send(combo, CB_SETCURSEL, index, 0);
}

/// Refresh the list of output devices (done when the panel opens and each time the drop-down opens).
pub fn refresh_devices() {
    let a = app();
    let selected = a.cfg.settings.audio_device.clone();
    if let Some(p) = a.panel.as_mut() {
        unsafe {
            p.populating = true;
            fill_devices(p, selected.as_deref());
            p.populating = false;
        }
    }
}

pub fn refresh_list() {
    let a = app();
    let (cfg, Some(p)) = (&a.cfg, a.panel.as_mut()) else { return };
    unsafe {
        p.populating = true;
        let list = child(p.hwnd, IDC_LIST);
        let selected_id = current_selection_id(p);
        send(list, LB_RESETCONTENT, 0, 0);
        p.ids = cfg.mascots.iter().map(|m| m.id).collect();
        for m in &cfg.mascots {
            let label = wide(&format!("{}  {}", if m.enabled { "\u{2713}" } else { "\u{2013}" }, m.name()));
            send(list, LB_ADDSTRING, 0, label.as_ptr() as isize);
        }
        let idx = selected_id.and_then(|id| p.ids.iter().position(|&i| i == id)).or(if p.ids.is_empty() { None } else { Some(0) });
        if let Some(i) = idx {
            send(list, LB_SETCURSEL, i, 0);
        }
        p.populating = false;
    }
}

unsafe fn current_selection_id(p: &Panel) -> Option<u64> {
    let i = send(child(p.hwnd, IDC_LIST), LB_GETCURSEL, 0, 0);
    if i < 0 {
        None
    } else {
        p.ids.get(i as usize).copied()
    }
}

/// Update the "selected mascot" controls.
pub fn refresh_selected() {
    let a = app();
    let (cfg, Some(p)) = (&a.cfg, a.panel.as_mut()) else { return };
    unsafe {
        p.populating = true;
        let h = p.hwnd;
        let m = current_selection_id(p).and_then(|id| cfg.mascots.iter().find(|m| m.id == id));
        for id in [IDC_SHOW, IDC_FLIP, IDC_MSPEED, IDC_BASEBPM, IDC_REMOVE, IDC_SMALLER, IDC_BIGGER, IDC_LAYER] {
            enable(child(h, id), m.is_some());
        }
        if let Some(m) = m {
            set_check(child(h, IDC_SHOW), m.enabled);
            set_check(child(h, IDC_FLIP), m.flip);
            send(child(h, IDC_LAYER), CB_SETCURSEL, m.stacking.map_or(0, |l| l.index() + 1), 0);
            send(child(h, IDC_MSPEED), TBM_SETPOS, 1, (m.speed * 100.0).round() as isize);
            set_text(child(h, IDC_MSPEED_LABEL), &format!("\u{00d7}{:.2}", m.speed));
            set_text(child(h, IDC_BASEBPM), &format!("{:.0}", m.base_bpm));
        } else {
            set_check(child(h, IDC_SHOW), false);
            set_check(child(h, IDC_FLIP), false);
            set_text(child(h, IDC_MSPEED_LABEL), "");
            set_text(child(h, IDC_BASEBPM), "");
        }
        p.populating = false;
    }
}

// ---------- the file picker ----------

/// Show the "open file" dialog and return the chosen GIF paths.
unsafe fn browse_for_gifs(owner: HWND) -> Vec<String> {
    let mut buf = vec![0u16; 32768];
    let filter: Vec<u16> = "GIF pictures (*.gif)\0*.gif\0\0".encode_utf16().collect();
    let title = wide("Add dancing GIFs");
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY,
        ..Default::default()
    };
    if !GetOpenFileNameW(&mut ofn).as_bool() {
        return Vec::new();
    }
    // One file: just its full path. Several: the folder, then each file name, separated by NULs.
    let parts: Vec<String> = buf.split(|&c| c == 0).take_while(|s| !s.is_empty()).map(String::from_utf16_lossy).collect();
    match parts.len() {
        0 => Vec::new(),
        1 => parts,
        _ => parts[1..].iter().map(|f| format!("{}\\{}", parts[0].trim_end_matches('\\'), f)).collect(),
    }
}

// ---------- the window procedure ----------

fn parse_bpm(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|b| (30.0..=300.0).contains(b))
}

unsafe fn on_command(hwnd: HWND, id: i32, code: u16) {
    let populating = app().panel.as_ref().is_none_or(|p| p.populating);
    if populating {
        return;
    }
    match (id, code) {
        (IDC_DEVICE, CBN_SELCHANGE) => {
            let sel = send(child(hwnd, IDC_DEVICE), CB_GETCURSEL, 0, 0);
            let device = if sel <= 0 { None } else { app().panel.as_ref().and_then(|p| p.devices.get(sel as usize - 1).cloned()) };
            app().set_audio_device(device);
        }
        (IDC_DEVICE, CBN_DROPDOWN) => refresh_devices(), // so a newly plugged-in device shows up
        (IDC_AUTO | IDC_MANUAL, BN_CLICKED) => {
            app().cfg.settings.auto_tempo = id == IDC_AUTO;
            app().mark_dirty();
            refresh_settings();
        }
        (IDC_BPM, EN_CHANGE) => {
            if let Some(b) = parse_bpm(&get_text(child(hwnd, IDC_BPM))) {
                app().cfg.settings.manual_bpm = b;
                app().mark_dirty();
            }
        }
        (IDC_CORR_HALF | IDC_CORR_ONE | IDC_CORR_DOUBLE, BN_CLICKED) => {
            app().cfg.settings.correction = match id {
                IDC_CORR_HALF => 0.5,
                IDC_CORR_DOUBLE => 2.0,
                _ => 1.0,
            };
            app().mark_dirty();
        }
        (IDC_STACK, CBN_SELCHANGE) => {
            let i = send(child(hwnd, IDC_STACK), CB_GETCURSEL, 0, 0);
            if i >= 0 {
                app().set_stacking(Stacking::from_index(i as usize));
            }
        }
        (IDC_FAST, BN_CLICKED) => {
            let on = is_checked(child(hwnd, IDC_FAST));
            app().set_prefer_fast(on);
        }
        (IDC_LOCK, BN_CLICKED) => {
            let on = is_checked(child(hwnd, IDC_LOCK));
            app().set_locked(on);
        }
        (IDC_LAYER, CBN_SELCHANGE) => {
            if let Some(mid) = selected_id() {
                let i = send(child(hwnd, IDC_LAYER), CB_GETCURSEL, 0, 0);
                let layer = if i <= 0 { None } else { Some(Stacking::from_index(i as usize - 1)) };
                app().set_mascot_stacking(mid, layer);
            }
        }
        (IDC_FULLSCREEN, BN_CLICKED) => {
            let on = is_checked(child(hwnd, IDC_FULLSCREEN));
            app().set_pause_on_fullscreen(on);
        }
        (IDC_STARTUP, BN_CLICKED) => {
            let on = is_checked(child(hwnd, IDC_STARTUP));
            app().set_launch_at_startup(on);
        }
        (IDC_RESET, BN_CLICKED) => app().reset_positions(),
        (IDC_HISTORY, BN_CLICKED) => app().open_graph(),
        (IDC_SMALLER | IDC_BIGGER, BN_CLICKED) => {
            if let Some(mid) = selected_id() {
                app().resize_mascot(mid, if id == IDC_BIGGER { 1.15 } else { 1.0 / 1.15 });
            }
        }
        (IDC_LIST, LBN_SELCHANGE) => refresh_selected(),
        (IDC_ADD, BN_CLICKED) => {
            let files = browse_for_gifs(hwnd); // modal: no references held
            if !files.is_empty() {
                app().add_gifs(&files);
            }
        }
        (IDC_REMOVE, BN_CLICKED) => {
            if let Some(id) = selected_id() {
                app().remove_mascot(id);
            }
        }
        (IDC_SHOW, BN_CLICKED) => {
            if let Some(id) = selected_id() {
                let on = is_checked(child(hwnd, IDC_SHOW));
                app().set_enabled(id, on);
            }
        }
        (IDC_FLIP, BN_CLICKED) => {
            if let Some(id) = selected_id() {
                let on = is_checked(child(hwnd, IDC_FLIP));
                app().set_flip(id, on);
            }
        }
        (IDC_BASEBPM, EN_CHANGE) => {
            if let (Some(id), Some(b)) = (selected_id(), parse_bpm(&get_text(child(hwnd, IDC_BASEBPM)))) {
                let a = app();
                if let Some(m) = a.cfg.mascots.iter_mut().find(|m| m.id == id) {
                    m.base_bpm = b;
                }
                a.mark_dirty();
            }
        }
        _ => {}
    }
}

fn selected_id() -> Option<u64> {
    let a = app();
    let p = a.panel.as_ref()?;
    unsafe { current_selection_id(p) }
}

unsafe fn on_hscroll(hwnd: HWND, slider: HWND) {
    if app().panel.as_ref().is_none_or(|p| p.populating) {
        return;
    }
    let pos = send(slider, TBM_GETPOS, 0, 0) as f64 / 100.0;
    if slider == child(hwnd, IDC_GSPEED) {
        app().cfg.settings.global_speed = pos;
        app().mark_dirty();
        set_text(child(hwnd, IDC_GSPEED_LABEL), &format!("\u{00d7}{pos:.2}"));
    } else if slider == child(hwnd, IDC_MSPEED) {
        if let Some(id) = selected_id() {
            let a = app();
            if let Some(m) = a.cfg.mascots.iter_mut().find(|m| m.id == id) {
                m.speed = pos;
            }
            a.mark_dirty();
            set_text(child(hwnd, IDC_MSPEED_LABEL), &format!("\u{00d7}{pos:.2}"));
        }
    }
}

unsafe fn on_drop_files(hdrop: HDROP) {
    let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
    let mut paths = Vec::new();
    for i in 0..count {
        let len = DragQueryFileW(hdrop, i, None) as usize;
        let mut buf = vec![0u16; len + 1];
        DragQueryFileW(hdrop, i, Some(&mut buf));
        paths.push(from_wide(&buf));
    }
    DragFinish(hdrop);
    app().add_gifs(&paths);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            on_command(hwnd, loword(wparam.0) as i32, hiword(wparam.0));
            LRESULT(0)
        }
        WM_HSCROLL => {
            on_hscroll(hwnd, HWND(lparam.0 as *mut std::ffi::c_void));
            LRESULT(0)
        }
        WM_DROPFILES => {
            on_drop_files(HDROP(wparam.0 as *mut std::ffi::c_void));
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            app().panel = None; // frees the font; the mascots keep running
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
