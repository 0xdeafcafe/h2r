//! The water shader's maths on the CPU: what `water.wgsl` computes, term
//! by term, for the tests (docs/engine/native-render/water.md, "The
//! shader"; the decode in docs/games/h3/notes/2026-12-06-water-shader-evidence.md).

/// Retail's Fresnel exponent (`static_per_pixel`: `(1 - N.V)^2.5`).
pub const RETAIL_FRESNEL_POWER: f32 = 2.5;

// The wave displacement is the simulation's (`sim_core::water`, docs/engine/
// native-render/water.md, "Waves as simulation state"): the shader's vertex
// stage and the sim's water height share this one source.
pub use sim_core::water::{Wave, displace, displacement_texel, signed};

/// The level of detail a vertex's slope is divided by: its distance over
/// `wave_visual_damping_distance`, at least 1.
pub fn lod(distance: f32, damping: f32) -> f32 {
    (distance / damping.max(1e-6)).max(1.0)
}

/// Paired signed XY normals. Only the base supplies Z for the combined
/// slope. Each map independently limits its XY length to one.
pub fn paired_slope(base: [f32; 2], detail: [f32; 2]) -> [f32; 2] {
    let squared = |v: [f32; 2]| v[0] * v[0] + v[1] * v[1];
    let limited = |v: [f32; 2]| v.map(|x| x / squared(v).max(1.0).sqrt());
    let z = (1.0 - squared(base).min(1.0)).sqrt().max(0.01);
    let (a, b) = (limited(base), limited(detail));
    [(a[0] + b[0]) / z, (a[1] + b[1]) / z]
}

/// The tangent-space normal of slopes `s` (x, y) at `lod`:
/// `normalize(s / lod, 1)`.
pub fn slope_normal(s: [f32; 2], lod: f32) -> [f32; 3] {
    let l = lod.max(1.0);
    let v = [s[0] / l, s[1] / l, 1.0];
    let n = (v[0] * v[0] + v[1] * v[1] + 1.0).sqrt();
    v.map(|c| c / n)
}

/// Schlick's form at exponent `power`: `f0 + (1 - f0)(1 - cos)^power`.
pub fn fresnel(f0: f32, power: f32, cos: f32) -> f32 {
    f0 + (1.0 - f0) * (1.0 - cos.clamp(0.0, 1.0)).powf(power)
}

