//! Halo 3's camera exposure, driven each frame by the frame's luminance
//! as retail drives it (docs/games/h3/materials.md, "Exposure"; evidence
//! in docs/games/h3/notes/2026-12-06-auto-exposure-evidence.md).
//!
//! The law, the grid's measure, the GPU reduction and the measure stage are
//! the engine's (`native_render::exposure`,
//! docs/engine/native-render/lighting/adaptive-exposure.md); this module
//! gives them Halo 3's constants and texel decode:
//!
//! - [`Law`]: default.xex 0x8216b4b8, the stops' step toward the target.
//! - [`measure`]: the `exposure_downsample` pixel shader over the grid of
//!   the frame's mean luminance, weighted by `auto_exposure_weight`.
//! - [`Reducer`]: the frame's grid on the GPU, read back a few frames late
//!   as retail reads its half a frame late.
//! - [`Live`]: what the H3 world ([`crate::world::H3World`]) and the
//!   engine's measure stage share.

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};

use level_packs::lightmap_bundle::{Bundle, Exposure, ExposureWeights, Feedback};
use native_render::exposure::{Clock, Constants, Settings};
pub use native_render::exposure::{GRID, INTENSITY, Live, live};

use crate::world::{Camera, alt_exposure_of_stops, exposure_of_stops};

/// The targets 0x8216b4b8 keeps, one a frame (`state + 0x14`, the index
/// at `+0x104` wraps at 0x3c).
pub const RING: usize = 60;

/// Retail's frames a second: the window's frames are `window` seconds
/// times the game's ticks a second (0x8216ba68 reads the `u16` at `+4` of
/// the game time globals, 30 in Halo 3), and its frame, which this law
/// steps once each, is drawn at that rate.
pub const TICKS_PER_SECOND: f32 = 30.0;

/// The step's cap against the distance: the rate is at most `0.05 *
/// |stops - target|` (the `f32` at 0x82022838, 0x3d4ccccd).
pub const RAMP: f32 = f32::from_bits(0x3d4c_cccd);

/// Halo 3's law constants, which the engine's law takes.
pub const CONSTANTS: Constants = Constants { ring: RING, ticks_per_second: TICKS_PER_SECOND, ramp: RAMP };

/// `exposure_downsample`'s `c255.x`, added to each luminance before its
/// log and to the mean before the blend's.
pub const EPSILON: f32 = f32::from_bits(0x3727_c5ac);

/// The law's settings when the bundle carries none (an import before
/// they were): `globals\default`'s `cfxs`, the last tag of retail's chain
/// (rate 0.01, window 1/30 s, blend 0).
pub const GLOBALS_FEEDBACK: Feedback = Feedback {
    rate: f32::from_bits(0x3c23_d70a),
    window: f32::from_bits(0x3d08_8889),
    blend: 0.0,
};

/// The texel decode of the reduction: the exposed colour behind a texel
/// the H3 family wrote (`h3_to_screen`).
pub const DECODE_WGSL: &str = native_render::surface_fog::TRANSFER;

/// The WGSL of the reduction with Halo 3's decode.
pub static REDUCE_WGSL: LazyLock<String> = LazyLock::new(|| native_render::exposure::reduce_source(DECODE_WGSL));

/// default.xex 0x8216b4b8 with its settings (`cfxs` through 0x8216ae48):
/// each frame the target, clamped, is kept in a ring of the last
/// [`RING`], and the stops move toward it by at most `rate` of the way.
/// The engine's law ([`native_render::exposure::Law`], which this derefs
/// to) with Halo 3's constants.
#[derive(Clone, Debug, PartialEq)]
pub struct Law(native_render::exposure::Law);

impl Law {
    /// The law at its start: the stops at the settings' `exposure`,
    /// clamped (**S**: where retail's state starts is not traced), and an
    /// empty ring (**S**: zeroes).
    pub fn new(exposure: Exposure, feedback: Feedback) -> Self {
        let settings = Settings {
            auto: exposure.auto,
            exposure: exposure.exposure,
            minimum: exposure.minimum,
            maximum: exposure.maximum,
            auto_target: exposure.auto_target,
        };
        let feedback = native_render::exposure::Feedback { rate: feedback.rate, window: feedback.window, blend: feedback.blend };
        Self(native_render::exposure::Law::new(settings, feedback, CONSTANTS))
    }
}

