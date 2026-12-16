//! The atmosphere under Lighting Dynamic
//! (docs/engine/native-render/lighting/dynamic-live-gi.md, "Sky light"):
//! Hillaire's sky (EGSR 2020) as the change the live sun makes to the
//! map's sky, never its colour.
//!
//! | Part | Where |
//! |---|---|
//! | The map's `sky-light` item and the `sky.*`, `atmo.*`, `fog.aerial` dials | [`Look`], [`set_look`], [`set_override`], [`in_force`] |
//! | The model on the CPU: transmittance, multiple scattering, the sky's radiance | [`model`] |
//! | The sky SH, `k' / k` and the cloud dimming the solve reads | [`shape`] (`crate::sky_shape::SkyShape`) |
//! | The LUTs on the GPU: transmittance, multiple scattering, sky-view, aerial perspective | [`Atmosphere`], `atmosphere.wgsl` |
//! | The aerial perspective's seam for the fog | [`AerialLut`], [`aerial_wgsl`] |
//! | The painted sky's, the fog's and the clouds' tint for the live sun (sunrise and sunset: glow, twilight band, Earth's shadow), the sun through the air at a height, and the night's floor | [`SkyTint`], [`tint`], [`note_tint`], [`noted_tint`], [`fog_colour`], [`sun_ratio`], [`cloud_sun`] |
//!
//! The model gives the change with the sun; the map gives the colour. The
//! sky the solve reads is `(1 - a) M + a M_ref * mean(M) / mean(M_ref)`
//! (`a` `sky.authored`, `mean` the hemisphere's mean luminance, `M` the model at the live sun, `M_ref` at the
//! authored), and a cluster's term is its fitted sky times that sky's
//! mean through the texel's bent cone over the authored sky's open-floor
//! mean. So at the authored sun an open floor gathers the fitted sky
//! exactly and the painted dome's palette stays. The painted share reads
//! the model at the authored sun in place of the sky cube's picture.
//!
//! Nothing here runs under Retail or Evolved but the 3D sky's: [`shape`]
//! answers `None` and the aerial seam reads no haze, while the sky-view and
//! transmittance LUTs are drawn for the 3D sky alone ([`Atmosphere::plan_sky`],
//! `sky_compose`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::sky_shape::{SkyShape, cone_mean};

/// The map's sky light (`sky-light` item, `sky_light::SkyLight`): what
/// the atmosphere draws with before this session's dials.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// `sky.authored`: the painted sky's share against the model, 0 to 1.
    pub authored: f32,
    /// `sky.cloud`: how much the clouds' cover dims the sky light, 0 to 1.
    pub cloud: f32,
    /// `sky.repaint`: how far the painted dome follows the model, 0 to 1
    /// (read by the sky tint pass).
    pub repaint: f32,
    /// `atmo.rayleigh`, `atmo.mie`: the model's two scattering scales.
    pub rayleigh: f32,
    pub mie: f32,
    /// `atmo.albedo`: the ground's albedo under the air.
    pub albedo: f32,
    /// `atmo.scale`: km of air a world unit, for the aerial perspective.
    pub scale: f32,
    /// `fog.aerial`: the retail sky fog's share the aerial haze takes over.
    pub aerial: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self { authored: 0.6, cloud: 0.5, repaint: 0.5, rayleigh: 1.0, mie: 1.0, albedo: 0.3, scale: 0.05, aerial: 0.5 }
    }
}

/// Each field: its `render.param`, its key in the `sky-light` YAML, what
/// it does, and its range.
pub const FIELDS: &[(&str, &str, &str)] = &[
    ("sky.authored", "authored", "Dynamic: the painted sky's share against the atmosphere model (1: the painted sky's colours, moved in brightness only)"),
    ("sky.cloud", "cloud", "Dynamic: how much the clouds' cover dims and greys the sky light"),
    ("sky.repaint", "repaint", "Dynamic: how far the painted dome follows the model as the sun turns"),
    ("atmo.rayleigh", "rayleigh", "Dynamic: the atmosphere's Rayleigh (blue sky) scattering scale"),
    ("atmo.mie", "mie", "Dynamic: the atmosphere's Mie (haze) scattering scale"),
    ("atmo.albedo", "albedo", "Dynamic: the ground's albedo under the atmosphere"),
    ("atmo.scale", "scale", "Dynamic: km of air a world unit, for the aerial haze"),
    ("fog.aerial", "aerial", "Dynamic: the sky fog's share the aerial haze takes over"),
];

/// Each field's range, in [`FIELDS`]'s order.
const RANGES: [(f32, f32); 8] = [(0.0, 1.0), (0.0, 1.0), (0.0, 1.0), (0.0, 8.0), (0.0, 8.0), (0.0, 1.0), (0.001, 2.0), (0.0, 1.0)];

impl Look {
    fn get(&self, i: usize) -> f32 {
        [self.authored, self.cloud, self.repaint, self.rayleigh, self.mie, self.albedo, self.scale, self.aerial][i]
    }

    fn set(&mut self, i: usize, v: f32) {
        let slot = match i {
            0 => &mut self.authored,
            1 => &mut self.cloud,
            2 => &mut self.repaint,
            3 => &mut self.rayleigh,
            4 => &mut self.mie,
            5 => &mut self.albedo,
            6 => &mut self.scale,
            _ => &mut self.aerial,
        };
        *slot = v;
    }

    /// Whether every field is a number in its range.
    pub fn check(&self) -> Result<(), String> {
        for (i, &(param, _, _)) in FIELDS.iter().enumerate() {
            let (lo, hi) = RANGES[i];
            let v = self.get(i);
            if !(lo..=hi).contains(&v) {
                return Err(format!("{param} {v} is outside {lo}..={hi}"));
            }
        }
        Ok(())
    }
}

/// The dials a 3D sky preset sets over the map's item (`atmosphere:` of a
/// `sky-preset`): the one removable overlay. A dial left `None` is the
/// map's own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Overlay {
    pub rayleigh: Option<f32>,
    pub mie: Option<f32>,
    pub albedo: Option<f32>,
    pub scale: Option<f32>,
}

