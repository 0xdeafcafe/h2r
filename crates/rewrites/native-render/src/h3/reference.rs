//! The standard and terrain families' pixel maths as plain Rust, what
//! `standard.wgsl` is checked against (docs/tools/h3/materials.md, "The
//! standard family", "The terrain family").

use content::lightmap_bundle::Sample;
use content::texture_pack::Curve;

/// The detail map's multiplier, the albedo entry point's `c255.z`
/// (materials.md, "The standard family").
pub const DETAIL_MULTIPLIER: f32 = 4.59479;

/// The texture fetch's curve: a stored colour to linear.
pub fn degamma(c: [f32; 3], curve: Curve) -> [f32; 3] {
    c.map(|v| match curve {
        Curve::Linear => v,
        Curve::Gamma2 => v * v,
        Curve::Srgb if v <= 0.04045 => v / 12.92,
        Curve::Srgb => ((v + 0.055) / 1.055).powf(2.4),
    })
}

/// One layer's inputs at a pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct PixelLayer {
    /// The base and detail maps' texels, as stored (0..1).
    pub base: [f32; 3],
    pub detail: [f32; 3],
    /// The base and detail maps' curves.
    pub curves: [Curve; 2],
    /// The bump map's texel (`x`, `y` as stored, 0..1), when drawn.
    pub bump: Option<[f32; 2]>,
    pub diffuse_coefficient: f32,
    /// The layer draws (a terrain's `off` material does not).
    pub drawn: bool,
}

/// The inputs of one pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixel {
    /// One layer (the standard family) or up to three (the terrain).
    pub layers: Vec<PixelLayer>,
    /// The terrain's blend map texel, as stored; `None` for the standard
    /// family.
    pub blend: Option<[f32; 3]>,
    /// The interpolated normal, binormal and tangent (world space).
    pub frame: [[f32; 3]; 3],
    /// The SH lightmap texel.
    pub light: Sample,
    pub albedo_color: [f32; 3],
    pub exposure: f32,
    pub self_illum: Option<PixelSelfIllum>,
}

/// A standard material's self-illumination inputs at a pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct PixelSelfIllum {
    /// The map's and the detail map's texels, as stored, and their curves;
    /// `simple` reads no detail (`None`).
    pub map: [f32; 3],
    pub detail: Option<[f32; 3]>,
    pub curves: [Curve; 2],
    pub color: [f32; 3],
    pub intensity: f32,
}

/// `g_alt_exposure.x`, the self-illumination's own exposure, before
/// `g_exposure`: the camera sets it, and it is not read (**S**: 1).
pub const ALT_EXPOSURE: f32 = 1.0;

/// The self-illumination's colour, linear, before the exposure:
/// static_per_pixel's `map * (detail * 4.59479) * self_illum_color *
/// self_illum_intensity * g_alt_exposure.x` (`illum_detail`; `simple`
/// has no detail).
pub fn self_illumination(s: &PixelSelfIllum) -> [f32; 3] {
    let map = degamma(s.map, s.curves[0]);
    let detail = s.detail.map_or([1.0; 3], |d| degamma(d, s.curves[1]).map(|x| x * DETAIL_MULTIPLIER));
    std::array::from_fn(|c| map[c] * detail[c] * s.color[c] * s.intensity * ALT_EXPOSURE)
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 { v.map(|x| x / l) } else { v }
}

/// A layer's tangent-space normal: the bump map's (`z` rebuilt), or up.
pub fn tangent_normal(bump: Option<[f32; 2]>) -> [f32; 3] {
    let Some([x, y]) = bump else { return [0.0, 0.0, 1.0] };
    let (x, y) = (2.0 * x - 1.0, 2.0 * y - 1.0);
    [x, y, (1.0 - x * x - y * y).clamp(0.0, 1.0).sqrt()]
}

/// The layers' weights: the standard family's one layer whole; the
/// terrain's blend texel's red, green and blue (layer 0, 1, 2) over their
/// sum across the drawn layers (`rmtr` albedo: `dp3` of the blend with 1
/// for three layers, `adds` of red and green for two, then `rcp`). Where
/// they sum to 0 retail's `rcp` is infinite and every layer is skipped
/// (`cndgt` on a NaN weight): all 0.
pub fn weights(layers: &[PixelLayer], blend: Option<[f32; 3]>) -> [f32; 3] {
    let Some(b) = blend else { return [1.0, 0.0, 0.0] };
    let w: [f32; 3] = std::array::from_fn(|l| if layers.get(l).is_some_and(|x| x.drawn) { b[l] } else { 0.0 });
    let sum = w[0] + w[1] + w[2];
    if sum > 0.0 { w.map(|x| x / sum) } else { [0.0; 3] }
}

/// The pixel's colour in Halo 2's LDR frame. The albedo entry point mixes
/// each drawn layer's base times detail (linear) by [`weights`] (a layer
/// of weight 0 is skipped), times the detail multiplier and
/// `albedo_color`; its normal is the weighted sum of the layers' tangent
/// normals, normalized. static_per_pixel lights it with the SH's diffuse
/// light at that normal over pi, times the layers' diffuse coefficients
/// mixed by the same weights (`mad r2.w, w1, diffuse_coefficient_m_1,
/// w0`), adds the self-illumination ([`self_illumination`]), times the
/// exposure, then the gamma-2 encode (`ldr_gamma2`).
pub fn shade(p: &Pixel) -> [f32; 3] {
    let w = weights(&p.layers, p.blend);
    let mut albedo = [0.0f32; 3];
    let mut t = [0.0f32; 3];
    let mut coefficient = 0.0;
    for (l, layer) in p.layers.iter().enumerate().take(3) {
        if w[l] <= 0.0 {
            continue;
        }
        let (base, detail) = (degamma(layer.base, layer.curves[0]), degamma(layer.detail, layer.curves[1]));
        let tn = tangent_normal(layer.bump);
        for c in 0..3 {
            albedo[c] += w[l] * base[c] * detail[c];
            t[c] += w[l] * tn[c];
        }
        coefficient += w[l] * layer.diffuse_coefficient;
    }
    if t == [0.0; 3] {
        t = [0.0, 0.0, 1.0];
    }
    let [n, b, tg] = p.frame;
    let n = normalize(n);
    let normal = normalize(std::array::from_fn(|k| t[0] * tg[k] + t[1] * b[k] + t[2] * n[k]));
    let e = p.light.irradiance(normal, &[]);
    let emit = p.self_illum.as_ref().map_or([0.0; 3], self_illumination);
    std::array::from_fn(|c| {
        let albedo = albedo[c] * DETAIL_MULTIPLIER * p.albedo_color[c];
        let diffuse = albedo * e[c] / std::f32::consts::PI * coefficient;
        ((diffuse + emit[c]) * p.exposure).max(0.0).sqrt()
    })
}
