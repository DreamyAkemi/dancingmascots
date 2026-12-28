//! Real-time tempo + beat tracking. A direct port of the tempo engine of the earlier JavaScript (Electron)
//! version, so both behave the same and share the same test vectors.
//!
//! How it works
//! ------------
//! 1. The caller feeds in an "onset strength" number (how much new sound energy just appeared,
//!    e.g. spectral flux) plus a loudness number, about 60 times a second.
//! 2. We keep the last few seconds of onset strength in a small buffer.
//! 3. For every candidate tempo (70-180 BPM) we slide a train of evenly spaced pulses over that
//!    buffer and measure how well the pulses line up with the onsets (a "comb filter"). The best
//!    scoring tempo wins.
//! 4. The winning tempo is smoothed over time so the dancers don't jitter, and a reading is only
//!    trusted when its confidence is high enough: during a beatless intro or breakdown the last
//!    confident tempo is held instead of following guesses.
//! 5. The best pulse alignment also tells us *when* beats fall, for the optional beat bounce.

use std::collections::VecDeque;

/// A reading is only "trusted" when its confidence is at least this (0..1). Measured on synthetic
/// tracks: clear drums score 0.65-0.8, quiet drums 0.45-0.7, while noise / pads / beatless
/// sections stay at 0.14-0.40 (95% below 0.31).
const TRUST_CONFIDENCE: f64 = 0.42;
/// Without any trusted reading for this long, forget the held tempo (probably a different song).
const HOLD_MAX_SEC: f64 = 45.0;
/// If we have NEVER got a trusted reading after this long, accept consistent low-confidence ones
/// (some real music is just hard to read).
const FALLBACK_AFTER_SEC: f64 = 30.0;
const FALLBACK_MIN_CONFIDENCE: f64 = 0.25;

/// "Prefer fast tempo" mode: a detected tempo below this is checked for a double-time reading.
const PROMOTE_BELOW_BPM: f64 = 95.0;
/// ... but the doubled tempo may not exceed this.
const PROMOTE_MAX_BPM: f64 = 200.0;
/// ... and is only taken when the beats in between the strong ones carry at least this fraction of
/// the strong beats' energy. Drum & bass has its backbone every second beat (so it reads as 87) but
/// also ghost notes and hats on the beats in between; a genuinely slow song has far less there.
pub const PROMOTE_SUPPORT: f64 = 0.55;

/// Tunable settings. `Default` gives the values the Electron version uses.
#[derive(Debug, Clone)]
pub struct TempoConfig {
    /// Onset buffer resolution in Hz.
    pub rate: f64,
    /// Seconds of history analysed.
    pub window_sec: f64,
    pub min_bpm: f64,
    pub max_bpm: f64,
    /// RMS loudness below this counts as silence.
    pub silence_level: f64,
    /// Silence must last this long to count as "stopped".
    pub silence_hold_sec: f64,
    /// `Some(x)`: if a tempo under 95 BPM has at least `x` times as much support at double speed,
    /// report the double (87 -> 174). Off by default, because some real songs are slow.
    pub promote_double: Option<f64>,
}

impl Default for TempoConfig {
    fn default() -> Self {
        Self { rate: 50.0, window_sec: 7.0, min_bpm: 70.0, max_bpm: 180.0, silence_level: 0.002, silence_hold_sec: 2.0, promote_double: None }
    }
}

/// What `update()` reports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoState {
    /// Is there sound right now?
    pub playing: bool,
    /// Tempo to use (`None` = no tempo known yet).
    pub bpm: Option<f64>,
    /// Latest unsmoothed estimate (for graphing).
    pub raw: Option<f64>,
    /// 0..1 for the latest reading.
    pub confidence: f64,
    /// False while the latest reading was too unsure to use (`bpm` is then "held").
    pub trusted: bool,
    /// Time (same clock as `push`) of a beat on the beat grid.
    pub beat_t: Option<f64>,
    /// Seconds per beat on that grid.
    pub period: Option<f64>,
}

/// The cleaned-up onset envelope, sampled with linear interpolation.
struct Envelope {
    s: Vec<f64>,
}

impl Envelope {
    fn len(&self) -> usize {
        self.s.len()
    }

    /// Envelope value at the fractional bin position `p` (0 outside the buffer).
    fn at(&self, p: f64) -> f64 {
        let n = self.s.len();
        if p < 0.0 || p > (n as f64) - 1.0 {
            return 0.0;
        }
        let i = p.floor() as usize;
        let f = p - i as f64;
        self.s[i] * (1.0 - f) + self.s.get(i + 1).copied().unwrap_or(0.0) * f
    }
}

