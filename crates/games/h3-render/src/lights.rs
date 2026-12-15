//! Dynamic lights and the live sun on Halo 3 surfaces
//! (docs/games/h3/dynamic-lighting.md). The level's and the objects'
//! Halo 3 passes take part in the light gather the Halo 2 content gets:
//!
//! | Lighting row | What a Halo 3 surface adds |
//! |---|---|
//! | every value | the view's local lights (the flashlight, muzzle flashes, light objects), shaded as Halo 3's `dynamic_light` entry point shades them ([`Light`]) |
//! | Dynamic | each light's live shadow (`local_shadows`), and the sun's dominant light cast live by the cascades (`sun_world`) |
//!
//! The lights are the game's own (`frame_scene::Light`, Halo 2 `ligh`
//! records): [`of_scene`] takes each one's position, posed volume and
//! colour, and fits them to the constants `dynamic_light` reads
//! (`simple_lights`, `c18`..`c21`). The surface's response is retail
//! Halo 3's (the rmsh `dynamic_light` pixel shader, read from Guardian's
//! microcode): `albedo * colour * A * (n . l) * diffuse_coefficient`.
//!
//! The sun: a Halo 3 lightmap texel folds its lights into SH and keeps its
//! dominant light apart (`xps_lightmap_halo3`: a clamped cosine of the
//! dominant direction times its intensity). Where that light points at the
//! sun the level's sky names ([`sky_sun`]), it is the sun, and under
//! Dynamic we remove that share ([`SUN_SHARE`]) before adding the
//! unoccluded sky light shaded by both live shadow maps.
//!
//! The view group (`standard.wgsl`'s group 0) holds the resources at
//! [`BINDINGS`]: the light list ([`H3_LIGHTS`]), the sun's block, cascades
//! and comparison sampler (`sun_world::SunShared`) and the local lights'
//! lookup (`local_shadows::Published`). A view with no published lights,
//! or a device with no cascades yet, binds [`Fallback`]'s empty ones.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use bytemuck::{Pod, Zeroable};
use level_packs::lightmap_bundle::{Bundle, f16_unpack};
use frame_scene::LightVolume;

use native_render::cone_shadows::{Cone, FRUSTUM};
use native_render::local_shadows::Published;
use native_render::sun_world::{SunBlock, SunShared};

/// The lights a view's Halo 3 surfaces take, nearest first; the rest are
/// left out, named once.
pub const MAX_LIGHTS: usize = 64;

/// The lights the water takes per frame, nearest its surfaces first (**S**:
/// retail's `simple_light_count_int` bounds a shader's simple lights; the
/// value is the engine's). The water shades every pixel of a large
/// surface, so its loop is held far under [`MAX_LIGHTS`].
pub const WATER_MAX_LIGHTS: usize = 8;

/// The group 0 bindings: the light list, the sun's block, cascades and
/// comparison sampler, the local lights' records, faces, depth array and
/// comparison sampler.
pub const BINDINGS: [u32; 8] = [4, 5, 6, 7, 8, 9, 10, 11];

/// The light list's header bytes: `(count, live, 0, 0)` and the day's
/// three words ([`crate::day::Day::words`]) and the sky's direct irradiance.
const HEAD_BYTES: u64 = 80;
/// The light list buffer's bytes: the header and [`MAX_LIGHTS`] records.
pub const H3_LIGHTS: u64 = HEAD_BYTES + (MAX_LIGHTS * std::mem::size_of::<GpuLight>()) as u64;

/// A sphere light's distance falloff `k` (**Design**): with Halo 3's
/// `a / (d^2 + b) + c` at `b = k R^2`, `c = -k`, `a = (1 + k) k R^2`, the
/// light is 1 at its centre and 0 at its radius `R`; at `k = 1` it is
/// `(R^2 - d^2) / (R^2 + d^2)`.
pub const SPHERE_FALLOFF: f32 = 1.0;

/// A frustum light's cone exponent, `c20.w` (**Design**): its angular term
/// falls linearly in the cosine from 1 on the axis to 0 at the cone's edge.
pub const CONE_EXPONENT: f32 = 1.0;

/// The cosines between a texel's dominant direction and the sun's over
/// which its dominant light becomes the sun's (`smoothstep`, **Design**):
/// below the first it is another light and keeps its baked shade.
pub const SUN_SHARE: [f32; 2] = [0.80, 0.95];