impl Overlay {
    /// Whether it sets no dial.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The map's item (the immutable base: only a map load sets it), the one
/// preset overlay over it and this session's dials over both.
struct Held {
    item: Option<Look>,
    overlay: Option<Overlay>,
    overrides: [Option<f32>; 8],
}

static HELD: Mutex<Held> = Mutex::new(Held { item: None, overlay: None, overrides: [None; 8] });
/// Bumped by every change of the look in force: the model and the LUTs
/// are drawn again.
static GENERATION: AtomicU64 = AtomicU64::new(1);

fn held() -> std::sync::MutexGuard<'static, Held> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// The map's `sky-light` item (`None`: no item, [`Look::default`]). The
/// base: a preset's overlay ([`set_overlay`]) is over it and never replaces it.
pub fn set_look(look: Option<Look>) {
    held().item = look;
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Puts the one preset overlay in force (`None`, or one that sets no dial:
/// none), over the map's item, so back on the original sky the look is the
/// base again with no map reload. The look's generation moves only when the
/// overlay changes.
pub fn set_overlay(overlay: Option<Overlay>) {
    let overlay = overlay.filter(|o| !o.is_empty());
    let mut h = held();
    if h.overlay != overlay {
        h.overlay = overlay;
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// The preset overlay in force.
pub fn overlay() -> Option<Overlay> {
    held().overlay
}
/// Whether the eye stands above the air (a 3D sky preset's
/// `atmosphere.eye: above`, `level_light::sky_preset_package::hand`): the
/// Earth-orbit levels. Set at a map load; false on the ground.
static EYE_ABOVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Puts the eye above the air or on the ground. The look's generation
/// moves when it changes, so the LUTs are drawn again.
pub fn set_eye_above(above: bool) {
    if EYE_ABOVE.swap(above, Ordering::Relaxed) != above {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Whether the eye stands above the air ([`set_eye_above`]).
pub fn eye_above() -> bool {
    EYE_ABOVE.load(Ordering::Relaxed)
}

/// The eye's altitude over the ground, km: [`model::EYE_ALTITUDE`] on the
/// ground, the top of the air's height above it (`model::TOP` less
/// `model::BOTTOM`) when [`eye_above`]. The one place a view's altitude is
/// read from the preset's `eye`.
pub fn eye_altitude() -> f32 {
    if eye_above() { model::TOP - model::BOTTOM } else { model::EYE_ALTITUDE }
}

/// Sets `param`'s dial over the map's item (`None`: the item's value),
/// held in its range; refused for a param that is not one of [`FIELDS`].
pub fn set_override(param: &str, v: Option<f32>) -> Result<(), String> {
    let i = FIELDS.iter().position(|f| f.0 == param).ok_or_else(|| format!("{param} is not an atmosphere field"))?;
    let (lo, hi) = RANGES[i];
    held().overrides[i] = v.filter(|v| v.is_finite()).map(|v| v.clamp(lo, hi));
    GENERATION.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// The look in force: the map's item (or the defaults), the preset's overlay
/// over it, and the dials set this session over both.
pub fn in_force() -> Look {
    let h = held();
    let mut look = h.item.unwrap_or_default();
    if let Some(o) = h.overlay {
        look.rayleigh = o.rayleigh.unwrap_or(look.rayleigh);
        look.mie = o.mie.unwrap_or(look.mie);
        look.albedo = o.albedo.unwrap_or(look.albedo);
        look.scale = o.scale.unwrap_or(look.scale);
    }
    for (i, v) in h.overrides.iter().enumerate() {
        if let Some(v) = v {
            look.set(i, *v);
        }
    }
    look
}

/// The dials set this session and their values, by `render.param`.
pub fn overrides() -> Vec<(&'static str, f32)> {
    let h = held();
    FIELDS.iter().zip(h.overrides).filter_map(|(f, v)| v.map(|v| (f.0, v))).collect()
}

/// The look's generation ([`GENERATION`]).
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// The atmosphere on the CPU (Hillaire 2020's model, Earth's constants
/// from the paper and Bruneton's): the reference of `atmosphere.wgsl`,
/// and what the solve's sky SH and the sun's colour come from. Lengths
/// are km, radiance is per unit of the sun's illuminance.
pub mod model {
    use super::Look;
    use std::f32::consts::PI;

    pub const BOTTOM: f32 = 6360.0;
    pub const TOP: f32 = 6460.0;
    pub const RAYLEIGH: [f32; 3] = [5.802e-3, 13.558e-3, 33.1e-3];
    pub const RAYLEIGH_HEIGHT: f32 = 8.0;
    pub const MIE_SCATTERING: f32 = 3.996e-3;
    pub const MIE_EXTINCTION: f32 = 4.40e-3;
    pub const MIE_HEIGHT: f32 = 1.2;
    pub const MIE_G: f32 = 0.8;
    pub const OZONE: [f32; 3] = [0.650e-3, 1.881e-3, 0.085e-3];
    /// The eye's altitude over the ground, km: a level stands on low ground.
    pub const EYE_ALTITUDE: f32 = 0.2;
    /// Below the horizon the sun fades out over this many degrees.
    pub const SUN_FADE_DEGREES: f32 = 4.0;

    const TW: usize = 64;
    const TH: usize = 32;
    const MW: usize = 16;
    const MH: usize = 16;

    /// The air's scattering and extinction at the ground.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Air {
        pub rayleigh: [f32; 3],
        pub mie_scattering: f32,
        pub mie_extinction: f32,
        pub ozone: [f32; 3],
        pub albedo: f32,
    }

    impl Air {
        pub fn of(look: &Look) -> Self {
            Self {
                rayleigh: RAYLEIGH.map(|v| v * look.rayleigh),
                mie_scattering: MIE_SCATTERING * look.mie,
                mie_extinction: MIE_EXTINCTION * look.mie,
                ozone: OZONE,
                albedo: look.albedo,
            }
        }

        /// Rayleigh scattering (rgb), Mie scattering and extinction (rgb)
        /// at altitude `h`.
        pub fn at(&self, h: f32) -> ([f32; 3], f32, [f32; 3]) {
            let h = h.max(0.0);
            let r = (-h / RAYLEIGH_HEIGHT).exp();
            let m = (-h / MIE_HEIGHT).exp();
            let o = (1.0 - (h - 25.0).abs() / 15.0).max(0.0);
            let rs = self.rayleigh.map(|v| v * r);
            let ext = std::array::from_fn(|c| rs[c] + self.mie_extinction * m + self.ozone[c] * o);
            (rs, self.mie_scattering * m, ext)
        }
    }

    /// The distance from radius `r` along cos-zenith `mu` to the ground.
    pub fn to_ground(r: f32, mu: f32) -> Option<f32> {
        if mu >= 0.0 {
            return None;
        }
        let d = r * r * (mu * mu - 1.0) + BOTTOM * BOTTOM;
        if d < 0.0 {
            return None;
        }
        Some(-r * mu - d.sqrt()).filter(|t| *t > 0.0)
    }

    /// The distance from radius `r` along `mu` to the top of the air.
    pub fn to_top(r: f32, mu: f32) -> f32 {
        let d = r * r * (mu * mu - 1.0) + TOP * TOP;
        (-r * mu + d.max(0.0).sqrt()).max(0.0)
    }

    /// The transmittance from altitude `h` along `mu` to the top, 40
    /// steps; 0 where the ray meets the ground.
    pub fn transmittance(air: &Air, h: f32, mu: f32) -> [f32; 3] {
        let r = BOTTOM + h.clamp(0.0, TOP - BOTTOM);
        if to_ground(r, mu).is_some() {
            return [0.0; 3];
        }
        let len = to_top(r, mu);
        let n = 40;
        let dt = len / n as f32;
        let mut od = [0.0f32; 3];
        for i in 0..n {
            let t = (i as f32 + 0.5) * dt;
            let hh = (r * r + t * t + 2.0 * r * mu * t).sqrt() - BOTTOM;
            let (_, _, ext) = air.at(hh);
            (0..3).for_each(|c| od[c] += ext[c] * dt);
        }
        od.map(|v| (-v).exp())
    }

    pub fn rayleigh_phase(c: f32) -> f32 {
        3.0 / (16.0 * PI) * (1.0 + c * c)
    }

    /// Cornette-Shanks.
    pub fn mie_phase(c: f32) -> f32 {
        let g = MIE_G;
        let k = 3.0 / (8.0 * PI) * (1.0 - g * g) / (2.0 + g * g);
        k * (1.0 + c * c) / (1.0 + g * g - 2.0 * g * c).max(1e-4).powf(1.5)
    }

    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    fn length(a: [f32; 3]) -> f32 {
        dot(a, a).sqrt()
    }

    fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
        std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t)
    }

    /// A table's bilinear read at `(fx, fy)` in texels.
    fn bilinear(t: &[[f32; 3]], w: usize, h: usize, fx: f32, fy: f32) -> [f32; 3] {
        let fx = fx.clamp(0.0, (w - 1) as f32);
        let fy = fy.clamp(0.0, (h - 1) as f32);
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        lerp(lerp(t[y0 * w + x0], t[y0 * w + x1], tx), lerp(t[y1 * w + x0], t[y1 * w + x1], tx), ty)
    }

    /// The model's two tables for one air.
    #[derive(Clone, Debug)]
    pub struct Tables {
        pub air: Air,
        trans: Vec<[f32; 3]>,
        multi: Vec<[f32; 3]>,
    }

    impl Tables {
        pub fn new(air: Air) -> Self {
            let span = TOP - BOTTOM;
            let mut trans = Vec::with_capacity(TW * TH);
            for y in 0..TH {
                let v = y as f32 / (TH - 1) as f32;
                for x in 0..TW {
                    let mu = 2.0 * x as f32 / (TW - 1) as f32 - 1.0;
                    trans.push(transmittance(&air, span * v * v, mu));
                }
            }
            let mut t = Self { air, trans, multi: Vec::new() };
            let mut multi = Vec::with_capacity(MW * MH);
            for y in 0..MH {
                let h = span * y as f32 / (MH - 1) as f32;
                for x in 0..MW {
                    let mu_s = 2.0 * x as f32 / (MW - 1) as f32 - 1.0;
                    multi.push(t.second_order(h, mu_s));
                }
            }
            t.multi = multi;
            t
        }

        /// The transmittance table at altitude `h` along `mu`.
        pub fn trans(&self, h: f32, mu: f32) -> [f32; 3] {
            let v = (h / (TOP - BOTTOM)).clamp(0.0, 1.0).sqrt();
            bilinear(&self.trans, TW, TH, (mu.clamp(-1.0, 1.0) + 1.0) * 0.5 * (TW - 1) as f32, v * (TH - 1) as f32)
        }

        /// `psi_ms` at altitude `h` under a sun of cos-zenith `mu_s`.
        pub fn multi(&self, h: f32, mu_s: f32) -> [f32; 3] {
            let v = (h / (TOP - BOTTOM)).clamp(0.0, 1.0);
            bilinear(&self.multi, MW, MH, (mu_s.clamp(-1.0, 1.0) + 1.0) * 0.5 * (MW - 1) as f32, v * (MH - 1) as f32)
        }

        /// Hillaire's `psi_ms = L_2nd / (1 - f_ms)` at altitude `h`: 64
        /// directions of 16 steps, the ground's bounce where they meet it.
        fn second_order(&self, h: f32, mu_s: f32) -> [f32; 3] {
            let r = BOTTOM + h;
            let pos = [0.0, 0.0, r];
            let sun = [(1.0 - mu_s * mu_s).max(0.0).sqrt(), 0.0, mu_s];
            let (mut sum_l, mut sum_f) = ([0.0f32; 3], [0.0f32; 3]);
            for i in 0..8 {
                let z = 1.0 - 2.0 * (i as f32 + 0.5) / 8.0;
                let s = (1.0 - z * z).max(0.0).sqrt();
                for j in 0..8 {
                    let phi = 2.0 * PI * (j as f32 + 0.5) / 8.0;
                    let dir = [s * phi.cos(), s * phi.sin(), z];
                    let ground = to_ground(r, z);
                    let t_max = ground.unwrap_or_else(|| to_top(r, z));
                    let n = 16;
                    let dt = t_max / n as f32;
                    let mut through = [1.0f32; 3];
                    let (mut l, mut f) = ([0.0f32; 3], [0.0f32; 3]);
                    for k in 0..n {
                        let t = (k as f32 + 0.5) * dt;
                        let p: [f32; 3] = std::array::from_fn(|c| pos[c] + dir[c] * t);
                        let rp = length(p);
                        let (rs, ms, ext) = self.air.at(rp - BOTTOM);
                        let ts = self.trans(rp - BOTTOM, dot(p, sun) / rp);
                        for c in 0..3 {
                            let scatter = rs[c] + ms;
                            let fall = (-ext[c] * dt).exp();
                            let kept = (1.0 - fall) / ext[c].max(1e-9);
                            l[c] += through[c] * scatter * ts[c] / (4.0 * PI) * kept;
                            f[c] += through[c] * scatter * kept;
                            through[c] *= fall;
                        }
                    }
                    if let Some(g) = ground {
                        let pg: [f32; 3] = std::array::from_fn(|c| pos[c] + dir[c] * g);
                        let mu_g = dot(pg, sun) / length(pg);
                        let tg = self.trans(0.0, mu_g);
                        (0..3).for_each(|c| l[c] += through[c] * tg[c] * mu_g.max(0.0) * self.air.albedo / PI);
                    }
                    (0..3).for_each(|c| {
                        sum_l[c] += l[c];
                        sum_f[c] += f[c];
                    });
                }
            }
            std::array::from_fn(|c| (sum_l[c] / 64.0) / (1.0 - (sum_f[c] / 64.0).min(0.99)))
        }

        /// The sky's radiance towards unit direction `dir` (world, z up)
        /// from the eye's altitude under the sun towards `to_sun`, per unit
        /// of the sun's illuminance: single scattering by both kinds of
        /// air and the multiple scattering's `psi_ms`, 24 steps.
        pub fn radiance(&self, dir: [f32; 3], to_sun: [f32; 3]) -> [f32; 3] {
            let r = BOTTOM + EYE_ALTITUDE;
            let mu = dir[2];
            let len = to_ground(r, mu).unwrap_or_else(|| to_top(r, mu));
            let c = dot(dir, to_sun);
            let (pr, pm) = (rayleigh_phase(c), mie_phase(c));
            let n = 24;
            let dt = len / n as f32;
            let mut through = [1.0f32; 3];
            let mut l = [0.0f32; 3];
            for k in 0..n {
                let t = (k as f32 + 0.5) * dt;
                let p = [dir[0] * t, dir[1] * t, r + dir[2] * t];
                let rp = length(p);
                let h = rp - BOTTOM;
                let mu_s = dot(p, to_sun) / rp;
                let (rs, ms, ext) = self.air.at(h);
                let ts = self.trans(h, mu_s);
                let psi = self.multi(h, mu_s);
                for ch in 0..3 {
                    let s = rs[ch] * pr * ts[ch] + ms * pm * ts[ch] + (rs[ch] + ms) * psi[ch];
                    let fall = (-ext[ch] * dt).exp();
                    l[ch] += through[ch] * s * (1.0 - fall) / ext[ch].max(1e-9);
                    through[ch] *= fall;
                }
            }
            l
        }

        /// The sun's light at the eye towards `to_sun`, per unit of its
        /// light above the air: the transmittance at its elevation (held
        /// at the horizon's), faded out over [`SUN_FADE_DEGREES`] below it.
        pub fn sun(&self, to_sun: [f32; 3]) -> [f32; 3] {
            let z = to_sun[2].clamp(-1.0, 1.0);
            let t = transmittance(&self.air, EYE_ALTITUDE, z.max(0.0));
            let fade = (1.0 + z.asin().to_degrees() / SUN_FADE_DEGREES).clamp(0.0, 1.0);
            t.map(|v| v * fade)
        }
    }

    /// A sky projected on SH: its coefficients to order 2 a channel and
    /// its mean radiance over the upper hemisphere.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Projected {
        pub sh: [[f32; 3]; 9],
        pub mean: [f32; 3],
    }

    /// The sky's radiance under the sun towards `to_sun` over the upper
    /// hemisphere (none below: the level stands there), projected on SH
    /// by 8 x 16 directions of equal solid angle.
    pub fn project(tables: &Tables, to_sun: [f32; 3]) -> Projected {
        let (nz, nphi) = (8usize, 16usize);
        let dw = 2.0 * PI / (nz * nphi) as f32;
        let mut sh = [[0.0f32; 3]; 9];
        let mut mean = [0.0f32; 3];
        for i in 0..nz {
            let z = (i as f32 + 0.5) / nz as f32;
            let s = (1.0 - z * z).sqrt();
            for j in 0..nphi {
                let phi = 2.0 * PI * (j as f32 + 0.5) / nphi as f32;
                let d = [s * phi.cos(), s * phi.sin(), z];
                let l = tables.radiance(d, to_sun);
                let y = crate::sky_shape::sh9(d);
                for k in 0..9 {
                    (0..3).for_each(|c| sh[k][c] += l[c] * y[k] * dw);
                }
                (0..3).for_each(|c| mean[c] += l[c]);
            }
        }
        Projected { sh, mean: mean.map(|v| v / (nz * nphi) as f32) }
    }
}

/// The solve's sky from `tables` under `look` for the live sun towards
/// `to_sun`, the map authored towards `authored`, under the clouds'
/// `cover` (0 none, 1 overcast), never below the night's floor `night`
/// (a share of the authored sky's open-floor luminance a channel,
/// `day_cycle::Night::floor_colour`), so a night is dark but its shade
/// still reads.
pub fn sky_shape(tables: &model::Tables, look: &Look, to_sun: [f32; 3], authored: [f32; 3], cover: f32, night: [f32; 3]) -> SkyShape {
    let live = model::project(tables, to_sun);
    let reference = model::project(tables, authored);
    let a = look.authored.clamp(0.0, 1.0);
    // The painted share keeps its colours and follows the model's
    // brightness alone.
    let lum = crate::sky_shape::luminance;
    let ratio = if lum(reference.mean) > 1e-9 { lum(live.mean) / lum(reference.mean) } else { 0.0 };
    let mut sh = [[0.0f32; 3]; 9];
    for k in 0..9 {
        for c in 0..3 {
            sh[k][c] = (1.0 - a) * live.sh[k][c] + a * reference.sh[k][c] * ratio;
        }
    }
    let reference_mean = cone_mean(&reference.sh, [0.0, 0.0, 1.0], 0.0);
    // The floor: what the open sky lacks of it goes into the even term.
    let open = cone_mean(&sh, [0.0, 0.0, 1.0], 0.0);
    let ref_lum = lum(reference_mean);
    for c in 0..3 {
        let want = night[c].max(0.0) * ref_lum;
        if open[c] < want {
            sh[0][c] += (want - open[c]) / crate::sky_shape::SH_Y00;
        }
    }
    SkyShape { sh, reference: reference_mean, cloud: (look.cloud * cover).clamp(0.0, 1.0), sun: sun_ratio(tables, to_sun, authored) }
}

/// The ringshine of the light noted for the frame
/// (`day_cycle::Light::ringshine`): `[0; 3]` with none noted.
fn ringshine_now() -> [f32; 3] {
    crate::sun_live::noted_light().map_or([0.0; 3], |l| l.ringshine)
}

/// The night's floor with the ring's light added: the sky never falls below
/// it, so ringshine shows where the sky is dark (the ring's shadow, dusk,
/// night) and is lost in a lit day's sky
/// (docs/engine/native-render/lighting/day-night.md, "Ringshine").
fn floor_with(ring: [f32; 3]) -> [f32; 3] {
    let f = crate::day_cycle::night().floor_colour();
    [0, 1, 2].map(|c| f[c] + ring[c])
}

/// What [`shape`] keeps between frames: the tables for the look's air,
/// the last answer and what it was asked.
struct Cache {
    generation: u64,
    look: Look,
    tables: Arc<model::Tables>,
    last: Option<(([f32; 3], [f32; 3], u64, [u32; 3]), SkyShape)>,
    /// The last [`tint`] and what it was asked.
    tint: Option<(([f32; 3], [f32; 3], u64, [u32; 3]), SkyTint)>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

/// The look's tables, made again when it changed.
pub fn tables() -> (Look, Arc<model::Tables>) {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let g = generation();
    if cache.as_ref().is_none_or(|c| c.generation != g) {
        let look = in_force();
        let air = model::Air::of(&look);
        let keep = cache.as_ref().filter(|c| model::Air::of(&c.look) == air).map(|c| Arc::clone(&c.tables));
        let tables = keep.unwrap_or_else(|| Arc::new(model::Tables::new(air)));
        *cache = Some(Cache { generation: g, look, tables, last: None, tint: None });
    }
    let c = cache.as_ref().expect("made above");
    (c.look, Arc::clone(&c.tables))
}

/// The solve's sky for the live sun towards `to_sun`, the bake's sun
/// towards `authored`, under no cloud cover (no cloud shadows the world):
/// kept while neither moves.
pub fn shape(to_sun: [f32; 3], authored: [f32; 3]) -> SkyShape {
    let (look, tables) = tables();
    let ring = ringshine_now();
    let key = (to_sun, authored, crate::day_cycle::generation(), ring.map(f32::to_bits));
    {
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, s)) = cache.as_ref().and_then(|c| c.last) {
            if k == key {
                return s;
            }
        }
    }
    let s = sky_shape(&tables, &look, to_sun, authored, 0.0, floor_with(ring));
    if let Some(c) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        c.last = Some((key, s));
    }
    s
}

/// The most the painted sky's tint brightens a channel by (a sun higher
/// than the authored one); a brighter tint is scaled down whole, keeping
/// its hue.
pub const TINT_MAX: f32 = 2.0;
/// The most the glow round the sun brightens a channel by: round a low
/// sun the model's forward (Mie) scattering is many times what the
/// authored sky has there.
pub const GLOW_MAX: f32 = 3.0;
/// The elevations, degrees, each side's horizon row reads the model at:
/// the band on the horizon (the twilight's band towards the sun, the
/// Earth's shadow away from it), the horizon, and over it (where the Belt
/// of Venus stands after sunset).
pub const TINT_ELEVATIONS: [f32; 3] = [1.5, 6.0, 16.0];
/// How far, degrees, over the sun (or over the horizon at the sun's
/// heading, once it has set) the glow is read: off the disc, inside the
/// lobe.
pub const GLOW_OFFSET_DEGREES: f32 = 3.0;

/// The tint ratio (live over authored radiance) under which the eye's
/// adaptation lifts it ([`twilight_lift`]): the model's radiance is linear,
/// and a sky a tenth as bright as noon's reads as a dimmer blue sky, not a
/// tenth of the pixel value.
pub const TWILIGHT_KNEE: f32 = 0.3;
/// The exponent of the lift under the knee in the twilight (the sun between
/// -10 degrees and the horizon and above): a ratio of 0.011 (the model's
/// zenith at -4 degrees) shows as 0.11.
pub const TWILIGHT_EXPONENT: f32 = 0.3;
/// The sun elevations, degrees, between which the lift is let go: whole from
/// the second, none (the exponent 1, the model's own ratio) at the first, so
/// the night under -18 degrees is the night's floor as it was.
pub const TWILIGHT_LIFT_DEGREES: [f32; 2] = [-18.0, -10.0];

/// The lift's exponent for the sun at `elevation_deg`: [`TWILIGHT_EXPONENT`]
/// from -10 degrees up, 1 under -18, smooth between.
pub fn twilight_exponent(elevation_deg: f32) -> f32 {
    let [lo, hi] = TWILIGHT_LIFT_DEGREES;
    let t = ((elevation_deg - lo) / (hi - lo)).clamp(0.0, 1.0);
    1.0 - (1.0 - TWILIGHT_EXPONENT) * t * t * (3.0 - 2.0 * t)
}

/// A tint ratio `r` (live over authored radiance, a channel) as the eye
/// takes it with the sun at `elevation_deg`: a ratio at or over
/// [`TWILIGHT_KNEE`] (and so every sky at the authored sun, and the glow's
/// over-bright ratios) as it is, under it `KNEE (r / KNEE)^p` with `p` the
/// [`twilight_exponent`], so the sky dims smoothly through twilight, and
/// where the exponent is 1 (under -18 degrees) as it is.
pub fn twilight_lift(r: f32, elevation_deg: f32) -> f32 {
    if r >= TWILIGHT_KNEE || r <= 0.0 {
        return r;
    }
    TWILIGHT_KNEE * (r / TWILIGHT_KNEE).powf(twilight_exponent(elevation_deg))
}

/// The sun elevations, degrees, between which the zenith's tint takes the
/// twilight's blue ([`blue_zenith`]): none from the second up, whole from
/// the first down.
pub const TWILIGHT_BLUE_DEGREES: [f32; 2] = [-2.0, 4.0];
/// The twilight zenith's hue at unit luminance (the blue hour's: the model's
/// own zenith hue at -10 degrees, about 0.81, 0.97, 1.87 over the low sky's
/// luminance, kept a little less saturated).
pub const TWILIGHT_BLUE: [f32; 3] = [0.76, 0.99, 1.78];

fn smooth01(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far the zenith's tint takes [`TWILIGHT_BLUE`] with the sun at
/// `elevation_deg`: 0 from 4 degrees up (the day's tint, as it is), 1 from
/// -2 down to -12, smooth between, and let go again from -12 to -18 (the
/// night's floor and the dome's share are the night's by then).
pub fn twilight_blue_share(elevation_deg: f32) -> f32 {
    let [lo, hi] = TWILIGHT_BLUE_DEGREES;
    (1.0 - smooth01(lo, hi, elevation_deg)) * smooth01(TWILIGHT_LIFT_DEGREES[0], -12.0, elevation_deg)
}

/// The zenith's tint `z` (a ratio, a channel) with the sun at
/// `elevation_deg` and a blue hour's hue: its luminance as it is, its hue
/// taken to [`TWILIGHT_BLUE`] by [`twilight_blue_share`]. The tint is a
/// multiplier on the painted dome, and a dome whose zenith is grey or mauve
/// (Coagulation's) shows the tint's hue over its own: a per-channel ratio
/// of the model's live zenith over the noon one keeps the red the noon's
/// blue was against (0.13, 0.10, 0.09 at -4 degrees), and the pixel turns
/// mauve. Whole at the authored sun and at every day's sun.
pub fn blue_zenith(z: [f32; 3], elevation_deg: f32) -> [f32; 3] {
    let (l, s) = (lum(z), twilight_blue_share(elevation_deg));
    if l <= 1e-9 || s <= 0.0 {
        return z;
    }
    let blue = lum(TWILIGHT_BLUE);
    std::array::from_fn(|c| l * ((1.0 - s) * z[c] / l + s * TWILIGHT_BLUE[c] / blue))
}

/// What the live sun does to the painted sky
/// (docs/engine/native-render/lighting/day-night.md, "Sunrise and
/// sunset"): the model's radiance at the live sun over that at the
/// authored one a channel, at the zenith, along each side's horizon at
/// [`TINT_ELEVATIONS`] and round the sun, never under the night's floor.
/// The sky tint pass multiplies sky pixels by [`Self::at`] with the
/// display floor from `sky_draw::painted_floor` (`fs_sky_tint`).
/// The fog takes [`Self::haze`], the clouds
/// [`Self::mean`] and [`cloud_sun`]. At the authored sun every term is 1,
/// so the sky is the map's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyTint {
    pub zenith: [f32; 3],
    /// The horizon's rows towards the sun, at [`TINT_ELEVATIONS`].
    pub toward: [[f32; 3]; 3],
    /// The same away from the sun.
    pub away: [[f32; 3]; 3],
    /// Round the sun, read [`GLOW_OFFSET_DEGREES`] over it and spread by
    /// [`glow_lobe`].
    pub glow: [f32; 3],
    /// Towards the live (true) sun, unit.
    pub to_sun: [f32; 3],
    /// Towards the sun the map was lit for.
    pub authored: [f32; 3],
    /// The sun's light at the eye through the air over the authored sun's
    /// ([`sun_ratio`], `SkyShape::sun`): redder and dimmer down a low
    /// sun's long path.
    pub light: [f32; 3],
    /// The fog's multiplier ([`Self::haze_of`], kept).
    pub haze: [f32; 3],
    /// The night's floor, a channel (`day_cycle::Night::floor_colour`).
    pub floor: [f32; 3],
    /// `sky.repaint`: how far the painted sky's colour follows the model;
    /// its brightness follows it whole.
    pub repaint: f32,
    /// The painted dome's share of the sky ([`crate::sky_compose::dome_weight`]
    /// of the zenith's brightness now over the authored one): 1 by day, 0
    /// at night, where the air and the dome's stars are the sky.
    pub dome: f32,
    /// The hue (unit luminance) of the model's low sky under the live sun
    /// with the night's floor: what the fog takes as the dome gives way.
    pub hue: [f32; 3],
    /// The luminance of the model's zenith under the live sun and under
    /// the authored one (the dome's share is [`crate::sky_compose::dome_weight`]
    /// of their ratio): what `render.environment` reports as `compose`.
    pub zenith_lum: [f32; 2],
}

impl SkyTint {
    /// No change: the painted sky as it is.
    pub const NONE: Self = Self {
        zenith: [1.0; 3],
        toward: [[1.0; 3]; 3],
        away: [[1.0; 3]; 3],
        glow: [1.0; 3],
        to_sun: [1.0, 0.0, 0.0],
        authored: [1.0, 0.0, 0.0],
        light: [1.0; 3],
        haze: [1.0; 3],
        floor: [0.0; 3],
        repaint: 1.0,
        dome: 1.0,
        hue: [1.0; 3],
        zenith_lum: [1.0; 2],
    };

    /// The sky's screen fog (the quad and the strip the sky tag's fog draws
    /// over the sky and the far scene) as the dome gives way: `rgb` and `alpha`
    /// as the map has them by day; at night its share goes (`alpha` times
    /// [`Self::dome`]) and what is left takes the model's low-sky hue at
    /// the map's colour's brightness under the night's haze, so the sky
    /// stays the air's blue-black under it. Whole at `dome` 1.
    pub fn screen_fog(&self, rgb: [f32; 3], alpha: f32) -> ([f32; 3], f32) {
        let dome = self.dome.clamp(0.0, 1.0);
        let l = lum(rgb) * lum(self.haze).min(1.0);
        let out = std::array::from_fn(|c| rgb[c] + (self.hue[c] * l - rgb[c]) * (1.0 - dome));
        (out, alpha * dome)
    }

    /// The other setup's fog ramp (the rasterizer's bitmap at stage 2 of
    /// `0x00025e50`'s block, which the final combiner takes as the fog's
    /// colour and, in its alpha, its coverage) under the same law as
    /// [`Self::screen_fog`]: each RGBA8 texel's colour and alpha as the dome
    /// gives way, the colour times the dome's share too (the ramp's colour
    /// is added whole by the blend, so a covered-nothing texel adds
    /// nothing). Whole at `dome` 1.
    pub fn screen_fog_texels(&self, rgba: &mut [u8]) {
        let dome = self.dome.clamp(0.0, 1.0);
        for px in rgba.chunks_exact_mut(4) {
            let c = |v: u8| f32::from(v) / 255.0;
            let (rgb, alpha) = self.screen_fog([c(px[0]), c(px[1]), c(px[2])], c(px[3]));
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            px.copy_from_slice(&[byte(rgb[0] * dome), byte(rgb[1] * dome), byte(rgb[2] * dome), byte(alpha)]);
        }
    }

    /// The fog's colour from the map's own (`day`): its colour times the
    /// low sky's tint by day, taking the model's low-sky hue at its
    /// brightness as the dome gives way (`1 - dome`): at dusk the
    /// horizon's orange, at night the air's blue-black, never the day's
    /// brown.
    pub fn fog(&self, day: [f32; 3]) -> [f32; 3] {
        let lit: [f32; 3] = std::array::from_fn(|c| day[c] * self.haze[c]);
        let (l, share) = (lum(lit), 1.0 - self.dome.clamp(0.0, 1.0));
        std::array::from_fn(|c| lit[c] + (self.hue[c] * l - lit[c]) * share)
    }

    /// The tint towards unit direction `d` (`sky_draw.wgsl`'s `sky_tint`):
    /// each side's horizon row by the elevation's sine, from away to
    /// towards the sun by the level direction, on to the zenith's over the
    /// top row by the square root of the sine, then to the glow by
    /// [`glow_lobe`] of the angle to the sun.
    pub fn at(&self, d: [f32; 3]) -> [f32; 3] {
        let sun = level_of(self.to_sun);
        let h = (d[0] * d[0] + d[1] * d[1]).sqrt();
        let side = if h > 1e-4 { (d[0] * sun[0] + d[1] * sun[1]) / h * 0.5 + 0.5 } else { 0.5 };
        let z = d[2].clamp(-1.0, 1.0);
        let (toward, away) = (tint_row(&self.toward, z), tint_row(&self.away, z));
        let top = TINT_ELEVATIONS[2].to_radians().sin().sqrt();
        let up = ((z.max(0.0).sqrt() - top) / (1.0 - top)).clamp(0.0, 1.0);
        let lobe = glow_lobe(d[0] * self.to_sun[0] + d[1] * self.to_sun[1] + d[2] * self.to_sun[2]);
        let t: [f32; 3] = std::array::from_fn(|c| {
            let horizon = away[c] + (toward[c] - away[c]) * side;
            let base = horizon + (self.zenith[c] - horizon) * up;
            base + (self.glow[c] - base) * lobe
        });
        self.finish(t)
    }

    /// The tint over the sky as a whole: the mean of the zenith's and the
    /// horizon's either side (the clouds' ambient, a family's sky texel).
    pub fn mean(&self) -> [f32; 3] {
        self.finish(std::array::from_fn(|c| (self.zenith[c] + self.toward[1][c] + self.away[1][c]) / 3.0))
    }

    /// The fog's tint: [`Self::at`] round the low sky where the fog lies
    /// (16 headings at the bottom two rows' elevations), so it takes the
    /// glow's in-scattering towards the sun and the Earth's shadow's grey
    /// at their share of the horizon.
    pub fn haze_of(&self) -> [f32; 3] {
        let mut sum = [0.0f32; 3];
        let mut n = 0.0;
        for e in &TINT_ELEVATIONS[..2] {
            let (s, c) = e.to_radians().sin_cos();
            for i in 0..16 {
                let a = std::f32::consts::TAU * (i as f32 + 0.5) / 16.0;
                let v = self.at([c * a.cos(), c * a.sin(), s]);
                (0..3).for_each(|k| sum[k] += v[k]);
                n += 1.0;
            }
        }
        sum.map(|v| v / n)
    }

    /// The share of the model's colour the painted sky takes: the repaint's
    /// by day, all of it through the blue hour ([`twilight_blue_share`]), so
    /// a map's own dusk paint (Coagulation's mauve) gives way to the blue
    /// sky from -2 degrees to -12 (`sky_draw.wgsl`'s `sky_tint`,
    /// `block.sky_sun.w`).
    pub fn colour_share(&self) -> f32 {
        let elevation = crate::day_cycle::angles(self.to_sun).1.to_degrees();
        self.repaint.clamp(0.0, 1.0).max(twilight_blue_share(elevation))
    }

    /// Brightness whole, colour at [`Self::colour_share`], over the floor.
    fn finish(&self, t: [f32; 3]) -> [f32; 3] {
        let l = lum(t);
        let k = self.colour_share();
        std::array::from_fn(|c| {
            let colour = if l > 1e-6 { t[c] / l } else { 1.0 };
            ((1.0 + (colour - 1.0) * k) * l).max(self.floor[c])
        })
    }
}

/// The level direction (x, y) towards `d`, unit; +x straight up or down.
fn level_of(d: [f32; 3]) -> [f32; 2] {
    let h = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if h > 1e-4 { [d[0] / h, d[1] / h] } else { [1.0, 0.0] }
}

/// A horizon row at elevation sine `z`: its first under the first
/// elevation, its last over the last, linear between.
fn tint_row(rows: &[[f32; 3]; 3], z: f32) -> [f32; 3] {
    let s = TINT_ELEVATIONS.map(|e| e.to_radians().sin());
    if z <= s[0] {
        return rows[0];
    }
    if z >= s[2] {
        return rows[2];
    }
    let (i, t) = if z < s[1] { (0, (z - s[0]) / (s[1] - s[0])) } else { (1, (z - s[1]) / (s[2] - s[1])) };
    std::array::from_fn(|c| rows[i][c] + (rows[i + 1][c] - rows[i][c]) * t)
}

/// The glow's share at cosine `c` of the angle to the sun: the Mie
/// phase's shape (Henyey-Greenstein's, `g` [`model::MIE_G`]) over its
/// peak, 1 at the sun, a half about 10 degrees off, a sixth at 20.
pub fn glow_lobe(c: f32) -> f32 {
    let g = model::MIE_G;
    ((1.0 - g) * (1.0 - g) / (1.0 + g * g - 2.0 * g * c.clamp(-1.0, 1.0)).max(1e-6)).powf(1.5)
}

/// The tint's constants for `sky_draw.wgsl` (`sky_draw::source`): the
/// rows' elevation sines and the glow's `g`.
pub fn tint_wgsl() -> String {
    let s = TINT_ELEVATIONS.map(|e| e.to_radians().sin());
    format!("const TINT_Z = vec3f({:?}, {:?}, {:?});\nconst GLOW_G: f32 = {:?};\n", s[0], s[1], s[2], model::MIE_G)
}

fn lum(c: [f32; 3]) -> f32 {
    crate::sky_shape::luminance(c)
}

/// The sun's light at the eye towards `to_sun` over that towards
/// `authored` a channel (`k' / k`, [`model::Tables::sun`]): the long path
/// of a low sun reddens it (Rayleigh's blue goes first, ozone takes some
/// green) and dims it. 0 where the authored sun gives none.
pub fn sun_ratio(tables: &model::Tables, to_sun: [f32; 3], authored: [f32; 3]) -> [f32; 3] {
    let (sun, sun_ref) = (tables.sun(to_sun), tables.sun(authored));
    std::array::from_fn(|c| if sun_ref[c] > 1e-6 { sun[c] / sun_ref[c] } else { 0.0 })
}

/// The drawn sun's angular radius, radians: [`crate::day_cycle::DISC_DEGREES`]
/// (the true disc) times [`DISC_SCALE`].
pub fn disc_radius() -> f32 {
    crate::day_cycle::drawn_disc_radius()
}

/// How much larger the drawn sun is than the true one
/// ([`crate::day_cycle::DISC_SCALE`]).
pub const DISC_SCALE: f32 = crate::day_cycle::DISC_SCALE;
/// The disc's radiance at the authored sun's strength, a channel over the
/// scene's 1: past 1 the core saturates to white, and the long path of a
/// low sun takes it down to orange. **Guess**.
pub const DISC_PEAK: f32 = 1.6;
/// Limb darkening's `u`: the edge's share of the centre's falls by this
/// (the solar disc's, about 0.6).
pub const LIMB_DARKENING: f32 = 0.6;

/// The sun's disc as the sky shows it towards unit `d` for `tint`'s sun
/// (`sky_draw.wgsl`'s `fs_sun_disc`): the sun's light through the air
/// ([`SkyTint::light`]) times [`DISC_PEAK`], limb-darkened, its edge soft
/// over a tenth of the radius, and cut at the level horizon, so a setting
/// sun is a disc the sea (or any ground the depth holds) takes from below.
/// Added to the sky; zero where the tint is none or the sun is down.
pub fn sun_disc(tint: &SkyTint, d: [f32; 3]) -> [f32; 3] {
    let c = d[0] * tint.to_sun[0] + d[1] * tint.to_sun[1] + d[2] * tint.to_sun[2];
    let radius = disc_radius();
    // 1 - cos r = r^2 / 2: the disc's squared radius fraction.
    // Kept off below 0: a unit d at the sun rounds c past 1 (1 + 1.2e-7
    // at Planet 6.5), whose root would be NaN and blank the disc.
    let x2 = (2.0 * (1.0 - c) / (radius * radius)).max(0.0);
    if x2 >= 1.0 {
        return [0.0; 3];
    }
    let x = x2.sqrt();
    let limb = 1.0 - LIMB_DARKENING * (1.0 - (1.0 - x2).max(0.0).sqrt());
    let edge = 1.0 - crate::day_cycle::smoothstep(0.9, 1.0, x);
    let cut = crate::day_cycle::smoothstep(-0.0005, 0.0015, d[2]);
    tint.light.map(|k| k * DISC_PEAK * limb * edge * cut)
}

/// The sun's light at height `h` km over the ground towards `to_sun`, per
/// unit of its light above the air: the transmittance along it, which
/// grazes ever lower air as the sun sinks under that height's own horizon
/// (`acos(R / (R + h))` below level), and none once its disc is under it
/// (faded over the disc's width, `day_cycle::DISC_DEGREES`). So a cloud
/// at 3 km keeps a red sun about 1.7 degrees after the ground's sunset.
pub fn sun_at_height(air: &model::Air, to_sun: [f32; 3], h: f32) -> [f32; 3] {
    let h = h.clamp(0.0, model::TOP - model::BOTTOM - 1e-3);
    let r = model::BOTTOM + h;
    let mu_h = -(1.0 - (model::BOTTOM / r).powi(2)).max(0.0).sqrt();
    let len = (to_sun[0] * to_sun[0] + to_sun[1] * to_sun[1] + to_sun[2] * to_sun[2]).sqrt();
    if len < 1e-6 {
        return [0.0; 3];
    }
    let mu = (to_sun[2] / len).clamp(-1.0, 1.0);
    let past = (mu.asin() - mu_h.asin()).to_degrees();
    let fade = crate::day_cycle::smoothstep(-crate::day_cycle::DISC_DEGREES, crate::day_cycle::DISC_DEGREES, past);
    if fade <= 0.0 {
        return [0.0; 3];
    }
    model::transmittance(air, h, mu.max(mu_h + 1e-4)).map(|v| v * fade)
}

/// The sun's light on a cloud layer at height `h` km towards `to_sun`
/// over the authored sun's there, a channel ([`sun_at_height`]): 1 at the
/// authored sun, orange to red as the sun sinks, and still lit for a
/// while after the ground's sunset, from below the layer's base.
pub fn cloud_light(air: &model::Air, to_sun: [f32; 3], authored: [f32; 3], h: f32) -> [f32; 3] {
    let (live, reference) = (sun_at_height(air, to_sun, h), sun_at_height(air, authored, h));
    std::array::from_fn(|c| if reference[c] > 1e-6 { live[c] / reference[c] } else { 0.0 })
}

/// [`cloud_light`] for the tint's suns under the look in force.
pub fn cloud_sun(tint: &SkyTint, h: f32) -> [f32; 3] {
    let (_, tables) = tables();
    cloud_light(&tables.air, tint.to_sun, tint.authored, h)
}

/// A layer at world z `layer` over an eye at world z `eye`, as km over
/// the ground: the eye at [`model::EYE_ALTITUDE`], world units at their
/// true size (`immersive::WORLD_UNIT_M`), not `atmo.scale`'s haze scale.
pub fn cloud_height_km(layer: f32, eye: f32) -> f32 {
    model::EYE_ALTITUDE + (layer - eye).max(0.0) * crate::immersive::WORLD_UNIT_M / 1000.0
}

/// The painted sky's tint from `tables` for the live sun towards `to_sun`,
/// the map authored towards `authored`, `repaint` the colour's share and
/// `floor` the night's ([`SkyTint`]).
pub fn sky_tint(tables: &model::Tables, to_sun: [f32; 3], authored: [f32; 3], repaint: f32, floor: [f32; 3]) -> SkyTint {
    let sun = level_of(to_sun);
    let toward_at = |s: f32, e_deg: f32| {
        let (se, ce) = e_deg.to_radians().sin_cos();
        [s * sun[0] * ce, s * sun[1] * ce, se]
    };
    let elevation = crate::day_cycle::angles(to_sun).1.to_degrees();
    let ratio = |d: [f32; 3], cap: f32| -> [f32; 3] {
        let (live, reference) = (tables.radiance(d, to_sun), tables.radiance(d, authored));
        let raw: [f32; 3] = std::array::from_fn(|c| {
            if reference[c] > 1e-9 { twilight_lift((live[c] / reference[c]).max(0.0), elevation) } else { 1.0 }
        });
        // Held to the cap as a whole, so a bright glow keeps its hue.
        let top = raw[0].max(raw[1]).max(raw[2]);
        if top > cap { raw.map(|v| v * cap / top) } else { raw }
    };
    let row = |s: f32| TINT_ELEVATIONS.map(|e| ratio(toward_at(s, e), TINT_MAX));
    let glow = ratio(toward_at(1.0, elevation.max(0.0) + GLOW_OFFSET_DEGREES), GLOW_MAX);
    // The zenith's brightness now over the authored one gives the dome's
    // share; the low sky's hue is the model's, over the night's air.
    let (zenith_now, zenith_ref) = (tables.radiance([0.0, 0.0, 1.0], to_sun), tables.radiance([0.0, 0.0, 1.0], authored));
    let day = if lum(zenith_ref) > 1e-9 { (lum(zenith_now) / lum(zenith_ref)).clamp(0.0, 1.0) } else { 1.0 };
    let scale = lut_light(tables, authored);
    let low = low_sky(tables, to_sun);
    let air: [f32; 3] = std::array::from_fn(|c| low[c] * scale + crate::sky_compose::NIGHT_AIR * floor[c]);
    let hue = if lum(air) > 1e-9 { air.map(|v| v / lum(air)) } else { [1.0; 3] };
    let mut t = SkyTint {
        dome: crate::sky_compose::dome_weight(day).max(crate::sky_compose::twilight_dome(elevation)),
        hue,
        zenith_lum: [lum(zenith_now), lum(zenith_ref)],
        zenith: blue_zenith(ratio([0.0, 0.0, 1.0], TINT_MAX), elevation),
        toward: row(1.0),
        // The top row away from the sun takes the blue hour's hue too, so the
        // sky between it and the zenith is blue; the sun's side keeps its glow.
        away: {
            let mut away = row(-1.0);
            away[2] = blue_zenith(away[2], elevation);
            away
        },
        glow,
        to_sun,
        authored,
        light: sun_ratio(tables, to_sun, authored),
        haze: [1.0; 3],
        floor,
        repaint,
    };
    t.haze = t.haze_of();
    t
}

/// The model's radiance over the low sky (16 headings at the bottom two
/// rows' elevations, as [`SkyTint::haze_of`]) under `to_sun`.
fn low_sky(tables: &model::Tables, to_sun: [f32; 3]) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    let mut n = 0.0;
    for e in &TINT_ELEVATIONS[..2] {
        let (s, c) = e.to_radians().sin_cos();
        for i in 0..16 {
            let a = std::f32::consts::TAU * (i as f32 + 0.5) / 16.0;
            let v = tables.radiance([c * a.cos(), c * a.sin(), s], to_sun);
            (0..3).for_each(|k| sum[k] += v[k]);
            n += 1.0;
        }
    }
    sum.map(|v| v / n)
}

/// The light the sky-view LUT is scaled by when no Dynamic sun lights it
/// ([`Atmosphere::plan_sky`]): the radiance at the zenith under the
/// authored sun displays as a middle grey (0.5), so the model's sky has the
/// painted one's scale. **Stand-in**: the painted dome's mean is not read.
pub fn lut_light(tables: &model::Tables, authored: [f32; 3]) -> f32 {
    let r = lum(tables.radiance([0.0, 0.0, 1.0], authored));
    if r > 1e-9 { 0.5 / r } else { 1.0 }
}

/// [`sky_tint`] for the live sun under the look and the night in force,
/// kept while neither moves.
pub fn tint(to_sun: [f32; 3], authored: [f32; 3]) -> SkyTint {
    let (look, tables) = tables();
    let ring = ringshine_now();
    let key = (to_sun, authored, crate::day_cycle::generation(), ring.map(f32::to_bits));
    {
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, t)) = cache.as_ref().and_then(|c| c.tint) {
            if k == key {
                return t;
            }
        }
    }
    let t = sky_tint(&tables, to_sun, authored, look.repaint, floor_with(ring));
    if let Some(c) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        c.tint = Some((key, t));
    }
    t
}

