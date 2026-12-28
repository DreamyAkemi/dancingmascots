//! Port of `test/tempo.test.js` from the Electron version: the same synthetic drum tracks and the
//! same expectations, so both engines are held to the same standard.

use mascots_core::tempo::{folded_rate, TempoTracker};

/// Same tiny random generator as the JS tests, so the noise is identical.
struct Lcg(u32);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 as f64 / 4294967296.0
    }
}

/// True on the frames where a 0.5 s tick passes (the app calls `update()` twice a second).
fn half_second_tick(t: f64, dt: f64) -> bool {
    (t * 2.0).floor() != ((t - dt) * 2.0).floor()
}

/// Synthetic drum track: kick on the beat, quieter off-beat hat, a little noise.
fn run(bpm: f64, seconds: f64) -> mascots_core::tempo::TempoState {
    let mut rng = Lcg(1);
    let mut tr = TempoTracker::default();
    let beat = 60.0 / bpm;
    let fps = 60.0;
    let mut t = 0.0;
    let mut st = tr.update();
    while t < seconds {
        let phase = (t % beat) / beat;
        let kick = (-phase * 25.0).exp();
        let hat = 0.4 * (-(phase - 0.5).abs() * 60.0).exp();
        tr.push(t, 20.0 * (kick + hat) + rng.next() * 3.0, 0.1);
        let dt = 1.0 / fps + (rng.next() - 0.5) * 0.008;
        t += dt;
        if half_second_tick(t, 1.0 / fps) {
            st = tr.update();
        }
    }
    st
}

#[test]
fn detects_common_tempos() {
    for bpm in [80.0, 100.0, 120.0, 128.0, 140.0, 174.0] {
        let s = run(bpm, 14.0);
        assert!(s.playing);
        // Very fast tracks are reported at half time (87 for 174); gif speed folding covers that.
        let expected = if bpm > 170.0 { bpm / 2.0 } else { bpm };
        let got = s.bpm.unwrap_or(0.0);
        assert!((got / expected - 1.0).abs() < 0.02, "expected ~{expected}, got {got} for {bpm}");
    }
}

#[test]
fn a_120_bpm_track_is_never_read_as_60() {
    // The mistake another tool made on "Upgrades" (120 BPM, read as 60-68): half time.
    let s = run(120.0, 14.0);
    let got = s.bpm.unwrap();
    assert!(got > 110.0 && got < 130.0, "got {got}");
}

#[test]
fn reports_silence_as_not_playing() {
    let mut tr = TempoTracker::default();
    let mut t = 0.0;
    while t < 5.0 {
        tr.push(t, 0.0, 0.0);
        t += 1.0 / 60.0;
    }
    assert!(!tr.update().playing);
}

#[test]
fn folded_rate_picks_nearest_to_natural_speed() {
    assert_eq!(folded_rate(120.0, 120.0, true), 1.0);
    assert_eq!(folded_rate(60.0, 120.0, true), 1.0); // 0.5 -> doubled
    assert_eq!(folded_rate(60.0, 120.0, false), 0.5);
}

#[test]
fn beat_grid_lines_up_with_the_kicks() {
    let (bpm, fps) = (120.0, 60.0);
    let beat = 60.0 / bpm;
    let mut tr = TempoTracker::default();
    let mut t = 0.0;
    let mut st = tr.update();
    while t < 14.0 {
        let phase = (t % beat) / beat;
        tr.push(t, 20.0 * (-phase * 25.0).exp(), 0.1);
        t += 1.0 / fps;
        if half_second_tick(t, 1.0 / fps) {
            st = tr.update();
        }
    }
    let (beat_t, period) = (st.beat_t.expect("beat grid"), st.period.expect("period"));
    assert!((period - beat).abs() < 0.02);
    // Kicks happen at multiples of `beat`; the grid must agree within ~60 ms.
    let off = ((beat_t % beat) + beat) % beat;
    assert!(off.min(beat - off) < 0.06, "grid off by {off}");
}

