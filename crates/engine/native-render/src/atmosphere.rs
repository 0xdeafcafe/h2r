//! The atmosphere under Lighting Dynamic
//! (docs/engine/native-render/lighting/dynamic-live-gi.md, "Sky light"):
//! Hillaire's sky (EGSR 2020) as the change the live sun makes to the
//! map's sky, never its colour.
//!
//! | Part | Where |
//! |---|---|
//! | The map's `sky-light` item and the `sky.*`, `atmo.*`, `fog.aerial` dials | [`Look`], [`set_look`], [`set_override`], [`in_force`] |
//! | The model on the CPU: transmittance, multiple scattering, the sky's radiance | [`model`] |
//! | The sky SH, `k' / k` and the cloud dimming the solve reads | [`shape`] (`level_packs::live_bounce::SkyShape`) |
//! | The LUTs on the GPU: transmittance, multiple scattering, sky-view, aerial perspective | [`Atmosphere`], `atmosphere.wgsl` |
//! | The aerial perspective's seam for the fog and the froxels | [`AerialLut`], [`aerial_wgsl`]; the froxels through [`offer_to_volumes`] |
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
//! Nothing here runs under Retail or Evolved: [`shape`] answers `None`,
//! the LUTs are not drawn and the aerial seam reads no haze.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use level_packs::live_bounce::{SkyShape, cone_mean};

/// The map's sky light (`sky-light` item, `sky_light::SkyLight`): what
/// the atmosphere draws with before this session's dials.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// `sky.authored`: the painted sky's share against the model, 0 to 1.
    pub authored: f32,
    /// `sky.cloud`: how much the clouds' cover dims the sky light, 0 to 1.
    pub cloud: f32,
    /// `sky.repaint`: how far the painted dome follows the model, 0 to 1
    /// (read by the froxels' apply pass).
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

/// The map's item, and this session's dials over it.
struct Held {
    item: Option<Look>,
    overrides: [Option<f32>; 8],
}

static HELD: Mutex<Held> = Mutex::new(Held { item: None, overrides: [None; 8] });
/// Bumped by every change of the look in force: the model and the LUTs
/// are drawn again.
static GENERATION: AtomicU64 = AtomicU64::new(1);

fn held() -> std::sync::MutexGuard<'static, Held> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// The map's `sky-light` item (`None`: no item, [`Look::default`]).
pub fn set_look(look: Option<Look>) {
    held().item = look;
    GENERATION.fetch_add(1, Ordering::Relaxed);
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

/// The look in force: the map's item (or the defaults) with the dials set
/// this session over it.
pub fn in_force() -> Look {
    let h = held();
    let mut look = h.item.unwrap_or_default();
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
                let y = level_packs::live_bounce::sh9(d);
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
/// `cover` (0 none, 1 overcast).
pub fn sky_shape(tables: &model::Tables, look: &Look, to_sun: [f32; 3], authored: [f32; 3], cover: f32) -> SkyShape {
    let live = model::project(tables, to_sun);
    let reference = model::project(tables, authored);
    let a = look.authored.clamp(0.0, 1.0);
    // The painted share keeps its colours and follows the model's
    // brightness alone.
    let lum = level_packs::live_bounce::luminance;
    let ratio = if lum(reference.mean) > 1e-9 { lum(live.mean) / lum(reference.mean) } else { 0.0 };
    let mut sh = [[0.0f32; 3]; 9];
    for k in 0..9 {
        for c in 0..3 {
            sh[k][c] = (1.0 - a) * live.sh[k][c] + a * reference.sh[k][c] * ratio;
        }
    }
    let (sun, sun_ref) = (tables.sun(to_sun), tables.sun(authored));
    SkyShape {
        sh,
        reference: cone_mean(&reference.sh, [0.0, 0.0, 1.0], 0.0),
        cloud: (look.cloud * cover).clamp(0.0, 1.0),
        sun: std::array::from_fn(|c| if sun_ref[c] > 1e-6 { sun[c] / sun_ref[c] } else { 0.0 }),
    }
}

/// What [`shape`] keeps between frames: the tables for the look's air,
/// the last answer and what it was asked.
struct Cache {
    generation: u64,
    look: Look,
    tables: Arc<model::Tables>,
    last: Option<(([f32; 3], [f32; 3], u32), SkyShape)>,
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
        *cache = Some(Cache { generation: g, look, tables, last: None });
    }
    let c = cache.as_ref().expect("made above");
    (c.look, Arc::clone(&c.tables))
}

/// The solve's sky for the live sun towards `to_sun`, the bake's sun
/// towards `authored`, under the clouds' cover ([`crate::cloud_shadow::cover`]):
/// kept while neither moves.
pub fn shape(to_sun: [f32; 3], authored: [f32; 3]) -> SkyShape {
    let (look, tables) = tables();
    let cover = crate::cloud_shadow::cover();
    let key = (to_sun, authored, cover.to_bits());
    {
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, s)) = cache.as_ref().and_then(|c| c.last) {
            if k == key {
                return s;
            }
        }
    }
    let s = sky_shape(&tables, &look, to_sun, authored, cover);
    if let Some(c) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        c.last = Some((key, s));
    }
    s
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

    pub fn live() -> Self {
        Self { depth: [AERIAL_DEPTH, AERIAL_SIZE as f32, 1.0, 0.0] }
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
    sky_view: Option<([f32; 3], u64)>,
}