static TINT: Mutex<Option<SkyTint>> = Mutex::new(None);

/// Notes the tint of the frame drawing now (`gpu::GpuWorld::sun_frame`):
/// `None` outside the live light, where the sky is the map's own.
pub fn note_tint(tint: Option<SkyTint>) {
    *TINT.lock().unwrap_or_else(|e| e.into_inner()) = tint;
}

/// Notes the tint of the sun [`crate::sun_live::note_light`] noted over
/// the tag's ([`crate::sun_live::note_tag`]), as [`gpu::GpuWorld::sky_frame`]
/// does: for a frame whose sun is noted without the cascades' sun frame
/// (the editor's held game), so the painted sky, the moved sun disc, the
/// fog and the clouds follow the live sun there too. `None` while the sun
/// is the tag's own.
pub fn note_live_tint() {
    let tint = crate::sun_live::noted_light()
        .zip(crate::sun_live::noted_tag())
        .and_then(|(light, tag)| (light.to_sun != tag).then(|| self::tint(light.to_sun, tag)));
    note_tint(tint);
}

/// The tint [`note_tint`] noted.
///
/// Under the 3D sky it holds on every frame that has a live sun: where the
/// frame noted none (the sun equals the authored one, a walk that did not
/// note, a sky or sun change not yet drawn by a sun frame), the tint is
/// made for the sun in force from the sun the world was lit for (the
/// tag's, else the last tint's), so the dome's share never reads as
/// absent and the authored dome is never drawn whole at night.
pub fn noted_tint() -> Option<SkyTint> {
    let stored = *TINT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = stored {
        *LAST_AUTHORED.lock().unwrap_or_else(|e| e.into_inner()) = Some(t.authored);
        return stored;
    }
    if !crate::day_cycle::sky_3d() {
        return None;
    }
    let light = crate::sun_live::noted_light()?;
    let authored = crate::sun_live::noted_tag().or(*LAST_AUTHORED.lock().unwrap_or_else(|e| e.into_inner()))?;
    Some(tint(light.to_sun, authored))
}

