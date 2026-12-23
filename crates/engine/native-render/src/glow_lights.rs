//! The renderer's side of the glow lights
//! (docs/engine/native-render/lighting/glow-lights.md):
//! under Lighting Dynamic each glowing region of a visible
//! object casts a live sphere light of its glow's colour. The
//! frame step makes them (`render_bridge::native_lights::glow`); this
//! module holds what the frame graph and the agent read: the Lighting
//! values that draw them ([`emits`]), the `glow.lights` and
//! `glow.lights.scale` render params, the Lighting the last walk drew
//! ([`note_lighting`], so the frame step makes none under Retail) and the
//! light numbers (`light_toggles`) a glow light drew under ([`mark`]), which
//! `render.pick` names with source `glow`.
//!
//! The Lighting values are the GPU build's (`gpu` feature): without it no
//! walk notes one, so every `*_active` and [`budget`] answer as Retail's.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[cfg(feature = "gpu")]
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
/// Magnification of the first-person flashlight's angular falloff.
pub const DEFAULT_FOCUS: f32 = 1.2;
static FOCUS: AtomicU32 = AtomicU32::new(DEFAULT_FOCUS.to_bits());
/// `headlights.beam`: vehicle headlights drawn as a soft beam
/// (docs/engine/native-render/lighting/headlights.md), 1 on (the default).
static HEADLIGHTS: AtomicBool = AtomicBool::new(true);
/// `headlights.range` and `headlights.scale`, as bits.
static HEADLIGHTS_RANGE: AtomicU32 = AtomicU32::new(crate::headlights::DEFAULT_RANGE.to_bits());
static HEADLIGHTS_SCALE: AtomicU32 = AtomicU32::new(crate::headlights::DEFAULT_SCALE.to_bits());
/// `lights.budget`: how many of the game's own lights a Dynamic view ranks at
/// full weight (retail fades all but three out; the default is [`DEFAULT_BUDGET`]).
static BUDGET: AtomicU32 = AtomicU32::new(DEFAULT_BUDGET);
/// The light numbers glow lights drew under.
static NUMBERS: Mutex<Option<HashSet<u32>>> = Mutex::new(None);

/// The default `lights.budget`: enough for a firefight's muzzle flashes and a
/// blast beside the placed lamps.
pub const DEFAULT_BUDGET: u32 = 20;
/// The most `lights.budget` takes (the ranking's history holds 32 rows).
pub const MAX_BUDGET: u32 = 32;

/// Whether frames drawn under `lighting` draw glow lights: Dynamic. Retail, and the relight review values,
/// stay retail: no light the game did not make.
#[cfg(feature = "gpu")]
pub fn emits(lighting: Lighting) -> bool {
    matches!(lighting, Lighting::Dynamic)
}

/// Whether a stage drawn under `lighting` is skipped: a glow light's
/// (`Stage::glow_light`) in a frame that does not emit glow.
#[cfg(feature = "gpu")]
pub fn skips(glow_light: bool, lighting: Lighting) -> bool {
    glow_light && !emits(lighting)
}

/// Whether a stage drawn under `lighting` is skipped: a retail light pass
/// that frames emitting glow replace with their own
/// (`Stage::campaign_evolved_replaced`, the flashlight's retail program;
/// docs/engine/native-render/lighting/flashlight-spot.md).
#[cfg(feature = "gpu")]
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

/// Keep the beam inside the volume used to select its lit geometry.
pub fn set_spot_focus(v: f32) {
    let focus = if v.is_finite() { v.clamp(1.0, 2.0) } else { DEFAULT_FOCUS };
    FOCUS.store(focus.to_bits(), Ordering::Relaxed);
}

pub fn spot_focus() -> f32 {
    f32::from_bits(FOCUS.load(Ordering::Relaxed))
}

/// Whether the frame step makes the flashlight's spot: the param is on and
/// the last walk drew a Lighting that emits glow. Otherwise the light host
/// draws the flashlight as retail's program alone.
pub fn spot_active() -> bool {
    spot_enabled() && LAST_EMITS.load(Ordering::Relaxed)
}

/// `headlights.beam`: 0 or less off (headlights draw retail's program
/// under every Lighting), anything else on.
pub fn set_headlights_enabled(v: f32) {
    HEADLIGHTS.store(!(v <= 0.0), Ordering::Relaxed);
}

pub fn headlights_enabled() -> bool {
    HEADLIGHTS.load(Ordering::Relaxed)
}

/// Whether the light host draws vehicle headlights as beams: the param is
/// on and the last walk drew a Lighting that emits glow (Dynamic).
pub fn headlights_active() -> bool {
    headlights_enabled() && LAST_EMITS.load(Ordering::Relaxed)
}

/// `headlights.range`: a multiplier on the beam's reach, 1 (the tag's) to
/// [`crate::headlights::MAX_RANGE`]; NaN is the default.
pub fn set_headlights_range(v: f32) {
    let v = if v.is_nan() { crate::headlights::DEFAULT_RANGE } else { v.clamp(1.0, crate::headlights::MAX_RANGE) };
    HEADLIGHTS_RANGE.store(v.to_bits(), Ordering::Relaxed);
}