impl Deref for Law {
    type Target = native_render::exposure::Law;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Law {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// `exposure_downsample` (rasterizer explicit shader 0x23) over a `w` by
/// `h` grid of the frame's mean luminance, row 0 the top, with the weight
/// map's texels (0 to 1) on the same grid: the engine's
/// [`native_render::exposure::measure`] with [`EPSILON`]. `None` where the
/// taps weigh nothing.
pub fn measure(grid: &[f32], weights: &[f32], w: usize, h: usize, blend: f32) -> Option<f32> {
    native_render::exposure::measure(grid, weights, w, h, blend, EPSILON)
}

/// The luminance retail measures, of a colour the H3 family wrote to
/// Halo 2's frame (`h3_to_screen`: the tone curve `1.5 x - 0.5 x^3` of the
/// exposed colour clamped to 0..1, then gamma 2): the exposed colour back
/// (`x = 2 sin(asin(v^2) / 3)`), then `downsample_4x4_block_bloom`'s
/// `intensity_vector` (0.299, 0.587, 0.114; default.xex 0x82000b2c,
/// 0x82000b18, 0x82000b1c). The CPU copy of `exposure.wgsl`'s.
pub fn luminance(frame: [f32; 3]) -> f32 {
    let x = frame.map(|v| 2.0 * ((v * v).clamp(0.0, 1.0).asin() / 3.0).sin());
    INTENSITY[0] * x[0] + INTENSITY[1] * x[1] + INTENSITY[2] * x[2]
}

/// The weight map as the measure reads it: the bundle's texels over 255,
/// or 1 at every texel of [`GRID`] (logged) without one.
pub fn weights_of(w: Option<&ExposureWeights>) -> (u32, u32, Vec<f32>) {
    match w.filter(|w| w.width > 0 && w.height > 0 && w.texels.len() == (w.width * w.height) as usize) {
        Some(w) => (w.width, w.height, w.texels.iter().map(|&t| f32::from(t) / 255.0).collect()),
        None => {
            logging::warn_once!(target: "native_render", "the halo 3 bundle carries no exposure weight map: the luminance measure weighs the frame evenly");
            (GRID.0, GRID.1, vec![1.0; (GRID.0 * GRID.1) as usize])
        }
    }
}

/// The GPU half of the measure over Halo 3's decode
/// ([`native_render::exposure::Reducer`], which this derefs to).
pub struct Reducer(native_render::exposure::Reducer);

impl Reducer {
    /// The pipeline and buffers for a `grid` of cells.
    pub fn new(device: &wgpu::Device, grid: (u32, u32)) -> Self {
        Self(native_render::exposure::Reducer::new(device, grid, DECODE_WGSL))
    }
}

impl Deref for Reducer {
    type Target = native_render::exposure::Reducer;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Reducer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// The albedo a plant's kept light is right for.
pub const PLANT_ALBEDO: f32 = 0.2;

/// The stops a level's plants are made at: the camera's own, or the middle
/// of what it moves between.
pub fn plant_stops(e: &Exposure) -> f32 {
    match e.auto {
        true => (e.minimum + e.maximum) / 2.0,
        false => e.exposure.clamp(e.minimum.min(e.maximum), e.maximum.max(e.minimum)),
    }
}

/// The light a plant shows for an exposed one: Halo 2 draws
/// `texel * 2 * light`, both ends in the frame's gamma, and Halo 3 the
/// root of its tone curve, `1.5 x - 0.5 x^3` of the lit colour. The two are
/// one at [`PLANT_ALBEDO`].
pub fn plant_light(exposed: f32) -> f32 {
    let x = (exposed.max(0.0) * PLANT_ALBEDO).min(1.0);
    (x * (1.5 - 0.5 * x * x)).sqrt() / PLANT_ALBEDO.sqrt() * 0.5
}

/// The kept light to the one `gain` times as exposed.
fn plant_curve(gain: f32) -> native_render::plant_light::Curve {
    native_render::plant_light::Curve::of(|kept| {
        // [`plant_light`] only rises: halving finds what it was made of.
        let (mut low, mut high) = (0.0f32, 1.0 / PLANT_ALBEDO);
        for _ in 0..24 {
            let mid = (low + high) / 2.0;
            match plant_light(mid) < kept {
                true => low = mid,
                false => high = mid,
            }
        }
        plant_light(low * gain)
    })
}

/// The law an H3 world draws with and its clock: stepped once each
/// 1/30 s of the frames drawn ([`TICKS_PER_SECOND`]), at most
/// [`Driver::MOST_STEPS`] a frame.
pub struct Driver {
    pub law: Law,
    pub live: Arc<Live>,
    alt: Option<level_packs::lightmap_bundle::AltExposure>,
    clock: Clock,
    /// What it was made from: the settings, the feedback and the size of the
    /// weight map ([`Live::weights`] holds the map).
    made_of: (Exposure, Feedback, (u32, u32)),
}

/// The driver the worlds of one level share.
static SHARED: Mutex<Weak<Mutex<Driver>>> = Mutex::new(Weak::new());

impl Driver {
    /// The steps a frame catches up at most, after a stall.
    pub const MOST_STEPS: u32 = 4;

    /// The driver of a bundle with a camera exposure, installed as the
    /// one [`live`] gives; `None` without one.
    pub fn of(bundle: Option<&Bundle>) -> Option<Self> {
        let b = bundle?;
        let e = b.manifest.exposure?;
        let feedback = e.feedback.unwrap_or_else(|| {
            logging::warn_once!(target: "native_render", "the halo 3 bundle carries no exposure feedback settings (an import before they were): globals\\default's drive it");
            GLOBALS_FEEDBACK
        });
        let (gw, gh, weights) = weights_of(b.manifest.exposure_weights.as_ref());
        let live = Arc::new(Live::new((gw, gh), weights, feedback.blend, EPSILON, DECODE_WGSL));
        native_render::exposure::install(&live);
        Some(Self { law: Law::new(e, feedback), live, alt: e.alt, clock: Clock::default(), made_of: (e, feedback, (gw, gh)) })
    }

    /// The driver of a world with `bundle`: the one another world drives
    /// already when it was made from the same settings, else a new one. A
    /// level's BSPs are each a world, and the frame is measured once: with a
    /// driver each, only the last made would follow it, and a view across two
    /// BSPs would have two exposures.
    pub fn shared(bundle: Option<&Bundle>) -> Option<Arc<Mutex<Self>>> {
        let m = &bundle?.manifest;
        let e = m.exposure?;
        let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(driver) = shared.upgrade() {
            let same = {
                let d = driver.lock().unwrap_or_else(PoisonError::into_inner);
                let (gw, gh, weights) = weights_of(m.exposure_weights.as_ref());
                let same = d.made_of == (e, e.feedback.unwrap_or(GLOBALS_FEEDBACK), (gw, gh)) && d.live.weights == weights;
                if same {
                    native_render::exposure::install(&d.live);
                }
                same
            };
            if same {
                return Some(driver);
            }
        }
        let driver = Arc::new(Mutex::new(Self::of(bundle)?));
        *shared = Arc::downgrade(&driver);
        Some(driver)
    }

    /// The camera at the law's stops, with a script's share of them.
    pub fn camera(&self) -> Camera {
        self.camera_with(native_render::scripted_exposure::now(), native_render::film_lights::darker())
    }

    /// A script's stops take its share of the exposure, and a film's shot
    /// is `darker` stops below that. The
    /// self-illumination's own is the law's over that
    /// (default.xex 0x8216bce0, 0x8244ccb8).
    fn camera_with(&self, script: Option<(f32, f32)>, darker: f32) -> Camera {
        let law = self.law.stops;
        let stops = script.map_or(law, |(stops, share)| law + (stops - law) * share) - darker;
        let alt = self.alt.as_ref().map_or(crate::reference::ALT_EXPOSURE, |a| alt_exposure_of_stops(law, a) * (law - stops).exp2());
        Camera { exposure: exposure_of_stops(stops), alt_exposure: alt, time: 0.0 }
    }

    /// Steps the law for the time since the last frame, with the newest
    /// measure, and gives the camera to draw with. The plants follow it.
    pub fn frame(&mut self) -> Camera {
        let steps = self.clock.ticks(TICKS_PER_SECOND, Self::MOST_STEPS);
        let measure = self.live.latest();
        // What is measured while a script holds the exposure is at the
        // script's stops, which the law's are not moved by.
        if native_render::scripted_exposure::now().is_none_or(|(_, share)| share < 1.0) {
            for _ in 0..steps {
                self.law.step(measure);
            }
        }
        let camera = self.camera();
        native_render::plant_light::set(plant_curve(camera.exposure / exposure_of_stops(plant_stops(&self.made_of.0))));
        camera
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plants_light_stays_as_kept_at_its_own_stops_and_follows_the_view_from_there() {
        let (same, up) = (plant_curve(1.0), plant_curve(2.0));
        // On the curve's own steps, where nothing is read between two.
        for step in [1, 4, 16, 32] {
            let kept = step as f32 / 64.0;
            assert!((same.at(kept) - kept).abs() < 1e-3, "{kept}: {}", same.at(kept));
            // The curve is nearly straight where it is dark: a stop is a
            // root of two on the screen.
            assert!(up.at(kept) > kept && up.at(kept) <= kept * 2f32.sqrt() + 1e-3, "{kept}: {}", up.at(kept));
        }
        assert!((up.at(1.0 / 64.0) * 64.0 - 2f32.sqrt()).abs() < 1e-2);
    }
}
