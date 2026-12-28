//! Loading an animated GIF into ready-to-show frames, and playing them.
//!
//! A GIF stores each frame as a small rectangle drawn over the previous result, and says what to do
//! with that area afterwards ("disposal"). We apply those rules on one full-size canvas, then scale
//! every finished picture to the size it will be shown at. Only the scaled pictures are kept.

use crate::scale::scale_to_premultiplied_bgra;
use gif::{ColorOutput, DecodeOptions, DisposalMethod};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

/// Limits that protect against huge or hostile files.
pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_DIMENSION: u16 = 4096;
pub const MAX_FRAMES: usize = 3000;

/// One ready-to-show picture.
pub struct Frame {
    /// Premultiplied BGRA, `width * height * 4` bytes.
    pub bgra: Vec<u8>,
    /// How long to show it at normal speed.
    pub delay_ms: u32,
}

/// A whole animation at one fixed display size.
pub struct Animation {
    pub width: usize,
    pub height: usize,
    pub frames: Vec<Frame>,
}

/// The GIF's own size, read from its header (no decoding).
pub fn gif_size(path: &Path) -> Result<(u16, u16), String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut head = [0u8; 10];
    f.read_exact(&mut head).map_err(|e| e.to_string())?;
    if &head[0..4] != b"GIF8" {
        return Err("not a GIF file".into());
    }
    Ok((u16::from_le_bytes([head[6], head[7]]), u16::from_le_bytes([head[8], head[9]])))
}

/// Browsers treat 0 and 10 ms delays as 100 ms, and so do we. `delay` is in 1/100 s as stored in GIFs.
fn delay_to_ms(delay: u16) -> u32 {
    if delay <= 1 {
        100
    } else {
        delay as u32 * 10
    }
}

/// Decode `path`, compose every frame, and scale each to `target_w` pixels wide (keeping the
/// proportions; up to 4x the GIF's own size and 1600 px, enlarged smoothly).
pub fn load_scaled(path: &Path, target_w: usize, flip: bool) -> Result<Animation, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_FILE_BYTES {
        return Err("GIF file is too large".into());
    }
    let file = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
    let mut opts = DecodeOptions::new();
    opts.set_color_output(ColorOutput::RGBA);
    let mut decoder = opts.read_info(file).map_err(|e| e.to_string())?;

    let (sw, sh) = (decoder.width(), decoder.height());
    if sw == 0 || sh == 0 || sw > MAX_DIMENSION || sh > MAX_DIMENSION {
        return Err("GIF dimensions are not supported".into());
    }
    let (sw, sh) = (sw as usize, sh as usize);
    let max_w = (sw * 4).min(1600).max(16);
    let dw = target_w.clamp(16, max_w);
    let dh = ((dw * sh) as f64 / sw as f64).round().max(1.0) as usize;

    let mut canvas = vec![0u8; sw * sh * 4]; // the full-size picture so far (straight RGBA)
    let mut saved: Option<Vec<u8>> = None; // copy for "restore to previous" disposal
    let mut prev: Option<(usize, usize, usize, usize, DisposalMethod)> = None; // left, top, w, h, disposal
    let mut frames = Vec::new();

    while let Some(frame) = decoder.read_next_frame().map_err(|e| e.to_string())? {
        if frames.len() >= MAX_FRAMES {
            return Err("GIF has too many frames".into());
        }
        // 1. Undo / clear the previous frame as it asked.
        if let Some((l, t, w, h, disposal)) = prev {
            match disposal {
                DisposalMethod::Background => clear_rect(&mut canvas, sw, sh, l, t, w, h),
                DisposalMethod::Previous => {
                    if let Some(s) = saved.take() {
                        canvas.copy_from_slice(&s);
                    }
                }
                _ => {}
            }
        }
        // 2. If this frame will be undone with "previous", remember the picture as it is now.
        if frame.dispose == DisposalMethod::Previous {
            saved = Some(canvas.clone());
        }
        // 3. Copy the opaque pixels of this frame's rectangle onto the canvas. GIF pixels are either
        //    fully opaque or fully transparent, so transparent ones are simply skipped.
        let (l, t, w, h) = (frame.left as usize, frame.top as usize, frame.width as usize, frame.height as usize);
        for y in 0..h {
            let cy = y + t;
            if cy >= sh {
                break;
            }
            for x in 0..w {
                let cx = x + l;
                if cx >= sw {
                    break;
                }
                let s = (y * w + x) * 4;
                if frame.buffer[s + 3] == 0 {
                    continue;
                }
                let o = (cy * sw + cx) * 4;
                canvas[o..o + 4].copy_from_slice(&frame.buffer[s..s + 4]);
            }
        }
        prev = Some((l, t, w, h, frame.dispose));

        frames.push(Frame {
            bgra: scale_to_premultiplied_bgra(&canvas, sw, sh, dw, dh, flip),
            delay_ms: delay_to_ms(frame.delay),
        });
    }
    if frames.is_empty() {
        return Err("GIF has no frames".into());
    }
    Ok(Animation { width: dw, height: dh, frames })
}

fn clear_rect(canvas: &mut [u8], sw: usize, sh: usize, l: usize, t: usize, w: usize, h: usize) {
    for y in t..(t + h).min(sh) {
        let a = (y * sw + l.min(sw)) * 4;
        let b = (y * sw + (l + w).min(sw)) * 4;
        canvas[a..b].fill(0);
    }
}

/// Keeps track of which frame is showing, advancing by elapsed time x playback speed.
pub struct Player {
    delays: Vec<u32>,
    cur: usize,
    acc_ms: f64,
}

impl Player {
    pub fn new(anim: &Animation) -> Self {
        Self { delays: anim.frames.iter().map(|f| f.delay_ms).collect(), cur: 0, acc_ms: 0.0 }
    }

    /// Index of the frame to show.
    pub fn current(&self) -> usize {
        self.cur
    }

    /// Jump to a frame (used to keep the animation in place after the mascot is resized).
    pub fn set_current(&mut self, i: usize) {
        self.cur = i.min(self.delays.len().saturating_sub(1));
        self.acc_ms = 0.0;
    }

    /// Move time forward by `dt_ms` at speed `rate` (1.0 = the GIF's own timing, 0 = paused).
    /// Returns true if the frame changed. Every frame in between is passed through in order.
    pub fn advance(&mut self, dt_ms: f64, rate: f64) -> bool {
        if self.delays.len() < 2 || rate <= 0.0 {
            return false;
        }
        self.acc_ms += dt_ms.max(0.0) * rate;
        let before = self.cur;
        while self.acc_ms >= self.delays[self.cur] as f64 {
            self.acc_ms -= self.delays[self.cur] as f64;
            self.cur = (self.cur + 1) % self.delays.len();
        }
        self.cur != before
    }
}
