//! A level's picture made from any still: a window of it at the size a
//! reader needs (docs/apps/studio/design/level-picture.md, "What the game
//! reads"). The game's slot has one size and no mips, so a still is
//! brought down to it here once, by area and with its edges kept, instead
//! of being sampled at a few points.

use super::{LARGE_H, LARGE_W, PREVIEW_H, PREVIEW_W};

/// The most UTF-16 units of a name and of a description the game's list
/// holds: its fields less the terminator.
pub const NAME_MAX: usize = super::NAME_UNITS - 1;
pub const DESCRIPTION_MAX: usize = super::DESCRIPTION_UNITS - 1;

/// How much of the detail an average takes off is given back.
const KEEP_EDGES: f32 = 0.6;
/// A window this many times the size it is brought down to, or more, has
/// its edges kept; nearer its own size an average takes nothing off.
const SHRUNK: f64 = 1.5;

/// The part of a `w` by `h` picture that is shown when it covers a `dw`
/// by `dh` one: its middle, `[x, y, width, height]` in its pixels.
pub fn cover(w: usize, h: usize, dw: usize, dh: usize) -> [f64; 4] {
    let scale = (dw as f64 / w as f64).max(dh as f64 / h as f64);
    let (sw, sh) = (dw as f64 / scale, dh as f64 / scale);
    [(w as f64 - sw) / 2.0, (h as f64 - sh) / 2.0, sw, sh]
}

/// Which source pixels one output pixel is made of, and how much of each.
struct Taps {
    first: usize,
    weights: Vec<f32>,
}

/// The taps of `out` pixels over `len` source pixels from `from`, of a
/// picture `size` long: a pixel's own area where the picture is brought
/// down, the two nearest pixels where it is not.
fn taps(from: f64, len: f64, size: usize, out: usize) -> Vec<Taps> {
    let step = len / out as f64;
    let last = (size - 1) as f64;
    (0..out)
        .map(|i| {
            if step <= 1.0 {
                let at = (from + (i as f64 + 0.5) * step - 0.5).clamp(0.0, last);
                let t = at.fract() as f32;
                let first = at.floor() as usize;
                let weights = if t > 0.0 { vec![1.0 - t, t] } else { vec![1.0] };
                return Taps { first, weights };
            }
            let a = (from + i as f64 * step).clamp(0.0, last);
            let b = (from + (i + 1) as f64 * step).clamp(a, size as f64);
            let first = a.floor() as usize;
            let end = (b.ceil() as usize).clamp(first + 1, size);
            let mut weights: Vec<f32> = (first..end)
                .map(|p| (b.min(p as f64 + 1.0) - a.max(p as f64)).max(0.0) as f32)
                .collect();
            let sum: f32 = weights.iter().sum();
            if sum > 0.0 {
                weights.iter_mut().for_each(|w| *w /= sum);
            } else {
                weights = vec![1.0];
            }
            Taps { first, weights }
        })
        .collect()
}

/// `window` (`[x, y, width, height]`, in pixels) of a `w` by `h` RGBA
/// picture at `dw` by `dh`: averaged by area with its edges kept where it
/// is brought down, bilinear where it is not.
pub fn window(w: usize, h: usize, rgba: &[u8], [x, y, sw, sh]: [f64; 4], dw: usize, dh: usize) -> Vec<u8> {
    assert_eq!(rgba.len(), w * h * 4);
    let (across, down) = (taps(x, sw, w, dw), taps(y, sh, h, dh));
    // The source rows any output row reads, each brought across once.
    let top = down.iter().map(|t| t.first).min().unwrap_or(0);
    let end = down.iter().map(|t| t.first + t.weights.len()).max().unwrap_or(0);
    let mut rows = vec![0f32; (end - top) * dw * 4];
    for (row, out) in rows.chunks_exact_mut(dw * 4).enumerate() {
        let src = &rgba[(top + row) * w * 4..][..w * 4];
        for (t, o) in across.iter().zip(out.as_chunks_mut::<4>().0) {
            for (k, weight) in t.weights.iter().enumerate() {
                let p = &src[(t.first + k) * 4..][..4];
                for c in 0..4 {
                    o[c] += f32::from(p[c]) * weight;
                }
            }
        }
    }
    let mut out = vec![0f32; dw * dh * 4];
    for (t, o) in down.iter().zip(out.chunks_exact_mut(dw * 4)) {
        for (k, weight) in t.weights.iter().enumerate() {
            let src = &rows[(t.first - top + k) * dw * 4..][..dw * 4];
            for (v, s) in o.iter_mut().zip(src) {
                *v += s * weight;
            }
        }
    }
    if sw / dw as f64 >= SHRUNK && sh / dh as f64 >= SHRUNK {
        out = edges_kept(&out, dw, dh);
    }
    out.into_iter().map(|v| v.round().clamp(0.0, 255.0) as u8).collect()
}

/// `v` with the detail an average softened given back, never past the
/// brightest and darkest pixel beside it, so an edge has no halo. Alpha is
/// left as it is.
fn edges_kept(v: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = v.to_vec();
    for y in 0..h {
        for x in 0..w {
            for c in 0..3 {
                let at = |x: usize, y: usize| v[(y * w + x) * 4 + c];
                let (mut sum, mut n, mut lo, mut hi) = (0.0, 0.0, f32::MAX, f32::MIN);
                for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let p = at(xx, yy);
                        sum += p;
                        n += 1.0;
                        lo = lo.min(p);
                        hi = hi.max(p);
                    }
                }
                let p = at(x, y);
                out[(y * w + x) * 4 + c] = (p + (p - sum / n) * KEEP_EDGES).clamp(lo, hi);
            }
        }
    }
    out
}

