//! Turns raw audio into tempo readings: the part of the app that "listens".
//!
//! Audio arrives from the sound card in small chunks of any size, any sample rate and any number of
//! channels. This module mixes it down to mono, cuts it into ~60 analysis frames a second, measures
//! each frame's loudness and how much *new* sound energy appeared (spectral flux, from an FFT), and
//! hands those two numbers to the [`TempoTracker`]. It mirrors what the Electron version got from
//! the browser's `AnalyserNode`, so both versions see the music the same way.
//!
//! It has no dependency on any audio library, so it is tested here with synthetic drum audio.

use crate::tempo::{spectral_flux, TempoState, TempoTracker};
use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::f32::consts::PI;
use std::sync::Arc;

/// FFT size (a power of two). 2048 samples is ~43 ms at 48 kHz.
const FFT_SIZE: usize = 2048;
/// Analysis frames per second.
const FRAMES_PER_SEC: u32 = 60;
/// Only energy below this frequency counts towards onsets (kicks, snares and bass live here).
const FLUX_MAX_HZ: f32 = 4450.0;

pub struct Analyser {
    sample_rate: u32,
    tracker: TempoTracker,
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    ring: Vec<f32>, // the most recent FFT_SIZE mono samples (circular)
    ring_pos: usize,
    hop: usize,       // samples between analysis frames
    since_hop: usize, // samples since the last analysis frame
    total_samples: u64,
    prev_db: Vec<f32>, // spectrum of the previous frame, in dB
    cur_db: Vec<f32>,
    frame_in: Vec<f32>,
    frame_out: Vec<Complex<f32>>,
    flux_bins: usize,
}

impl Analyser {
    pub fn new(sample_rate: u32) -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
        // Blackman window, as used by the Web Audio AnalyserNode.
        let window = (0..FFT_SIZE)
            .map(|n| {
                let x = n as f32 / FFT_SIZE as f32;
                0.42 - 0.5 * (2.0 * PI * x).cos() + 0.08 * (4.0 * PI * x).cos()
            })
            .collect();
        let bin_hz = sample_rate as f32 / FFT_SIZE as f32;
        let bins = FFT_SIZE / 2 + 1;
        Self {
            sample_rate,
            tracker: TempoTracker::default(),
            frame_out: fft.make_output_vec(),
            fft,
            window,
            ring: vec![0.0; FFT_SIZE],
            ring_pos: 0,
            hop: (sample_rate / FRAMES_PER_SEC).max(1) as usize,
            since_hop: 0,
            total_samples: 0,
            prev_db: vec![-100.0; bins],
            cur_db: vec![-100.0; bins],
            frame_in: vec![0.0; FFT_SIZE],
            flux_bins: ((FLUX_MAX_HZ / bin_hz).round() as usize).clamp(8, bins),
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Seconds of audio processed so far (the clock the tempo tracker's beat times use).
    pub fn time(&self) -> f64 {
        self.total_samples as f64 / self.sample_rate as f64
    }

    /// Forget the music heard so far (e.g. after switching device).
    pub fn reset(&mut self) {
        self.tracker.reset();
        self.prev_db.fill(-100.0);
    }

    /// Feed interleaved samples (`channels` per frame). Any chunk size works.
    pub fn process(&mut self, interleaved: &[f32], channels: usize) {
        let channels = channels.max(1);
        for frame in interleaved.chunks_exact(channels) {
            let mono = frame.iter().sum::<f32>() / channels as f32;
            self.ring[self.ring_pos] = mono;
            self.ring_pos = (self.ring_pos + 1) % FFT_SIZE;
            self.total_samples += 1;
            self.since_hop += 1;
            if self.since_hop >= self.hop {
                self.since_hop = 0;
                self.analyse_frame();
            }
        }
    }

    /// Account for `frames` samples of silence. Windows' loopback capture delivers *nothing* while
    /// nothing is playing, so the caller uses this to keep time moving.
    pub fn process_silence(&mut self, frames: usize) {
        const ZEROS: [f32; 4096] = [0.0; 4096];
        let mut left = frames;
        while left > 0 {
            let n = left.min(ZEROS.len());
            self.process(&ZEROS[..n], 1);
            left -= n;
        }
    }

    /// See [`TempoTracker::set_prefer_fast`].
    pub fn set_prefer_fast(&mut self, on: bool) {
        self.tracker.set_prefer_fast(on);
    }

    /// Latest smoothed tempo reading. Call a couple of times a second.
    pub fn update(&mut self) -> TempoState {
        self.tracker.update()
    }

    /// Measure the latest FFT_SIZE samples and give the tracker its two numbers.
    fn analyse_frame(&mut self) {
        let t = self.time();
        // The latest samples in time order (the ring is circular).
        for i in 0..FFT_SIZE {
            self.frame_in[i] = self.ring[(self.ring_pos + i) % FFT_SIZE];
        }
        let rms = (self.frame_in.iter().map(|s| s * s).sum::<f32>() / FFT_SIZE as f32).sqrt() as f64;

        // Silence: just record that it is quiet and skip the expensive spectrum work.
        if !self.tracker.playing() && rms < 0.002 {
            self.tracker.push(t, 0.0, rms);
            self.prev_db.fill(-100.0);
            return;
        }

        for (s, w) in self.frame_in.iter_mut().zip(&self.window) {
            *s *= w;
        }
        if self.fft.process(&mut self.frame_in, &mut self.frame_out).is_err() {
            return;
        }
        for (db, c) in self.cur_db.iter_mut().zip(&self.frame_out) {
            let magnitude = c.norm() / FFT_SIZE as f32;
            *db = 20.0 * magnitude.max(1e-12).log10();
        }
        let flux = spectral_flux(&self.prev_db, &self.cur_db, self.flux_bins);
        std::mem::swap(&mut self.prev_db, &mut self.cur_db);
        self.tracker.push(t, flux, rms);
    }
}