pub struct TempoTracker {
    cfg: TempoConfig,
    onsets: VecDeque<f64>, // onset strength per time bin, oldest first
    last_bin: Option<i64>, // absolute index of the newest bin (time * rate)
    last_loud_t: f64,      // last time we heard anything above `silence_level`
    last_t: f64,           // time of the most recent push()
    bpm: Option<f64>,      // smoothed output
    confidence: f64,
    raw: Option<f64>,
    trusted: bool,
    pending: Vec<f64>, // recent disagreeing trusted estimates
    weak: Vec<f64>,    // recent low-confidence estimates (fallback only)
    trust_ref_t: Option<f64>, // time of the last trusted reading (or when we first started guessing)
    beat_t: Option<f64>,
    period: Option<f64>,
}

impl Default for TempoTracker {
    fn default() -> Self {
        Self::new(TempoConfig::default())
    }
}

impl TempoTracker {
    pub fn new(cfg: TempoConfig) -> Self {
        Self {
            cfg,
            onsets: VecDeque::new(),
            last_bin: None,
            last_loud_t: f64::NEG_INFINITY,
            last_t: 0.0,
            bpm: None,
            confidence: 0.0,
            raw: None,
            trusted: false,
            pending: Vec::new(),
            weak: Vec::new(),
            trust_ref_t: None,
            beat_t: None,
            period: None,
        }
    }

    /// Forget everything (e.g. when the audio source changes).
    pub fn reset(&mut self) {
        self.onsets.clear();
        self.last_bin = None;
        self.bpm = None;
        self.confidence = 0.0;
        self.raw = None;
        self.pending.clear();
        self.weak.clear();
        self.trust_ref_t = None;
        self.trusted = false;
        self.beat_t = None;
        self.period = None;
    }

    /// Feed one analysis frame: time in seconds (any monotonic clock), onset strength, RMS loudness.
    pub fn push(&mut self, t: f64, onset: f64, level: f64) {
        self.last_t = t;
        if level >= self.cfg.silence_level {
            self.last_loud_t = t;
        }
        let bin = (t * self.cfg.rate).floor() as i64;
        let last = match self.last_bin {
            None => {
                // very first frame
                self.onsets.clear();
                self.onsets.push_back(onset);
                self.last_bin = Some(bin);
                return;
            }
            Some(b) => b,
        };
        if bin == last {
            // several frames landed in the same bin: keep the loudest
            if let Some(v) = self.onsets.back_mut() {
                if onset > *v {
                    *v = onset;
                }
            }
            return;
        }
        // New bin: pad any skipped bins with 0 (frames arrive at slightly irregular times).
        let max_gap = (self.cfg.rate * self.cfg.window_sec) as i64;
        let gap = (bin - last).min(max_gap);
        for _ in 1..gap {
            self.onsets.push_back(0.0);
        }
        self.onsets.push_back(onset);
        self.last_bin = Some(bin);

        // Drop history older than the analysis window.
        let max = (self.cfg.rate * self.cfg.window_sec).round() as usize;
        while self.onsets.len() > max {
            self.onsets.pop_front();
        }
    }

    /// Switch the "prefer fast tempo" mode (see [`TempoConfig::promote_double`]) on or off.
    pub fn set_prefer_fast(&mut self, on: bool) {
        let new = if on { Some(PROMOTE_SUPPORT) } else { None };
        if self.cfg.promote_double != new {
            self.cfg.promote_double = new;
            self.pending.clear(); // readings made under the old rule shouldn't vote
            self.weak.clear();
        }
    }

    /// True while sound has been heard within the last `silence_hold_sec` seconds.
    pub fn playing(&self) -> bool {
        self.last_t - self.last_loud_t <= self.cfg.silence_hold_sec
    }

    /// Turn the raw onset buffer into a cleaned-up envelope: subtract a ~0.5 s moving average (so
    /// only peaks remain), drop negatives, then blur by one bin. `None` when there is too little
    /// (or no) signal.
    fn envelope(&self) -> Option<Envelope> {
        let n = self.onsets.len();
        let rate = self.cfg.rate;
        if (n as f64) < rate * 4.0 {
            return None; // need at least ~4 s of audio
        }
        let w = (rate * 0.5).round() as usize;
        let mut prefix = vec![0.0; n + 1]; // prefix sums -> O(1) moving averages
        for i in 0..n {
            prefix[i + 1] = prefix[i] + self.onsets[i];
        }
        let mut x = vec![0.0; n];
        let mut total = 0.0;
        for i in 0..n {
            let a = i.saturating_sub(w);
            let b = (i + w + 1).min(n);
            let mean = (prefix[b] - prefix[a]) / (b - a) as f64;
            x[i] = (self.onsets[i] - mean).max(0.0);
            total += x[i];
        }
        if total <= 1e-9 {
            return None; // flat signal: nothing to track
        }
        let mut s = vec![0.0; n]; // light 3-tap blur
        for i in 0..n {
            let prev = if i > 0 { x[i - 1] } else { 0.0 };
            let next = if i + 1 < n { x[i + 1] } else { 0.0 };
            s[i] = 0.5 * x[i] + 0.25 * prev + 0.25 * next;
        }
        Some(Envelope { s })
    }

