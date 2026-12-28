//! Listening to the music playing on this PC (Windows).
//!
//! Windows can hand us a copy of everything an *output* device is playing ("loopback"). Through
//! `cpal`, opening an input stream on an output device switches that on. Unlike the browser engine
//! the Electron version used, this works for **any** output device you pick, not only the default
//! one, so you can listen to your music device (say, a Sonar "Media" output) and ignore voice chat.
//!
//! This module also keeps the listening alive: it reconnects when the default device changes, when a
//! device disappears or the stream errors out, and now and then after a long silence.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use mascots_core::analyser::Analyser;
use mascots_core::tempo::TempoState;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A device's name as shown to the user (and used to pick it).
fn device_name(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|d| d.name().to_string())
}

/// Names of all output devices that can be listened to.
pub fn list_output_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names: Vec<String> = match host.output_devices() {
        Ok(devices) => devices.filter_map(|d| device_name(&d)).collect(),
        Err(_) => Vec::new(),
    };
    names.dedup();
    names
}

/// Name of the Windows default output device.
pub fn default_output_name() -> Option<String> {
    cpal::default_host().default_output_device().and_then(|d| device_name(&d))
}

/// Is this error a real failure (the stream is dead and must be rebuilt)? The audio library also
/// reports harmless notices through its error callback: a route change it already handled itself, a
/// tiny buffer glitch, a refused real-time priority. Those must not make us tear the stream down.
fn is_fatal(kind: cpal::ErrorKind) -> bool {
    !matches!(kind, cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied)
}

/// State shared with the audio thread.
struct Shared {
    started: Instant, // wall-clock moment the stream began; audio time is kept in step with it
    analyser: Mutex<Analyser>,
    failed: AtomicBool, // the stream reported a fatal error (device unplugged, driver reset...)
    last_error: Mutex<String>, // the most recent error of any kind, to show the user what went wrong
}

impl Shared {
    /// Called on the audio thread with each chunk of interleaved samples.
    fn feed(&self, samples: &[f32], channels: usize) {
        let Ok(mut an) = self.analyser.lock() else { return };
        let rate = an.sample_rate() as f64;
        let chunk_secs = (samples.len() / channels.max(1)) as f64 / rate;
        // Windows sends no audio while nothing plays. If there was a gap, count it as silence so the
        // tracker notices the music stopped.
        let gap = self.started.elapsed().as_secs_f64() - chunk_secs - an.time();
        if gap > 0.1 {
            an.process_silence((gap * rate) as usize);
        }
        an.process(samples, channels);
    }

    /// Called from the main thread: bring the clock up to date and read the tempo.
    fn read(&self) -> Option<TempoState> {
        let mut an = self.analyser.lock().ok()?;
        let rate = an.sample_rate() as f64;
        let gap = self.started.elapsed().as_secs_f64() - an.time();
        if gap > 0.25 {
            an.process_silence((gap * rate) as usize);
        }
        Some(an.update())
    }
}

/// What the main thread learns each time it polls.
pub struct Reading {
    pub state: TempoState,
    /// A short sentence for the menu, e.g. "Listening to Speakers (Realtek)".
    pub status: String,
}

pub struct Capture {
    prefer_fast: bool,
    selected: Option<String>, // None = follow the Windows default output device
    shared: Option<Arc<Shared>>,
    stream: Option<cpal::Stream>,
    current_device: Option<String>,
    status: String,
    last_default_check: Instant,
    next_retry: Instant,
    retry_delay: Duration,
    silent_since: Option<Instant>,
    next_watchdog: Instant,
    watchdog_delay: Duration,
}

impl Capture {
    pub fn new(selected: Option<String>) -> Self {
        let now = Instant::now();
        let mut c = Self {
            prefer_fast: false,
            selected,
            shared: None,
            stream: None,
            current_device: None,
            status: String::new(),
            last_default_check: now,
            next_retry: now,
            retry_delay: Duration::from_secs(2),
            silent_since: None,
            next_watchdog: now,
            watchdog_delay: Duration::from_secs(30),
        };
        c.connect();
        c
    }

    /// Read fast music at its full tempo (see `TempoConfig::promote_double`).
    pub fn set_prefer_fast(&mut self, on: bool) {
        self.prefer_fast = on;
        if let Some(shared) = &self.shared {
            if let Ok(mut an) = shared.analyser.lock() {
                an.set_prefer_fast(on);
            }
        }
    }

    /// Choose a device by name, or `None` to follow the Windows default output.
    pub fn select(&mut self, device: Option<String>) {
        self.selected = device;
        self.connect();
    }

    /// (Re)open the stream on the chosen device.
    fn connect(&mut self) {
        self.stream = None; // drops (and stops) the old stream
        self.shared = None;
        self.current_device = None;
        self.silent_since = None;
        match self.try_build() {
            Ok((stream, shared, name)) => {
                self.status = format!("Listening to {name}");
                self.stream = Some(stream);
                self.shared = Some(shared);
                self.current_device = Some(name);
                self.retry_delay = Duration::from_secs(2);
            }
            Err(e) => {
                self.status = e;
                self.next_retry = Instant::now() + self.retry_delay;
                self.retry_delay = (self.retry_delay * 2).min(Duration::from_secs(30));
            }
        }
    }

