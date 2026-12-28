//! End-to-end tests of the listening chain: synthetic drum AUDIO in, tempo out.

use mascots_core::analyser::Analyser;

struct Lcg(u32);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 as f32 / 4294967296.0 * 2.0 - 1.0 // -1..1
    }
}

/// One sample of a synthetic drum loop at `bpm`: a 60 Hz kick on the beat, a short noise hat on the
/// off-beat, and a faint noise floor.
fn drums(t: f64, bpm: f64, rng: &mut Lcg) -> f32 {
    let beat = 60.0 / bpm;
    let tb = t % beat;
    let kick = (2.0 * std::f64::consts::PI * 60.0 * tb).sin() * (-tb * 25.0).exp();
    let off = ((t + beat / 2.0) % beat).max(0.0);
    let hat = (rng.next() as f64) * (-off * 90.0).exp() * 0.3;
    (0.6 * kick + hat) as f32 + rng.next() * 0.002
}

/// Run `seconds` of audio through an Analyser in callback-sized chunks, calling update() twice a
/// second of audio, and return the final state.
fn run(sample_rate: u32, channels: usize, bpm: f64, seconds: f64) -> mascots_core::tempo::TempoState {
    let mut rng = Lcg(7);
    let mut an = Analyser::new(sample_rate);
    let total = (seconds * sample_rate as f64) as usize;
    let chunk = 480usize; // like a typical audio callback
    let mut next_update = 0.5;
    let mut state = an.update();
    let mut i = 0;
    while i < total {
        let n = chunk.min(total - i);
        let mut buf = Vec::with_capacity(n * channels);
        for k in 0..n {
            let s = drums((i + k) as f64 / sample_rate as f64, bpm, &mut rng);
            for _ in 0..channels {
                buf.push(s);
            }
        }
        an.process(&buf, channels);
        i += n;
        while an.time() >= next_update {
            state = an.update();
            next_update += 0.5;
        }
    }
    state
}

#[test]
fn hears_the_tempo_of_real_audio_at_48k_stereo() {
    for bpm in [90.0, 110.0, 128.0, 140.0] {
        let s = run(48000, 2, bpm, 16.0);
        let got = s.bpm.unwrap_or(0.0);
        assert!((got / bpm - 1.0).abs() < 0.03, "expected ~{bpm}, got {got} (confidence {})", s.confidence);
        assert!(s.trusted, "reading for {bpm} should be trusted (confidence {})", s.confidence);
    }
}

#[test]
fn works_at_other_sample_rates_and_in_mono() {
    for (rate, ch) in [(44100, 1), (44100, 2), (96000, 2), (22050, 1)] {
        let s = run(rate, ch, 128.0, 16.0);
        let got = s.bpm.unwrap_or(0.0);
        assert!((got / 128.0 - 1.0).abs() < 0.03, "{rate} Hz x{ch}: got {got}");
    }
}

#[test]
fn a_120_bpm_track_is_not_read_as_60() {
    let got = run(48000, 2, 120.0, 16.0).bpm.unwrap();
    assert!(got > 112.0 && got < 128.0, "got {got}");
}

#[test]
fn silence_is_not_playing_and_costs_nothing() {
    let mut an = Analyser::new(48000);
    an.process_silence(48000 * 10);
    let s = an.update();
    assert!(!s.playing);
    assert!((an.time() - 10.0).abs() < 0.1);
}

#[test]
fn music_then_a_gap_with_no_data_stops_playing() {
    // Windows delivers no audio at all while nothing plays; the caller reports the gap as silence.
    let mut an = Analyser::new(48000);
    let mut rng = Lcg(3);
    for i in 0..(48000 * 8) {
        an.process(&[drums(i as f64 / 48000.0, 128.0, &mut rng)], 1);
    }
    assert!(an.update().playing);
    an.process_silence(48000 * 4);
    assert!(!an.update().playing);
}
