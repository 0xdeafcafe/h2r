//! Lighting Dynamic with no bake
//! (docs/engine/native-render/lighting/dynamic-live-gi.md, "No bake"): a
//! BSP with no bundle of ours draws the live sun from the level's own sky
//! (`N.L` on the vertex or bump normal, the cascades' shadow, the clouds'
//! share), the live sky term as its ambient and the local lights, with no
//! baked page read.
//!
//! | Part | Where |
//! |---|---|
//! | The sun the level's sky names, installed with the sky groups | [`AuthoredSun`], `program::ProgramSet::install_sky` |
//! | The arm block's sun and sky gain, written each Dynamic frame | `GpuWorld::sun_frame`, `program::ProgramSet::sky_write` |
//! | The dials (`nobake.sun`, `nobake.sky`) | [`set_sun`], [`set_sky`], `hot_params` |
//! | An object's light | [`k_now`], `level_light::relight::SkyLight` |
//! | The CPU reference of a texel | [`texel`] |

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

/// The no-bake sun's strength in page units: what a floor facing it in
/// the open takes before the cascades and the clouds. A **Guess**, to be
/// set on the lab so the map is not darker than Retail at the authored
/// sun on average (dynamic-live-gi.md, "No bake").
pub const SUN_STRENGTH: f32 = 0.9;
/// The sky term's gain on the no-bake path, over `sky_visibility::sky_light`
/// (which `gi.sky` already scales). A **Guess**, set with [`SUN_STRENGTH`]
/// against Retail at the authored sun: with no bounce the shade is the sky
/// alone, so it stands above the bundle path's 1.
pub const SKY_GAIN: f32 = 1.4;

static SUN: AtomicU32 = AtomicU32::new(SUN_STRENGTH.to_bits());
static SKY: AtomicU32 = AtomicU32::new(SKY_GAIN.to_bits());

fn set_dial(dial: &AtomicU32, v: f32, hi: f32) {
    if v.is_finite() {
        dial.store(v.clamp(0.0, hi).to_bits(), Ordering::Relaxed);
    }
}

/// `nobake.sun`: the no-bake sun's strength, 0 to 8 page units.
pub fn set_sun(v: f32) {
    set_dial(&SUN, v, 8.0);
}

/// `nobake.sun` now.
pub fn sun_strength() -> f32 {
    f32::from_bits(SUN.load(Ordering::Relaxed))
}

/// `nobake.sky`: the sky term's gain on the no-bake path, 0 to 8.
pub fn set_sky(v: f32) {
    set_dial(&SKY, v, 8.0);
}

/// `nobake.sky` now.
pub fn sky_gain() -> f32 {
    f32::from_bits(SKY.load(Ordering::Relaxed))
}

/// The sun the level's sky names (its first light with parameters), which
/// the no-bake path lights with and the live sun turns from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuthoredSun {
    /// The unit vector towards it.
    pub to_sun: [f32; 3],
    /// The light's colour (its parameters' `color`), any scale; `None`:
    /// white.
    pub colour: Option<[f32; 3]>,
}

impl AuthoredSun {
    /// The sun towards `to_sun` (normalised; `None` for a zero or broken
    /// vector) with `colour`.
    pub fn new(to_sun: [f32; 3], colour: Option<[f32; 3]>) -> Option<Self> {
        let l = to_sun.iter().map(|v| v * v).sum::<f32>().sqrt();
        (l.is_finite() && l > 1e-6).then(|| Self { to_sun: to_sun.map(|v| v / l), colour })
    }

    /// The sun's `k` in page units at `strength` (the dial times the live
    /// sun's scale, weight and clouds' share): its colour with the luma
    /// taken out, so the dial sets the brightness and the sky its hue.
    pub fn k(&self, strength: f32) -> [f32; 3] {
        let tint = self
            .colour
            .filter(|c| c.iter().all(|v| v.is_finite() && *v >= 0.0))
            .map(|c| {
                let luma = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
                if luma > 1e-6 { c.map(|v| v / luma) } else { [1.0; 3] }
            })
            .unwrap_or([1.0; 3]);
        let s = if strength.is_finite() { strength.max(0.0) } else { 0.0 };
        tint.map(|t| t * s)
    }
}