/// The LUTs on one device, made at its first Dynamic frame
/// ([`registered`]).
pub struct Atmosphere {
    block: wgpu::Buffer,
    sampler: wgpu::Sampler,
    transmittance: (wgpu::Texture, wgpu::TextureView),
    multi: (wgpu::Texture, wgpu::TextureView),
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
            multi,
            sky_view,
            aerial: AerialLut { view: aerial.1, sampler: sampler.clone(), block: aerial_block },
            sampler,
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

    /// This frame's work and its block writes for the view: `block` the
    /// frame's [`AtmoBlock`]; `None` when nothing is drawn (not Dynamic:
    /// the aerial block is written back to no haze once).
    pub fn plan(&self, block: AtmoBlock, on: bool) -> (Option<Planned>, Vec<(wgpu::Buffer, u64, Vec<u8>)>) {
        let mut writes = Vec::new();
        let aerial = if on { AerialBlock::live() } else { AerialBlock::none() };
        writes.push((self.aerial.block.clone(), 0, bytemuck::bytes_of(&aerial).to_vec()));
        if !on {
            return (None, writes);
        }
        writes.push((self.block.clone(), 0, bytemuck::bytes_of(&block).to_vec()));
        let g = generation();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let luts = state.drawn != Some(g);
        state.drawn = Some(g);
        let sun = [block.sun[0], block.sun[1], block.sun[2]];
        let sky_view = luts || state.sky_view != Some((sun, g));
        state.sky_view = Some((sun, g));
        (Some(Planned { luts, sky_view, aerial: true }), writes)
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
pub fn existing(device: &wgpu::Device) -> Option<Arc<Atmosphere>> {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(d, _)| d == device).map(|(_, a)| Arc::clone(a))
}

/// The aerial perspective's seam on `device` (slice 3's froxels and the
/// fog read it): no haze until Dynamic draws.
pub fn aerial(device: &wgpu::Device) -> AerialLut {
    registered(device).aerial().clone()
}

/// Feeds the froxel grid's aerial seam ([`crate::volumes::offer_aerial`])
/// on `device` from [`aerial`]: the view's volume (alpha the
/// transmittance), [`AERIAL_DEPTH`] its reach and `fog.aerial` its share,
/// while `on` (Dynamic's live light drew it this frame); else withdrawn.
pub fn offer_to_volumes(device: &wgpu::Device, on: bool) {
    let binding = existing(device).filter(|_| on).map(|a| crate::volumes::AerialBinding {
        view: a.aerial().view.clone(),
        reach: AERIAL_DEPTH,
        share: in_force().aerial.clamp(0.0, 1.0),
    });
    crate::volumes::offer_aerial(device, binding);
}

/// The sun's light for `lb`'s fitted `k` under the live shape: `k * k' / k`.
pub fn sun_light(k: [f32; 3], shape: &SkyShape) -> [f32; 3] {
    std::array::from_fn(|c| k[c] * shape.sun[c])
}

#[cfg(test)]
mod tests {
    use super::*;
    use level_packs::live_bounce::{sky_scale, sky_word};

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
        let s = sky_shape(&t, &look, authored, authored, 0.0);
        let floor = sky_scale(Some(&s), sky_word([0.0, 0.0, 1.0], 1.0));
        assert!(floor.iter().all(|v| (v - 1.0).abs() < 1e-3), "{floor:?}");
        assert!(s.sun.iter().all(|v| (v - 1.0).abs() < 1e-5));
        let dusk = sky_shape(&t, &look, at(5.0), authored, 0.0);
        let f = sky_scale(Some(&dusk), sky_word([0.0, 0.0, 1.0], 1.0));
        assert!(f.iter().all(|&v| v < 1.0 && v > 0.0), "a low sun dims the open sky, never to black: {f:?}");
        assert!(dusk.sun[0] > dusk.sun[2], "the low sun warms: {:?}", dusk.sun);
        let painted = sky_shape(&t, &Look { authored: 1.0, ..look }, at(5.0), authored, 0.0);
        let p = sky_scale(Some(&painted), sky_word([0.0, 0.0, 1.0], 1.0));
        let mean = |v: [f32; 3]| (v[0] + v[1] + v[2]) / 3.0;
        assert!((p[0] - p[2]).abs() < (f[0] - f[2]).abs() + 1e-6, "the painted share keeps its colour: {p:?} {f:?}");
        assert!(mean(p) < 1.0);
        let cloudy = sky_shape(&t, &look, authored, authored, 1.0);
        assert!((cloudy.cloud - look.cloud).abs() < 1e-6);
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

    #[test]
    fn the_blocks_are_their_wgsl_sizes() {
        assert_eq!(std::mem::size_of::<AtmoBlock>(), 160);
        assert_eq!(std::mem::size_of::<AerialBlock>(), 16);
        assert_eq!(AerialBlock::none().depth[2], 0.0, "the seam's default is no haze");
    }
}