    fn try_build(&self) -> Result<(cpal::Stream, Arc<Shared>, String), String> {
        let host = cpal::default_host();
        let device = match &self.selected {
            None => host.default_output_device().ok_or("No output device found")?,
            Some(wanted) => host
                .output_devices()
                .map_err(|e| format!("Could not list devices: {e}"))?
                .find(|d| device_name(d).as_deref() == Some(wanted.as_str()))
                .ok_or_else(|| format!("Device not found: {wanted}"))?,
        };
        let name = device_name(&device).unwrap_or_else(|| "output device".into());
        // Loopback records what the device is *playing*, in the format it plays it.
        let supported = device.default_output_config().map_err(|e| format!("{name}: {e}"))?;
        let channels = supported.channels() as usize;
        let rate = supported.sample_rate();
        let format = supported.sample_format();
        let config = supported.config();

        let mut analyser = Analyser::new(rate);
        analyser.set_prefer_fast(self.prefer_fast);
        let shared = Arc::new(Shared {
            started: Instant::now(),
            analyser: Mutex::new(analyser),
            failed: AtomicBool::new(false),
            last_error: Mutex::new(String::new()),
        });
        let on_error = {
            let shared = shared.clone();
            move |e: cpal::Error| {
                if let Ok(mut last) = shared.last_error.lock() {
                    *last = format!("{:?}: {e}", e.kind());
                }
                if is_fatal(e.kind()) {
                    shared.failed.store(true, Ordering::Relaxed);
                }
            }
        };
        let stream = match format {
            SampleFormat::F32 => {
                device.build_input_stream::<f32, _, _>(config, callback::<f32>(shared.clone(), channels), on_error, None)
            }
            SampleFormat::I16 => {
                device.build_input_stream::<i16, _, _>(config, callback::<i16>(shared.clone(), channels), on_error, None)
            }
            SampleFormat::I32 => {
                device.build_input_stream::<i32, _, _>(config, callback::<i32>(shared.clone(), channels), on_error, None)
            }
            other => return Err(format!("{name}: unsupported sample format {other:?}")),
        }
        .map_err(|e| format!("{name}: {e}"))?;
        stream.play().map_err(|e| format!("{name}: {e}"))?;
        Ok((stream, shared, name))
    }

    /// Call about twice a second. Reads the tempo and takes care of reconnecting.
    pub fn poll(&mut self) -> Reading {
        let now = Instant::now();

        // 1. The stream broke: reconnect (with a growing delay between attempts).
        if self.shared.as_ref().is_some_and(|s| s.failed.load(Ordering::Relaxed)) {
            let reason = self.shared.as_ref().and_then(|s| s.last_error.lock().ok().map(|e| e.clone())).unwrap_or_default();
            self.stream = None;
            self.shared = None;
            self.status = format!("Audio device lost ({reason}), reconnecting...");
            self.next_retry = now + self.retry_delay;
            self.retry_delay = (self.retry_delay * 2).min(Duration::from_secs(30));
        }

        // 2. Following the default: notice when Windows switches it.
        if self.selected.is_none() && now.duration_since(self.last_default_check) > Duration::from_secs(2) {
            self.last_default_check = now;
            if self.shared.is_some() && default_output_name() != self.current_device {
                self.connect();
            }
        }

        // 3. Not connected: try again when it is time.
        if self.shared.is_none() && now >= self.next_retry {
            self.connect();
        }

        let Some(shared) = self.shared.clone() else {
            return Reading { state: idle_state(), status: self.status.clone() };
        };
        let state = shared.read().unwrap_or_else(idle_state);

        // 4. Watchdog: after a long silence, reopen the stream in case it went stale. Waits longer
        //    each time the silence continues.
        if state.playing {
            self.silent_since = None;
            self.watchdog_delay = Duration::from_secs(30);
            self.next_watchdog = now;
        } else {
            let since = *self.silent_since.get_or_insert(now);
            if now.duration_since(since) >= Duration::from_secs(30) && now >= self.next_watchdog {
                self.next_watchdog = now + self.watchdog_delay;
                self.watchdog_delay = (self.watchdog_delay * 2).min(Duration::from_secs(600));
                self.connect();
            }
        }

        let name = self.current_device.clone().unwrap_or_default();
        let status = if state.playing { format!("Listening to {name}") } else { format!("No sound on {name}") };
        Reading { state, status }
    }
}

fn idle_state() -> TempoState {
    TempoState { playing: false, bpm: None, raw: None, confidence: 0.0, trusted: false, beat_t: None, period: None }
}

/// Build the audio-thread callback for samples of type `T`, converting them to `f32` first.
fn callback<T>(shared: Arc<Shared>, channels: usize) -> impl FnMut(&[T], &cpal::InputCallbackInfo) + Send + 'static
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let mut buf: Vec<f32> = Vec::new();
    move |data: &[T], _info: &cpal::InputCallbackInfo| {
        buf.clear();
        buf.extend(data.iter().map(|&s| f32::from_sample_(s)));
        shared.feed(&buf, channels);
    }
}
