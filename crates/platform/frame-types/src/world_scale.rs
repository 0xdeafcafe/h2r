//! The VR world scale: one process-wide factor on how big the world is
//! to a headset wearer (docs/extensions/game/vr-head-look.md, "World scale").
//!
//! A world unit is [`BASE_UNIT_M`] metres at scale 1. Scale `s` makes it
//! `BASE_UNIT_M * s` metres, so above 1 the world looks bigger: the eyes'
//! offsets, the head's motion and the hands' positions, all tracked in
//! metres, cover fewer world units. `native_render::immersive` (eyes) and
//! `input_hands::hand_aim` (hands) both read it.

use std::sync::atomic::{AtomicU32, Ordering};

/// Metres in a world unit (10 ft) at scale 1.
pub const BASE_UNIT_M: f32 = 3.048;

/// The smallest scale [`set`] takes.
pub const MIN: f32 = 0.5;
/// The largest scale [`set`] takes.
pub const MAX: f32 = 2.0;

static SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0f32

/// Tests that set the scale hold this, in every crate that links it; each
/// restores 1 before it lets go.
#[doc(hidden)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The scale now; 1 until [`set`].
pub fn get() -> f32 {
    f32::from_bits(SCALE.load(Ordering::Relaxed))
}

/// Sets the scale, clamped to [`MIN`]..=[`MAX`]; a non-finite value is
/// ignored. Returns the scale in force.
pub fn set(scale: f32) -> f32 {
    if scale.is_finite() {
        SCALE.store(scale.clamp(MIN, MAX).to_bits(), Ordering::Relaxed);
    }
    get()
}

/// Metres per world unit now: [`BASE_UNIT_M`] times the scale.
pub fn unit_m() -> f32 {
    BASE_UNIT_M * get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_clamps_and_ignores_non_finite() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(set(1.0), 1.0);
        assert_eq!(set(5.0), MAX);
        assert_eq!(set(0.01), MIN);
        assert_eq!(set(f32::NAN), MIN);
        assert_eq!(set(1.5), 1.5);
        assert_eq!(unit_m(), BASE_UNIT_M * 1.5);
        set(1.0);
    }
}