/// The light list, one light's maths, the day's turn and the unshadowed
/// loop (`lights_core.wgsl`): what needs no sun or shadow maps. The water
/// reads it with the list at a binding of its own (`h3::water`).
pub const LIGHTS_CORE_WGSL: &str = include_str!("lights_core.wgsl");

/// Shared by opaque surfaces and water, without local shadow resources.
pub const SUN_WGSL: &str = concat!(include_str!("sun_response.wgsl"), "\n", include_str!("sun_sample.wgsl"));

/// The full family also takes the local shadow lookups.
pub const LIGHTS_WGSL: &str = concat!(
    include_str!("lights_core.wgsl"), "\n", include_str!("sun_response.wgsl"), "\n",
    include_str!("sun_sample.wgsl"), "\n", include_str!("lights.wgsl")
);

/// One light as the Halo 3 surfaces take it: the `simple_lights` constants
/// of retail's `dynamic_light` (`c18` position and distance offset, `c19`
/// forward and cone add, `c20` colour and cone exponent, `c21` the
/// distance scale, cone scale, distance bias and cone bias).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// The light datum, which the local shadow records are keyed by.
    pub handle: u32,
    pub position: [f32; 3],
    /// Unit vector from the apex towards the far plane.
    pub forward: [f32; 3],
    /// Linear colour; the light's passes' colour A with its scale undone.
    pub colour: [f32; 3],
    pub falloff: Falloff,
    /// A gelled first-person cone. Keep the offered falloff at its
    /// authored width so a Retail capture can use the same light list.
    pub first_person_spot: bool,
}

/// The falloff constants of [`Light`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Falloff {
    /// `c18.w`: added to the squared distance.
    pub offset: f32,
    /// `c21.x`, `c21.z`: the distance term is `max(scale / (d^2 + offset) + bias, 0)`.
    pub scale: f32,
    pub bias: f32,
    /// `c21.y`, `c21.w`, `c20.w`, `c19.w`: the cone term is
    /// `max(cos * cone_scale + cone_bias, 0)^cone_exponent + cone_add`.
    pub cone_scale: f32,
    pub cone_bias: f32,
    pub cone_exponent: f32,
    pub cone_add: f32,
}

impl Falloff {
    /// A sphere of `radius` ([`SPHERE_FALLOFF`]); no cone.
    pub fn sphere(radius: f32) -> Self {
        let k = SPHERE_FALLOFF;
        let r2 = radius * radius;
        Self { offset: k * r2, scale: (1.0 + k) * k * r2, bias: -k, cone_scale: 0.0, cone_bias: 1.0, cone_exponent: 1.0, cone_add: 0.0 }
    }

    /// A cone reaching `radius` whose edge is at cosine `edge` from its
    /// axis ([`CONE_EXPONENT`]).
    pub fn cone(radius: f32, edge: f32) -> Self {
        let span = (1.0 - edge).max(1e-4);
        Self { cone_scale: 1.0 / span, cone_bias: -edge / span, cone_exponent: CONE_EXPONENT, ..Self::sphere(radius) }
    }

    /// The squared distance past which [`Self::attenuation`] is 0 whatever
    /// the cone: where `scale / (d2 + offset) + bias` reaches 0. `None`
    /// when it never does (a non-negative bias, or a non-positive scale).
    pub fn reach_squared(&self) -> Option<f32> {
        if !(self.bias < 0.0 && self.scale > 0.0) {
            return None;
        }
        let r2 = self.scale / -self.bias - self.offset;
        r2.is_finite().then_some(r2.max(0.0))
    }

