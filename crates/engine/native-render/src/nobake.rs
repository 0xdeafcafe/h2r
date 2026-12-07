//! Lighting Dynamic with no bake
//! (docs/engine/native-render/lighting/dynamic-live-gi.md, "No bake"): a
//! BSP with no bundle of ours draws the live sun from the level's own sky
//! (`N.L` on the vertex or bump normal, the cascades' shadow, the clouds'
//! share), the live sky term as its ambient and the local lights, with no
//! baked page read. When the background bake's bundle and bounce arrive
//! the arm fades from this look to the full bounce over [`FADE_SECONDS`].
//!
//! | Part | Where |
//! |---|---|
//! | The sun the level's sky names, installed with the sky groups | [`AuthoredSun`], `program::ProgramSet::install_sky` |
//! | The arm block's sun and sky gain, written each Dynamic frame | `GpuWorld::sun_frame`, `program::ProgramSet::sky_write` |
//! | The dials (`nobake.sun`, `nobake.sky`) | [`set_sun`], [`set_sky`], `hot_params` |
//! | The fade to the bounce | [`Fade`], `program::ProgramSet::bundle_fade_writes` |
//! | An object's light | [`k_now`], `level_light::relight::SkyLight` |
//! | The CPU reference of a texel | [`texel`] |

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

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
/// How long the arm takes to fade from the no-bake look to the bounce.
pub const FADE_SECONDS: f32 = 1.0;
/// How recently a no-bake frame must have been drawn for a world with a
/// bounce to fade in rather than cut: the world the bake reloads replaces
/// the one drawing within a frame or two.
pub const FADE_FROM_WITHIN: Duration = Duration::from_secs(1);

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

/// The no-bake look's share `t` seconds into the fade: 1 at its start, 0
/// at [`FADE_SECONDS`] and after, smooth at both ends.
pub fn share(t: f32) -> f32 {
    if !t.is_finite() || t >= FADE_SECONDS {
        return 0.0;
    }
    let x = (t / FADE_SECONDS).clamp(0.0, 1.0);
    1.0 - x * x * (3.0 - 2.0 * x)
}

/// A world with a bounce's fade from the no-bake look, decided at its
/// first Dynamic frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fade {
    /// No Dynamic frame yet.
    #[default]
    Undecided,
    /// Fading since then.
    Fading(Instant),
    /// No fade, or the fade is over and its last write made.
    Done,
}

impl Fade {
    /// This frame's share of the no-bake look to write into the bundle's
    /// blocks, or `None` for no write. At the first frame the fade starts
    /// when `from_nobake` (a no-bake frame was drawn lately), else it is
    /// done with nothing to write. The frame that ends the fade writes 0,
    /// which is the bundle's own block, once.
    pub fn step(&mut self, now: Instant, from_nobake: impl FnOnce() -> bool) -> Option<f32> {
        match *self {
            Self::Undecided => {
                if from_nobake() {
                    *self = Self::Fading(now);
                    Some(1.0)
                } else {
                    *self = Self::Done;
                    None
                }
            }
            Self::Fading(start) => {
                let s = share(now.saturating_duration_since(start).as_secs_f32());
                if s <= 0.0 {
                    *self = Self::Done;
                }
                Some(s)
            }
            Self::Done => None,
        }
    }
}

/// The last no-bake frame drawn, the fade's share in force and the sun's
/// `k` the objects take.
struct State {
    drawn: Option<Instant>,
    fading: Option<f32>,
    k: [f32; 3],
}

static STATE: Mutex<State> = Mutex::new(State { drawn: None, fading: None, k: [0.0; 3] });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Notes a Dynamic frame drawn on the no-bake path, with the sun's `k`
/// the world's arm took (the objects take it too, [`k_now`]).
pub fn note_drawn(k: [f32; 3]) {
    let mut s = state();
    s.drawn = Some(Instant::now());
    s.fading = None;
    s.k = k;
}

/// Whether a no-bake frame was drawn within [`FADE_FROM_WITHIN`].
pub fn drawn_lately() -> bool {
    state().drawn.is_some_and(|t| t.elapsed() <= FADE_FROM_WITHIN)
}

/// Notes the fade's share this frame (`None`: no fade).
pub fn note_fade(share: Option<f32>) {
    state().fading = share.filter(|s| *s > 0.0);
}

/// The fade's share last noted, while one runs.
pub fn fading() -> Option<f32> {
    state().fading
}

/// The no-bake sun's `k` the last no-bake frame drew with: what an
/// object's sample takes on the flat normal.
pub fn k_now() -> [f32; 3] {
    state().k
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

    /// The fade runs from all no-bake to none over [`FADE_SECONDS`], writes
    /// its last share of 0 once, and a world drawn with no no-bake frame
    /// before it does not fade at all.
    #[test]
    fn the_fade_runs_from_one_to_zero_and_ends_once() {
        assert_eq!(share(0.0), 1.0);
        assert!((share(FADE_SECONDS / 2.0) - 0.5).abs() < 1e-6);
        assert_eq!(share(FADE_SECONDS), 0.0);
        assert_eq!(share(f32::NAN), 0.0);
        let mut last = 1.0;
        for i in 1..10 {
            let s = share(FADE_SECONDS * i as f32 / 10.0);
            assert!(s < last, "the share only falls");
            last = s;
        }
        let t0 = Instant::now();
        let mut fade = Fade::default();
        assert_eq!(fade.step(t0, || true), Some(1.0));
        let mid = fade.step(t0 + Duration::from_millis(500), || unreachable!()).unwrap();
        assert!(mid > 0.0 && mid < 1.0);
        assert_eq!(fade.step(t0 + Duration::from_secs(2), || unreachable!()), Some(0.0), "the end writes the bundle's own block");
        assert_eq!(fade, Fade::Done);
        assert_eq!(fade.step(t0 + Duration::from_secs(3), || unreachable!()), None, "once");
        let mut cut = Fade::default();
        assert_eq!(cut.step(t0, || false), None, "a map loaded with its bounce draws it at once");
        assert_eq!(cut, Fade::Done);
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
