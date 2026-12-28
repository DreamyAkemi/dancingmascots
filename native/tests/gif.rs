//! Tests for GIF loading, compositing, scaling and playback. The GIF files are built in memory with
//! the `gif` crate, so no binary fixtures are needed.

use gif::{DisposalMethod, Encoder, Frame, Repeat};
use mascots_core::gifload::{gif_size, load_scaled, Animation, Player};
use mascots_core::scale::scale_to_premultiplied_bgra;
use std::path::PathBuf;

const W: u16 = 40;
const H: u16 = 30;

/// A moving purple block on a transparent background (straight RGBA, full size).
fn full_picture(step: u16) -> Vec<u8> {
    let mut px = vec![0u8; W as usize * H as usize * 4];
    let (x0, y0) = (2 + step * 5, 6);
    for y in y0..y0 + 10 {
        for x in x0..x0 + 8 {
            let o = (y as usize * W as usize + x as usize) * 4;
            px[o..o + 4].copy_from_slice(&[120, 40, 200, 255]);
        }
    }
    px
}

fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("mascots-test-{}-{}.gif", std::process::id(), name))
}

/// Write a GIF of the animation, either as full-size frames or cropped to the block's rectangle.
fn write_gif(name: &str, cropped: bool, dispose: DisposalMethod) -> PathBuf {
    let path = temp_path(name);
    let file = std::fs::File::create(&path).unwrap();
    let mut enc = Encoder::new(file, W, H, &[]).unwrap();
    enc.set_repeat(Repeat::Infinite).unwrap();
    for step in 0..4u16 {
        let mut full = full_picture(step);
        let mut frame = if cropped {
            let (x0, y0, w, h) = (2 + step * 5, 6u16, 8u16, 10u16);
            let mut sub = Vec::new();
            for y in y0..y0 + h {
                for x in x0..x0 + w {
                    let o = (y as usize * W as usize + x as usize) * 4;
                    sub.extend_from_slice(&full[o..o + 4]);
                }
            }
            let mut f = Frame::from_rgba_speed(w, h, &mut sub, 10);
            f.left = x0;
            f.top = y0;
            f
        } else {
            Frame::from_rgba_speed(W, H, &mut full, 10)
        };
        frame.delay = 5;
        frame.dispose = dispose;
        enc.write_frame(&frame).unwrap();
    }
    path
}

fn alpha(anim: &Animation, frame: usize, x: usize, y: usize) -> u8 {
    anim.frames[frame].bgra[(y * anim.width + x) * 4 + 3]
}

#[test]
fn background_stays_transparent_and_the_block_is_drawn() {
    for (name, cropped) in [("full", false), ("cropped", true)] {
        let path = write_gif(name, cropped, DisposalMethod::Background);
        let anim = load_scaled(&path, W as usize, false).unwrap();
        assert_eq!((anim.width, anim.height), (W as usize, H as usize));
        assert_eq!(anim.frames.len(), 4);
        for i in 0..4 {
            assert_eq!(alpha(&anim, i, 0, 0), 0, "{name}: corner opaque in frame {i}");
            assert_eq!(alpha(&anim, i, W as usize - 1, 2), 0, "{name}: edge opaque in frame {i}");
            let bx = 2 + i * 5 + 3; // inside the block
            let o = (10 * anim.width + bx) * 4;
            // premultiplied BGRA of (120, 40, 200) with alpha 255
            assert_eq!(&anim.frames[i].bgra[o..o + 4], &[200, 40, 120, 255], "{name}: block pixel, frame {i}");
        }
        std::fs::remove_file(path).ok();
    }
}

#[test]
fn cropped_frames_look_identical_to_full_frames() {
    // The case that tripped up the Electron version's testing: the same animation stored as small
    // cropped rectangles (what many editors export) must look exactly like the full-frame one.
    let a = load_scaled(&write_gif("eq-full", false, DisposalMethod::Background), W as usize, false).unwrap();
    let b = load_scaled(&write_gif("eq-crop", true, DisposalMethod::Background), W as usize, false).unwrap();
    assert_eq!(a.frames.len(), b.frames.len());
    for i in 0..a.frames.len() {
        assert_eq!(a.frames[i].bgra, b.frames[i].bgra, "frame {i} differs");
    }
}

#[test]
fn leave_in_place_disposal_keeps_earlier_pixels() {
    // With "keep", each frame is drawn over the last, so the block leaves a trail.
    let anim = load_scaled(&write_gif("keep", true, DisposalMethod::Keep), W as usize, false).unwrap();
    let first_block_pixel = (10 * anim.width + 2 + 3) * 4 + 3;
    assert_eq!(anim.frames[0].bgra[first_block_pixel], 255);
    assert_eq!(anim.frames[3].bgra[first_block_pixel], 255, "the first block should still be there");
}

#[test]
fn scaling_down_keeps_the_proportions_and_transparency() {
    let path = write_gif("scale", false, DisposalMethod::Background);
    let anim = load_scaled(&path, 20, false).unwrap();
    assert_eq!((anim.width, anim.height), (20, 15));
    assert_eq!(anim.frames[0].bgra.len(), 20 * 15 * 4);
    assert_eq!(alpha(&anim, 0, 0, 0), 0);
    // can be enlarged (smoothly), but only up to 4x the GIF's own size
    assert_eq!(load_scaled(&path, 100, false).unwrap().width, 100);
    assert_eq!(load_scaled(&path, 500, false).unwrap().width, W as usize * 4);
    std::fs::remove_file(path).ok();
}