    /// `A`, the light's strength at squared distance `d2` and cosine `cos`
    /// off its axis, as `dynamic_light` computes it (slots 20 to 46).
    pub fn attenuation(&self, d2: f32, cos: f32) -> f32 {
        let distance = (self.scale / (d2 + self.offset) + self.bias).max(0.0);
        let c = (cos * self.cone_scale + self.cone_bias).max(0.0);
        let cone = if c > 0.0 { c.powf(self.cone_exponent) } else { 0.0 } + self.cone_add;
        distance * cone
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Light {
    /// The light's diffuse irradiance on a surface at `point` with unit
    /// normal `n`, before the albedo and the diffuse coefficient: the CPU
    /// copy of `h3_light` (`lights_core.wgsl`). Each light is clamped at zero
    /// on its own, as retail's per-light pass ends `max(r0, 0)`.
    pub fn diffuse(&self, point: [f32; 3], n: [f32; 3]) -> [f32; 3] {
        let to = sub(self.position, point);
        let d2 = dot(to, to);
        if d2 <= 1e-12 {
            return [0.0; 3];
        }
        let l = to.map(|v| v / d2.sqrt());
        // The cone measures from the apex to the surface. Lambert uses the reverse.
        let a = self.falloff.attenuation(d2, -dot(l, self.forward)) * dot(n, l);
        self.colour.map(|c| (c * a).max(0.0))
    }

    fn gpu(&self, slot: Option<u32>) -> GpuLight {
        let f = &self.falloff;
        let [x, y, z] = self.position;
        let [fx, fy, fz] = self.forward;
        let [r, g, b] = self.colour;
        GpuLight {
            position: [x, y, z, f.offset],
            forward: [fx, fy, fz, f.cone_add],
            colour: [r, g, b, f.cone_exponent],
            falloff: [f.scale, f.cone_scale, f.bias, f.cone_bias],
            shadow: [slot.map_or(0.0, |s| s as f32 + 1.0), 0.0, 0.0, 0.0],
        }
    }
}

/// [`Light`] as `lights.wgsl`'s `H3Light`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuLight {
    pub position: [f32; 4],
    pub forward: [f32; 4],
    pub colour: [f32; 4],
    pub falloff: [f32; 4],
    /// x: the light's local shadow record plus one (0: none).
    pub shadow: [f32; 4],
}

/// The colour the light's passes would light with: colour A as the frame
/// holds it (weight-scaled, then halved over 1 or quartered over 2 and
/// clamped, `0x000497a0`), times 2 to the scale mode back.
fn colour_of(c: &frame_scene::LightConstants) -> [f32; 3] {
    let undo = match c.mode {
        1 => 2.0,
        2 => 4.0,
        _ => 1.0,
    };
    c.colour_a.map(|w| f32::from_bits(w) * undo)
}

/// Why a scene light does not light Halo 3 surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No candidate record, or its constants did not read.
    NoConstants,
    /// No volume, a projected shape other than the frustum, or one that is
    /// not finite.
    Shape,
    /// Black: it adds nothing.
    Dark,
}

/// `light` as Halo 3's surfaces take it: a sphere's centre and radius, a
/// frustum's apex, axis, reach to its far corner and the cone through its
/// wider half extent; the colour of its unshadowed passes (a host light's,
/// which has no passes of the game's: its colour times its intensity).
pub fn of_scene(light: &frame_scene::Light) -> Result<Light, Refusal> {
    let c = light.candidate.as_ref().ok_or(Refusal::NoConstants)?;
    let colour = match (&c.constants, light.host) {
        (Some(constants), _) => colour_of(&constants.unshadowed),
        (None, Some(_)) => c.colour_a.map(|v| v * c.intensity),
        (None, None) => return Err(Refusal::NoConstants),
    };
    if !colour.iter().all(|v| v.is_finite()) {
        return Err(Refusal::NoConstants);
    }
    if colour.iter().all(|&v| v <= 0.0) {
        return Err(Refusal::Dark);
    }
    let colour = colour.map(|v| v.max(0.0));
    let finite = |v: &[f32]| v.iter().all(|x| x.is_finite());
    let (position, forward, falloff) = match c.volume.as_ref().ok_or(Refusal::Shape)? {
        &LightVolume::Sphere { origin, radius } => {
            if !(radius.is_finite() && radius > 0.0 && finite(&origin)) {
                return Err(Refusal::Shape);
            }
            let f = c.forward;
            let len = dot(f, f).sqrt();
            let forward = if len.is_finite() && len > 0.0 { f.map(|v| v / len) } else { [0.0, 0.0, 1.0] };
            (origin, forward, Falloff::sphere(radius))
        }
        LightVolume::Projected { kind, .. } if *kind == FRUSTUM => {
            let cone = Cone::of(light).map_err(|_| Refusal::Shape)?;
            let wide = cone.slopes[0].max(cone.slopes[1]);
            let corner = (1.0 + cone.slopes[0] * cone.slopes[0] + cone.slopes[1] * cone.slopes[1]).sqrt();
            let edge = 1.0 / (1.0 + wide * wide).sqrt();
            (cone.apex, cone.axis, Falloff::cone(cone.far * corner, edge))
        }
        LightVolume::Projected { .. } => return Err(Refusal::Shape),
    };
    let first_person_spot = falloff.cone_scale > 0.0 && c.constants.as_ref().is_some_and(|variants| {
        let u = &variants.unshadowed;
        engine::light_passes::takes_spot(u.flags, u.definition_flags as u8, u.gel.is_some())
    });
    Ok(Light { handle: light.handle, position, forward, colour, falloff, first_person_spot })
}

