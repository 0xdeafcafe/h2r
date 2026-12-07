//! The eye stream's test card (`head.testcard`, docs/extensions/game/vr-head-look.md,
//! "Colour and the test card"): a known picture of colour patches, a grey
//! ramp and resolution gratings, sent through the real encoder in place of
//! the eyes. Comparing the card's known values with a headset screenshot
//! (ship/platform/quest/shot.sh) shows what the colour path and the stream size
//! do, with no game in the way.
//!
//! The card is drawn per eye (each half of the frame is the same picture)
//! as sRGB-encoded values, the way the game's own readback is.

use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

/// Turns the card on or off; returns whether it was on.
pub fn set(on: bool) -> bool {
    ON.swap(on, Ordering::Relaxed)
}

/// The card replaces the eyes.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The patches of the colour row, left to right: red, green, blue, cyan,
/// magenta, yellow, white, black (sRGB-encoded 8-bit values).
pub const PATCHES: [[u8; 3]; 8] = [
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [0, 255, 255],
    [255, 0, 255],
    [255, 255, 0],
    [255, 255, 255],
    [0, 0, 0],
];

/// The encoded grey that displays as 50% linear light (the sRGB curve at
/// 0.5): the gamma patch is this solid, the gamma bars beside it are
/// alternating black and white lines, which also average to 50% linear.
/// The two match on screen only when the path decodes sRGB exactly.
pub const HALF_LINEAR: u8 = 188;

/// The grey ramp's step count.
pub const RAMP_STEPS: u32 = 16;

/// The grey of ramp step `i` (0 black, `RAMP_STEPS - 1` white).
pub fn ramp_grey(i: u32) -> u8 {
    (i * 255 / (RAMP_STEPS - 1)) as u8
}

/// Where the card's bands sit in one eye of height `h`: rows
/// `[start, end)` of the ramp, the patches, the gamma check and the
/// gratings; the rest above, between and below is mid grey (128).
pub fn bands(h: u32) -> [(u32, u32); 4] {
    let q = h / 8;
    [(q, 2 * q), (2 * q, 3 * q), (3 * q, 4 * q), (5 * q, 7 * q)]
}

/// The card for a frame of `size` (two eyes side by side): RGBA rows.
/// Each eye has a one pixel white border (the frame's real edge), the
/// ramp, the patches, the gamma check (left half a solid grey, right half
/// one pixel black and white lines) and four gratings of one, two, three
/// and four pixel period (the finest the stream carries first).
pub fn card(size: (u32, u32)) -> Vec<u8> {
    let (w, h) = size;
    let eye_w = (w / 2).max(1);
    let mut out = vec![0u8; (w * h * 4) as usize];
    let [ramp, patches, gamma, grating] = bands(h);
    for y in 0..h {
        for x in 0..w {
            let ex = x % eye_w;
            let edge = ex == 0 || ex + 1 == eye_w || y == 0 || y + 1 == h;
            let px = if edge {
                [255; 3]
            } else if (ramp.0..ramp.1).contains(&y) {
                [ramp_grey(ex * RAMP_STEPS / eye_w); 3]
            } else if (patches.0..patches.1).contains(&y) {
                PATCHES[(ex * PATCHES.len() as u32 / eye_w) as usize]
            } else if (gamma.0..gamma.1).contains(&y) {
                if ex < eye_w / 2 {
                    [HALF_LINEAR; 3]
                } else if y & 1 == 0 {
                    [255; 3]
                } else {
                    [0; 3]
                }
            } else if (grating.0..grating.1).contains(&y) {
                let quarter = (eye_w / 4).max(1);
                let period = 1 + (ex / quarter).min(3);
                if (ex % quarter / period) & 1 == 0 { [255; 3] } else { [0; 3] }
            } else {
                [128; 3]
            };
            let at = ((y * w + x) * 4) as usize;
            out[at..at + 4].copy_from_slice(&[px[0], px[1], px[2], 255]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * w + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    }

    #[test]
    fn the_card_is_the_frames_size_with_the_same_picture_in_each_eye() {
        let (w, h) = (800u32, 400u32);
        let c = card((w, h));
        assert_eq!(c.len(), (w * h * 4) as usize);
        assert!(c.chunks(4).all(|p| p[3] == 255));
        for y in 0..h {
            for x in 0..w / 2 {
                assert_eq!(at(&c, w, x, y), at(&c, w, x + w / 2, y), "({x},{y})");
            }
        }
    }

    #[test]
    fn the_patches_ramp_gamma_check_and_borders_hold_their_values() {
        let (w, h) = (800u32, 400u32);
        let c = card((w, h));
        let [ramp, patches, gamma, grating] = bands(h);
        for (i, want) in PATCHES.iter().enumerate() {
            let x = (i as u32 * 2 + 1) * (w / 2) / (PATCHES.len() as u32 * 2);
            assert_eq!(at(&c, w, x, (patches.0 + patches.1) / 2), *want, "patch {i}");
        }
        let y = (ramp.0 + ramp.1) / 2;
        assert_eq!(at(&c, w, 5, y), [0; 3]);
        assert_eq!(at(&c, w, w / 2 - 5, y), [255; 3]);
        assert!(at(&c, w, w / 8, y)[0] < at(&c, w, w / 4, y)[0]);
        let gy = (gamma.0 + gamma.1) / 2;
        assert_eq!(at(&c, w, w / 8, gy), [HALF_LINEAR; 3]);
        assert_ne!(at(&c, w, w / 2 - 20, gy), at(&c, w, w / 2 - 20, gy + 1));
        // The one pixel grating alternates every pixel.
        let ty = (grating.0 + grating.1) / 2;
        assert_ne!(at(&c, w, 10, ty), at(&c, w, 11, ty));
        // The frame's edge is white; between bands is mid grey.
        assert_eq!(at(&c, w, 0, 100), [255; 3]);
        assert_eq!(at(&c, w, w / 2, 100), [255; 3]);
        assert_eq!(at(&c, w, 100, 0), [255; 3]);
        assert_eq!(at(&c, w, 100, ramp.0 - 1), [128; 3]);
    }

    #[test]
    fn half_linear_is_the_srgb_curve_at_one_half() {
        let v = f64::from(HALF_LINEAR) / 255.0;
        let lin = ((v + 0.055) / 1.055).powf(2.4);
        assert!((lin - 0.5).abs() < 0.005, "{lin}");
    }

    #[test]
    fn the_switch_reports_the_state_it_replaced() {
        set(false);
        assert!(!set(true));
        assert!(on());
        assert!(set(false));
        assert!(!on());
    }
}
