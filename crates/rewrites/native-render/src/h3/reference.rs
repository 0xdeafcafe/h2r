//! The standard family's pixel maths as plain Rust, what `standard.wgsl`
//! is checked against (docs/tools/h3/materials.md, "The standard family").

use content::lightmap_bundle::Sample;
use content::texture_pack::Curve;

/// The detail map's multiplier: its stored neutral grey, 0.5, read through
/// Halo 3's gamma (2.2 for the constant: `2^2.2`) is 1. **S**: the albedo
/// entry point's disassembly confirms it (materials.md, "Not verified").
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

/// The inputs of one pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixel {
    /// The base and detail maps' texels, as stored (0..1).
    pub base: [f32; 3],
    pub detail: [f32; 3],
    /// The base and detail maps' curves.
    pub curves: [Curve; 2],
    /// The bump map's texel (`x`, `y` as stored, 0..1), when drawn.
    pub bump: Option<[f32; 2]>,
    /// The interpolated normal, binormal and tangent (world space).
    pub frame: [[f32; 3]; 3],
    /// The SH lightmap texel.
    pub light: Sample,
    pub albedo_color: [f32; 3],
    pub diffuse_coefficient: f32,
    pub exposure: f32,
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 { v.map(|x| x / l) } else { v }
}

/// The shaded normal: the bump map's tangent-space normal (`z` rebuilt)
/// through the frame, or the interpolated normal.
pub fn normal(bump: Option<[f32; 2]>, frame: [[f32; 3]; 3]) -> [f32; 3] {
    let [n, b, t] = frame;
    let Some([x, y]) = bump else { return normalize(n) };
    let (x, y) = (2.0 * x - 1.0, 2.0 * y - 1.0);
    let z = (1.0 - x * x - y * y).clamp(0.0, 1.0).sqrt();
    normalize(std::array::from_fn(|k| x * t[k] + y * b[k] + z * n[k]))
}

/// The pixel's colour in Halo 2's LDR frame: albedo (base times detail
/// times `albedo_color`, linear) times the SH's diffuse light over pi times
/// `diffuse_coefficient`, times the exposure, then the gamma-2 encode
/// (`ldr_gamma2`).
pub fn shade(p: &Pixel) -> [f32; 3] {
    let (base, detail) = (degamma(p.base, p.curves[0]), degamma(p.detail, p.curves[1]));
    let n = normal(p.bump, p.frame);
    let e = p.light.irradiance(n, &[]);
    std::array::from_fn(|c| {
        let albedo = base[c] * detail[c] * DETAIL_MULTIPLIER * p.albedo_color[c];
        let diffuse = albedo * e[c] / std::f32::consts::PI * p.diffuse_coefficient;
        (diffuse * p.exposure).max(0.0).sqrt()
    })
}