/// The squared distance from `p` to `b` (0 inside).
fn distance_squared_to(b: &native_render::world::Aabb, p: [f32; 3]) -> f32 {
    (0..3)
        .map(|a| {
            let d = (b.min[a] - p[a]).max(p[a] - b.max[a]).max(0.0);
            d * d
        })
        .sum()
}

/// The lights the water takes this frame: of `lights`, those that reach
/// at least one of `bounds` (the drawn surfaces' boxes: a light whose
/// falloff ends before the nearest box adds nothing there, so it is left
/// out), the [`WATER_MAX_LIGHTS`] nearest a box first. Taken once a frame
/// for the whole water, not per surface or pixel. Nothing when `bounds`
/// is empty.
pub fn for_water(lights: &[Light], bounds: &[native_render::world::Aabb]) -> Vec<Light> {
    let mut near: Vec<(f32, &Light)> = lights
        .iter()
        .filter_map(|l| {
            let d2 = bounds.iter().map(|b| distance_squared_to(b, l.position)).fold(f32::INFINITY, f32::min);
            let reaches = d2.is_finite() && l.falloff.reach_squared().is_none_or(|r2| d2 < r2);
            reaches.then_some((d2, l))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.handle.cmp(&b.1.handle)));
    near.truncate(WATER_MAX_LIGHTS);
    near.into_iter().map(|(_, l)| *l).collect()
}

/// The light list's bytes: the header (`count`, `live`: 1 when the
/// cascades and the local shadows are this view's, then `day`'s words,
/// [`crate::day::Day::words`]) and the records, the lights nearest `eye`
/// first, each with its local shadow record when `slots` places it.
pub fn bytes(lights: &[Light], eye: [f32; 3], slots: Option<&HashMap<u32, u32>>, live: bool, day: Option<crate::day::Day>, sun: Option<[f32; 3]>) -> Vec<u8> {
    let mut order: Vec<&Light> = lights.iter().collect();
    let reach = |l: &Light| {
        let d = sub(l.position, eye);
        dot(d, d)
    };
    order.sort_by(|a, b| reach(a).total_cmp(&reach(b)).then(a.handle.cmp(&b.handle)));
    if order.len() > MAX_LIGHTS {
        logging::warn_once!(target: "native_render", "halo 3 surfaces take the {MAX_LIGHTS} nearest of a view's lights; the rest do not light them");
        order.truncate(MAX_LIGHTS);
    }
    let head = [order.len() as u32, u32::from(live), 0, 0];
    let mut out = Vec::with_capacity(H3_LIGHTS as usize);
    out.extend_from_slice(bytemuck::bytes_of(&head));
    out.extend_from_slice(bytemuck::cast_slice(&crate::day::Day::words(day)));
    let direct = sun.map_or([0.0; 4], |[r, g, b]| [r, g, b, 1.0]);
    out.extend_from_slice(bytemuck::bytes_of(&direct));
    let focus = if live && native_render::glow_lights::spot_enabled() { native_render::glow_lights::spot_focus() } else { 1.0 };
    for l in order {
        let slot = if live { slots.and_then(|s| s.get(&l.handle).copied()) } else { None };
        let mut gpu = l.gpu(slot);
        if l.first_person_spot {
            // The cone term falls with 1 - cos(angle), quadratic near
            // its axis. Shape its core without cutting off the spill.
            gpu.colour[3] *= focus * focus;
        }
        out.extend_from_slice(bytemuck::bytes_of(&gpu));
    }
    out
}

/// Keep each view's offers with the BSP that gathered them. A retiring
/// gather may finish after the next level installs its own lights.
#[derive(Default)]
pub(crate) struct Offers(Mutex<Vec<(u8, Arc<Vec<Light>>)>>);

/// The game view being drawn.
static VIEW: AtomicU8 = AtomicU8::new(0);

