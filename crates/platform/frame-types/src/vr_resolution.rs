//! The VR resolution: one process-wide percentage on the headset eye's
//! size (docs/extensions/game/vr-head-look.md, "Resolution"). 100 is the
//! headset's own recommended per-eye extent (a Quest 3's 2064x2208,
//! [`RECOMMENDED_EYE`]) and [`DEFAULT`] is 125; the Graphics page's "VR Resolution" row sets it,
//! and `game_vr::head_pose_server` scales the stream's eye by it.

use std::sync::atomic::{AtomicU32, Ordering};

/// A Quest 3's recommended per-eye swapchain extent, width by height. The
/// eye size before a headset has said its own.
pub const RECOMMENDED_EYE: [u32; 2] = [2064, 2208];

/// The smallest percentage [`set`] takes.
pub const MIN: u32 = 50;
/// The largest percentage [`set`] takes.
pub const MAX: u32 = 150;

/// The percentage before [`set`], and the Graphics row's default.
pub const DEFAULT: u32 = 125;

static PERCENT: AtomicU32 = AtomicU32::new(DEFAULT);

/// The percentage now; [`DEFAULT`] until [`set`].
pub fn get() -> u32 {
    PERCENT.load(Ordering::Relaxed)
}

/// Sets the percentage, clamped to [`MIN`]..=[`MAX`]; returns the one in
/// force.
pub fn set(percent: u32) -> u32 {
    PERCENT.store(percent.clamp(MIN, MAX), Ordering::Relaxed);
    get()
}

/// `extent` scaled by `percent`, both sides rounded to even (the
/// encoder's 4:2:0 chroma halves them); zero stays zero.
pub fn scaled([w, h]: [u32; 2], percent: u32) -> [u32; 2] {
    let side = |v: u32| if v == 0 { 0 } else { ((u64::from(v) * u64::from(percent) / 100) as u32 & !1).max(2) };
    [side(w), side(h)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recommended_eye_is_the_quest_3s_and_the_default_is_125_percent() {
        assert_eq!(RECOMMENDED_EYE, [2064, 2208]);
        assert_eq!(scaled(RECOMMENDED_EYE, 100), RECOMMENDED_EYE);
        assert_eq!((DEFAULT, get()), (125, 125));
    }

    #[test]
    fn a_percentage_scales_both_sides_to_even_pixels() {
        assert_eq!(scaled(RECOMMENDED_EYE, 50), [1032, 1104]);
        assert_eq!(scaled(RECOMMENDED_EYE, 125), [2580, 2760]);
        assert_eq!(scaled([1001, 999], 75), [750, 748]);
        assert_eq!(scaled([0, 0], 150), [0, 0]);
    }
}