    /// Find the pulse-train alignment that best matches the envelope. Returns the mean envelope
    /// value under the pulses and the winning start offset in bins.
    fn comb(env: &Envelope, period: f64, phases: usize) -> (f64, f64) {
        let n = env.len() as f64;
        let (mut best_score, mut best_offset) = (0.0, 0.0);
        for ph in 0..phases {
            let offset = (ph as f64 / phases as f64) * period;
            let (mut acc, mut count) = (0.0, 0usize);
            let mut p = offset;
            while p < n {
                acc += env.at(p);
                count += 1;
                p += period;
            }
            if count >= 3 && acc / count as f64 > best_score {
                best_score = acc / count as f64;
                best_offset = offset;
            }
        }
        (best_score, best_offset)
    }

    /// One raw (unsmoothed) tempo estimate from the current buffer: `(bpm, confidence)`.
    pub fn estimate(&self) -> Option<(f64, f64)> {
        let env = self.envelope()?;
        let rate = self.cfg.rate;
        let steps = ((self.cfg.max_bpm - self.cfg.min_bpm) / 0.5).floor() as usize + 1;

        let (mut best_bpm, mut best_score) = (0.0, -1.0);
        let mut scores = Vec::with_capacity(steps);
        for k in 0..steps {
            let bpm = self.cfg.min_bpm + 0.5 * k as f64;
            let period = 60.0 / bpm * rate;
            // Every beat counts fully; every *other* beat counts half (rewards bar-level structure).
            let score = Self::comb(&env, period, 12).0 + 0.5 * Self::comb(&env, period * 2.0, 12).0;
            // Gentle bias towards typical dance tempos (log-normal bump centred on 115 BPM).
            let prior = (-0.5 * ((bpm / 115.0).log2() / 0.9).powi(2)).exp();
            let weighted = score * prior;
            scores.push(weighted);
            if weighted > best_score {
                best_score = weighted;
                best_bpm = bpm;
            }
        }
        // Optional: prefer the double-time reading of a slow-looking tempo (see PROMOTE_* above).
        if let Some(support) = self.cfg.promote_double {
            if best_bpm < PROMOTE_BELOW_BPM && best_bpm * 2.0 <= PROMOTE_MAX_BPM {
                let period = 60.0 / best_bpm * rate;
                let on_beats = Self::comb(&env, period, 12).0;
                let doubled = Self::comb(&env, period / 2.0, 12).0;
                if on_beats > 0.0 && doubled >= support * on_beats {
                    best_bpm *= 2.0;
                }
            }
        }
        // Confidence: how far the winner stands out from a typical (median) candidate.
        let mut sorted = scores.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median = sorted[sorted.len() / 2];
        let confidence = if best_score > 0.0 { ((best_score - median) / best_score).max(0.0) } else { 0.0 };
        Some((best_bpm, confidence))
    }

    /// Work out where beats fall for the given tempo and ease our beat grid towards it (only a
    /// little each time, so the bounce doesn't jitter).
    fn update_beat_grid(&mut self, bpm: f64) {
        let Some(env) = self.envelope() else { return };
        let Some(last_bin) = self.last_bin else { return };
        let n = env.len() as f64;
        let period_bins = 60.0 / bpm * self.cfg.rate;
        let (_, offset) = Self::comb(&env, period_bins, 48);

        // Newest beat inside the buffer, converted from bins back to seconds.
        let start_bin = last_bin as f64 - n + 1.0;
        let last_idx = offset + ((n - 1.0 - offset) / period_bins).floor() * period_bins;
        let new_beat_t = (start_bin + last_idx) / self.cfg.rate;
        let period_sec = 60.0 / bpm;

        match self.beat_t {
            None => self.beat_t = Some(new_beat_t),
            Some(cur) => {
                // Signed distance from our current grid to the new measurement, wrapped to +-half a beat.
                let mut err = (new_beat_t - cur) % period_sec;
                if err > period_sec / 2.0 {
                    err -= period_sec;
                }
                if err < -period_sec / 2.0 {
                    err += period_sec;
                }
                self.beat_t = Some(cur + 0.3 * err);
            }
        }
        self.period = Some(period_sec);
    }