/// Replace this view's lights on the level held when the gather began.
pub fn offer(level: &crate::objects::Level, view: u8, lights: Vec<Light>) {
    let mut all = level.lights.0.lock().unwrap_or_else(|e| e.into_inner());
    let lights = Arc::new(lights);
    match all.iter_mut().find(|(v, _)| *v == view) {
        Some((_, l)) => *l = lights,
        None => all.push((view, lights)),
    }
}

/// Notes the game view whose world stage records next: its stages read its
/// lights ([`current`]).
pub fn set_view(view: u8) {
    VIEW.store(view, Ordering::Relaxed);
}

/// The current level's lights for the view being drawn ([`set_view`]).
pub fn current() -> Arc<Vec<Light>> {
    for_level(crate::objects::level().as_deref())
}

/// Object draws take their lights from the same level as their materials.
pub(crate) fn for_level(level: Option<&crate::objects::Level>) -> Arc<Vec<Light>> {
    for_view(level, VIEW.load(Ordering::Relaxed))
}

pub(crate) fn for_view(level: Option<&crate::objects::Level>, view: u8) -> Arc<Vec<Light>> {
    let Some(level) = level else { return Arc::default() };
    let all = level.lights.0.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(v, _)| *v == view).map(|(_, l)| Arc::clone(l)).unwrap_or_default()
}

/// The unit vector towards a Halo 3 level's sun: the one its sky names,
/// which the converter stores in the bundle (`Manifest::sky_sun`, the sky
/// render model's last `sky_lights` element, default.xex's real sun).
/// `None` when the bundle names no sky sun; the level then has no live sun.
pub fn sky_sun(bundle: &Bundle) -> Option<[f32; 3]> {
    let [x, y, z] = bundle.manifest.sky_sun?.direction;
    let len = (x * x + y * y + z * z).sqrt();
    (len.is_finite() && len > 1e-4).then(|| [x / len, y / len, z / len])
}

/// A check, never the renderer's sun: the direction a Halo 3 bundle's
/// brightest dominant lights share ([`fit_sun_texels`] of every lit texel
/// of its pages' first mips), which the disc tests hold against the sky's
/// sun ([`sky_sun`]). `None` when the texels name no such sun.
pub fn fit_sun(bundle: &Bundle) -> Option<[f32; 3]> {
    let texels = bundle.sh_pages.iter().filter_map(|p| p.mips.first()).flat_map(|l| {
        (0..l.sh[0].len()).map(move |i| std::array::from_fn::<[f32; 4], 4, _>(|k| l.sh[k][i].map(f16_unpack)))
    });
    fit_sun_texels(texels)
}

/// The share of the dominant lights, by luminance, that the fit takes as
/// the sun's candidates: the brightest tenth.
const FIT_TOP: f32 = 0.10;
/// The cosine within which a candidate counts towards the fitted direction.
const FIT_CONE: f32 = 0.95;
/// The share of the candidates' luminance the fitted direction must gather:
/// below it the bright dominant lights point many ways (lamps, no sun).
const FIT_GATHER: f32 = 0.5;

/// [`fit_sun`] over texels (`L00`, `L1-1`, `L10`, `L11` in `rgb`, the
/// dominant intensity in `w` of the first three): of the lit texels, the
/// brightest dominant lights ([`FIT_TOP`]); their luminance-weighted mean
/// direction, then the mean again over those within [`FIT_CONE`] of it.
/// The sun is that direction when it gathers [`FIT_GATHER`] of their
/// luminance and stands above the horizon.
pub fn fit_sun_texels(texels: impl IntoIterator<Item = [[f32; 4]; 4]>) -> Option<[f32; 3]> {
    use level_packs::lightmap_bundle::irradiance::{LUMINANCE, dominant_direction};
    let lum = |c: [f32; 3]| dot(c, LUMINANCE);
    let mut lit: Vec<([f32; 3], f32)> = texels
        .into_iter()
        .filter_map(|t| {
            let sh: [[f32; 3]; 4] = t.map(|k| [k[0], k[1], k[2]]);
            let w = lum([t[0][3], t[1][3], t[2][3]]);
            let d = dominant_direction(&sh)?;
            (w.is_finite() && w > 0.0).then_some((d, w))
        })
        .collect();
    if lit.is_empty() {
        return None;
    }
    lit.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top = &lit[..((lit.len() as f32 * FIT_TOP).ceil() as usize).clamp(1, lit.len())];
    let mean = |within: Option<[f32; 3]>| {
        let mut s = [0.0f64; 3];
        let mut w_sum = 0.0f64;
        for (d, w) in top {
            if within.is_some_and(|c| dot(*d, c) < FIT_CONE) {
                continue;
            }
            for i in 0..3 {
                s[i] += f64::from(d[i] * w);
            }
            w_sum += f64::from(*w);
        }
        let len = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
        (len > 0.0).then(|| (s.map(|v| (v / len) as f32), w_sum))
    };
    let (first, _) = mean(None)?;
    let (sun, gathered) = mean(Some(first))?;
    let total: f64 = top.iter().map(|(_, w)| f64::from(*w)).sum();
    (gathered >= f64::from(FIT_GATHER) * total && sun[2] > 0.0).then_some(sun)
}

