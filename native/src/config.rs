//! Saved settings and the mascot library, stored as JSON.
//!
//! Everything read from disk is treated as untrusted: unknown fields are ignored, missing ones get
//! defaults, and every number is clamped to a sane range before use.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Where the mascots sit relative to other windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stacking {
    /// Always in front of every other window.
    #[default]
    Above,
    /// An ordinary window: other windows can cover it, and it comes forward when you click it.
    Normal,
    /// Behind every other window, just above the desktop. Visible only when the desktop is.
    Behind,
}

impl Stacking {
    pub const ALL: [Stacking; 3] = [Stacking::Above, Stacking::Normal, Stacking::Behind];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&s| s == self).unwrap_or(0)
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
}

/// Settings that apply to every mascot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Output device to listen to; `None` follows the Windows default output.
    pub audio_device: Option<String>,
    /// Follow the music's tempo (true) or use `manual_bpm`.
    pub auto_tempo: bool,
    pub manual_bpm: f64,
    /// Fixes for half/double-time mistakes: 0.5, 1 or 2.
    pub correction: f64,
    /// Multiplier applied to every mascot's speed.
    pub global_speed: f64,
    /// Where mascots sit relative to other windows.
    pub stacking: Stacking,
    /// Read fast music (drum & bass, hardstyle...) at its full tempo instead of half of it.
    pub prefer_fast: bool,
    /// Click-through: mouse clicks pass straight through the mascots.
    pub locked: bool,
    /// Pause and hide the mascots on a monitor while another app is fullscreen there.
    pub pause_on_fullscreen: bool,
    /// Start with Windows (hidden in the tray).
    pub launch_at_startup: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { audio_device: None, auto_tempo: true, manual_bpm: 120.0, correction: 1.0, global_speed: 1.0, stacking: Stacking::Above, prefer_fast: false, locked: false, pause_on_fullscreen: true, launch_at_startup: false }
    }
}

/// One GIF in the library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MascotConfig {
    pub id: u64,
    pub path: String,
    pub enabled: bool,
    pub x: i32,
    pub y: i32,
    /// Width in screen pixels; 0 = pick a default when first shown.
    pub width: u32,
    pub flip: bool,
    /// This mascot's own speed multiplier.
    pub speed: f64,
    /// The tempo at which the GIF looks right at normal speed.
    pub base_bpm: f64,
    /// This mascot's own layer; `None` follows the setting for all mascots.
    pub stacking: Option<Stacking>,
}

impl Default for MascotConfig {
    fn default() -> Self {
        Self { id: 0, path: String::new(), enabled: true, x: 120, y: 160, width: 0, flip: false, speed: 1.0, base_bpm: 120.0, stacking: None }
    }
}

impl MascotConfig {
    /// The layer this mascot uses, given the setting for all mascots.
    pub fn layer(&self, global: Stacking) -> Stacking {
        self.stacking.unwrap_or(global)
    }

    /// The name shown in the list: the file name without its folder.
    pub fn name(&self) -> String {
        // Split on both kinds of slash so Windows paths work no matter where this runs.
        let file = self.path.rsplit(['/', '\\']).next().unwrap_or(&self.path);
        match file.rsplit_once('.') {
            Some((stem, _)) if !stem.is_empty() => stem.to_string(),
            _ => file.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub mascots: Vec<MascotConfig>,
}

impl Config {
    /// Clamp every value into its allowed range and drop unusable entries.
    pub fn sanitize(&mut self) {
        let s = &mut self.settings;
        s.manual_bpm = clamp(s.manual_bpm, 30.0, 300.0, 120.0);
        s.global_speed = clamp(s.global_speed, 0.1, 4.0, 1.0);
        if ![0.5, 1.0, 2.0].contains(&s.correction) {
            s.correction = 1.0;
        }
        if s.audio_device.as_deref().is_some_and(|d| d.is_empty() || d.len() > 512) {
            s.audio_device = None;
        }

        self.mascots.retain(|m| !m.path.is_empty() && m.path.len() <= 4096);
        let mut seen = std::collections::HashSet::new();
        let mut next_id = self.mascots.iter().map(|m| m.id).max().unwrap_or(0) + 1;
        for m in &mut self.mascots {
            m.speed = clamp(m.speed, 0.1, 4.0, 1.0);
            m.base_bpm = clamp(m.base_bpm, 30.0, 300.0, 120.0);
            m.width = if m.width == 0 { 0 } else { m.width.clamp(40, 4000) };
            m.x = m.x.clamp(-20000, 20000);
            m.y = m.y.clamp(-20000, 20000);
            if m.id == 0 || !seen.insert(m.id) {
                m.id = next_id; // ids must be unique and non-zero
                next_id += 1;
                seen.insert(m.id);
            }
        }
    }

    /// Read a config file. A missing or damaged file gives the defaults.
    pub fn load_from(path: &Path) -> Config {
        let mut cfg: Config = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        cfg.sanitize();
        cfg
    }

    /// Write the config. It goes to a temporary file first and is then moved into place, so a crash
    /// halfway through can never leave a half-written config behind.
    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, path)
    }

    /// Add a GIF to the library (or switch an existing entry back on). Returns its id.
    pub fn add_mascot(&mut self, path: &str) -> u64 {
        if let Some(m) = self.mascots.iter_mut().find(|m| m.path.eq_ignore_ascii_case(path)) {
            m.enabled = true;
            return m.id;
        }
        let id = self.mascots.iter().map(|m| m.id).max().unwrap_or(0) + 1;
        let n = self.mascots.len() as i32;
        // Stagger the starting positions so new mascots don't stack exactly on each other.
        self.mascots.push(MascotConfig { id, path: path.to_string(), x: 120 + (n % 6) * 90, y: 160 + (n % 4) * 60, ..Default::default() });
        id
    }
}

/// Keep `v` within `lo..=hi`; anything that isn't a real number becomes `fallback`.
fn clamp(v: f64, lo: f64, hi: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}