    /// Smooth a trusted estimate into the reported tempo.
    fn accept_trusted(&mut self, bpm: f64) {
        match self.bpm {
            None => {
                // First lock: wait for two trusted readings in a row that agree, so one lucky blip
                // of noise can't claim a tempo.
                self.pending.push(bpm);
                if self.pending.len() > 2 {
                    self.pending.remove(0);
                }
                if self.pending.len() == 2 && (self.pending[0] / self.pending[1] - 1.0).abs() < 0.04 {
                    self.bpm = Some(self.pending[1]);
                    self.pending.clear();
                }
            }
            Some(cur) if (bpm / cur - 1.0).abs() < 0.04 => {
                self.bpm = Some(cur + 0.3 * (bpm - cur)); // small drift: ease towards it
                self.pending.clear();
            }
            Some(_) => {
                // Big change (new song? octave error?): only jump once it has been seen 3 times in a row.
                self.pending.push(bpm);
                if self.pending.len() > 4 {
                    self.pending.remove(0);
                }
                let last = *self.pending.last().unwrap();
                if self.pending.len() >= 3 && self.pending.iter().all(|v| (v / last - 1.0).abs() < 0.04) {
                    self.bpm = Some(last);
                    self.pending.clear();
                    self.beat_t = None; // tempo changed, so the old beat grid is meaningless
                }
            }
        }
    }

    /// Call a couple of times per second. Returns the smoothed state.
    ///
    /// Hold-last-tempo behaviour: when the beat disappears (a quiet intro, a breakdown) the
    /// readings become guesses. Instead of following them, we keep the last tempo we were sure
    /// about and keep the beat grid free-running, so the dancers stay in time for the drop.
    pub fn update(&mut self) -> TempoState {
        if !self.playing() {
            // After a real gap, start fresh so the next song locks on quickly.
            if self.last_t - self.last_loud_t > self.cfg.silence_hold_sec + 1.0 {
                self.reset();
            }
            return TempoState { playing: false, bpm: self.bpm, raw: None, confidence: 0.0, trusted: false, beat_t: None, period: None };
        }

        if let Some((est_bpm, est_conf)) = self.estimate() {
            self.confidence = est_conf;
            self.raw = Some(est_bpm);
            self.trusted = est_conf >= TRUST_CONFIDENCE;

            if self.trusted {
                self.trust_ref_t = Some(self.last_t);
                self.weak.clear();
                self.accept_trusted(est_bpm);
                if let Some(b) = self.bpm {
                    self.update_beat_grid(b);
                }
            } else {
                let ref_t = *self.trust_ref_t.get_or_insert(self.last_t); // start the "no trusted reading" clock
                let unsure = self.last_t - ref_t;
                if self.bpm.is_some() && unsure > HOLD_MAX_SEC {
                    // Held for too long: this is probably something new, so go back to "no tempo known".
                    self.bpm = None;
                    self.beat_t = None;
                    self.period = None;
                    self.pending.clear();
                } else if self.bpm.is_none() && unsure > FALLBACK_AFTER_SEC && est_conf >= FALLBACK_MIN_CONFIDENCE {
                    // Never found a clear beat: accept low-confidence readings if they agree with each other.
                    self.weak.push(est_bpm);
                    if self.weak.len() > 4 {
                        self.weak.remove(0);
                    }
                    let last = *self.weak.last().unwrap();
                    if self.weak.len() >= 3 && self.weak.iter().all(|v| (v / last - 1.0).abs() < 0.04) {
                        self.bpm = Some(last);
                        self.weak.clear();
                        self.update_beat_grid(last);
                    }
                }
            }
        }
        TempoState {
            playing: true,
            bpm: self.bpm,
            raw: self.raw,
            confidence: self.confidence,
            trusted: self.trusted,
            beat_t: self.beat_t,
            period: self.period,
        }
    }
}

/// Spectral flux between two magnitude spectra in dB (as an FFT analyser produces): the sum of all
/// *increases* in energy per frequency bin. A big value means something just hit (a drum, a note).
/// Only the first `bins` bins are used (~0-4 kHz, where kicks, snares and bass live), which keeps
/// hi-hat/noise from dominating.
pub fn spectral_flux(prev: &[f32], cur: &[f32], bins: usize) -> f64 {
    let n = bins.min(cur.len()).min(prev.len());
    let mut flux = 0.0_f64;
    for i in 1..n {
        let a = cur[i].max(-100.0); // clamp -infinity dB
        let b = prev[i].max(-100.0);
        let d = (a - b) as f64;
        if d > 0.0 {
            flux += d;
        }
    }
    flux
}

/// Playback-speed multiplier for a GIF.
///  * `bpm`: the song's tempo
///  * `base_bpm`: the tempo at which the GIF looks right at normal speed
///  * `smart`: if true, also consider half/double time and pick whichever gives a speed closest
///    to 1x (so a 70 BPM song still suits a 140 BPM dance)
pub fn folded_rate(bpm: f64, base_bpm: f64, smart: bool) -> f64 {
    let base = bpm / base_bpm;
    if !smart {
        return base;
    }
    let mut best = base;
    for k in [0.5, 2.0] {
        if (base * k).ln().abs() < best.ln().abs() {
            best = base * k;
        }
    }
    best
}