/// How much of a texel's dominant light is the sun's: `smoothstep` of the
/// cosine between its direction `d` and `to_sun` over [`SUN_SHARE`]
/// (`h3_sun_share`).
pub fn sun_share(d: [f32; 3], to_sun: [f32; 3]) -> f32 {
    let [lo, hi] = SUN_SHARE;
    let t = ((dot(d, to_sun) - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The direct contribution to remove before applying the live sun.
/// A probe uses the SH projection of a ray instead of a clamped cosine.
pub fn stored_sun(texel: &[[f32; 4]; 4], n: [f32; 3], to_sun: [f32; 3], probe: bool) -> [f32; 3] {
    bounded_stored_sun(texel, n, to_sun, probe, [f32::INFINITY; 3])
}

/// A direction match can also include a bright local light. Bound the
/// extracted ray by the sky's unoccluded irradiance before applying either
/// angular response. `direct` excludes scale, time of day and visibility.
pub fn bounded_stored_sun(
    texel: &[[f32; 4]; 4], n: [f32; 3], to_sun: [f32; 3], probe: bool, direct: [f32; 3],
) -> [f32; 3] {
    use level_packs::lightmap_bundle::irradiance::{HALO3_DOMINANT, dominant_direction};
    let sh: [[f32; 3]; 4] = texel.map(|k| [k[0], k[1], k[2]]);
    let Some(d) = dominant_direction(&sh) else { return [0.0; 3] };
    let c = dot(n, d);
    let response = if probe {
        0.886227 * 0.2820948 + 1.023328 * 0.4886025 * c + 0.3125 * (0.5 * (3.0 * c * c - 1.0))
    } else {
        std::f32::consts::PI * HALO3_DOMINANT * c.max(0.0)
    };
    let share = sun_share(d, to_sun);
    let factor = std::f32::consts::PI * HALO3_DOMINANT;
    std::array::from_fn(|i| (texel[i][3] * share).min(direct[i].max(0.0) / factor) * response)
}

/// The group 0 layout entries at [`BINDINGS`].
pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 8] {
    let fragment = wgpu::ShaderStages::FRAGMENT;
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: fragment, ty, count: None };
    let storage = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None };
    let depth = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Depth,
        view_dimension: wgpu::TextureViewDimension::D2Array,
        multisampled: false,
    };
    let compare = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison);
    let [lights, block, map, cmp, local_lights, faces, local_map, local_cmp] = BINDINGS;
    // The list's header carries the day, which the vertex stage's
    // atmosphere reads (`h3_scatter`).
    let mut list = entry(lights, storage);
    list.visibility = wgpu::ShaderStages::VERTEX_FRAGMENT;
    [
        list,
        entry(block, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
        entry(map, depth),
        entry(cmp, compare),
        entry(local_lights, storage),
        entry(faces, storage),
        entry(local_map, depth),
        entry(local_cmp, compare),
    ]
}

pub(crate) fn shadow_wgsl([block, map, cmp]: [u32; 3]) -> String {
    shaders::psh::SUN_WGSL
        .replace("@group(1) @binding(9)", &format!("@group(0) @binding({block})"))
        .replace("@group(1) @binding(10)", &format!("@group(0) @binding({map})"))
        .replace("@group(1) @binding(11)", &format!("@group(0) @binding({cmp})"))
}