/// The authored sun of the last tint noted ([`noted_tint`]'s fallback).
static LAST_AUTHORED: Mutex<Option<[f32; 3]>> = Mutex::new(None);

/// Who built the sky LUTs and how often, since the process began
/// (`render.environment`'s `compose.luts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Built {
    /// The last to plan them: `""` or `"plan_sky"`.
    pub by: &'static str,
    /// Frames the sky planned work (`Atmosphere::plan_sky`).
    pub sky: u64,
}

static BUILT: Mutex<Built> = Mutex::new(Built { by: "", sky: 0 });

/// [`Built`] so far.
pub fn built() -> Built {
    *BUILT.lock().unwrap_or_else(|e| e.into_inner())
}

fn note_built(f: impl FnOnce(&mut Built)) {
    f(&mut BUILT.lock().unwrap_or_else(|e| e.into_inner()));
}

/// The original sky's fog is a screen blend. Convert the low sky's linear
/// light ratio to a display multiplier on the added colour only. Its
/// authored colour already carries the map's haze, so keep the hue.
fn painted_fog_gain(t: &SkyTint) -> f32 {
    let night = crate::day_cycle::smoothstep(0.0, -6.0, crate::day_cycle::angles(t.to_sun).1.to_degrees());
    1.0 + night * (lum(t.haze).clamp(0.0, 1.0).sqrt() - 1.0)
}