#[test]
fn flip_mirrors_left_to_right() {
    let path = write_gif("flip", false, DisposalMethod::Background);
    let normal = load_scaled(&path, W as usize, false).unwrap();
    let flipped = load_scaled(&path, W as usize, true).unwrap();
    let w = normal.width;
    for x in 0..w {
        let a = &normal.frames[0].bgra[(10 * w + x) * 4..(10 * w + x) * 4 + 4];
        let b = &flipped.frames[0].bgra[(10 * w + (w - 1 - x)) * 4..(10 * w + (w - 1 - x)) * 4 + 4];
        assert_eq!(a, b);
    }
    std::fs::remove_file(path).ok();
}

#[test]
fn delays_follow_the_browser_rule() {
    let path = write_gif("delay", false, DisposalMethod::Background);
    let anim = load_scaled(&path, W as usize, false).unwrap();
    assert!(anim.frames.iter().all(|f| f.delay_ms == 50)); // 5 hundredths of a second
    std::fs::remove_file(path).ok();
}

#[test]
fn header_gives_the_gif_size_without_decoding() {
    let path = write_gif("size", false, DisposalMethod::Background);
    assert_eq!(gif_size(&path).unwrap(), (W, H));
    std::fs::remove_file(path).ok();
}

#[test]
fn rejects_files_that_are_not_gifs() {
    let path = temp_path("junk");
    std::fs::write(&path, b"this is not a gif at all").unwrap();
    assert!(load_scaled(&path, 100, false).is_err());
    assert!(gif_size(&path).is_err());
    std::fs::remove_file(path).ok();
}

// ---- scaling maths ----

#[test]
fn solid_colour_survives_scaling() {
    let src: Vec<u8> = (0..16).flat_map(|_| [10u8, 100, 200, 255]).collect(); // 4x4 solid
    let out = scale_to_premultiplied_bgra(&src, 4, 4, 2, 2, false);
    for px in out.chunks(4) {
        assert_eq!(px, &[200, 100, 10, 255]);
    }
}

#[test]
fn transparent_pixels_do_not_tint_their_neighbours() {
    // Left pixel opaque red, right pixel transparent (but white underneath): the average must be
    // half-transparent red with no white mixed in.
    let src = [255u8, 0, 0, 255, 255, 255, 255, 0];
    let out = scale_to_premultiplied_bgra(&src, 2, 1, 1, 1, false);
    assert_eq!(out[3], 128, "alpha"); // 0.5 coverage
    assert_eq!(out[2], 128, "premultiplied red");
    assert_eq!(out[0], 0, "no blue");
    assert_eq!(out[1], 0, "no green");
}

// ---- playback ----

fn anim_with_delays(delays: &[u32]) -> Animation {
    Animation {
        width: 1,
        height: 1,
        frames: delays.iter().map(|&d| mascots_core::gifload::Frame { bgra: vec![0; 4], delay_ms: d }).collect(),
    }
}

#[test]
fn player_advances_and_loops() {
    let mut p = Player::new(&anim_with_delays(&[100, 100, 100]));
    assert!(!p.advance(50.0, 1.0));
    assert_eq!(p.current(), 0);
    assert!(p.advance(60.0, 1.0)); // 110 ms in
    assert_eq!(p.current(), 1);
    assert!(p.advance(200.0, 1.0)); // passes frame 1 and 2, back to 0
    assert_eq!(p.current(), 0);
}

#[test]
fn player_speed_scales_time_and_zero_pauses() {
    let mut fast = Player::new(&anim_with_delays(&[100, 100, 100, 100]));
    fast.advance(100.0, 2.0); // twice as fast: two frames in 100 ms
    assert_eq!(fast.current(), 2);

    let mut paused = Player::new(&anim_with_delays(&[100, 100]));
    assert!(!paused.advance(10_000.0, 0.0));
    assert_eq!(paused.current(), 0);
}

#[test]
fn enlarging_is_smooth_and_keeps_transparency() {
    // A 2x1 picture, left pixel opaque red and right pixel transparent, enlarged to 6x1: alpha must fade
    // from opaque to transparent, never jump or overshoot.
    let src = [255u8, 0, 0, 255, 0, 0, 0, 0];
    let out = scale_to_premultiplied_bgra(&src, 2, 1, 6, 1, false);
    let alphas: Vec<u8> = out.chunks(4).map(|p| p[3]).collect();
    assert_eq!(alphas[0], 255);
    assert_eq!(alphas[5], 0);
    assert!(alphas.windows(2).all(|w| w[0] >= w[1]), "alpha should only fall: {alphas:?}");
    assert!(alphas[2] > 0 && alphas[2] < 255, "there is a soft edge: {alphas:?}");
}

#[test]
fn solid_colour_survives_enlarging() {
    let src: Vec<u8> = (0..4).flat_map(|_| [10u8, 100, 200, 255]).collect(); // 2x2 solid
    for px in scale_to_premultiplied_bgra(&src, 2, 2, 7, 5, false).chunks(4) {
        assert_eq!(px, &[200, 100, 10, 255]);
    }
}
