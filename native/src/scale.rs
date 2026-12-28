//! Image scaling for the mascot frames.
//!
//! Frames are scaled once, when a GIF is loaded (and again if the mascot is resized), to exactly the
//! size they are shown at. That is what keeps memory low: only the small, ready-to-show pictures are
//! kept, never the full-size originals.

/// Scale straight (non-premultiplied) RGBA to `dw` x `dh` and return **premultiplied BGRA**, the
/// layout a Windows layered window wants.
///
/// It is an area average on premultiplied colour (every output pixel is the coverage-weighted mean of
/// the source pixels under it), which is the correct way to shrink pictures with transparency: fully
/// transparent pixels contribute nothing, and edges fade smoothly without dark or white fringes.
/// When enlarging, the same maths gives a plain nearest-neighbour look, which is fine because
/// mascots are never shown bigger than their GIF.
///
/// `flip` mirrors the picture left-to-right.
pub fn scale_to_premultiplied_bgra(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize, flip: bool) -> Vec<u8> {
    assert_eq!(src.len(), sw * sh * 4, "source size does not match its dimensions");
    assert!(sw > 0 && sh > 0 && dw > 0 && dh > 0);

    let xs = spans(sw, dw);
    let ys = spans(sh, dh);

    // Pass 1: horizontal. `tmp` holds sh rows of dw premultiplied RGBA float pixels.
    let mut tmp = vec![0.0_f32; sh * dw * 4];
    for y in 0..sh {
        let row = &src[y * sw * 4..(y + 1) * sw * 4];
        for (dx, span) in xs.iter().enumerate() {
            let (mut r, mut g, mut b, mut a, mut wsum) = (0.0_f32, 0.0, 0.0, 0.0, 0.0);
            for &(sx, w) in span {
                let p = &row[sx * 4..sx * 4 + 4];
                let alpha = p[3] as f32 / 255.0;
                r += p[0] as f32 * alpha * w;
                g += p[1] as f32 * alpha * w;
                b += p[2] as f32 * alpha * w;
                a += alpha * w;
                wsum += w;
            }
            let o = (y * dw + dx) * 4;
            tmp[o] = r / wsum;
            tmp[o + 1] = g / wsum;
            tmp[o + 2] = b / wsum;
            tmp[o + 3] = a / wsum;
        }
    }

    // Pass 2: vertical, writing premultiplied BGRA bytes (mirrored if asked).
    let mut out = vec![0u8; dw * dh * 4];
    for (dy, span) in ys.iter().enumerate() {
        for dx in 0..dw {
            let (mut r, mut g, mut b, mut a, mut wsum) = (0.0_f32, 0.0, 0.0, 0.0, 0.0);
            for &(sy, w) in span {
                let o = (sy * dw + dx) * 4;
                r += tmp[o] * w;
                g += tmp[o + 1] * w;
                b += tmp[o + 2] * w;
                a += tmp[o + 3] * w;
                wsum += w;
            }
            let ox = if flip { dw - 1 - dx } else { dx };
            let o = (dy * dw + ox) * 4;
            out[o] = (b / wsum + 0.5).min(255.0) as u8;
            out[o + 1] = (g / wsum + 0.5).min(255.0) as u8;
            out[o + 2] = (r / wsum + 0.5).min(255.0) as u8;
            out[o + 3] = (a / wsum * 255.0 + 0.5).min(255.0) as u8;
        }
    }
    out
}

/// For each of the `dst` output positions, the source pixels it draws from and their weights.
///
/// Shrinking uses an area average (every source pixel under the output pixel counts, by how much of
/// it is covered). Enlarging uses linear interpolation between the two nearest source pixels, so a
/// mascot made bigger than its GIF looks smooth rather than blocky.
fn spans(src: usize, dst: usize) -> Vec<Vec<(usize, f32)>> {
    let ratio = src as f64 / dst as f64;
    if ratio < 1.0 {
        return (0..dst)
            .map(|d| {
                let centre = ((d as f64 + 0.5) * ratio - 0.5).clamp(0.0, (src - 1) as f64);
                let i0 = centre.floor() as usize;
                let frac = (centre - i0 as f64) as f32;
                let i1 = (i0 + 1).min(src - 1);
                if i0 == i1 || frac <= 0.0 {
                    vec![(i0, 1.0)]
                } else {
                    vec![(i0, 1.0 - frac), (i1, frac)]
                }
            })
            .collect();
    }
    (0..dst)
        .map(|d| {
            let start = d as f64 * ratio;
            let end = ((d + 1) as f64 * ratio).max(start + 1e-6);
            let first = start.floor() as usize;
            let last = (end.ceil() as usize).min(src);
            (first..last.max(first + 1))
                .map(|s| {
                    let lo = start.max(s as f64);
                    let hi = end.min((s + 1) as f64);
                    (s.min(src - 1), (hi - lo).max(1e-6) as f32)
                })
                .collect()
        })
        .collect()
}