/// A song shaped like an EDM track: beatless intro, beat at 124, beatless breakdown, drop.
#[test]
fn holds_the_last_confident_tempo_through_beatless_sections() {
    let mut rng = Lcg(3);
    let beat = 60.0 / 124.0;
    let sections: [(f64, bool); 4] = [(14.0, false), (30.0, true), (46.0, false), (60.0, true)];
    let mut tr = TempoTracker::default();
    let mut seen = Vec::new(); // state at the end of each section
    let (mut t, mut s) = (0.0, 0usize);
    let mut st = tr.update();
    while t < 60.0 {
        while t >= sections[s].0 {
            seen.push(st);
            s += 1;
        }
        let onset = if sections[s].1 {
            20.0 * (-((t % beat) / beat) * 25.0).exp() + rng.next() * 3.0
        } else {
            8.0 + rng.next() * 5.0 // pads / noise
        };
        tr.push(t, onset, 0.1);
        t += 1.0 / 60.0;
        if half_second_tick(t, 1.0 / 60.0) {
            st = tr.update();
        }
    }
    seen.push(st);

    assert_eq!(seen[0].bpm, None, "no tempo should be claimed during a beatless intro");
    assert!((seen[1].bpm.unwrap() / 124.0 - 1.0).abs() < 0.02, "locks on the beat: {:?}", seen[1].bpm);
    assert!((seen[2].bpm.unwrap() / 124.0 - 1.0).abs() < 0.02, "still ~124 after the breakdown: {:?}", seen[2].bpm);
    assert!(!seen[2].trusted, "the breakdown reading should be flagged as held");
    assert!((seen[3].bpm.unwrap() / 124.0 - 1.0).abs() < 0.02, "and ~124 after the drop: {:?}", seen[3].bpm);
    assert!(seen[3].trusted);
}

// ---- "prefer fast tempo" mode (drum & bass and similar read as half their tempo by default) ----

/// Kick/snare backbone every second beat (strong) with weaker hits on the beats in between.
fn backbone_pattern(bpm: f64, strong: f64, between: f64, fast_mode: bool) -> Option<f64> {
    let mut rng = Lcg(5);
    let mut tr = TempoTracker::default();
    tr.set_prefer_fast(fast_mode);
    let beat = 60.0 / bpm;
    let (mut t, mut st) = (0.0, tr.update());
    while t < 16.0 {
        let n = (t / beat).floor() as i64;
        let phase = (t % beat) / beat;
        let amp = if n % 2 == 0 { strong } else { between };
        tr.push(t, amp * (-phase * 25.0).exp() + rng.next() * 3.0, 0.1);
        t += 1.0 / 60.0;
        if half_second_tick(t, 1.0 / 60.0) {
            st = tr.update();
        }
    }
    st.bpm
}

#[test]
fn fast_music_reads_as_half_time_by_default() {
    // The behaviour behind "Take It Away shows 87 instead of 174": documented here so a change is deliberate.
    let got = backbone_pattern(174.0, 20.0, 9.0, false).unwrap();
    assert!((got / 87.0 - 1.0).abs() < 0.03, "got {got}");
}

#[test]
fn prefer_fast_mode_reads_drum_and_bass_at_full_tempo() {
    for between in [9.0, 7.0] {
        let got = backbone_pattern(174.0, 20.0, between, true).unwrap();
        assert!((got / 174.0 - 1.0).abs() < 0.03, "between={between}: got {got}");
    }
}

#[test]
fn prefer_fast_mode_leaves_normal_tempos_alone() {
    // 100 BPM with an alternating strong/medium backbone and 128 BPM four-on-the-floor must not move.
    let pop = backbone_pattern(100.0, 20.0, 10.0, true).unwrap();
    assert!((pop / 100.0 - 1.0).abs() < 0.03, "pop got {pop}");
    let mut rng = Lcg(1);
    let mut tr = TempoTracker::default();
    tr.set_prefer_fast(true);
    let beat = 60.0 / 128.0;
    let (mut t, mut st) = (0.0, tr.update());
    while t < 14.0 {
        let phase = (t % beat) / beat;
        tr.push(t, 20.0 * (-phase * 25.0).exp() + rng.next() * 3.0, 0.1);
        t += 1.0 / 60.0;
        if half_second_tick(t, 1.0 / 60.0) {
            st = tr.update();
        }
    }
    assert!((st.bpm.unwrap() / 128.0 - 1.0).abs() < 0.02, "house got {:?}", st.bpm);
}