pub fn headlights_range() -> f32 {
    f32::from_bits(HEADLIGHTS_RANGE.load(Ordering::Relaxed))
}

/// `headlights.scale`: a multiplier on the beam's colour, 0 to
/// [`crate::headlights::MAX_SCALE`]; NaN or a negative is the default.
pub fn set_headlights_scale(v: f32) {
    let v = if v.is_finite() && v >= 0.0 { v.min(crate::headlights::MAX_SCALE) } else { crate::headlights::DEFAULT_SCALE };
    HEADLIGHTS_SCALE.store(v.to_bits(), Ordering::Relaxed);
}

pub fn headlights_scale() -> f32 {
    f32::from_bits(HEADLIGHTS_SCALE.load(Ordering::Relaxed))
}

/// `lights.budget`: a count from 3 (retail's) to [`MAX_BUDGET`]; anything
/// else (NaN, under 3) is retail's 3 and a larger one is the most.
pub fn set_budget(v: f32) {
    let n = if v.is_nan() { 3 } else { (v.clamp(3.0, MAX_BUDGET as f32)) as u32 };
    BUDGET.store(n, Ordering::Relaxed);
}

/// The ranking's limit for the next frame's lights: the `lights.budget`
/// while the last walk drew Dynamic, else 0 (retail's three). Gunfire and
/// explosion lights are the game's own (`ligh` effect parts and attachments),
/// so this only stops the ranking fading them out.
pub fn budget() -> usize {
    if LAST_EMITS.load(Ordering::Relaxed) { BUDGET.load(Ordering::Relaxed) as usize } else { 0 }
}

/// The frame graph's walk notes the Lighting it draws under.
#[cfg(feature = "gpu")]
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

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;

    #[test]
    fn dynamic_draws_glow_lights_and_retail_does_not() {
        assert!(emits(Lighting::Dynamic));
        assert!(!emits(Lighting::Retail));
        assert!(!emits(Lighting::RelightOn) && !emits(Lighting::RelightOff));
        assert!(skips(true, Lighting::Retail), "a glow stage under Retail is skipped");
        assert!(!skips(true, Lighting::Dynamic));
        assert!(!skips(false, Lighting::Retail), "every other stage is untouched");
        assert!(skips_replaced(true, Lighting::Dynamic));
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
        set_spot_focus(0.2);
        assert_eq!(spot_focus(), 1.0);
        set_spot_focus(3.0);
        assert_eq!(spot_focus(), 2.0);
        set_spot_focus(f32::NAN);
        assert_eq!(spot_focus(), DEFAULT_FOCUS);
        set_headlights_range(0.5);
        assert_eq!(headlights_range(), 1.0, "never short of the tag's reach");
        set_headlights_range(100.0);
        assert_eq!(headlights_range(), crate::headlights::MAX_RANGE);
        set_headlights_range(f32::NAN);
        assert_eq!(headlights_range(), crate::headlights::DEFAULT_RANGE);
        set_headlights_scale(-1.0);
        assert_eq!(headlights_scale(), crate::headlights::DEFAULT_SCALE);
        set_headlights_scale(0.0);
        assert_eq!(headlights_scale(), 0.0, "0 is dark, not the default");
        set_headlights_scale(100.0);
        assert_eq!(headlights_scale(), crate::headlights::MAX_SCALE);
        set_headlights_scale(crate::headlights::DEFAULT_SCALE);
        // Every light the renderer makes beyond the game's (glow, emitted,
        // spot) is off under Retail and on under Dynamic.
        set_enabled(1.0);
        set_emitted_enabled(1.0);
        set_spot_enabled(1.0);
        for lighting in [Lighting::Retail, Lighting::RelightOn, Lighting::RelightOff] {
            note_lighting(lighting);
            assert!(!active() && !emitted_active() && !spot_active(), "{lighting:?} makes none");
            assert!(!headlights_active(), "{lighting:?} draws retail's headlights");
        }
        {
            let lighting = Lighting::Dynamic;
            note_lighting(lighting);
            assert!(active() && emitted_active() && spot_active(), "{lighting:?} makes all");
            assert!(headlights_active(), "{lighting:?} draws the beams");
            set_headlights_enabled(0.0);
            assert!(!headlights_active(), "the switch is off");
            set_headlights_enabled(1.0);
        }
        // The ranking's budget: retail's three (0) outside Dynamic, the param inside.
        set_budget(f32::NAN);
        assert_eq!(budget(), 3, "NaN is retail's");
        set_budget(1.0);
        assert_eq!(budget(), 3, "under retail's three is retail's");
        set_budget(100.0);
        assert_eq!(budget(), MAX_BUDGET as usize);
        set_budget(DEFAULT_BUDGET as f32);
        assert_eq!(budget(), 20);
        note_lighting(Lighting::Retail);
        assert_eq!(budget(), 0, "Retail ranks as retail does");
        mark(4_000_001);
        assert!(is_glow(4_000_001) && !is_glow(4_000_002));
    }
}