/// Multiplier for the screen blend's source RGB. The 3D sky adjusts its
/// own ramp, plate and combiner before the blend.
pub fn screen_fog_gain() -> f32 {
    if crate::day_cycle::sky_3d() {
        return 1.0;
    }
    noted_tint().as_ref().map_or(1.0, painted_fog_gain)
}

/// The share of the sky's screen fog in force: the dome's under the 3D sky
/// and the live light, 1 elsewhere ([`SkyTint::screen_fog`]).
pub fn screen_fog_share() -> f32 {
    screen_fog_tint().map_or(1.0, |t| t.dome.clamp(0.0, 1.0))
}

/// The tint the screen fog follows: the live one under the 3D sky, `None`
/// elsewhere (the fog is the map's).
pub fn screen_fog_tint() -> Option<SkyTint> {
    noted_tint().filter(|_| crate::day_cycle::sky_3d())
}

/// The sky's screen fog under the live sun ([`SkyTint::screen_fog`]); as
/// the map has it outside the 3D sky and the live light.
pub fn screen_fog(rgb: [f32; 3], alpha: f32) -> ([f32; 3], f32) {
    match noted_tint() {
        Some(t) if crate::day_cycle::sky_3d() => t.screen_fog(rgb, alpha),
        _ => (rgb, alpha),
    }
}

/// The fog's colour from the map's own `day` colour: the low sky's tint by
/// day, and under the 3D sky the model's low-sky hue as the dome gives way
/// ([`SkyTint::fog`]); `day` outside the live light.
pub fn fog_colour(day: [f32; 3]) -> [f32; 3] {
    match noted_tint() {
        None => day,
        Some(t) if crate::day_cycle::sky_3d() => t.fog(day),
        Some(t) => std::array::from_fn(|c| day[c] * t.haze[c]),
    }
}

/// The sky's mean tint ([`SkyTint::mean`]), 1 outside the live light (a
/// family's sky texel, `h3_render::day`).
pub fn sky_mean_tint() -> [f32; 3] {
    noted_tint().map_or([1.0; 3], |t| t.mean())
}

// ---- the LUTs on the GPU ----

/// The LUTs' sizes (Hillaire's).
pub const TRANSMITTANCE_SIZE: (u32, u32) = (256, 64);
pub const MULTI_SIZE: (u32, u32) = (32, 32);
pub const SKY_VIEW_SIZE: (u32, u32) = (192, 108);
/// The aerial perspective volume's edge: texels across, down and slices.
pub const AERIAL_SIZE: u32 = 32;
/// The aerial perspective's depth, world units: the far slice.
pub const AERIAL_DEPTH: f32 = 3000.0;
const LUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const WGSL: &str = include_str!("atmosphere.wgsl");

/// `atmosphere.wgsl`'s `Atmo` block.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct AtmoBlock {
    pub rayleigh: [f32; 4],
    pub mie: [f32; 4],
    pub ozone: [f32; 4],
    pub radii: [f32; 4],
    pub sun: [f32; 4],
    pub light: [f32; 4],
    pub eye: [f32; 4],
    pub ray0: [f32; 4],
    pub ray_x: [f32; 4],
    pub ray_y: [f32; 4],
}

impl AtmoBlock {
    /// The block for the sky-view LUT alone, under `look` with the sun
    /// towards `to_sun`, its light `scale` ([`lut_light`]) a channel: the
    /// view's aerial perspective is not drawn.
    pub fn for_sky(look: &Look, to_sun: [f32; 3], scale: f32) -> Self {
        Self::new(look, to_sun, [scale / std::f32::consts::PI; 3], [0.0; 3], 0.0, [[0.0; 3]; 3], true)
    }

    /// The block for `look`, the sun towards `to_sun` of light `light`
    /// (page units), the view's eye at `eye` over ground at `ground_z`
    /// with its `rays` ([`crate::clouds::rays`]); `on` when Dynamic draws.
    pub fn new(look: &Look, to_sun: [f32; 3], light: [f32; 3], eye: [f32; 3], ground_z: f32, rays: [[f32; 3]; 3], on: bool) -> Self {
        let air = model::Air::of(look);
        let v = |a: [f32; 3], w: f32| [a[0], a[1], a[2], w];
        Self {
            rayleigh: v(air.rayleigh, model::RAYLEIGH_HEIGHT),
            mie: [air.mie_scattering, air.mie_extinction, model::MIE_HEIGHT, model::MIE_G],
            ozone: v(air.ozone, air.albedo),
            radii: [model::BOTTOM, model::TOP, model::EYE_ALTITUDE, look.scale],
            sun: v(to_sun, if on { 1.0 } else { 0.0 }),
            // A radiance displays as pi times itself in page units (a white
            // Lambert surface under E shows E).
            light: v(light.map(|c| c * std::f32::consts::PI), AERIAL_DEPTH),
            eye: v(eye, ground_z),
            ray0: v(rays[0], 0.0),
            ray_x: v(rays[1], 0.0),
            ray_y: v(rays[2], 0.0),
        }
    }
}

/// The aerial perspective's numbers a reader binds beside the volume
/// ([`aerial_wgsl`]'s `AtmoAerial`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct AerialBlock {
    /// x: the far slice's view depth, world units; y: slices; z: 1 when the
    /// volume holds this frame's haze (Dynamic), 0 for none; w: 0.
    pub depth: [f32; 4],
}

impl AerialBlock {
    /// No haze: the seam's neutral default.
    pub fn none() -> Self {
        Self { depth: [AERIAL_DEPTH, AERIAL_SIZE as f32, 0.0, 0.0] }
    }
}

/// The reader's side of the aerial perspective: a 3D texture, a linear
/// clamping sampler and [`AerialBlock`], bound at three bindings of the
/// reader's choosing ([`AerialLut::layout_entries`], [`AerialLut::entries`])
/// and read through [`aerial_wgsl`]'s `atmo_aerial(uv, view_depth)`:
/// `(in-scattered light, transmittance)` to apply as
/// `scene * a + rgb`. Until Dynamic draws a frame the block reads no haze
/// (`(0, 0, 0, 1)`), so a reader may bind it under every Lighting value.
#[derive(Clone, Debug)]
pub struct AerialLut {
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    pub block: wgpu::Buffer,
}

impl AerialLut {
    /// The three layout entries from `first` (volume, sampler, block),
    /// visible to `stages`.
    pub fn layout_entries(first: u32, stages: wgpu::ShaderStages) -> [wgpu::BindGroupLayoutEntry; 3] {
        [
            wgpu::BindGroupLayoutEntry {
                binding: first,
                visibility: stages,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D3,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: first + 1,
                visibility: stages,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: first + 2,
                visibility: stages,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(std::mem::size_of::<AerialBlock>() as u64),
                },
                count: None,
            },
        ]
    }

    pub fn entries(&self, first: u32) -> [wgpu::BindGroupEntry<'_>; 3] {
        [
            wgpu::BindGroupEntry { binding: first, resource: wgpu::BindingResource::TextureView(&self.view) },
            wgpu::BindGroupEntry { binding: first + 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            wgpu::BindGroupEntry { binding: first + 2, resource: self.block.as_entire_binding() },
        ]
    }
}

/// The reader's WGSL for [`AerialLut`] at `group` from binding `first`:
/// `atmo_aerial(uv, view_depth) -> vec4f`, `uv` the pixel's place in its
/// view (0..1, y down) and `view_depth` its depth along the camera's
/// forward axis, world units. Before the first slice the haze fades in
/// from none.
pub fn aerial_wgsl(group: u32, first: u32) -> String {
    format!(
        r#"
struct AtmoAerial {{
    depth: vec4f,
}}
@group({group}) @binding({b0}) var atmo_aerial_lut: texture_3d<f32>;
@group({group}) @binding({b1}) var atmo_aerial_smp: sampler;
@group({group}) @binding({b2}) var<uniform> atmo_aerial_block: AtmoAerial;

fn atmo_aerial(uv: vec2f, view_depth: f32) -> vec4f {{
    let d = atmo_aerial_block.depth;
    if d.z < 0.5 || view_depth <= 0.0 {{
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }}
    let slices = d.y;
    let s = clamp(view_depth / d.x * slices, 0.0, slices);
    let v = textureSampleLevel(atmo_aerial_lut, atmo_aerial_smp, vec3f(uv, max(s - 0.5, 0.5) / slices), 0.0);
    // The first slice's haze from none at the eye.
    let w = clamp(s, 0.0, 1.0);
    return mix(vec4f(0.0, 0.0, 0.0, 1.0), v, w);
}}
"#,
        b0 = first,
        b1 = first + 1,
        b2 = first + 2,
    )
}