/// A no-bake texel's light (the CPU reference of the arm on the sky
/// groups): the sky term `sky` plus `k` on unit `normal` towards the live
/// sun `to_sun` under the shade `shade` (the cascades' lit fraction times
/// the cloud shadow), `k max(0, n.l) shade`.
pub fn texel(sky: [f32; 3], k: [f32; 3], to_sun: [f32; 3], normal: [f32; 3], shade: f32) -> [f32; 3] {
    let nl = (to_sun[0] * normal[0] + to_sun[1] * normal[1] + to_sun[2] * normal[2]).max(0.0);
    std::array::from_fn(|c| sky[c] + k[c] * nl * shade.clamp(0.0, 1.0))
}

/// The sun's `k` the last no-bake frame drew with, which the objects take.
static STATE: Mutex<[f32; 3]> = Mutex::new([0.0; 3]);

fn state() -> std::sync::MutexGuard<'static, [f32; 3]> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Notes a Dynamic frame drawn on the no-bake path, with the sun's `k`
/// the world's arm took (the objects take it too, [`k_now`]).
pub fn note_drawn(k: [f32; 3]) {
    *state() = k;
}

/// The no-bake sun's `k` the last no-bake frame drew with: what an
/// object's sample takes on the flat normal.
pub fn k_now() -> [f32; 3] {
    *state()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The live sun's direction moves the no-bake texel's light: a floor
    /// lit from straight above takes `k`, from 60 degrees off half of it,
    /// from below none; a wall facing it takes what the floor loses.
    #[test]
    fn the_live_sun_direction_changes_n_dot_l() {
        let sky = [0.1, 0.12, 0.15];
        let k = [0.9, 0.8, 0.7];
        let up = [0.0, 0.0, 1.0];
        let noon = texel(sky, k, up, up, 1.0);
        let low = texel(sky, k, [0.866_025_4, 0.0, 0.5], up, 1.0);
        let night = texel(sky, k, [0.0, 0.0, -1.0], up, 1.0);
        for c in 0..3 {
            assert!((noon[c] - (sky[c] + k[c])).abs() < 1e-6);
            assert!((low[c] - (sky[c] + 0.5 * k[c])).abs() < 1e-5);
            assert!((night[c] - sky[c]).abs() < 1e-6, "a sun under the floor lights none of it");
        }
        let wall = [1.0, 0.0, 0.0];
        assert!(texel(sky, k, [0.866_025_4, 0.0, 0.5], wall, 1.0)[0] > texel(sky, k, up, wall, 1.0)[0], "the low sun lights the wall facing it");
        // The cascades' shadow takes the sun, never the sky.
        assert_eq!(texel(sky, k, up, up, 0.0), sky);
    }

    #[test]
    fn the_suns_k_is_the_dial_in_the_skys_hue() {
        let white = AuthoredSun::new([0.0, 0.0, 2.0], None).unwrap();
        assert_eq!(white.to_sun, [0.0, 0.0, 1.0]);
        assert_eq!(white.k(0.9), [0.9; 3]);
        let warm = AuthoredSun::new([0.0, 0.0, 1.0], Some([2.0, 1.6, 1.2])).unwrap();
        let k = warm.k(1.0);
        let luma = 0.299 * k[0] + 0.587 * k[1] + 0.114 * k[2];
        assert!((luma - 1.0).abs() < 1e-5, "the dial sets the brightness, not the tag's power: {k:?}");
        assert!(k[0] > k[2]);
        assert_eq!(warm.k(f32::NAN), [0.0; 3]);
        assert!(AuthoredSun::new([0.0; 3], None).is_none());
    }

    #[test]
    fn the_dials_hold_their_range() {
        set_sun(-1.0);
        assert_eq!(sun_strength(), 0.0);
        set_sun(f32::NAN);
        assert_eq!(sun_strength(), 0.0, "a value that is not a number is refused");
        set_sun(SUN_STRENGTH);
        set_sky(20.0);
        assert_eq!(sky_gain(), 8.0);
        set_sky(SKY_GAIN);
    }
}
