//! The CPU reference of the lighting arm's evaluator: the irradiance a
//! bundle texel gives a normal, in either basis
//! (docs/rewrites/native-render/lighting/gpu-lightmaps.md, "The evaluator";
//! Halo 3's maths is docs/tools/h3/lighting.md). `shaders::psh::LIGHTMAP_WGSL`
//! is the same function on the GPU.
//!
//! The result is irradiance: a diffuse surface of albedo `a` sends
//! `a * E / pi`. Halo 3's `static_per_pixel` computes `E / pi` (its SH term
//! times `1 / pi`, its dominant light times 0.281), so a Halo 3 family
//! divides by pi; the Halo 2 arm puts `E` where the pass read the lightmap
//! colour.

use super::{Basis, Bundle, HALO2_VECTOR_SCALE, f16_unpack, rgb9e5_unpack, snorm8_unpack};

/// Rec. 709 luminance weights, the ones Halo 3's shader takes the dominant
/// direction with.
pub const LUMINANCE: [f32; 3] = [0.212656, 0.715158, 0.0721856];
/// `Y00`, the constant SH basis function.
pub const SH_Y0: f32 = 0.282_094_8;
/// The linear SH basis functions' factor: `Y1m = SH_Y1 * (-y, z, -x)`.
pub const SH_Y1: f32 = 0.488_602_5;
/// The clamped cosine's band 0 and band 1 weights times their basis
/// constants: `pi * Y00` and `2 pi / 3 * SH_Y1`.
pub const SH_E0: f32 = 0.886_227;
pub const SH_E1: f32 = 1.023_328;
/// Halo 3's weight on the dominant light's clamped cosine, after its own
/// division by pi (read from `static_per_pixel`'s constants).
pub const HALO3_DOMINANT: f32 = 0.281;

/// One texel of a page: the page's index, the mip, and the column and row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Texel {
    pub page: u32,
    pub mip: u32,
    pub x: u32,
    pub y: u32,
}

