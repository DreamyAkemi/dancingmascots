//! The app itself: owns the settings, the mascots, the audio listener, the tray icon and the control
//! panel, and ties them together with a hidden window that receives timers and tray clicks.
//!
//! Everything runs on one thread (the Windows message loop), so state is kept in a single `App` that
//! the window procedures reach through [`app()`]. The rule that keeps this sound: never keep a
//! reference to the `App` across a call that can run a message loop of its own (menus, dialogs,
//! `DestroyWindow`). Fetch it again afterwards.

use super::mascot::{self, Mascot};
use super::graph;
use super::panel::{self, Panel};
use super::screens::{fullscreen_monitors, monitors, Monitor};
use super::startup;
use super::tray::{self, WM_TRAY};
use super::util::{menu_text, message_box};
use crate::audio::{Capture, Reading};
use mascots_core::config::{Config, MascotConfig, Settings, Stacking};
use mascots_core::fullscreen::{monitor_of_point, Rect};
use mascots_core::tempo::folded_rate;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC, GetDC, ReleaseDC, HDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::*;

// Menu commands shared with the mascot window's right-click menu.
pub const CMD_HIDE: usize = 20;
pub const CMD_OPEN_PANEL: usize = 21;
pub const CMD_QUIT: usize = 22;
const CMD_TRAY_LOCK: usize = 30;
const CMD_TRAY_MASCOT_BASE: usize = 1000; // + index into the mascot list

/// Sent by a second copy of the app to ask the running one to show its panel.
pub const WM_SHOW_PANEL: u32 = WM_APP + 2;

const TIMER_FRAME: usize = 1; // drives every mascot's animation
const TIMER_AUDIO: usize = 2; // reads the tempo twice a second
const TIMER_SAVE: usize = 3; // writes the config shortly after something changed
const TIMER_FULLSCREEN: usize = 4; // looks for a fullscreen app every 2 seconds

const MSG_CLASS: PCWSTR = w!("DancingMascotsNativeApp");

/// How the tempo currently looks, computed once per tick and shared by all mascots.
#[derive(Clone, Copy)]
struct TempoView {
    auto: bool,
    playing: bool,
    detected: Option<f64>,
    manual_bpm: f64,
    correction: f64,
    global_speed: f64,
}

impl TempoView {
    fn new(s: &Settings, reading: Option<&Reading>) -> Self {
        Self {
            auto: s.auto_tempo,
            playing: reading.is_some_and(|r| r.state.playing),
            detected: reading.and_then(|r| r.state.bpm),
            manual_bpm: s.manual_bpm,
            correction: s.correction,
            global_speed: s.global_speed,
        }
    }

    /// Playback speed (1 = the GIF's own timing, 0 = frozen) for one mascot.
    fn rate(&self, m: &MascotConfig) -> f64 {
        let tempo_rate = if self.auto {
            if !self.playing {
                return 0.0; // nothing playing: freeze
            }
            // No tempo found yet (e.g. a beatless intro): dance at the GIF's natural speed.
            self.detected.map_or(1.0, |b| folded_rate(b * self.correction, m.base_bpm, false))
        } else {
            folded_rate(self.manual_bpm * self.correction, m.base_bpm, false)
        };
        tempo_rate * m.speed * self.global_speed
    }
}

/// One point on the tempo history graph (taken twice a second).
#[derive(Clone, Copy)]
pub struct Sample {
    pub at: Instant,
    pub playing: bool,
    /// The tempo the mascots are using (after the half/double correction).
    pub applied: Option<f64>,
    /// The detector's latest raw guess.
    pub raw: Option<f64>,
    /// The beat was unclear, so the last confident tempo is being held.
    pub held: bool,
}

const HISTORY_SECONDS: u64 = 180;

pub struct App {
    pub cfg: Config,
    config_path: PathBuf,
    pub mascots: Vec<Box<Mascot>>,
    pub capture: Capture,
    pub reading: Option<Reading>,
    pub panel: Option<Panel>,
    pub hinstance: HINSTANCE,
    msg_hwnd: HWND,
    mem_dc: HDC,
    icon: HICON,
    dirty: bool,
    last_tick: Instant,
    taskbar_created: u32,
    ticks: u32,
    pub history: VecDeque<Sample>,
    pub graph: Option<HWND>,
    fullscreen_on: Vec<bool>, // per monitor: is another app fullscreen there?
}