/// The picture a package keeps from `rect` of a still: `(width, height,
/// RGBA)`, opaque, in the slot's shape. As many pixels as the still has
/// there, at least the slot's 220 by 207 and at most the 880 by 828 the
/// menus draw it at on a big window, since nothing reads more.
pub fn kept(w: usize, h: usize, rgba: &[u8], rect: [f64; 4]) -> (usize, usize, Vec<u8>) {
    let tall = (rect[3].round() as usize).clamp(PREVIEW_H, LARGE_H);
    let (dw, dh) = if tall == LARGE_H {
        (LARGE_W, LARGE_H)
    } else {
        ((tall * PREVIEW_W).div_ceil(PREVIEW_H), tall)
    };
    let mut out = window(w, h, rgba, rect, dw, dh);
    out.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 0xff);
    (dw, dh, out)
}

/// The picture the game's own slot holds, RGBA at 220 by 207: `picture`
/// (`w` by `h`) covering it, with the slot's see-through middle, cut
/// corner and, from `slot` (RGBA of the picture there before), its border.
pub fn slot(w: usize, h: usize, picture: &[u8], slot: Option<&[u8]>) -> Vec<u8> {
    let mut out = window(w, h, picture, cover(w, h, PREVIEW_W, PREVIEW_H), PREVIEW_W, PREVIEW_H);
    let slot = slot.filter(|s| s.len() == super::PREVIEW_LEN);
    for (i, p) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        p[3] = super::preview_alpha(i % PREVIEW_W, i / PREVIEW_W);
        if let (0xff, Some(s)) = (p[3], slot) {
            p[..3].copy_from_slice(&s[i * 4..i * 4 + 3]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn still(w: usize, h: usize, px: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let [r, g, b] = px(x, y);
                [r, g, b, 255]
            })
            .collect()
    }

    /// Lines one pixel wide come down to their mean, whatever pixel the
    /// output's centre falls on: sampling a few points gave stripes.
    #[test]
    fn a_picture_brought_down_is_averaged_by_area() {
        let s = still(880, 828, |x, _| if x % 2 == 0 { [255; 3] } else { [0; 3] });
        let out = window(880, 828, &s, cover(880, 828, 220, 207), 220, 207);
        for p in out.as_chunks::<4>().0 {
            assert!((127..=128).contains(&p[0]), "{p:?}");
            assert_eq!(p[3], 255);
        }
    }

    /// An edge keeps its two sides: nothing brighter than the bright side
    /// or darker than the dark one.
    #[test]
    fn an_edge_has_no_halo() {
        let s = still(880, 828, |x, _| if x < 442 { [200; 3] } else { [60; 3] });
        let out = window(880, 828, &s, cover(880, 828, 220, 207), 220, 207);
        assert!(out.as_chunks::<4>().0.iter().all(|p| (60..=200).contains(&p[0])));
        let px = |x: usize| out[(100 * 220 + x) * 4];
        assert_eq!((px(20), px(200)), (200, 60));
    }

    /// The window is what is kept: a corner of the still, not its middle.
    #[test]
    fn a_window_takes_its_own_part_of_the_still() {
        let s = still(1920, 1080, |x, y| [(x / 8) as u8, (y / 8) as u8, 0]);
        let (w, h, out) = kept(1920, 1080, &s, [0.0, 0.0, 440.0, 414.0]);
        assert_eq!((w, h), (440, 414), "as many pixels as the still has there");
        assert_eq!(out[..4], [0, 0, 0, 255]);
        let end = &out[out.len() - 4..];
        assert!(end[0].abs_diff(54) <= 1 && end[1].abs_diff(51) <= 1, "{end:?}");
    }

    #[test]
    fn what_is_kept_is_between_the_slot_and_the_menu_s_largest() {
        let s = still(64, 64, |_, _| [9, 9, 9]);
        let (w, h, _) = kept(64, 64, &s, cover(64, 64, 220, 207));
        assert_eq!((w, h), (PREVIEW_W, PREVIEW_H));
        let s = still(2000, 1900, |_, _| [9, 9, 9]);
        let (w, h, out) = kept(2000, 1900, &s, cover(2000, 1900, 220, 207));
        assert_eq!((w, h), (LARGE_W, LARGE_H));
        assert_eq!(out.len(), LARGE_W * LARGE_H * 4);
    }

    /// The disc's slot keeps its border's colours and its cut corner.
    #[test]
    fn a_slot_keeps_its_border() {
        let s = still(440, 414, |_, _| [10, 20, 30]);
        let before = [1u8, 2, 3, 255].repeat(PREVIEW_W * PREVIEW_H);
        let out = slot(440, 414, &s, Some(&before));
        let px = |x: usize, y: usize| &out[(y * PREVIEW_W + x) * 4..][..4];
        assert_eq!(px(0, 0), [1, 2, 3, 255]);
        assert_eq!(px(100, 100), [10, 20, 30, 0xbf]);
        assert_eq!(px(219, 206)[3], 0);
    }
}
