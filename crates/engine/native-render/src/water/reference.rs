//! The water shader's maths on the CPU: what `water.wgsl` computes, term
//! by term, for the tests (docs/engine/native-render/water.md, "The
//! shader"; the decode in docs/games/h3/notes/2026-12-06-water-shader-evidence.md).

/// Retail's Fresnel exponent (`static_per_pixel`: `(1 - N.V)^2.5`).
pub const RETAIL_FRESNEL_POWER: f32 = 2.5;

/// A wave map's texel `t` (0..1) as the signed value it stands for:
/// `t * range - range / 2`.
pub fn signed(t: f32, range: f32) -> f32 {
    t * range - 0.5 * range
}

/// One displacement fetch's three values: the texel's green on the
/// forward axis (range y), red on the side axis (range x), blue up
/// (range z), as the vertex microcode routes them.
pub fn displacement_texel(texel: [f32; 3], range: [f32; 3]) -> [f32; 3] {
    [signed(texel[1], range[1]), signed(texel[0], range[0]), signed(texel[2], range[2])]
}

/// The inputs of a vertex's displacement.
#[derive(Clone, Copy, Debug)]
pub struct Wave {
    /// The main and aux fetches' values ([`displacement_texel`]).
    pub main: [f32; 3],
    pub aux: [f32; 3],
    /// `wave_height`, `wave_height_aux`.
    pub heights: [f32; 2],
    /// The displacement array's scale (x, y).
    pub scale: [f32; 2],
    /// The vertex's wave amplitude (its water value 0).
    pub amplitude: f32,
    /// The global shape's height and choppiness factors (1, 1 for none).
    pub shape: [f32; 2],
    /// `choppiness_forward`, `_backward`, `_side`.
    pub chop: [f32; 3],
}

/// How far a vertex moves along its tangent, its side (minus its
/// binormal) and its normal: the main and aux waves summed by their
/// heights, over the square root of the array's larger scale, times the
/// amplitude; forward chopped by the backward choppiness where it leans
/// back (>= 0) and the forward where it leans ahead, side by the side
/// choppiness, both by the shape's choppiness; up by the shape's height.
pub fn displace(w: &Wave) -> [f32; 3] {
    let k = w.amplitude / w.scale[0].max(w.scale[1]).sqrt();
    let d: [f32; 3] = std::array::from_fn(|i| (w.main[i] * w.heights[0] + w.aux[i] * w.heights[1]) * k);
    let forward = d[0] * if d[0] >= 0.0 { w.chop[1] } else { w.chop[0] } * w.shape[1];
    let side = d[1] * w.chop[2] * w.shape[1];
    [forward, side, d[2] * w.shape[0]]
}

/// The level of detail a vertex's slope is divided by: its distance over
/// `wave_visual_damping_distance`, at least 1.
pub fn lod(distance: f32, damping: f32) -> f32 {
    (distance / damping.max(1e-6)).max(1.0)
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

/// The foam by wave height: `saturate((h - foam_height) / (top -
/// foam_height))^foam_pow`, `h` the vertex's rise times 10 and `top` the
/// most it can rise times 10.
pub fn auto_foam(h: f32, top: f32, height: f32, pow: f32) -> f32 {
    let d = top - height;
    let x = if d.abs() < 1e-6 { 0.0 } else { ((h - height) / d).clamp(0.0, 1.0) };
    x.powf(pow)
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

/// The surface's colour under the atmosphere: `lit * extinction + inscatter
/// * exposure` (`lit` is exposed; the inscatter is not, as the atmosphere
/// is added before the exposure).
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

/// A light as the water's dynamic loop reads it: a position, a unit axis,
/// a colour, the distance falloff `max(scale / (d^2 + offset) + bias, 0)`
/// and the cone term `max((l . axis) cone_scale + cone_bias, 0)^exponent +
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
    let c = (dot(dir, l.axis) * l.cone_scale + l.cone_bias).max(0.0);
    let cone = l.cone_add + if c > 0.0 { c.powf(l.exponent) } else { 0.0 };
    l.colour.map(|k| (k * (reach * cone * dot(n, dir))).max(0.0))
}