static APP_PTR: AtomicPtr<App> = AtomicPtr::new(std::ptr::null_mut());

/// The one `App`. Only call this from the UI thread, and not while holding another reference to it.
pub fn app() -> &'static mut App {
    unsafe { &mut *APP_PTR.load(Ordering::Relaxed) }
}

fn config_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("DancingMascotsNative").join("config.json")
}

/// Start the app. `gifs` are files to add to the library (for example dragged onto the .exe).
pub fn run(gifs: Vec<String>, hidden: bool) -> Result<(), String> {
    unsafe {
        // One copy at a time: if the app is already running, ask it to show its panel and stop.
        let _mutex = CreateMutexW(None, true, w!("Local\\DancingMascotsNativeSingleInstance")).map_err(|e| e.to_string())?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(existing) = FindWindowW(MSG_CLASS, PCWSTR::null()) {
                let _ = PostMessageW(existing, WM_SHOW_PANEL, WPARAM(0), LPARAM(0));
            }
            return Ok(());
        }

        let hinstance: HINSTANCE = GetModuleHandleW(None).map_err(|e| e.to_string())?.into();
        mascot::register_class(hinstance)?;
        panel::register_class(hinstance)?;
        graph::register_class(hinstance)?;
        panel::init_common_controls();

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(msg_wndproc),
            hInstance: hinstance,
            lpszClassName: MSG_CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err("Could not register the main window class".into());
        }

        let path = config_path();
        let mut cfg = Config::load_from(&path);
        for g in &gifs {
            cfg.add_mascot(g);
        }
        let first_run = cfg.mascots.is_empty();

        let screen = GetDC(None);
        let mem_dc = CreateCompatibleDC(screen);
        ReleaseDC(None, screen);

        let icon = LoadIconW(hinstance, PCWSTR(1 as *const u16)) // the .exe's embedded icon
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default();

        let boxed = Box::new(App {
            capture: Capture::new(cfg.settings.audio_device.clone()),
            cfg,
            config_path: path,
            mascots: Vec::new(),
            reading: None,
            panel: None,
            hinstance,
            msg_hwnd: HWND::default(),
            mem_dc,
            icon,
            dirty: !gifs.is_empty(),
            last_tick: Instant::now(),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            ticks: 0,
            history: VecDeque::new(),
            graph: None,
            fullscreen_on: Vec::new(),
        });
        APP_PTR.store(Box::into_raw(boxed), Ordering::Relaxed);

        // The hidden window that receives timers, tray clicks and "show the panel" requests.
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), MSG_CLASS, w!("Dancing Mascots"), WS_POPUP, 0, 0, 0, 0, None, None, hinstance, None)
            .map_err(|e| format!("Could not create the main window: {e}"))?;
        let a = app();
        a.msg_hwnd = hwnd;
        a.capture.set_prefer_fast(a.cfg.settings.prefer_fast);
        tray::add(hwnd, a.icon);
        SetTimer(hwnd, TIMER_FRAME, 15, None);
        SetTimer(hwnd, TIMER_AUDIO, 500, None);
        SetTimer(hwnd, TIMER_SAVE, 2000, None);
        SetTimer(hwnd, TIMER_FULLSCREEN, 2000, None);

        // Windows' own Startup apps list is the truth: the user may have switched us off (or on) there.
        // If we are on it, refresh the entry so it points at this copy of the app (it may have moved).
        a.cfg.settings.launch_at_startup = startup::is_enabled();
        if a.cfg.settings.launch_at_startup {
            let _ = startup::set_enabled(true);
        }
        a.show_enabled_mascots();
        a.check_fullscreen();
        // Show the controls unless we were started quietly with Windows (--hidden); the first run,
        // with nothing to see yet, always shows them.
        if first_run || !hidden {
            a.open_panel();
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // Let the panel's keyboard handling (Tab, Enter...) work.
            let panel_hwnd = app().panel.as_ref().map(|p| p.hwnd);
            if let Some(ph) = panel_hwnd {
                if IsDialogMessageW(ph, &msg).as_bool() {
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Shut down: save, then release everything.
        let a = app();
        a.save_now();
        tray::remove(a.msg_hwnd, a.icon);
        let _ = DeleteDC(a.mem_dc);
    }
    Ok(())
}

impl App {
    /// (Re)create a window for every mascot that is switched on.
    unsafe fn show_enabled_mascots(&mut self) {
        let ids: Vec<u64> = self.cfg.mascots.iter().filter(|m| m.enabled).map(|m| m.id).collect();
        for id in ids {
            self.show_mascot(id);
        }
    }

    fn cfg_index(&self, id: u64) -> Option<usize> {
        self.cfg.mascots.iter().position(|m| m.id == id)
    }

    /// Open the window for one mascot (if it isn't open).
    pub unsafe fn show_mascot(&mut self, id: u64) {
        if self.mascots.iter().any(|m| m.id == id) {
            return;
        }
        let Some(i) = self.cfg_index(id) else { return };
        keep_on_screen(&mut self.cfg.mascots[i]);
        let cfg = self.cfg.mascots[i].clone();
        match Mascot::create(self.hinstance, self.mem_dc, &cfg, cfg.layer(self.cfg.settings.stacking), self.cfg.settings.locked) {
            Ok(m) => {
                self.cfg.mascots[i].width = m.width() as u32;
                self.mascots.push(m);
                self.dirty = true;
            }
            Err(e) => {
                self.cfg.mascots[i].enabled = false;
                message_box(&format!("Could not show this GIF:\n\n{e}"), "Dancing Mascots (native)");
            }
        }
    }

    /// Close the window for one mascot.
    pub unsafe fn hide_mascot(&mut self, id: u64) {
        if let Some(i) = self.mascots.iter().position(|m| m.id == id) {
            let mut m = self.mascots.remove(i);
            let _ = DestroyWindow(m.hwnd);
            m.release();
        }
    }

    pub fn set_enabled(&mut self, id: u64, enabled: bool) {
        let Some(i) = self.cfg_index(id) else { return };
        self.cfg.mascots[i].enabled = enabled;
        unsafe {
            if enabled {
                self.show_mascot(id);
            } else {
                self.hide_mascot(id);
            }
        }
        self.dirty = true;
        panel::refresh_mascots();
    }

    pub fn set_flip(&mut self, id: u64, flip: bool) {
        if let Some(i) = self.cfg_index(id) {
            self.cfg.mascots[i].flip = flip;
        }
        if let Some(m) = self.mascots.iter_mut().find(|m| m.id == id) {
            m.set_flip(flip);
        }
        self.dirty = true;
        panel::refresh_selected();
    }

    /// Add GIFs to the library and show them.
    pub fn add_gifs(&mut self, paths: &[String]) {
        for p in paths {
            if !p.to_ascii_lowercase().ends_with(".gif") {
                continue;
            }
            let id = self.cfg.add_mascot(p);
            self.set_enabled_quiet(id);
        }
        self.dirty = true;
        panel::refresh_mascots();
    }

    fn set_enabled_quiet(&mut self, id: u64) {
        unsafe { self.show_mascot(id) };
    }

    /// Remove a mascot from the library.
    pub fn remove_mascot(&mut self, id: u64) {
        unsafe { self.hide_mascot(id) };
        self.cfg.mascots.retain(|m| m.id != id);
        self.dirty = true;
        panel::refresh_mascots();
    }

    pub fn remember_position(&mut self, id: u64, x: i32, y: i32) {
        if let Some(i) = self.cfg_index(id) {
            self.cfg.mascots[i].x = x;
            self.cfg.mascots[i].y = y;
            self.dirty = true;
        }
    }

    pub fn remember_geometry(&mut self, id: u64, x: i32, y: i32, width: usize) {
        if let Some(i) = self.cfg_index(id) {
            self.cfg.mascots[i].x = x;
            self.cfg.mascots[i].y = y;
            self.cfg.mascots[i].width = width as u32;
            self.dirty = true;
        }
    }

    /// Lock (click-through) or unlock every mascot.
    pub fn set_locked(&mut self, locked: bool) {
        self.cfg.settings.locked = locked;
        for m in &self.mascots {
            m.set_click_through(locked);
        }
        self.dirty = true;
        panel::refresh_settings();
    }

    /// Read fast music (drum & bass...) at its full tempo instead of half of it.
    pub fn set_prefer_fast(&mut self, on: bool) {
        self.cfg.settings.prefer_fast = on;
        self.capture.set_prefer_fast(on);
        self.dirty = true;
    }

    /// Make one mascot bigger or smaller by a factor (1.15 = 15% bigger).
    pub fn resize_mascot(&mut self, id: u64, factor: f64) {
        let Some(m) = self.mascots.iter_mut().find(|m| m.id == id) else { return };
        let width = ((m.current_width() as f64 * factor).round() as usize).clamp(60, 1600);
        m.resize(width);
        let (x, y) = m.position();
        let w = m.current_width();
        self.remember_geometry(id, x, y, w);
    }

    /// The layer for all mascots that don't have their own: above other windows, like a normal
    /// window, or behind everything.
    pub fn set_stacking(&mut self, stacking: Stacking) {
        self.cfg.settings.stacking = stacking;
        self.apply_layers();
        self.dirty = true;
    }

    /// Give one mascot its own layer (`None` = follow the setting for all mascots).
    pub fn set_mascot_stacking(&mut self, id: u64, stacking: Option<Stacking>) {
        if let Some(i) = self.cfg_index(id) {
            self.cfg.mascots[i].stacking = stacking;
        }
        self.apply_layers();
        self.dirty = true;
    }

    /// Put every mascot window on its layer.
    fn apply_layers(&self) {
        for m in &self.mascots {
            if let Some(c) = self.cfg.mascots.iter().find(|c| c.id == m.id) {
                m.set_stacking(c.layer(self.cfg.settings.stacking));
            }
        }
    }

    /// Choose the output device to listen to (`None` = follow the Windows default).
    pub fn set_audio_device(&mut self, device: Option<String>) {
        self.cfg.settings.audio_device = device.clone();
        self.capture.select(device);
        self.reading = Some(self.capture.poll());
        self.dirty = true;
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn open_panel(&mut self) {
        unsafe {
            if let Some(h) = self.panel.as_ref().map(|p| p.hwnd) {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
                return;
            }
            self.panel = panel::open(self.hinstance);
            panel::refresh_all();
        }
    }

    pub fn quit(&mut self) {
        unsafe {
            let panel_hwnd = self.panel.as_ref().map(|p| p.hwnd);
            let msg_hwnd = self.msg_hwnd;
            if let Some(h) = panel_hwnd {
                let _ = DestroyWindow(h);
            }
            let _ = DestroyWindow(msg_hwnd); // ends the message loop
        }
    }

    pub fn save_now(&mut self) {
        self.dirty = false;
        if let Err(e) = self.cfg.save_to(&self.config_path) {
            eprintln!("could not save settings: {e}");
        }
    }

    /// Text for the panel's status line.
    pub fn status_text(&self) -> String {
        let Some(r) = &self.reading else { return "Starting...".into() };
        let tempo = if self.cfg.settings.auto_tempo {
            match (r.state.playing, r.state.bpm) {
                (true, Some(b)) => {
                    let shown = b * self.cfg.settings.correction;
                    format!("{:.0} BPM (detected; double-time would be {:.0})", shown, shown * 2.0)
                }
                (true, None) => "listening for the beat...".to_string(),
                (false, _) => "nothing playing: mascots paused".to_string(),
            }
        } else {
            format!("{:.0} BPM (manual)", self.cfg.settings.manual_bpm * self.cfg.settings.correction)
        };
        format!("{}\r\n{}", r.status, tempo)
    }

    /// Advance every mascot's animation by the time since the last tick.
    fn tick(&mut self) {
        let now = Instant::now();
        let dt = (now.duration_since(self.last_tick).as_secs_f64() * 1000.0).min(100.0);
        self.last_tick = now;
        // In "behind all windows" mode, keep pushing the mascots to the back about once a second, in
        // case something (a click on a mascot, a fullscreen app closing) brought one forward.
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks % 66 == 0 {
            for m in &self.mascots {
                let layer = self.cfg.mascots.iter().find(|c| c.id == m.id).map_or(self.cfg.settings.stacking, |c| c.layer(self.cfg.settings.stacking));
                if layer == Stacking::Behind {
                    m.set_stacking(Stacking::Behind);
                }
            }
        }
        let tv = TempoView::new(&self.cfg.settings, self.reading.as_ref());
        for m in &mut self.mascots {
            if m.is_hidden() {
                continue; // another app is fullscreen on this monitor: no drawing at all
            }
            let Some(c) = self.cfg.mascots.iter().find(|c| c.id == m.id) else { continue };
            if m.player.advance(dt, tv.rate(c)) {
                m.present();
            }
        }
    }

    fn poll_audio(&mut self) {
        self.reading = Some(self.capture.poll());
        self.record_history();
        panel::refresh_status();
        graph::refresh();
    }

    /// Add a point to the tempo history (kept for the last three minutes).
    fn record_history(&mut self) {
        let Some(r) = &self.reading else { return };
        let s = &self.cfg.settings;
        let applied = if s.auto_tempo { r.state.bpm } else { Some(s.manual_bpm) }.map(|b| b * s.correction);
        self.history.push_back(Sample {
            at: Instant::now(),
            playing: r.state.playing,
            applied,
            raw: r.state.raw.map(|b| b * s.correction),
            held: s.auto_tempo && r.state.playing && r.state.bpm.is_some() && !r.state.trusted,
        });
        while self.history.front().is_some_and(|f| f.at.elapsed().as_secs() > HISTORY_SECONDS) {
            self.history.pop_front();
        }
    }

    // ----- screens -----

    /// Look for fullscreen apps and pause/hide the mascots on their monitors (every 2 s, and after changes).
    pub fn check_fullscreen(&mut self) {
        let screens = monitors();
        self.fullscreen_on = if self.cfg.settings.pause_on_fullscreen {
            fullscreen_monitors(&screens)
        } else {
            vec![false; screens.len()]
        };
        self.apply_fullscreen(&screens);
    }

    /// Hide the mascots that sit on a monitor with a fullscreen app, and show all the others.
    fn apply_fullscreen(&mut self, screens: &[Monitor]) {
        let rects: Vec<Rect> = screens.iter().map(|m| m.rect).collect();
        for m in &mut self.mascots {
            let (cx, cy) = m.center();
            let idx = monitor_of_point(&rects, cx, cy);
            m.set_hidden(self.fullscreen_on.get(idx).copied().unwrap_or(false));
        }
    }

    /// Bring any mascot that is no longer on a connected monitor back onto the main one.
    pub fn keep_all_on_screen(&mut self) {
        let screens = monitors();
        let Some(main) = screens.first() else { return };
        let mut moved = Vec::new();
        for m in &mut self.mascots {
            let (x, y) = m.position();
            let (w, h) = (m.current_width() as i32, m.anim.height as i32);
            if !visible_on_any(&screens, x, y, w, h) {
                m.move_to(main.work.left + 80, main.work.top + 80);
                moved.push((m.id, main.work.left + 80, main.work.top + 80));
            }
        }
        for (id, x, y) in moved {
            self.remember_position(id, x, y);
        }
    }

    /// Put one mascot on a chosen monitor.
    pub fn move_to_monitor(&mut self, id: u64, index: usize) {
        let screens = monitors();
        let Some(target) = screens.get(index) else { return };
        let (x, y) = (target.work.left + 80, target.work.top + 80);
        if let Some(m) = self.mascots.iter_mut().find(|m| m.id == id) {
            m.move_to(x, y);
        }
        self.remember_position(id, x, y);
        self.check_fullscreen();
    }

    /// Line every mascot up on the main monitor again (they may have ended up somewhere odd).
    pub fn reset_positions(&mut self) {
        let screens = monitors();
        let Some(main) = screens.first() else { return };
        for (n, c) in self.cfg.mascots.iter_mut().enumerate() {
            c.x = main.work.left + 120 + (n as i32 % 6) * 90;
            c.y = main.work.top + 160 + (n as i32 % 4) * 60;
        }
        let spots: Vec<(u64, i32, i32)> = self.cfg.mascots.iter().map(|c| (c.id, c.x, c.y)).collect();
        for m in &mut self.mascots {
            if let Some(&(_, x, y)) = spots.iter().find(|(id, _, _)| *id == m.id) {
                m.move_to(x, y);
            }
        }
        self.dirty = true;
        self.check_fullscreen();
    }

    pub fn set_pause_on_fullscreen(&mut self, on: bool) {
        self.cfg.settings.pause_on_fullscreen = on;
        self.dirty = true;
        self.check_fullscreen();
    }

    /// Start (or stop starting) with Windows.
    pub fn set_launch_at_startup(&mut self, on: bool) {
        match startup::set_enabled(on) {
            Ok(()) => {
                self.cfg.settings.launch_at_startup = on;
                self.dirty = true;
            }
            Err(e) => {
                message_box(&e, "Dancing Mascots (native)");
                panel::refresh_settings(); // put the checkbox back to the real state
            }
        }
    }

    pub fn open_graph(&mut self) {
        unsafe { graph::open(self.hinstance) };
    }
}

/// Is any 40x40 px part of the rectangle on a connected monitor?
fn visible_on_any(screens: &[Monitor], x: i32, y: i32, w: i32, h: i32) -> bool {
    screens.iter().any(|m| {
        let vis_w = (x + w).min(m.rect.right) - x.max(m.rect.left);
        let vis_h = (y + h).min(m.rect.bottom) - y.max(m.rect.top);
        vis_w >= 40 && vis_h >= 40
    })
}

/// If a saved position is no longer on any screen (a monitor was unplugged, say), move the mascot back
/// to a visible spot on the main monitor.
unsafe fn keep_on_screen(m: &mut MascotConfig) {
    let screens = monitors();
    let Some(main) = screens.first() else { return };
    let w = if m.width > 0 { m.width as i32 } else { 200 };
    if !visible_on_any(&screens, m.x, m.y, w, w) {
        m.x = main.work.left + 120;
        m.y = main.work.top + 160;
    }
}

/// The tray icon's right-click menu.
unsafe fn show_tray_menu(hwnd: HWND) {
    let items: Vec<(String, bool)> = app().cfg.mascots.iter().map(|m| (m.name(), m.enabled)).collect();
    let Ok(menu) = CreatePopupMenu() else { return };
    let locked = app().cfg.settings.locked;
    let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN_PANEL, w!("Open control panel"));
    let lock_flags = if locked { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, lock_flags, CMD_TRAY_LOCK, w!("Lock mascots (click-through)"));
    if !items.is_empty() {
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    }
    let labels: Vec<Vec<u16>> = items.iter().map(|(n, _)| menu_text(n)).collect();
    for (i, (_, enabled)) in items.iter().enumerate() {
        let flags = if *enabled { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, flags, CMD_TRAY_MASCOT_BASE + i, PCWSTR(labels[i].as_ptr()));
    }
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit"));

    let mut p = windows::Win32::Foundation::POINT::default();
    let _ = GetCursorPos(&mut p);
    let _ = SetForegroundWindow(hwnd); // required so the menu closes when you click elsewhere
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, None).0 as usize;
    let _ = DestroyMenu(menu);

    match cmd {
        CMD_OPEN_PANEL => app().open_panel(),
        CMD_TRAY_LOCK => app().set_locked(!locked),
        CMD_QUIT => app().quit(),
        c if c >= CMD_TRAY_MASCOT_BASE => {
            let a = app();
            if let Some((i, enabled)) = items.get(c - CMD_TRAY_MASCOT_BASE).map(|(_, e)| (c - CMD_TRAY_MASCOT_BASE, *e)) {
                if let Some(id) = a.cfg.mascots.get(i).map(|m| m.id) {
                    a.set_enabled(id, !enabled);
                }
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn msg_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if APP_PTR.load(Ordering::Relaxed).is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    match msg {
        WM_TIMER => {
            match wparam.0 {
                TIMER_FRAME => app().tick(),
                TIMER_AUDIO => app().poll_audio(),
                TIMER_FULLSCREEN => app().check_fullscreen(),
                TIMER_SAVE => {
                    if app().dirty {
                        app().save_now();
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TRAY => {
            match tray::event(lparam) {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => app().open_panel(),
                WM_RBUTTONUP => show_tray_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_SHOW_PANEL => {
            app().open_panel();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            // A monitor was plugged in or out, or the resolution changed.
            app().keep_all_on_screen();
            app().check_fullscreen();
            LRESULT(0)
        }
        WM_ENDSESSION => {
            app().save_now(); // Windows is shutting down: don't lose changes
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ if msg == app().taskbar_created => {
            // Explorer restarted: put our tray icon back.
            tray::add(hwnd, app().icon);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