/// Weight of the nearest lake in a river's reflection. The shader receives
/// the same two heights and count in the lake row of the reflection block.
pub fn river_mirror_weight(z: f32, planes: &[f32]) -> f32 {
    let Some(&first) = planes.first() else { return 0.0 };
    let a = (z - first).abs();
    let b = planes.get(1).map_or(super::MIRROR_REACH, |second| (z - second).abs());
    let reach = super::MIRROR_REACH.min(a.max(b)).max(1e-6);
    let t = (a.min(b) / reach).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Confidence after refining a scene reflection. The depth gap and ray
/// length are in world units, the edge distance in fractions of the short
/// side of the target. A miss leaves the cube or probe at full weight.
pub fn scene_hit_weight(gap: f32, ray: f32, edge: f32, rise: f32) -> f32 {
    let smooth = |x: f32| {
        let t = x.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let tolerance = 0.08 + 0.04 * ray;
    (1.0 - smooth(2.0 * gap / tolerance - 1.0)) * smooth(edge / 0.04)
        * (1.0 - smooth((ray - 28.0) / 11.0)) * smooth(rise / 0.06)
}

/// How much of the scene behind shows through: `exp(-murkiness *
/// lerp(ray, dz, ratio))`, `ray` the length of the view ray under the
/// surface and `dz` its drop.
pub fn transmittance(murkiness: f32, ray: f32, dz: f32, ratio: f32) -> f32 {
    (-murkiness * (ray + (dz - ray) * ratio)).exp()
}

/// The fade of the refraction with distance: `saturate(1 - d / extinct)`.
pub fn extinction_fade(distance: f32, extinct: f32) -> f32 {
    (1.0 - distance / extinct.max(1e-6)).clamp(0.0, 1.0)
}

/// The bank's alpha: `saturate(depth / bankalpha_infuence_depth)`.
pub fn bank(depth: f32, influence: f32) -> f32 {
    (depth / influence.max(1e-6)).clamp(0.0, 1.0)
}

/// Height foam uses ten times the damped rise and the undamped crest
/// bound. Both the available range and the resulting ratio saturate.
pub fn auto_foam(h: f32, top: f32, height: f32, pow: f32) -> f32 {
    let span = (top - height).clamp(0.0, 1.0);
    if span == 0.0 {
        return 0.0;
    }
    ((h - height) / span).clamp(0.0, 1.0).powf(pow)
}

/// The cube's reflection weight: `min(a, cut) + saturate(a - cut) *
/// saturate(light - mark)^2`, the alpha's sun spot shown where the
/// surface is lit past `mark`.
pub fn sunspot(alpha: f32, cut: f32, light: f32, mark: f32) -> f32 {
    alpha.min(cut) + (alpha - cut).clamp(0.0, 1.0) * (light - mark).clamp(0.0, 1.0).powi(2)
}

/// The game's screen tone curve (`h3_render::reference::to_screen`), inverted on 0..1: the exposed
/// value a screen value `s` came from, the root of `x (1.5 - 0.5 x^2) =
/// s^2` in 0..1, `2 cos(acos(-s^2) / 3 - 2 pi / 3)`.
pub fn from_screen(s: f32) -> f32 {
    let c = (s * s).clamp(0.0, 1.0);
    2.0 * ((-c).acos() / 3.0 - 2.0 * std::f32::consts::PI / 3.0).cos()
}

/// The surface's colour before the screen, all exposed: the bank mixes
/// the scene with the water (refraction and reflection by `fresnel`,
/// plus the diffuse), then the foam over it.
pub fn compose(scene: [f32; 3], refraction: [f32; 3], reflection: [f32; 3], diffuse: [f32; 3], foam: [f32; 3], fresnel: f32, bank: f32, foam_amount: f32) -> [f32; 3] {
    std::array::from_fn(|i| {
        let water = refraction[i] + (reflection[i] - refraction[i]) * fresnel + diffuse[i];
        let banked = scene[i] + (water - scene[i]) * bank;
        banked + (foam[i] - banked) * foam_amount
    })
}

/// A painted reflection (Halo 1's masked `swat`, docs/engine/native-render/water.md,
/// "Painted reflection"), in screen colour: `scene` the undistorted scene
/// behind, `seen` the cube or live probe the ripples pick, `ramp` the
/// tint and opacity the view angle picks between the facing and grazing
/// endpoints, `mask` the base map's texel, `background` the look's
/// `watercolor` (`swat` flag bit 1). Retail's three passes: the ramp's
/// opacity times the mask's alpha into destination alpha (`0x650c0`); the
/// scene times the mask's colour where `background` (`0x652f1`: `ZERO`,
/// `SRCCOLOR`); the reflection, `mix(seen^8, seen, tint)`, added weighed by
/// that alpha (`0x65543`: `DESTALPHA`, `ONE`, add), saturating at 1.
pub fn painted(scene: [f32; 3], seen: [f32; 3], ramp: [f32; 4], mask: [f32; 4], background: bool) -> [f32; 3] {
    let coverage = (mask[3] * ramp[3]).clamp(0.0, 1.0);
    std::array::from_fn(|i| {
        let c = seen[i].clamp(0.0, 1.0);
        let reflected = c.powi(8) + (c - c.powi(8)) * ramp[i];
        let beneath = if background { scene[i] * mask[i] } else { scene[i] };
        (beneath + reflected * coverage).min(beneath.max(1.0))
    })
}

/// The surface's colour under the atmosphere: `lit * extinction +
/// inscatter * exposure` (`lit` is exposed; the inscatter is not, as the
/// atmosphere is added before the exposure).
pub fn fogged(lit: [f32; 3], extinction: [f32; 3], inscatter: [f32; 3], exposure: f32) -> [f32; 3] {
    std::array::from_fn(|i| lit[i] * extinction[i] + inscatter[i] * exposure)
}

/// What a dynamic light's irradiance adds to a surface of colour
/// `albedo`: the product, in the exposed colour's units (the light's
/// colour is display-referred, so no exposure applies).
pub fn lit_by(albedo: [f32; 3], irradiance: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| albedo[i] * irradiance[i])
}

/// The lamps' light on the water where it is the surface drawn: its weight
/// is the bank's, less the foam over it.
pub fn with_lamps(fogged: [f32; 3], lamps: [f32; 3], bank: f32, foam_amount: f32) -> [f32; 3] {
    let w = bank * (1.0 - foam_amount);
    std::array::from_fn(|i| fogged[i] + lamps[i] * w)
}

/// A light as the water's dynamic loop reads it: a position, a unit axis pointing
/// from the lamp into the cone,
/// a colour, the distance falloff `max(scale / (d^2 + offset) + bias, 0)`
/// and the cone term `max((-l . axis) cone_scale + cone_bias, 0)^exponent +
/// cone_add` (the power taken only where the base is positive).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub position: [f32; 3],
    pub axis: [f32; 3],
    pub colour: [f32; 3],
    pub scale: f32,
    pub offset: f32,
    pub bias: f32,
    pub cone_scale: f32,
    pub cone_bias: f32,
    pub cone_add: f32,
    pub exponent: f32,
}

/// One lamp's irradiance at `point` on unit normal `n`, before the albedo:
/// `colour * reach * cone * (n . l)`, clamped at zero; 0 at the lamp
/// itself. What `water_dynamic` sums over the view's lights.
pub fn lamp(l: &Lamp, point: [f32; 3], n: [f32; 3]) -> [f32; 3] {
    let to: [f32; 3] = std::array::from_fn(|i| l.position[i] - point[i]);
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let d2 = dot(to, to);
    if d2 <= 1e-12 {
        return [0.0; 3];
    }
    let dir = to.map(|c| c / d2.sqrt());
    let reach = (l.scale / (d2 + l.offset) + l.bias).max(0.0);
    // The cone uses lamp to surface. Lambert uses surface to lamp.
    let c = (-dot(dir, l.axis) * l.cone_scale + l.cone_bias).max(0.0);
    let cone = l.cone_add + if c > 0.0 { c.powf(l.exponent) } else { 0.0 };
    l.colour.map(|k| (k * (reach * cone * dot(n, dir))).max(0.0))
}