/// One frame's atmosphere work ([`Atmosphere::plan`]).
pub struct Planned {
    /// Draw the transmittance and multiple-scattering LUTs (the look changed).
    luts: bool,
    /// Draw the sky-view (the sun or the look changed).
    sky_view: bool,
    /// Draw the view's aerial perspective.
    aerial: bool,
}

struct GpuState {
    /// The look's generation the first two LUTs were drawn for.
    drawn: Option<u64>,
    /// The sun and generation the sky-view was drawn for.
    /// The sky-view's inputs as last drawn: the sun, the light it bakes
    /// (`AtmoBlock::light`) and the look's generation.
    sky_view: Option<([f32; 3], [f32; 3], u64)>,
}

/// The LUTs on one device, made at its first Dynamic frame
/// ([`registered`]).
pub struct Atmosphere {
    block: wgpu::Buffer,
    transmittance: (wgpu::Texture, wgpu::TextureView),
    sky_view: (wgpu::Texture, wgpu::TextureView),
    aerial: AerialLut,
    pipes: [wgpu::ComputePipeline; 4],
    /// Each pipe's group (transmittance, multiple scattering, sky-view,
    /// aerial): everything they bind is the device's own and kept, so
    /// they are made once (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
    groups: [wgpu::BindGroup; 4],
    state: Mutex<GpuState>,
}

fn lut(device: &wgpu::Device, label: &str, (w, h): (u32, u32), depth: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: depth },
        mip_level_count: 1,
        sample_count: 1,
        dimension: if depth > 1 { wgpu::TextureDimension::D3 } else { wgpu::TextureDimension::D2 },
        format: LUT_FORMAT,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

/// Whether the sky-view LUT must be drawn again: the LUTs were, or its inputs
/// changed (the sun, the light its texels bake, the look's generation). A
/// strength edit under a fixed sun changes the light alone.
pub(crate) fn sky_view_due(last: Option<([f32; 3], [f32; 3], u64)>, now: ([f32; 3], [f32; 3], u64), luts: bool) -> bool {
    luts || last != Some(now)
}

impl Atmosphere {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("atmosphere"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
        let pipe = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("atmosphere"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let block = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("atmosphere block"),
            size: std::mem::size_of::<AtmoBlock>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let aerial_block = gfx::churn::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("atmosphere aerial block"),
                contents: bytemuck::bytes_of(&AerialBlock::none()),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            },
        );
        let aerial = lut(device, "atmosphere aerial", (AERIAL_SIZE, AERIAL_SIZE), AERIAL_SIZE);
        let transmittance = lut(device, "atmosphere transmittance", TRANSMITTANCE_SIZE, 1);
        let multi = lut(device, "atmosphere multiple scattering", MULTI_SIZE, 1);
        let sky_view = lut(device, "atmosphere sky-view", SKY_VIEW_SIZE, 1);
        let pipes = ["cs_transmittance", "cs_multi", "cs_sky_view", "cs_aerial"].map(pipe);
        let groups = {
            let [trans, multi_pipe, sky, aerial_pipe] = &pipes;
            let b = || block.as_entire_binding();
            let smp = || wgpu::BindingResource::Sampler(&sampler);
            fn view(v: &wgpu::TextureView) -> wgpu::BindingResource<'_> {
                wgpu::BindingResource::TextureView(v)
            }
            [
                group(device, "atmosphere transmittance", trans, vec![(0, b()), (4, view(&transmittance.1))]),
                group(device, "atmosphere multiple scattering", multi_pipe, vec![(0, b()), (1, smp()), (2, view(&transmittance.1)), (4, view(&multi.1))]),
                group(device, "atmosphere sky-view", sky, vec![(0, b()), (1, smp()), (2, view(&transmittance.1)), (3, view(&multi.1)), (4, view(&sky_view.1))]),
                group(device, "atmosphere aerial perspective", aerial_pipe, vec![(0, b()), (1, smp()), (2, view(&transmittance.1)), (3, view(&multi.1)), (5, view(&aerial.1))]),
            ]
        };
        Self {
            block,
            transmittance,
            sky_view,
            aerial: AerialLut { view: aerial.1, sampler, block: aerial_block },
            pipes,
            groups,
            state: Mutex::new(GpuState { drawn: None, sky_view: None }),
        }
    }

    /// The aerial perspective's seam.
    pub fn aerial(&self) -> &AerialLut {
        &self.aerial
    }

    /// The sky-view LUT (192 x 108, world azimuth across, `(1 - cos
    /// zenith) / 2` down, the sky's radiance times the sun's light): the
    /// painted dome's repaint and the fog's live colour read it.
    pub fn sky_view(&self) -> &wgpu::TextureView {
        &self.sky_view.1
    }

    /// The transmittance LUT (256 x 64: `u = (mu + 1) / 2`, `v = sqrt(h /
    /// H)`, read through `unit_to_uv`): the 3D sky's `T_view`.
    pub fn transmittance_view(&self) -> &wgpu::TextureView {
        &self.transmittance.1
    }

    /// The frame's work for the 3D sky: the transmittance and multiple-scattering LUTs when the look
    /// changed, the sky-view when the sun did, no aerial perspective and
    /// no aerial block touched.
    pub fn plan_sky(&self, block: AtmoBlock) -> (Option<Planned>, Vec<(wgpu::Buffer, u64, Vec<u8>)>) {
        let writes = vec![(self.block.clone(), 0, bytemuck::bytes_of(&block).to_vec())];
        let g = generation();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let luts = state.drawn != Some(g);
        state.drawn = Some(g);
        let sun = [block.sun[0], block.sun[1], block.sun[2]];
        let light = [block.light[0], block.light[1], block.light[2]];
        let sky_view = sky_view_due(state.sky_view, (sun, light, g), luts);
        state.sky_view = Some((sun, light, g));
        note_built(|b| {
            b.sky += 1;
            b.by = "plan_sky";
        });
        (Some(Planned { luts, sky_view, aerial: false }), writes)
    }

    /// Records `planned`: the LUTs that are due, then the view's aerial
    /// perspective, each with its kept group.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, planned: &Planned) {
        let [trans, multi, sky, aerial] = &self.pipes;
        let [g_trans, g_multi, g_sky, g_aerial] = &self.groups;
        let groups = |(w, h): (u32, u32)| (w.div_ceil(8), h.div_ceil(8));
        if planned.luts {
            dispatch(encoder, "atmosphere transmittance", trans, g_trans, groups(TRANSMITTANCE_SIZE));
            dispatch(encoder, "atmosphere multiple scattering", multi, g_multi, groups(MULTI_SIZE));
        }
        if planned.sky_view {
            dispatch(encoder, "atmosphere sky-view", sky, g_sky, groups(SKY_VIEW_SIZE));
        }
        if planned.aerial {
            dispatch(encoder, "atmosphere aerial perspective", aerial, g_aerial, groups((AERIAL_SIZE, AERIAL_SIZE)));
        }
    }
}

/// `pipe`'s group 0 (the pipeline's own layout: the bindings its entry
/// reads) with `entries`.
fn group(
    device: &wgpu::Device,
    label: &str,
    pipe: &wgpu::ComputePipeline,
    entries: Vec<(u32, wgpu::BindingResource<'_>)>,
) -> wgpu::BindGroup {
    let entries: Vec<wgpu::BindGroupEntry<'_>> = entries.into_iter().map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource }).collect();
    gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor { label: Some(label), layout: &pipe.get_bind_group_layout(0), entries: &entries })
}

/// One compute pass of `pipe` over `groups` with `bind` at group 0.
fn dispatch(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    pipe: &wgpu::ComputePipeline,
    bind: &wgpu::BindGroup,
    groups: (u32, u32),
) {
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some(label), timestamp_writes: gfx::timing::pass_stamps("atmosphere").compute() });
    pass.set_pipeline(pipe);
    pass.set_bind_group(0, bind, &[]);
    pass.dispatch_workgroups(groups.0, groups.1, 1);
}

static REGISTERED: Mutex<Vec<(wgpu::Device, Arc<Atmosphere>)>> = Mutex::new(Vec::new());

/// The device's LUTs, made at the first ask.
pub fn registered(device: &wgpu::Device) -> Arc<Atmosphere> {
    let mut all = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, a)) = all.iter().find(|(d, _)| d == device) {
        return Arc::clone(a);
    }
    let a = Arc::new(Atmosphere::new(device));
    all.push((device.clone(), Arc::clone(&a)));
    a
}

