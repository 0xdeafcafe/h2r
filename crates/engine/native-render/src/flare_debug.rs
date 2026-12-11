//! Switches to isolate a lens flare's parts live: `flare.skip` (a bit
//! mask of reflection indices left out of the flare pass), `flare.glow`
//! (the late glow, 1 on) and `flare.sky` (the sky's flares, 1 on). They
//! change what the flare pass draws and nothing it computes; the pass
//! (`render_bridge::flare_pass`) reads them. All on by default.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static SKIP: AtomicU32 = AtomicU32::new(0);
static GLOW: AtomicBool = AtomicBool::new(true);
static SKY: AtomicBool = AtomicBool::new(true);
static TESTED: AtomicBool = AtomicBool::new(true);

/// `flare.skip`: bit `i` set leaves reflection `i` of every lens out.
pub fn set_skip(v: f32) {
    SKIP.store(if v.is_finite() && v > 0.0 { v.min(u32::MAX as f32) as u32 } else { 0 }, Ordering::Relaxed);
}

/// `flare.glow`: 0 draws no late glow.
pub fn set_glow(v: f32) {
    GLOW.store(v >= 0.5, Ordering::Relaxed);
}

/// `flare.sky`: 0 leaves the sky's flares out of the submit.
pub fn set_sky(v: f32) {
    SKY.store(v >= 0.5, Ordering::Relaxed);
}

/// `flare.depth`: 0 draws the reflections with no depth test, to tell a
/// depth-test cut from a geometry one.
pub fn set_depth(v: f32) {
    TESTED.store(v >= 0.5, Ordering::Relaxed);
}

/// Whether a reflection that asks for the depth test gets it.
pub fn tested() -> bool {
    TESTED.load(Ordering::Relaxed)
}

/// Whether reflection `index` is left out.
pub fn skips(index: u32) -> bool {
    index < 32 && SKIP.load(Ordering::Relaxed) & (1 << index) != 0
}

/// Whether the late glow draws.
pub fn glow_on() -> bool {
    GLOW.load(Ordering::Relaxed)
}

/// Whether the sky's flares are submitted.
pub fn sky_on() -> bool {
    SKY.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_skip_mask_names_reflections_by_index() {
        set_skip(5.0);
        assert!(skips(0) && !skips(1) && skips(2) && !skips(40));
        set_skip(0.0);
        assert!(!skips(0));
        set_skip(f32::NAN);
        assert!(!skips(0));
    }
}