/// A texel's stored lighting, decoded from its layers.
#[derive(Clone, Debug, PartialEq)]
pub enum Sample {
    /// Ambient irradiance on the flat normal; per channel the stored
    /// vector (times [`HALO2_VECTOR_SCALE`] it is the channel's linear SH
    /// over its ambient); per sun the tangent-frame direction and `V`.
    Halo2 {
        ambient: [f32; 3],
        vectors: [[f32; 3]; 3],
        suns: Vec<[f32; 4]>,
    },
    /// Linear SH coefficients 0..3 (`L00`, `L1-1`, `L10`, `L11`) of red,
    /// green and blue, world space, the dominant light included; and the
    /// dominant light's intensity.
    Halo3 {
        sh: [[f32; 3]; 4],
        dominant: [f32; 3],
    },
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The dominant light's direction Halo 3 takes from linear SH: the
/// gradient of the luminance's linear part, `(-L11, -L1-1, L10)`, made
/// unit. `None` when the SH has no linear part.
pub fn dominant_direction(sh: &[[f32; 3]; 4]) -> Option<[f32; 3]> {
    let lum = |c: [f32; 3]| dot(c, LUMINANCE);
    let d = [-lum(sh[3]), -lum(sh[1]), lum(sh[2])];
    let len = dot(d, d).sqrt();
    (len > 0.0 && len.is_finite()).then(|| d.map(|v| v / len))
}

impl Sample {
    /// The irradiance on unit `normal` (the basis's frame: tangent for
    /// Halo 2, world for Halo 3). `sun_colours[i]` is sun `i`'s colour
    /// times power (`k`), the scene's; a sun past the slice adds nothing.
    /// Halo 2's suns are shaded by their baked `V` (Retail).
    pub fn irradiance(&self, normal: [f32; 3], sun_colours: &[[f32; 3]]) -> [f32; 3] {
        match self {
            Self::Halo2 {
                ambient,
                vectors,
                suns,
            } => {
                // light_c(n) = ambient_c (1 + s dot(vec_c, n - z))
                //            + k_c max(0, dot(sun, n)) V
                let off = [normal[0], normal[1], normal[2] - 1.0];
                let mut e: [f32; 3] = std::array::from_fn(|c| {
                    ambient[c] * (1.0 + HALO2_VECTOR_SCALE * dot(vectors[c], off))
                });
                for (sun, k) in suns.iter().zip(sun_colours) {
                    let cos = dot([sun[0], sun[1], sun[2]], normal).max(0.0);
                    for c in 0..3 {
                        e[c] += k[c] * cos * sun[3];
                    }
                }
                e
            }
            Self::Halo3 { sh, dominant } => {
                let n = normal;
                // No direction (Halo 3's shader makes NaN here): the SH as
                // it is, no dominant light.
                let (d, dominant) = match dominant_direction(sh) {
                    Some(d) => (d, *dominant),
                    None => ([0.0; 3], [0.0; 3]),
                };
                // the SH with the dominant light's projection taken out
                let y = [SH_Y0, -SH_Y1 * d[1], SH_Y1 * d[2], -SH_Y1 * d[0]];
                let rest: [[f32; 3]; 4] =
                    std::array::from_fn(|k| std::array::from_fn(|c| sh[k][c] - y[k] * dominant[c]));
                let cos = dot(n, d).max(0.0);
                std::array::from_fn(|c| {
                    let band1 = -n[0] * rest[3][c] - n[1] * rest[1][c] + n[2] * rest[2][c];
                    SH_E0 * rest[0][c]
                        + SH_E1 * band1
                        + std::f32::consts::PI * HALO3_DOMINANT * dominant[c] * cos
                })
            }
        }
    }
}

impl Bundle {
    /// The stored lighting at `at`; `None` for a page, mip or texel the
    /// bundle does not have.
    pub fn sample(&self, at: Texel) -> Option<Sample> {
        let mip = at.mip as usize;
        match self.manifest.basis {
            Basis::Halo2 => {
                let p = self.pages.iter().find(|p| p.index == at.page)?;
                let l = p.mips.get(mip)?;
                let i = texel_index(p.width, p.height, mip, at)?;
                let v = |t: [i8; 4]| [t[0], t[1], t[2]].map(snorm8_unpack);
                Some(Sample::Halo2 {
                    ambient: rgb9e5_unpack(*l.ambient.get(i)?),
                    vectors: [v(l.sh[0][i]), v(l.sh[1][i]), v(l.sh[2][i])],
                    suns: l.suns.iter().map(|s| s[i].map(snorm8_unpack)).collect(),
                })
            }
            Basis::Halo3 => {
                let p = self.sh_pages.iter().find(|p| p.index == at.page)?;
                let l = p.mips.get(mip)?;
                let i = texel_index(p.width, p.height, mip, at)?;
                let t: [[f32; 4]; 4] = std::array::from_fn(|k| l.sh[k][i].map(f16_unpack));
                Some(Sample::Halo3 {
                    sh: t.map(|v| [v[0], v[1], v[2]]),
                    dominant: [t[0][3], t[1][3], t[2][3]],
                })
            }
        }
    }
}

fn texel_index(width: u32, height: u32, mip: usize, at: Texel) -> Option<usize> {
    let (w, h) = (super::mip_dim(width, mip), super::mip_dim(height, mip));
    (at.x < w && at.y < h).then(|| (at.y as usize) * (w as usize) + at.x as usize)
}

/// The irradiance texel `at` of `bundle` gives unit `normal` (in the
/// basis's frame), with `sun_colours` the scene's sun colours (Halo 2
/// only). `None` when the bundle has no such texel.
pub fn irradiance(
    bundle: &Bundle,
    at: Texel,
    normal: [f32; 3],
    sun_colours: &[[f32; 3]],
) -> Option<[f32; 3]> {
    bundle.sample(at).map(|s| s.irradiance(normal, sun_colours))
}