/// The WGSL the family's body reads the lights through: the sun's lookup
/// (`shaders::psh::SUN_WGSL`) and the local lights' (`LOCAL_SHADOW_WGSL`)
/// with their resources at [`BINDINGS`], then [`LIGHTS_WGSL`].
pub fn wgsl() -> String {
    let [_, block, map, cmp, local_lights, faces, local_map, local_cmp] = BINDINGS;
    let sun = shadow_wgsl([block, map, cmp]);
    let local = shaders::psh::local_shadow_wgsl_at(0, [local_lights, faces, local_map, local_cmp]);
    format!("{sun}\n{local}\n{LIGHTS_WGSL}")
}

/// What the group binds when no view has published its own: an empty sun
/// block (its `off.w` 0, so nothing is live), one-layer depth arrays, and
/// one empty record of each kind.
pub struct Fallback {
    block: wgpu::Buffer,
    map: wgpu::TextureView,
    compare: wgpu::Sampler,
    local_lights: wgpu::Buffer,
    faces: wgpu::Buffer,
}

impl Fallback {
    pub fn new(device: &wgpu::Device) -> Self {
        let buffer = |label, size: u64, usage| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        let map = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("h3 lights empty depth"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: native_render::sun_world::FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        Self {
            block: buffer("h3 lights empty sun", std::mem::size_of::<SunBlock>() as u64, wgpu::BufferUsages::UNIFORM),
            map,
            compare: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("h3 lights empty compare"),
                compare: Some(wgpu::CompareFunction::LessEqual),
                ..Default::default()
            }),
            local_lights: buffer("h3 lights empty local", 32, wgpu::BufferUsages::STORAGE),
            faces: buffer("h3 lights empty faces", 80, wgpu::BufferUsages::STORAGE),
        }
    }
}

/// The resources the group binds beside its light list: the device's sun
/// ([`native_render::sun_world::registered`]) and the latest published local
/// lights, else [`Fallback`]'s. Equal when the same objects are bound.
#[derive(Clone, PartialEq)]
pub struct Bound {
    block: wgpu::Buffer,
    map: wgpu::TextureView,
    compare: wgpu::Sampler,
    local_lights: wgpu::Buffer,
    faces: wgpu::Buffer,
    local_map: wgpu::TextureView,
    local_compare: wgpu::Sampler,
}

impl Bound {
    /// What `device` has now.
    pub fn now(device: &wgpu::Device, fallback: &Fallback) -> Self {
        Self::of(native_render::sun_world::registered(device).as_ref(), native_render::local_shadows::published(device).as_ref(), fallback)
    }

    pub fn of(sun: Option<&SunShared>, local: Option<&Published>, f: &Fallback) -> Self {
        Self {
            block: sun.map_or_else(|| f.block.clone(), |s| s.block.clone()),
            map: sun.map_or_else(|| f.map.clone(), |s| s.map.clone()),
            compare: sun.map_or_else(|| f.compare.clone(), |s| s.compare.clone()),
            local_lights: local.map_or_else(|| f.local_lights.clone(), |p| p.lights.clone()),
            faces: local.map_or_else(|| f.faces.clone(), |p| p.faces.clone()),
            local_map: local.map_or_else(|| f.map.clone(), |p| p.map.clone()),
            local_compare: local.map_or_else(|| f.compare.clone(), |p| p.compare.clone()),
        }
    }

    /// The group entries at [`BINDINGS`], `lights` the light list.
    pub fn entries<'a>(&'a self, lights: &'a wgpu::Buffer) -> [wgpu::BindGroupEntry<'a>; 8] {
        use wgpu::BindingResource as R;
        let [l, block, map, cmp, local_lights, faces, local_map, local_cmp] = BINDINGS;
        let e = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        [
            e(l, lights.as_entire_binding()),
            e(block, self.block.as_entire_binding()),
            e(map, R::TextureView(&self.map)),
            e(cmp, R::Sampler(&self.compare)),
            e(local_lights, self.local_lights.as_entire_binding()),
            e(faces, self.faces.as_entire_binding()),
            e(local_map, R::TextureView(&self.local_map)),
            e(local_cmp, R::Sampler(&self.local_compare)),
        ]
    }
}

/// A light list buffer of [`H3_LIGHTS`] bytes.
pub fn list_buffer(device: &wgpu::Device, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: H3_LIGHTS,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[cfg(test)]
#[path = "lights_tests.rs"]
mod tests;
