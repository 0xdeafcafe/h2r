//! The renderer's side of the glow lights
//! (docs/engine/native-render/lighting/glow-lights.md):
//! under Lighting Evolved and Dynamic each glowing region of a visible
//! object casts a live sphere light of its glow's colour. The
//! frame step makes them (`render_bridge::native_lights::glow`); this
//! module holds what the frame graph and the agent read: the Lighting
//! values that draw them ([`emits`]), the `glow.lights` and
//! `glow.lights.scale` render params, the Lighting the last walk drew
//! ([`note_lighting`], so the frame step makes none under Retail) and the
//! light numbers (`light_toggles`) a glow light drew under ([`mark`]), which
//! `render.pick` names with source `glow`.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::lighting::Lighting;

/// `glow.lights`: 1 on (the default), 0 off.
static ENABLED: AtomicBool = AtomicBool::new(true);
/// `glow.lights.scale`: a multiplier on every glow light's colour, as bits.
static SCALE: AtomicU32 = AtomicU32::new(0x4000_0000);
/// Whether the Lighting the last walk drew emits glow ([`note_lighting`]).
static LAST_EMITS: AtomicBool = AtomicBool::new(false);
/// `emitted.lights`: the plasma bolts' and shield flashes' lights
/// (docs/engine/native-render/lighting/emitted-lights.md), 1 on (the default).
static EMITTED: AtomicBool = AtomicBool::new(true);
/// `flashlight.spot`: the first-person flashlight drawn as a spot
/// (docs/engine/native-render/lighting/flashlight-spot.md), 1 on (the default).
static SPOT: AtomicBool = AtomicBool::new(true);
/// The light numbers glow lights drew under.
static NUMBERS: Mutex<Option<HashSet<u32>>> = Mutex::new(None);

/// Whether frames drawn under `lighting` draw glow lights: Evolved
/// (`Lighting::Vibey`) and Dynamic. Retail, and the relight review values,
/// stay retail: no light the game did not make.
pub fn emits(lighting: Lighting) -> bool {
    matches!(lighting, Lighting::Vibey | Lighting::Dynamic)
}

/// Whether a stage drawn under `lighting` is skipped: a glow light's
/// (`Stage::glow_light`) in a frame that does not emit glow.
pub fn skips(glow_light: bool, lighting: Lighting) -> bool {
    glow_light && !emits(lighting)
}

/// Whether a stage drawn under `lighting` is skipped: a retail light pass
/// that frames emitting glow replace with their own
/// (`Stage::evolved_replaced`, the flashlight's retail program;
/// docs/engine/native-render/lighting/flashlight-spot.md).
pub fn skips_replaced(replaced: bool, lighting: Lighting) -> bool {
    replaced && emits(lighting)
}

/// `glow.lights`: 0 or less off, anything else on.
pub fn set_enabled(v: f32) {
    ENABLED.store(!(v <= 0.0), Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// `glow.lights.scale`: a finite value of 0 or more; anything else is 2, the default.
pub fn set_scale(v: f32) {
    let v = if v.is_finite() && v >= 0.0 { v } else { 2.0 };
    SCALE.store(v.to_bits(), Ordering::Relaxed);
}

pub fn scale() -> f32 {
    f32::from_bits(SCALE.load(Ordering::Relaxed))
}

/// `emitted.lights`: 0 or less off, anything else on.
pub fn set_emitted_enabled(v: f32) {
    EMITTED.store(!(v <= 0.0), Ordering::Relaxed);
}

pub fn emitted_enabled() -> bool {
    EMITTED.load(Ordering::Relaxed)
}

/// Whether the frame step makes the emitted lights: the param is on and
/// the last walk drew a Lighting that emits glow.
pub fn emitted_active() -> bool {
    emitted_enabled() && LAST_EMITS.load(Ordering::Relaxed)
}

/// `flashlight.spot`: 0 or less off (the flashlight draws retail's program
/// under every Lighting), anything else on.
pub fn set_spot_enabled(v: f32) {
    SPOT.store(!(v <= 0.0), Ordering::Relaxed);
}

pub fn spot_enabled() -> bool {
    SPOT.load(Ordering::Relaxed)
}

/// Whether the frame step makes the flashlight's spot: the param is on and
/// the last walk drew a Lighting that emits glow. Otherwise the light host
/// draws the flashlight as retail's program alone.
pub fn spot_active() -> bool {
    spot_enabled() && LAST_EMITS.load(Ordering::Relaxed)
}

/// The frame graph's walk notes the Lighting it draws under.
pub fn note_lighting(lighting: Lighting) {
    LAST_EMITS.store(emits(lighting), Ordering::Relaxed);
}

/// Whether the frame step makes glow lights: the param is on and the
/// last walk drew a Lighting that emits them. A frame drawn under another
/// Lighting than the last walk's (a capture's) still skips them by
/// [`skips`], so this only saves the work.
pub fn active() -> bool {
    enabled() && LAST_EMITS.load(Ordering::Relaxed)
}

/// Light number `n` drew a glow light.
pub fn mark(n: u32) {
    NUMBERS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert(n);
}

/// Whether light number `n` has drawn a glow light.
pub fn is_glow(n: u32) -> bool {
    NUMBERS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(&n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evolved_and_dynamic_draw_glow_lights_and_retail_does_not() {
        assert!(emits(Lighting::Vibey));
        assert!(emits(Lighting::Dynamic));
        assert!(!emits(Lighting::Retail));
        assert!(!emits(Lighting::RelightOn) && !emits(Lighting::RelightOff));
        assert!(skips(true, Lighting::Retail), "a glow stage under Retail is skipped");
        assert!(!skips(true, Lighting::Vibey));
        assert!(!skips(false, Lighting::Retail), "every other stage is untouched");
        assert!(skips_replaced(true, Lighting::Vibey) && skips_replaced(true, Lighting::Dynamic));
        assert!(!skips_replaced(true, Lighting::Retail), "retail keeps its own program");
        assert!(!skips_replaced(false, Lighting::Dynamic));
    }

    #[test]
    fn the_params_switch_and_scale_and_a_bad_scale_is_the_default() {
        set_scale(2.5);
        assert_eq!(scale(), 2.5);
        set_scale(f32::NAN);
        assert_eq!(scale(), 2.0);
        set_scale(-1.0);
        assert_eq!(scale(), 2.0);
        set_emitted_enabled(0.0);
        assert!(!emitted_enabled() && !emitted_active());
        set_emitted_enabled(1.0);
        assert!(emitted_enabled());
        set_spot_enabled(0.0);
        assert!(!spot_enabled());
        set_spot_enabled(f32::NAN);
        assert!(spot_enabled(), "NaN is not 0 or less: on");
        // Every light the renderer makes beyond the game's (glow, emitted,
        // spot) is off under Retail and on under Evolved and Dynamic.
        set_enabled(1.0);
        set_emitted_enabled(1.0);
        set_spot_enabled(1.0);
        for lighting in [Lighting::Retail, Lighting::RelightOn, Lighting::RelightOff] {
            note_lighting(lighting);
            assert!(!active() && !emitted_active() && !spot_active(), "{lighting:?} makes none");
        }
        for lighting in [Lighting::Vibey, Lighting::Dynamic] {
            note_lighting(lighting);
            assert!(active() && emitted_active() && spot_active(), "{lighting:?} makes all");
        }
        note_lighting(Lighting::Retail);
        mark(4_000_001);
        assert!(is_glow(4_000_001) && !is_glow(4_000_002));
    }
}
