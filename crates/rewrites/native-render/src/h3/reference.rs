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
/// terrain's blend texel's red, green and blue over their sum (layers with
/// no diffuse coefficient weigh nothing), the first layer whole where they
/// sum to 0. **S** until the terrain's disassembly is read.
pub fn weights(layers: &[PixelLayer], blend: Option<[f32; 3]>) -> [f32; 3] {
    let Some(b) = blend else { return [1.0, 0.0, 0.0] };
    let w: [f32; 3] = std::array::from_fn(|l| if layers.get(l).is_some_and(|x| x.diffuse_coefficient != 0.0) { b[l] } else { 0.0 });
    let sum = w[0] + w[1] + w[2];
    if sum > 1e-6 { w.map(|x| x / sum) } else { [1.0, 0.0, 0.0] }
}

/// The pixel's colour in Halo 2's LDR frame: each layer's albedo (base
/// times detail times the detail multiplier times its diffuse coefficient,
/// linear) mixed by [`weights`], times `albedo_color`, times the SH's
/// diffuse light at the mixed normal over pi, times the exposure, then the
/// gamma-2 encode (`ldr_gamma2`).
pub fn shade(p: &Pixel) -> [f32; 3] {
    let w = weights(&p.layers, p.blend);
    let mut albedo = [0.0f32; 3];
    let mut t = [0.0f32; 3];
    for (l, layer) in p.layers.iter().enumerate().take(3) {
        let (base, detail) = (degamma(layer.base, layer.curves[0]), degamma(layer.detail, layer.curves[1]));
        let tn = tangent_normal(layer.bump);
        for c in 0..3 {
            albedo[c] += w[l] * base[c] * detail[c] * DETAIL_MULTIPLIER * layer.diffuse_coefficient;
            t[c] += w[l] * tn[c];
        }
    }
    let [n, b, tg] = p.frame;
    let n = normalize(n);
    let normal = normalize(std::array::from_fn(|k| t[0] * tg[k] + t[1] * b[k] + t[2] * n[k]));
    let e = p.light.irradiance(normal, &[]);
    std::array::from_fn(|c| {
        let diffuse = albedo[c] * p.albedo_color[c] * e[c] / std::f32::consts::PI;
        (diffuse * p.exposure).max(0.0).sqrt()
    })
}