/// The device's LUTs if a Dynamic frame made them.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sky_shape::{sky_scale, sky_word};

    /// The sky-view bakes the light: a strength edit under a fixed sun draws it
    /// again, and an unchanged frame does not.
    #[test]
    fn the_sky_view_is_drawn_again_when_its_light_changes() {
        let (sun, light) = ([0.0, 0.0, 1.0], [1.0, 0.9, 0.8]);
        let last = Some((sun, light, 3));
        assert!(!sky_view_due(last, (sun, light, 3), false), "nothing changed");
        assert!(sky_view_due(last, (sun, [2.0, 1.8, 1.6], 3), false), "the light under a fixed sun");
        assert!(sky_view_due(last, ([0.0, 0.6, 0.8], light, 3), false), "the sun");
        assert!(sky_view_due(last, (sun, light, 4), false), "the look");
        assert!(sky_view_due(last, (sun, light, 3), true), "the LUTs were drawn");
        assert!(sky_view_due(None, (sun, light, 3), false), "never drawn");
    }

    /// A preset's `eye: above` lifts the eye to the top of the air and
    /// moves the look's generation once; back on the ground it is the
    /// level's own altitude.
    #[test]
    fn the_eye_stands_above_the_air_when_a_preset_says_so() {
        set_eye_above(false);
        assert_eq!(eye_altitude(), model::EYE_ALTITUDE);
        let before = generation();
        set_eye_above(true);
        assert!(eye_above() && generation() > before);
        assert_eq!(eye_altitude(), model::TOP - model::BOTTOM);
        set_eye_above(false);
        assert!(!eye_above());
    }

    /// A preset's dials are one removable overlay over the map's item: put
    /// on, the look has them; removed, the look is the item's exactly, and
    /// the item set by a map load is never replaced by them.
    #[test]
    fn a_preset_overlay_is_removed_without_a_reload() {
        let item = Look { mie: 0.5, rayleigh: 1.5, ..Look::default() };
        set_look(Some(item));
        set_overlay(None);
        assert_eq!(in_force(), item);
        let g = generation();
        set_overlay(Some(Overlay { mie: Some(2.0), ..Overlay::default() }));
        assert!(generation() > g);
        assert_eq!(in_force(), Look { mie: 2.0, ..item }, "its dials over the item, the item's others kept");
        let g = generation();
        set_overlay(Some(Overlay { mie: Some(2.0), ..Overlay::default() }));
        assert_eq!(generation(), g, "the same overlay changes nothing");
        set_overlay(Some(Overlay::default()));
        assert_eq!((in_force(), overlay()), (item, None), "an overlay that sets no dial is none");
        set_overlay(Some(Overlay { rayleigh: Some(0.2), ..Overlay::default() }));
        set_overlay(None);
        assert_eq!(in_force(), item, "removed: the base look, as a load set it");
        set_look(None);
    }

    fn noon() -> [f32; 3] {
        [0.0, 0.0, 1.0]
    }

    fn at(elevation_deg: f32) -> [f32; 3] {
        let e = elevation_deg.to_radians();
        [e.cos(), 0.0, e.sin()]
    }

    #[test]
    fn the_luts_validate() {
        shaders::validate(WGSL).expect("atmosphere WGSL");
        shaders::validate(&format!("{}\n@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {{ return atmo_aerial(p.xy, p.z); }}", aerial_wgsl(0, 3)))
            .expect("the aerial reader's WGSL");
    }

    /// Earth's air: the noon sky is blue overhead, the low sun's light is
    /// red, the sun below the horizon is gone and the sky keeps its
    /// twilight.
    #[test]
    fn the_model_is_blue_at_noon_and_red_at_dusk() {
        let t = model::Tables::new(model::Air::of(&Look::default()));
        let zenith = t.radiance([0.0, 0.0, 1.0], at(45.0));
        assert!(zenith[2] > zenith[1] && zenith[1] > zenith[0], "blue overhead: {zenith:?}");
        let high = t.sun(noon());
        let low = t.sun(at(2.0));
        assert!(high.iter().all(|&v| v > 0.7), "the noon sun is nearly whole: {high:?}");
        assert!(low[0] / low[2] > 2.0 * high[0] / high[2], "the low sun reddens: {low:?}");
        assert_eq!(t.sun(at(-5.0)), [0.0; 3], "under the horizon by more than the fade");
        let twilight = t.radiance([0.0, 0.0, 1.0], at(-3.0));
        assert!(twilight.iter().all(|&v| v > 0.0) && twilight[2] < zenith[2], "twilight: {twilight:?}");
    }

    /// At the authored sun the shape keeps the fitted sky on an open floor
    /// and the fitted sun; a lower sun dims the sky and warms the sun;
    /// `sky.authored` 1 keeps the painted colours, moved in brightness.
    #[test]
    fn the_shape_is_the_fitted_sky_at_the_authored_sun() {
        let look = Look::default();
        let t = model::Tables::new(model::Air::of(&look));
        let authored = at(50.0);
        let s = sky_shape(&t, &look, authored, authored, 0.0, [0.0; 3]);
        let floor = sky_scale(Some(&s), sky_word([0.0, 0.0, 1.0], 1.0));
        assert!(floor.iter().all(|v| (v - 1.0).abs() < 1e-3), "{floor:?}");
        assert!(s.sun.iter().all(|v| (v - 1.0).abs() < 1e-5));
        let dusk = sky_shape(&t, &look, at(5.0), authored, 0.0, [0.0; 3]);
        let f = sky_scale(Some(&dusk), sky_word([0.0, 0.0, 1.0], 1.0));
        assert!(f.iter().all(|&v| v < 1.0 && v > 0.0), "a low sun dims the open sky, never to black: {f:?}");
        assert!(dusk.sun[0] > dusk.sun[2], "the low sun warms: {:?}", dusk.sun);
        let painted = sky_shape(&t, &Look { authored: 1.0, ..look }, at(5.0), authored, 0.0, [0.0; 3]);
        let p = sky_scale(Some(&painted), sky_word([0.0, 0.0, 1.0], 1.0));
        let mean = |v: [f32; 3]| (v[0] + v[1] + v[2]) / 3.0;
        assert!((p[0] - p[2]).abs() < (f[0] - f[2]).abs() + 1e-6, "the painted share keeps its colour: {p:?} {f:?}");
        assert!(mean(p) < 1.0);
        let cloudy = sky_shape(&t, &look, authored, authored, 1.0, [0.0; 3]);
        assert!((cloudy.cloud - look.cloud).abs() < 1e-6);
    }

    /// A night sky falls to the floor and no further; by day the floor
    /// changes nothing.
    #[test]
    fn the_night_keeps_its_floor() {
        let look = Look::default();
        let t = model::Tables::new(model::Air::of(&look));
        let authored = at(50.0);
        let floor = [0.02, 0.025, 0.035];
        let night = sky_shape(&t, &look, at(-30.0), authored, 0.0, floor);
        let open = sky_scale(Some(&night), sky_word([0.0, 0.0, 1.0], 1.0));
        let l = |v: [f32; 3]| 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
        assert!(open.iter().all(|&v| v > 0.0), "the night's shade reads: {open:?}");
        assert!(l(open) < 0.1, "and is dark: {open:?}");
        let day = sky_shape(&t, &look, authored, authored, 0.0, floor);
        assert_eq!(day, sky_shape(&t, &look, authored, authored, 0.0, [0.0; 3]));
    }

    /// The painted sky's tint is 1 at the authored sun, brightens with the
    /// sun's elevation at the zenith, warms the horizon towards a low sun
    /// and holds the floor at night.
    #[test]
    fn the_sky_tint_follows_the_suns_elevation() {
        let look = Look::default();
        let t = model::Tables::new(model::Air::of(&look));
        let authored = at(50.0);
        let floor = [0.02, 0.025, 0.035];
        let same = sky_tint(&t, authored, authored, 0.5, floor);
        for d in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [-0.6, 0.6, 0.5]] {
            let v = same.at(d);
            assert!(v.iter().all(|c| (c - 1.0).abs() < 1e-4), "{d:?}: {v:?}");
        }
        let mut last = 0.0f32;
        let mut e = -30.0f32;
        while e <= 50.0 {
            let z = lum(sky_tint(&t, at(e), authored, 1.0, floor).at([0.0, 0.0, 1.0]));
            assert!(z + 1e-4 >= last, "the zenith darkens as the sun climbs at {e}: {last} -> {z}");
            last = z;
            e += 2.0;
        }
        let dusk = sky_tint(&t, at(3.0), authored, 1.0, floor);
        assert!(dusk.toward[1][0] > dusk.toward[1][2], "a warm horizon at a low sun: {:?}", dusk.toward);
        let deep = sky_tint(&t, at(-30.0), authored, 1.0, floor);
        let v = deep.at([0.0, 0.0, 1.0]);
        assert!(v.iter().zip(floor).all(|(a, b)| (a - b).abs() < 1e-4), "the floor at night: {v:?}");
        assert_eq!(SkyTint::NONE.at([0.3, 0.2, 0.9]), [1.0; 3]);
        // The new terms are 1 at the authored sun too.
        for v in [same.glow, same.light, same.haze, same.toward[0], same.away[2]] {
            assert!(v.iter().all(|c| (c - 1.0).abs() < 1e-4), "{v:?}");
        }
    }

    fn azimuth(az_deg: f32, elevation_deg: f32) -> [f32; 3] {
        let (a, e) = (az_deg.to_radians(), elevation_deg.to_radians());
        [e.cos() * a.cos(), e.cos() * a.sin(), e.sin()]
    }

    /// The sun's light through the air: dimmer and redder the lower the
    /// sun, all the way to the horizon.
    #[test]
    fn the_suns_light_reddens_and_dims_to_the_horizon() {
        let t = model::Tables::new(model::Air::of(&Look::default()));
        let authored = at(50.0);
        let mut last: Option<[f32; 3]> = None;
        for e in [60.0, 30.0, 15.0, 8.0, 4.0, 2.0, 0.5] {
            let k = sun_ratio(&t, at(e), authored);
            if let Some(l) = last {
                assert!(lum(k) < lum(l), "dimmer at {e}: {l:?} -> {k:?}");
                assert!(k[0] / k[2] > l[0] / l[2], "redder at {e}: {l:?} -> {k:?}");
            }
            last = Some(k);
        }
        let low = last.unwrap();
        assert!(low[0] > low[1] && low[1] > low[2], "orange to red at the horizon: {low:?}");
        assert!(lum(low) < 0.2, "and dim: {low:?}");
        assert_eq!(sun_ratio(&t, at(-6.0), authored), [0.0; 3], "set");
    }

    /// The sky dims smoothly through twilight and is the night's under -18
    /// degrees: the lift leaves a bright ratio and the night's own alone, the
    /// dome stays whole to -2 degrees and is the night's at -12.
    #[test]
    fn the_twilight_keeps_a_blue_sky_to_minus_twelve() {
        for e in [6.0f32, -4.0, -10.0, -18.0] {
            assert_eq!(twilight_lift(0.5, e), 0.5, "a bright ratio is as it is at {e}");
        }
        // The model's zenith at -4 degrees, a hundredth of noon's.
        let r = 0.011;
        assert!((twilight_lift(r, 6.0) - 0.111).abs() < 5e-3, "{}", twilight_lift(r, 6.0));
        assert!((twilight_lift(r, -4.0) - 0.111).abs() < 5e-3, "{}", twilight_lift(r, -4.0));
        assert!(twilight_lift(r, -10.0) > 0.1);
        assert_eq!(twilight_lift(r, -18.0), r, "the night's own");
        assert_eq!(twilight_lift(r, -30.0), r);
        assert!(twilight_lift(r, -14.0) < twilight_lift(r, -10.0) && twilight_lift(r, -14.0) > r);
        assert_eq!(twilight_exponent(-18.0), 1.0);
        assert!((twilight_exponent(-10.0) - TWILIGHT_EXPONENT).abs() < 1e-6);
        // The tint's dome through the sun's descent: whole, then given up.
        let t = model::Tables::new(model::Air::of(&Look::default()));
        let authored = at(50.0);
        let dome = |e: f32| sky_tint(&t, at(e), authored, 1.0, [0.0; 3]).dome;
        assert_eq!(dome(6.0), 1.0);
        assert!(dome(-4.0) >= 0.89, "the sky is still the day's at -4: {}", dome(-4.0));
        assert!(dome(-10.0) <= dome(-4.0) && dome(-10.0) >= 0.1 - 1e-3);
        assert_eq!(dome(-18.0), 0.0);
        // The composed zenith pixel, as the shader makes it
        // (`sky_compose::dome_pixel`: the painted dome times its tint, the
        // night's gain through the air, the air's in-scatter), over two
        // painted zeniths (a blue one and Coagulation's grey-mauve one):
        // blue from -2 to -12 degrees and dimming all the way from 6.
        let tv = [0.95, 0.9, 0.8];
        let pixel = |paint: [f32; 3], e: f32| {
            let tint = sky_tint(&t, at(e), authored, 1.0, [0.0; 3]);
            let scale = lut_light(&t, authored);
            let inscatter = t.radiance([0.0, 0.0, 1.0], at(e)).map(|v| v * scale);
            crate::sky_compose::dome_pixel(paint, tint.at([0.0, 0.0, 1.0]), tv, inscatter, [0.0; 3], tint.dome, true, 0.35)
        };
        // At the default repaint (0.5) the blue hour's colour is taken whole:
        // Coagulation's mauve zenith is a clear blue from -2 to -8, and the
        // day's sky keeps the repaint's share.
        let lavender = [65.0f32, 63.0, 77.0].map(|v| v / 255.0);
        for e in [-2.0f32, -4.0, -6.0] {
            let tint = sky_tint(&t, at(e), authored, 0.5, [0.0; 3]);
            assert_eq!(tint.colour_share(), 1.0, "whole at {e}");
            let scale = lut_light(&t, authored);
            let inscatter = t.radiance([0.0, 0.0, 1.0], at(e)).map(|v| v * scale);
            let p = crate::sky_compose::dome_pixel(lavender, tint.at([0.0, 0.0, 1.0]), tv, inscatter, [0.0; 3], tint.dome, true, 0.35);
            assert!(p[2] > 1.3 * p[0] && p[2] > 1.3 * p[1], "a clear blue at {e}: {p:?}");
        }
        assert_eq!(sky_tint(&t, at(28.0), authored, 0.5, [0.0; 3]).colour_share(), 0.5);
        for paint in [[65.0, 96.0, 171.0], [65.0, 63.0, 77.0]].map(|p| p.map(|v| v / 255.0)) {
            let mut last = f32::MAX;
            for e in [6.0f32, -2.0, -3.0, -4.0, -6.0, -8.0, -10.0, -11.0, -12.0] {
                let p = pixel(paint, e);
                // The grey paint's texels are under the star cut by -8: only
                // the blue one is judged where the dome has given way.
                if e < 0.0 && (paint[2] > 0.5 || e >= -6.0) {
                    assert!(p[2] > p[0] && p[2] > p[1], "blue at {e}: {p:?} over {paint:?}");
                }
                if [6.0, -4.0, -10.0, -12.0].contains(&e) {
                    assert!(lum(p) < last, "dimmer at {e}: {} after {last}", lum(p));
                    last = lum(p);
                }
            }
        }
        // The day's tint is as it was: no hue change from 4 degrees up.
        assert_eq!(twilight_blue_share(28.0), 0.0);
        assert_eq!(twilight_blue_share(4.0), 0.0);
        assert_eq!(twilight_blue_share(-4.0), 1.0);
        assert_eq!(twilight_blue_share(-18.0), 0.0);
        let day = [0.7, 0.5, 0.4];
        assert_eq!(blue_zenith(day, 28.0), day);
        let dusk = blue_zenith([0.134, 0.0955, 0.094], -4.0);
        assert!((lum(dusk) - lum([0.134, 0.0955, 0.094])).abs() < 1e-5 && dusk[2] > dusk[0], "{dusk:?}");
    }

    /// The ozone's Chappuis band takes red and green out of the twilight's
    /// zenith: the blue hour.
    #[test]
    fn ozone_makes_the_blue_hour() {
        let air = model::Air::of(&Look::default());
        let with = model::Tables::new(air).radiance([0.0, 0.0, 1.0], at(-4.0));
        let without = model::Tables::new(model::Air { ozone: [0.0; 3], ..air }).radiance([0.0, 0.0, 1.0], at(-4.0));
        assert!(with[2] / with[0] > without[2] / without[0], "{with:?} {without:?}");
    }

    /// Just after sunset the model's sky is brightest and warmest low
    /// towards the sun, and the band falls off with height and heading;
    /// the tint's glow is its lobe round the sun.
    #[test]
    fn the_twilight_band_falls_off() {
        let t = model::Tables::new(model::Air::of(&Look::default()));
        let sun = azimuth(0.0, -2.0);
        let l = |d: [f32; 3]| lum(t.radiance(d, sun));
        let warm = |d: [f32; 3]| {
            let r = t.radiance(d, sun);
            r[0] / r[2].max(1e-9)
        };
        let band = azimuth(0.0, 2.0);
        assert!(l(band) > l(azimuth(0.0, 16.0)) && l(azimuth(0.0, 16.0)) > l([0.0, 0.0, 1.0]), "falls off with height");
        assert!(l(band) > l(azimuth(90.0, 2.0)) && l(band) > l(azimuth(180.0, 2.0)), "and with heading");
        assert!(warm(band) > warm([0.0, 0.0, 1.0]), "warm low, blue high");
        // The lobe: 1 at the sun, falling with the angle.
        assert!((glow_lobe(1.0) - 1.0).abs() < 1e-4);
        let off = |deg: f32| glow_lobe(deg.to_radians().cos());
        assert!(off(5.0) > off(10.0) && off(10.0) > off(20.0) && off(20.0) > off(90.0));
        assert!(off(10.0) > 0.3 && off(10.0) < 0.7 && off(20.0) < 0.25 && off(90.0) < 0.01, "{} {} {}", off(10.0), off(20.0), off(90.0));
        let dusk = sky_tint(&t, sun, at(50.0), 1.0, [0.0; 3]);
        let towards = dusk.at(sun);
        let glow = dusk.finish(dusk.glow);
        assert!(towards.iter().zip(glow).all(|(a, b)| (a - b).abs() < 1e-4), "the glow at the sun: {towards:?} {glow:?}");
        assert!(dusk.glow.iter().all(|&c| c <= GLOW_MAX + 1e-4));
        assert!(tint_wgsl().contains("const TINT_Z = vec3f(") && tint_wgsl().contains("const GLOW_G: f32 = 0.8"));
    }

    /// A cloud layer keeps the sun after the ground has lost it, lit from
    /// under its base by a red sun, until the sun sets for the layer too;
    /// at the authored sun its light is the item's own.
    #[test]
    fn a_cloud_base_is_underlit_only_after_the_grounds_sunset() {
        let air = model::Air::of(&Look::default());
        let authored = at(50.0);
        let ground = model::EYE_ALTITUDE;
        let base = cloud_height_km(984.0, 0.0);
        assert!((base - 3.2).abs() < 0.05, "984 world units over the eye is 3 km: {base}");
        assert!(cloud_light(&air, authored, authored, base).iter().all(|c| (c - 1.0).abs() < 1e-5));
        // Over the horizon both have the sun, from above.
        let day = cloud_light(&air, at(5.0), authored, base);
        assert!(day.iter().all(|&c| c > 0.0) && cloud_light(&air, at(5.0), authored, ground).iter().all(|&c| c > 0.0));
        // A degree under: the ground's sun has set, the base's has not, and
        // it comes from below the base, red.
        let under = cloud_light(&air, at(-1.0), authored, base);
        assert_eq!(cloud_light(&air, at(-1.0), authored, ground), [0.0; 3], "the ground's sun has set");
        assert!(under[0] > 1e-3 && under[0] > 10.0 * under[2], "the base glows red: {under:?}");
        // Three degrees under, past a 3 km layer's horizon: none.
        assert_eq!(cloud_light(&air, at(-3.0), authored, base), [0.0; 3]);
        // A layer under the eye is at the eye's height: no twilight of its own.
        assert_eq!(cloud_height_km(-500.0, 0.0), ground);
        // No step at the layer's own sunset.
        let mut last = cloud_light(&air, at(-1.5), authored, base)[0];
        let mut e = -1.5f32;
        while e > -2.5 {
            e -= 0.01;
            let v = cloud_light(&air, at(e), authored, base)[0];
            assert!((v - last).abs() < 0.02, "a step at {e}: {last} -> {v}");
            last = v;
        }
    }

    #[test]
    fn the_dials_override_the_item_in_their_ranges() {
        set_look(Some(Look { authored: 0.2, ..Look::default() }));
        assert_eq!(in_force().authored, 0.2);
        set_override("sky.authored", Some(0.9)).unwrap();
        set_override("atmo.mie", Some(99.0)).unwrap();
        assert_eq!((in_force().authored, in_force().mie), (0.9, 8.0));
        assert!(overrides().contains(&("sky.authored", 0.9)));
        assert!(set_override("sky.nothing", Some(1.0)).is_err());
        set_override("sky.authored", None).unwrap();
        set_override("atmo.mie", Some(f32::NAN)).unwrap();
        assert_eq!(in_force(), Look { authored: 0.2, ..Look::default() });
        set_look(None);
        assert_eq!(in_force(), Look::default());
        assert!(Look::default().check().is_ok());
        assert!(Look { scale: 0.0, ..Look::default() }.check().is_err());
        assert_eq!(FIELDS.len(), RANGES.len());
    }

    /// The drawn sun dims and reddens down the sky, is cut at the level
    /// horizon and is 0 off its disc and with the sun down.
    #[test]
    fn the_sun_disc_sinks_dim_and_red_and_is_cut_at_the_horizon() {
        let t = model::Tables::new(model::Air::of(&Look::default()));
        let authored = at(50.0);
        let tint = |e: f32| sky_tint(&t, at(e), authored, 1.0, [0.0; 3]);
        let core = |e: f32| sun_disc(&tint(e), at(e));
        let (noon, mid, low) = (core(50.0), core(8.0), core(1.0));
        assert!(noon.iter().all(|c| (c - DISC_PEAK).abs() < 1e-3), "authored: peak white {noon:?}");
        assert!(lum(noon) > lum(mid) && lum(mid) > lum(low), "{noon:?} {mid:?} {low:?}");
        assert!(low[0] > low[1] && low[1] > low[2], "orange to red: {low:?}");
        // Off the disc: nothing; at the rim: less than the core (limb).
        let r = disc_radius();
        let rot = |e: f32, by: f32| at(e + by.to_degrees());
        assert_eq!(sun_disc(&tint(30.0), rot(30.0, 2.0 * r)), [0.0; 3]);
        assert!(lum(sun_disc(&tint(30.0), rot(30.0, 0.85 * r))) < 0.75 * lum(core(30.0)));
        // The horizon cuts it: a sun centred on it keeps its upper half.
        let level = tint(0.0);
        assert!(lum(sun_disc(&level, rot(0.0, 0.5 * r))) > 0.0, "above the line");
        assert_eq!(sun_disc(&level, rot(0.0, -0.5 * r)), [0.0; 3], "below the line");
        // A sun that is down gives no light, so no disc.
        assert_eq!(sun_disc(&tint(-3.0), at(-3.0)), [0.0; 3]);
    }

    #[test]
    fn the_blocks_are_their_wgsl_sizes() {
        assert_eq!(std::mem::size_of::<AtmoBlock>(), 160);
        assert_eq!(std::mem::size_of::<AerialBlock>(), 16);
        assert_eq!(AerialBlock::none().depth[2], 0.0, "the seam's default is no haze");
    }

    #[test]
    fn a_noted_sun_off_the_tags_notes_a_tint_and_the_tags_own_notes_none() {
        let tag = crate::sun_live::sun_direction(0.1, 0.5);
        let dawn = crate::sun_live::sun_direction(3.5, 0.2);
        crate::sun_live::note_tag(tag);
        crate::sun_live::note_light(Some(crate::day_cycle::Light::sun(dawn)));
        note_live_tint();
        assert!(noted_tint().is_some(), "the sun moved off the tag's: the sky follows it");
        crate::sun_live::note_light(Some(crate::day_cycle::Light::sun(tag)));
        note_live_tint();
        assert!(noted_tint().is_none(), "the tag's own sun leaves the painted sky as it is");
        crate::sun_live::note_light(None);
        note_tint(None);
    }

    /// The dome is the sky's at the authored sun and gone at night; the
    /// fog's hue is the model's low sky, a unit-luminance colour.
    #[test]
    fn the_dome_gives_way_to_the_air_as_the_sun_goes_down() {
        let look = Look::default();
        let t = model::Tables::new(model::Air::of(&look));
        let authored = at(50.0);
        let floor = [0.02, 0.025, 0.035];
        let day = sky_tint(&t, authored, authored, 1.0, floor);
        assert_eq!(day.dome, 1.0, "the authored sun: the painted sky whole");
        let dusk = sky_tint(&t, at(2.0), authored, 1.0, floor);
        assert!((0.0..=1.0).contains(&dusk.dome), "dusk: {}", dusk.dome);
        assert!(sky_tint(&t, at(10.0), authored, 1.0, floor).dome > 0.0, "a sun at ten degrees still lights the sky");
        let night = sky_tint(&t, at(-30.0), authored, 1.0, floor);
        assert_eq!(night.dome, 0.0, "night: the air and the stars");
        for tint in [day, dusk, night] {
            assert!((lum(tint.hue) - 1.0).abs() < 1e-4, "a unit-luminance hue: {:?}", tint.hue);
        }
        assert!(night.hue[2] > night.hue[0], "the night's air is blue: {:?}", night.hue);
        let lo = |d: f32| sky_tint(&t, at(d), authored, 1.0, floor).dome;
        let mut last = 1.0;
        for d in (-30..=50).rev().step_by(4) {
            let w = lo(d as f32);
            assert!(w <= last + 1e-6, "the dome only gives way as the sun sinks");
            last = w;
        }
    }

    /// The fog is the map's colour times the low sky's tint by day (as
    /// before) and the model's low-sky hue, at that colour's brightness, at
    /// night: not the day's brown.
    #[test]
    fn the_fog_takes_the_models_low_sky_hue_at_night() {
        let look = Look::default();
        let t = model::Tables::new(model::Air::of(&look));
        let authored = at(50.0);
        let floor = [0.02, 0.025, 0.035];
        let brown = [0.25, 0.23, 0.19];
        let day = sky_tint(&t, authored, authored, 1.0, floor);
        let by_day = day.fog(brown);
        for c in 0..3 {
            assert!((by_day[c] - brown[c] * day.haze[c]).abs() < 1e-7, "unchanged by day");
        }
        let night = sky_tint(&t, at(-30.0), authored, 1.0, floor);
        let fog = night.fog(brown);
        let lit: [f32; 3] = std::array::from_fn(|c| brown[c] * night.haze[c]);
        assert!((lum(fog) - lum(lit)).abs() < 1e-6, "its brightness is the lit one's");
        assert!(fog[2] > fog[0], "blue-black, not brown: {fog:?}");
    }

    /// The sky-view LUT's light puts the authored sun's zenith at a middle
    /// grey.
    #[test]
    fn the_luts_light_puts_the_authored_zenith_at_a_middle_grey() {
        let t = model::Tables::new(model::Air::of(&Look::default()));
        let authored = at(50.0);
        let k = lut_light(&t, authored);
        assert!((lum(t.radiance([0.0, 0.0, 1.0], authored)) * k - 0.5).abs() < 1e-4);
        let block = AtmoBlock::for_sky(&Look::default(), authored, k);
        assert_eq!(block.sun[3], 1.0);
        assert!((block.light[0] - k).abs() < 1e-4 * k.max(1.0), "the block carries it (times pi over pi)");
    }

    /// The screen fog is the map's by day and gone at night (its colour the
    /// air's), so it cannot veil the sky and its bodies.
    #[test]
    fn painted_fog_follows_low_sky_light_through_twilight() {
        let at = |elevation: f32| {
            let (z, x) = elevation.to_radians().sin_cos();
            painted_fog_gain(&SkyTint { to_sun: [x, 0.0, z], haze: [0.04; 3], ..SkyTint::NONE })
        };
        assert_eq!(at(25.0), 1.0);
        assert_eq!(at(0.0), 1.0);
        assert!((at(-3.0) - 0.6).abs() < 1e-5);
        assert!((at(-20.0) - 0.2).abs() < 1e-5);
    }

    #[test]
    fn the_screen_fog_goes_with_the_dome() {
        let t = model::Tables::new(model::Air::of(&Look::default()));
        let authored = at(50.0);
        let floor = [0.02, 0.025, 0.035];
        let brown = [0.25, 0.23, 0.19];
        let day = sky_tint(&t, authored, authored, 1.0, floor);
        assert_eq!(day.screen_fog(brown, 0.46), (brown, 0.46));
        let night = sky_tint(&t, at(-30.0), authored, 1.0, floor);
        let (rgb, alpha) = night.screen_fog(brown, 0.46);
        assert_eq!(alpha, 0.0, "no veil at night");
        assert!(lum(rgb) < 0.05 * lum(brown) && rgb[2] > rgb[0], "and what is left is dark and blue: {rgb:?}");
    }

    /// A fog ramp at the dome's share 0 is nothing: every texel's colour and
    /// alpha are 0, so the strip draws nothing over black (the blend adds the
    /// source times 1 and keeps the target times one less its alpha); at
    /// share 1 the ramp is as the map has it.
    #[test]
    fn a_fog_ramp_at_night_draws_nothing_over_black() {
        let t = model::Tables::new(model::Air::of(&Look::default()));
        let authored = at(50.0);
        let floor = [0.02, 0.025, 0.035];
        let ramp: Vec<u8> = (0..=255u8).flat_map(|i| [i, i / 2, i / 4, i]).collect();
        let night = sky_tint(&t, at(-30.0), authored, 1.0, floor);
        assert_eq!(night.dome, 0.0);
        let mut dark = ramp.clone();
        night.screen_fog_texels(&mut dark);
        assert!(dark.iter().all(|&v| v == 0), "nothing at night");
        for px in dark.chunks_exact(4) {
            let over_black = [0.0f32; 3].map(|d| f32::from(px[0]) / 255.0 + d * (1.0 - f32::from(px[3]) / 255.0));
            assert_eq!(over_black, [0.0; 3]);
        }
        let day = sky_tint(&t, authored, authored, 1.0, floor);
        let mut same = ramp.clone();
        day.screen_fog_texels(&mut same);
        assert_eq!(same, ramp, "whole by day");
    }
}
