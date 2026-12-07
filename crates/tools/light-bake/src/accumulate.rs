//! Step 6 of the bake (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The bake" and "The layout"): the paths' samples of a texel, summed in
//! f32 into the layers a page stores.
//!
//! A sample is radiance `L` along a cosine-distributed direction `w` in
//! the texel's tangent frame. The L2 SH of the radiance over the upper
//! hemisphere, `c_k = pi * mean(L * Y_k(w) / max(w.z, FLOOR))` (the pdf is
//! `w.z / pi`; the `FLOOR` bounds the weight of a grazing ray at a small
//! bias), is convolved with the clamped cosine and projected by least
//! squares onto `e0 + g . n` over the hemisphere ([`projector`]): `E(n) =
//! e0 + g . n` is the layout's arm, `E(n) = ambient * (1 + dot(vec, n -
//! z))`. The projection is linear, so a texel sums only what it reads: per
//! channel the fit's gradient `g` (3 floats), and for the luminance the 4
//! coefficients that, with `g`, give its 7 that matter ([`luminance_coeffs`]):
//! 19 floats with the radiance, the counts and the variance's `m2`, as many
//! as the device's row ([`SUMS_ROW`]).
//!
//! - `ambient_c = pi * mean(L_c)`, the irradiance on the flat normal, as
//!   it always was: unbiased, where the `1 / max(w.z, FLOOR)` weights are
//!   low by a few percent;
//! - `vec_c = g_c t rho / ambient_c`, stored `vec / SH_SCALE`, so snorm8
//!   holds `|vec| <= SH_SCALE`; `w` is spare. `rho` takes the luminance's
//!   fit to its exact `ambient` at the flat normal, and `t` is the Sloan
//!   window ([`sloan`], Iwanicki and Sloan, CoD:IW 2017): where the
//!   luminance's irradiance is negative somewhere on the hemisphere, the
//!   smallest strength that makes it not, and 1 elsewhere. One window for
//!   all three channels; the colours of a texel follow the luminance's.
//!   The Halo 2 arm rebuilds the mean `e0 = ambient - g_z` from the stored
//!   vector's `z` (`xps_lightmap_halo2_soft`), so the bundle holds no L0 of
//!   its own.
//!
//! `N` counts only the valid samples: a sample whose first hit was a back
//! face started inside a solid and is left out of every sum but the count
//! of them (Frostbite's texel validity, GDC 2018; Unity's backface
//! tolerance). A texel with over [`crate::finish::BURIED`] of its samples
//! on back faces is invalid, and `finish` fills it from its neighbours.
//!
//! The luminance of `pi * L` gives the standard error that decides when a
//! texel is done.
use crate::paths::{Sample, frame_of};
use crate::receivers::{NONE, Page};
use crate::{V3, add, dot, luminance, scale, sub, unit};
use std::sync::OnceLock;

/// Least samples before a texel can be done.
pub const MIN_SAMPLES: u32 = 4;
/// Bound on `1 / cos` in the gradient's weight.
pub const COSINE_FLOOR: f32 = 0.1;
/// The scale of the stored vectors: the layout's `s`.
pub const SH_SCALE: f32 = 4.0;

/// Coefficients of an L2 SH a channel.
pub const SH9: usize = 9;

/// A texel's samples summed.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sums {
    /// Samples taken, valid or not.
    n: u32,
    radiance: V3,
    /// Per channel the least squares fit's gradient `g` (`x`, `y`, `z`) of
    /// the whole L2 irradiance, unwindowed: `L_c * q(w)`, `q = P[1..4] .
    /// Y(w) / max(w.z, FLOOR)` ([`projector`]).
    grad: [V3; 3],
    /// The luminance's `c0`, `c20`, `c2yz` and `c2xz` (`L * Y_k(w) /
    /// max(w.z, FLOOR)`): with the luminance's `g` they give all the bands
    /// the window needs ([`luminance_coeffs`]).
    lum_sh: [f32; 4],
    /// Squared deviations of the irradiance sample's luminance from its
    /// running mean (Welford; the mean is `pi * luminance(radiance) /
    /// valid`).
    m2: f32,
    /// Samples whose first hit was a back face: in `n` and in no sum.
    back: u32,
}

impl Sums {
    /// The samples the sums hold.
    fn valid(&self) -> u32 {
        self.n - self.back
    }

    /// Over [`crate::finish::BURIED`] of the samples started inside a
    /// solid.
    fn invalid(&self) -> bool {
        self.n > 0 && self.back as f32 > crate::finish::BURIED * self.n as f32
    }
}

/// The bytes one texel's sums hold.
pub(crate) const SUMS_BYTES: usize = std::mem::size_of::<Sums>();
/// Floats of a texel's sums on the device (`gpu_sums.wgsl`'s `SUMS_ROW`):
/// the same sums, so the same bytes.
pub(crate) const SUMS_ROW: usize = 19;
const _: () = assert!(SUMS_BYTES == SUMS_ROW * 4, "the device's row and the CPU's sums are one size");

/// A page's texels as the paths come in.
#[derive(Clone, Debug)]
pub struct Accumulator {
    sums: Vec<Sums>,
    /// Per texel its row of `sums`, or [`NONE`]; `None` where every texel
    /// has a row ([`Accumulator::new`]).
    index: Option<Vec<u32>>,
    texels: usize,
}

/// The sun layer's inputs: the direction to it in world space and its
/// baked visibility at every texel, row-major.
#[derive(Clone, Copy, Debug)]
pub struct SunInput<'a> {
    pub direction: V3,
    pub visibility: &'a [f32],
}

/// A page's layers, ready for `level_packs::lightmap_bundle`: `ambient` for
/// `rgb9e5_pack`, `sh` and `sun` for `snorm8_pack`. An uncovered texel
/// is zero.
#[derive(Clone, Debug, PartialEq)]
pub struct BakedPage {
    pub ambient: Vec<[f32; 3]>,
    /// Red, green, blue: `[vec.x, vec.y, vec.z, 0] / SH_SCALE`, in `[-1, 1]`.
    pub sh: [Vec<[f32; 4]>; 3],
    /// The direction to the sun in the tangent frame, and its `V`.
    pub sun: Vec<[f32; 4]>,
    /// The share of each texel's samples whose first hit was a back face.
    pub buried: Vec<f32>,
    /// The variance of each texel's mean irradiance luminance (the square
    /// of [`Accumulator::standard_error`]); negative where it is not known
    /// (under two valid samples). The denoiser's luminance stop reads it
    /// ([`crate::denoise`]).
    pub variance: Vec<f32>,
    /// Samples taken over the page.
    pub samples: u64,
    /// `ambient` and the vectors are already filtered ([`crate::denoise`]):
    /// the GPU's paths filter on the device.
    pub denoised: bool,
}

impl Accumulator {
    pub fn new(texels: usize) -> Self {
        Self {
            sums: vec![Sums::default(); texels],
            index: None,
            texels,
        }
    }

    /// Sums for `page`'s covered texels only: the paths add to no other,
    /// and an uncovered texel reads as one with no samples.
    pub fn covered(page: &Page) -> Self {
        let mut rows = 0u32;
        let index: Vec<u32> = page
            .texels
            .iter()
            .map(|t| {
                if t.covered() {
                    rows += 1;
                    rows - 1
                } else {
                    NONE
                }
            })
            .collect();
        Self {
            sums: vec![Sums::default(); rows as usize],
            index: Some(index),
            texels: page.texels.len(),
        }
    }

    /// The bytes [`Accumulator::covered`] holds for a page of `texels`
    /// texels, `covered` of them covered.
    pub fn covered_bytes(texels: usize, covered: usize) -> usize {
        texels * 4 + covered * SUMS_BYTES
    }

    fn row(&self, i: usize) -> Option<usize> {
        match &self.index {
            None => Some(i),
            Some(index) => (index[i] != NONE).then_some(index[i] as usize),
        }
    }

    fn sum(&self, i: usize) -> Sums {
        self.row(i).map_or_else(Sums::default, |r| self.sums[r])
    }

    pub fn add(&mut self, i: usize, s: &Sample) {
        let r = self.row(i).expect("samples only for a texel with sums");
        add_to(&mut self.sums[r], s);
    }

    /// The rows of sums: with [`Accumulator::covered`], the covered
    /// texels' in page order.
    pub(crate) fn rows_mut(&mut self) -> &mut [Sums] {
        &mut self.sums
    }

    /// Samples taken, valid or not.
    pub fn count(&self, i: usize) -> u32 {
        self.sum(i).n
    }

    /// The irradiance on the flat normal so far, over the valid samples.
    pub fn ambient(&self, i: usize) -> V3 {
        let a = self.sum(i);
        if a.valid() == 0 {
            return [0.0; 3];
        }
        scale(a.radiance, std::f32::consts::PI / a.valid() as f32)
    }

    /// The share of the texel's samples that started inside a solid.
    pub fn buried(&self, i: usize) -> f32 {
        let a = self.sum(i);
        if a.n == 0 { 0.0 } else { a.back as f32 / a.n as f32 }
    }

    /// The standard error of the irradiance's luminance over the valid
    /// samples; infinite before two.
    pub fn standard_error(&self, i: usize) -> f32 {
        let a = self.sum(i);
        if a.valid() < 2 {
            return f32::INFINITY;
        }
        let n = a.valid() as f32;
        let var = (a.m2 / (n - 1.0)).max(0.0);
        (var / n).sqrt()
    }

    /// The variance of the mean irradiance luminance: the standard error
    /// squared, negative where it is not known (under two valid samples).
    pub fn variance(&self, i: usize) -> f32 {
        let e = self.standard_error(i);
        if e.is_finite() { e * e } else { -1.0 }
    }

    /// The texel has [`MIN_SAMPLES`] and its standard error is within
    /// `bar`, or it has them and is invalid (`finish` fills it, so more
    /// samples change nothing). A negative bar is never met.
    pub fn done(&self, i: usize, bar: f32) -> bool {
        let a = self.sum(i);
        a.n >= MIN_SAMPLES && (a.invalid() || self.standard_error(i) <= bar)
    }

    /// The page's layers. `sun` is `None` for a page the sun does not
    /// light; its layer is then zero.
    pub fn finish(&self, page: &Page, sun: Option<SunInput>) -> BakedPage {
        let n = self.texels;
        let mut out = BakedPage {
            ambient: vec![[0.0; 3]; n],
            sh: std::array::from_fn(|_| vec![[0.0; 4]; n]),
            sun: vec![[0.0; 4]; n],
            buried: (0..n).map(|i| self.buried(i)).collect(),
            variance: (0..n).map(|i| self.variance(i)).collect(),
            samples: self.sums.iter().map(|s| u64::from(s.n)).sum(),
            denoised: false,
        };
        for i in 0..n {
            let texel = &page.texels[i];
            if !texel.covered() {
                continue;
            }
            let a = self.sum(i);
            let ambient = self.ambient(i);
            out.ambient[i] = ambient;
            if a.valid() == 0 || !ambient.iter().any(|v| *v > 1e-6) {
                continue;
            }
            let k = std::f32::consts::PI / a.valid() as f32;
            let g: [V3; 3] = std::array::from_fn(|c| scale(a.grad[c], k));
            let (t, rho) = window_and_anchor(&g, a.lum_sh.map(|v| v * k), luminance(ambient));
            for c in 0..3 {
                if !(ambient[c] > 1e-6) {
                    continue;
                }
                let v = scale(g[c], t * rho / (ambient[c] * SH_SCALE));
                out.sh[c][i] = [
                    v[0].clamp(-1.0, 1.0),
                    v[1].clamp(-1.0, 1.0),
                    v[2].clamp(-1.0, 1.0),
                    0.0,
                ];
            }
        }
        if let Some(s) = sun {
            out.sun = sun_layer(page, s);
        }
        out
    }
}

/// A sun's layer over `page`: its direction in each covered texel's
/// tangent frame and its visibility there; an uncovered texel is zero.
pub fn sun_layer(page: &Page, s: SunInput) -> Vec<[f32; 4]> {
    let d = unit(s.direction).unwrap_or([0.0, 0.0, 1.0]);
    page.texels
        .iter()
        .enumerate()
        .map(|(i, texel)| {
            if !texel.covered() {
                return [0.0; 4];
            }
            let (t, b, nrm) = frame_of(texel);
            let vis = s.visibility.get(i).copied().unwrap_or(0.0);
            [dot(d, t), dot(d, b), dot(d, nrm), vis]
        })
        .collect()
}

const Y0: f32 = 0.282_094_8;
const Y1: f32 = 0.488_602_5;
const Y2A: f32 = 1.092_548_4;
const Y2B: f32 = 0.315_391_57;
const Y2C: f32 = 0.546_274_2;
/// The clamped cosine's weight on each band: `pi`, `2 pi / 3`, `pi / 4`.
const BAND: [f32; 3] = [
    std::f32::consts::PI,
    2.0 * std::f32::consts::PI / 3.0,
    std::f32::consts::FRAC_PI_4,
];
/// The band of each of the 9 coefficients.
const BAND_OF: [usize; SH9] = [0, 1, 1, 1, 2, 2, 2, 2, 2];

/// The 9 real SH basis functions at unit `d`, in the order `Y00`,
/// `Y1(y, z, x)`, `Y2(xy, yz, 3 z^2 - 1, xz, x^2 - y^2)`.
pub fn sh9(d: V3) -> [f32; SH9] {
    let [x, y, z] = d;
    [
        Y0,
        Y1 * y,
        Y1 * z,
        Y1 * x,
        Y2A * x * y,
        Y2A * y * z,
        Y2B * (3.0 * z * z - 1.0),
        Y2A * x * z,
        Y2C * (x * x - y * y),
    ]
}

/// The fit's basis `[1, x, y, z]` at unit `n`.
fn flat_basis(n: V3) -> [f64; 4] {
    [1.0, n[0] as f64, n[1] as f64, n[2] as f64]
}

/// `P`, 4 by 9: the least squares fit of `[1, n.x, n.y, n.z]` to each
/// band-weighted basis function `A_l Y_k(n)` over the upper hemisphere,
/// from a fixed midpoint quadrature (uniform in solid angle).
pub(crate) fn projector() -> &'static [[f32; SH9]; 4] {
    static P: OnceLock<[[f32; SH9]; 4]> = OnceLock::new();
    P.get_or_init(|| {
        const NU: usize = 256;
        const NP: usize = 32;
        let mut gram = [[0.0f64; 4]; 4];
        let mut rhs = [[0.0f64; 4]; SH9];
        for i in 0..NU {
            let z = (i as f32 + 0.5) / NU as f32;
            let r = (1.0 - z * z).sqrt();
            for j in 0..NP {
                let phi = (j as f32 + 0.5) / NP as f32 * std::f32::consts::TAU;
                let n = [r * phi.cos(), r * phi.sin(), z];
                let f = flat_basis(n);
                let y = sh9(n);
                for a in 0..4 {
                    for b in 0..4 {
                        gram[a][b] += f[a] * f[b];
                    }
                    for k in 0..SH9 {
                        rhs[k][a] += f[a] * (BAND[BAND_OF[k]] * y[k]) as f64;
                    }
                }
            }
        }
        let inv = invert4(gram);
        let mut p = [[0.0f32; SH9]; 4];
        for k in 0..SH9 {
            for a in 0..4 {
                p[a][k] = (0..4).map(|b| inv[a][b] * rhs[k][b]).sum::<f64>() as f32;
            }
        }
        p
    })
}

/// A 4 by 4 inverse by Gauss-Jordan (the Gram matrix is well conditioned).
fn invert4(m: [[f64; 4]; 4]) -> [[f64; 4]; 4] {
    let mut a = m;
    let mut inv = [[0.0f64; 4]; 4];
    for i in 0..4 {
        inv[i][i] = 1.0;
    }
    for c in 0..4 {
        let pivot = (c..4).max_by(|&x, &y| a[x][c].abs().total_cmp(&a[y][c].abs())).unwrap();
        a.swap(c, pivot);
        inv.swap(c, pivot);
        let d = a[c][c];
        for k in 0..4 {
            a[c][k] /= d;
            inv[c][k] /= d;
        }
        for r in 0..4 {
            if r != c {
                let f = a[r][c];
                for k in 0..4 {
                    a[r][k] -= f * a[c][k];
                    inv[r][k] -= f * inv[c][k];
                }
            }
        }
    }
    inv
}

/// A channel's fit `[e0, gx, gy, gz]` of `coeffs` with the bands 1 and 2
/// scaled by `w1` and `w2`.
fn fit(coeffs: &[f32; SH9], w1: f32, w2: f32) -> [f32; 4] {
    let p = projector();
    let w = [1.0, w1, w1, w1, w2, w2, w2, w2, w2];
    std::array::from_fn(|a| (0..SH9).map(|k| p[a][k] * w[k] * coeffs[k]).sum())
}

/// The least value `e0 + g . n` takes over the upper hemisphere of unit
/// normals: `e0 - |g|` where `g` points down (the lowest normal is inside
/// the hemisphere), else `e0 - |g_xy|` (on its rim).
pub fn hemisphere_min(fit: [f32; 4]) -> f32 {
    let [e0, gx, gy, gz] = fit;
    if gz < 0.0 {
        e0 - (gx * gx + gy * gy + gz * gz).sqrt()
    } else {
        e0 - (gx * gx + gy * gy).sqrt()
    }
}

/// Sloan's window on band `l` for strength `lambda`:
/// `1 / (1 + lambda l^2 (l + 1)^2)`.
pub fn sloan(lambda: f32, l: u32) -> f32 {
    let q = (l * (l + 1)) as f32;
    1.0 / (1.0 + lambda * q * q)
}

/// The radiance coefficients `coeffs` of three channels as irradiance fits
/// `[e0, gx, gy, gz]` (`E(n) = e0 + g . n`) over the upper hemisphere: the
/// least squares projection of the L2 irradiance onto L1. Where any
/// channel's fit goes negative on the hemisphere the bands 1 and 2 of all
/// three take one Sloan window ([`sloan`]), the smallest strength that
/// leaves none negative; elsewhere the window is 1.
pub fn project(coeffs: &[[f32; SH9]; 3]) -> [[f32; 4]; 3] {
    let lambda = window(coeffs);
    let (w1, w2) = (sloan(lambda, 1), sloan(lambda, 2));
    std::array::from_fn(|c| fit(&coeffs[c], w1, w2))
}

/// The smallest Sloan strength that leaves every channel of `coeffs`
/// non-negative over the hemisphere; 0 where none is negative.
pub fn window(coeffs: &[[f32; SH9]]) -> f32 {
    let at = |lambda: f32| -> bool {
        let (w1, w2) = (sloan(lambda, 1), sloan(lambda, 2));
        coeffs.iter().all(|c| {
            let f = fit(c, w1, w2);
            hemisphere_min(f) >= -1e-5 * f[0].abs().max(1e-12)
        })
    };
    if at(0.0) {
        return 0.0;
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    while !at(hi) && hi < 1e7 {
        lo = hi;
        hi *= 4.0;
    }
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        if at(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// The luminance's 9 coefficients from its windowless gradient `g` and the
/// four sums `[c0, c20, c2yz, c2xz]`: `g` is `P . c` and each of `g`'s axes
/// takes one band 1 and one band 2 coefficient, so band 1 is what `g` has
/// over band 2's share.
pub fn luminance_coeffs(g: V3, lum: [f32; 4]) -> [f32; SH9] {
    let p = projector();
    let [c0, c20, c2yz, c2xz] = lum;
    let mut c = [0.0; SH9];
    c[0] = c0;
    c[6] = c20;
    c[5] = c2yz;
    c[7] = c2xz;
    c[1] = (g[1] - p[2][5] * c2yz) / p[2][1];
    c[2] = (g[2] - p[3][6] * c20) / p[3][2];
    c[3] = (g[0] - p[1][7] * c2xz) / p[1][3];
    c
}

/// The texel's one window and anchor, from the luminance: `t` scales every
/// channel's windowless gradient `g` (the windowed luminance gradient's
/// length over the plain one's), and `rho = ambient / E_lum(z)` takes the
/// fit to the exact luminance `ambient` (the `FLOOR`'s bias is common to the
/// channels). `(1, 0)` where the luminance fit is not positive on the flat
/// normal.
pub fn window_and_anchor(g: &[V3; 3], lum: [f32; 4], ambient: f32) -> (f32, f32) {
    let gl: V3 = std::array::from_fn(|k| luminance([g[0][k], g[1][k], g[2][k]]));
    let cl = luminance_coeffs(gl, lum);
    let lambda = window(&[cl]);
    let f = fit(&cl, sloan(lambda, 1), sloan(lambda, 2));
    let flat = f[0] + f[3];
    if !(flat > 1e-6) || !(ambient > 1e-6) {
        return (1.0, 0.0);
    }
    let plain = (gl[0] * gl[0] + gl[1] * gl[1] + gl[2] * gl[2]).sqrt();
    let t = if plain > 1e-12 { ((f[1] * f[1] + f[2] * f[2] + f[3] * f[3]).sqrt() / plain).min(1.0) } else { 1.0 };
    (t, ambient / flat)
}

/// Adds sample `s` to sums `a`: [`Accumulator::add`]'s step.
pub(crate) fn add_to(a: &mut Sums, s: &Sample) {
    a.n += 1;
    if s.buried {
        a.back += 1;
        return;
    }
    a.radiance = add(a.radiance, s.radiance);
    let y = sh9(s.dir);
    let inv = 1.0 / s.dir[2].max(COSINE_FLOOR);
    let p = projector();
    let q: V3 = std::array::from_fn(|a| (0..SH9).map(|k| p[a + 1][k] * y[k]).sum::<f32>() * inv);
    for c in 0..3 {
        a.grad[c] = add(a.grad[c], scale(q, s.radiance[c]));
    }
    let l = luminance(s.radiance) * inv;
    a.lum_sh[0] += l * y[0];
    a.lum_sh[1] += l * y[6];
    a.lum_sh[2] += l * y[5];
    a.lum_sh[3] += l * y[7];
    // Welford on the irradiance's luminance, its mean taken from the sums.
    let valid = (a.n - a.back) as f32;
    let e = std::f32::consts::PI * luminance(s.radiance);
    let before = if valid > 1.0 {
        std::f32::consts::PI * luminance(sub(a.radiance, s.radiance)) / (valid - 1.0)
    } else {
        0.0
    };
    let after = std::f32::consts::PI * luminance(a.radiance) / valid;
    a.m2 += (e - before) * (e - after);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(radiance: f32, buried: bool) -> Sample {
        Sample {
            dir: [0.0, 0.0, 1.0],
            radiance: [radiance; 3],
            buried,
        }
    }

    fn near(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol * (1.0 + b.abs())
    }

    /// The coefficients whose irradiance is exactly `e0 + g . n`.
    fn l1_field(e0: f32, g: V3) -> [f32; SH9] {
        let mut c = [0.0; SH9];
        c[0] = e0 / (BAND[0] * Y0);
        c[1] = g[1] / (BAND[1] * Y1);
        c[2] = g[2] / (BAND[1] * Y1);
        c[3] = g[0] / (BAND[1] * Y1);
        c
    }

    /// A known L1 field round-trips: the irradiance `e0 + g . n` comes
    /// back as its own fit, with no window (it is positive on the
    /// hemisphere).
    #[test]
    fn a_known_l1_field_round_trips() {
        let fields = [(2.0, [0.3, -0.2, 0.5]), (1.0, [0.0, 0.0, 0.9]), (3.0, [-1.0, 0.4, -0.7])];
        for (e0, g) in fields {
            let c = l1_field(e0, g);
            let fits = project(&[c, c, c]);
            for f in fits {
                assert!(near(f[0], e0, 1e-4), "{f:?} want {e0}");
                for k in 0..3 {
                    assert!(near(f[1 + k], g[k], 1e-4), "{f:?} want {g:?}");
                }
            }
        }
    }

    /// A sharp lobe (radiance far over its mean in one direction) fits
    /// negative over part of the hemisphere unwindowed; the window takes it
    /// to none, one window for all three channels, and a field that needed
    /// none is left as it was.
    #[test]
    fn a_sharp_lobe_gives_no_negative_irradiance_over_the_hemisphere() {
        let sharp: [f32; SH9] = sh9([1.0, 0.0, 0.0]).map(|y| y * 40.0);
        let mut weak = [0.0; SH9];
        weak[0] = 3.0;
        let plain = fit(&sharp, 1.0, 1.0);
        assert!(hemisphere_min(plain) < 0.0, "the lobe rings negative unwindowed: {plain:?}");
        let fits = project(&[sharp, weak, sharp]);
        for f in fits {
            assert!(hemisphere_min(f) >= -1e-4 * f[0].abs().max(1e-6), "{f:?}");
            // By sampling the hemisphere, not only the formula.
            for i in 0..64 {
                let z = (i as f32 + 0.5) / 64.0;
                for j in 0..16 {
                    let phi = j as f32 / 16.0 * std::f32::consts::TAU;
                    let r = (1.0 - z * z).sqrt();
                    let n = [r * phi.cos(), r * phi.sin(), z];
                    let e = f[0] + f[1] * n[0] + f[2] * n[1] + f[3] * n[2];
                    assert!(e >= -1e-3 * f[0].abs().max(1e-6), "{e} at {n:?} for {f:?}");
                }
            }
        }
        // The channel with no bands 1 and 2 is its mean either way.
        assert_eq!(fits[1], fit(&weak, 1.0, 1.0));
        // A field that needs no window comes back as the plain fit.
        let c = l1_field(2.0, [0.3, -0.2, 0.5]);
        assert_eq!(project(&[c, c, c])[0], fit(&c, 1.0, 1.0));
    }

    /// A uniform hemisphere sky through the sample path: `E(n) = pi L (1 +
    /// n.z) / 2`, so `ambient = pi L` (exact) and the stored vector is
    /// `g / (ambient * SH_SCALE)`, `(0, 0, 1/2) / SH_SCALE`. Cosine-distributed
    /// samples on a grid; the grazing floor biases the SH sums a little,
    /// which the rescale to `ambient` takes out of the vector's ratio.
    #[test]
    fn a_uniform_sky_gives_its_irradiance_and_a_vertical_vector() {
        let pi = std::f32::consts::PI;
        let mut acc = Accumulator::new(1);
        let (nr, np) = (64, 64);
        for i in 0..nr {
            let xi = (i as f32 + 0.5) / nr as f32;
            let z = (1.0 - xi).sqrt();
            let r = xi.sqrt();
            for j in 0..np {
                let phi = (j as f32 + 0.5) / np as f32 * std::f32::consts::TAU;
                acc.add(0, &Sample { dir: [r * phi.cos(), r * phi.sin(), z], radiance: [2.0; 3], buried: false });
            }
        }
        let page = Page {
            index: 0,
            size: [1, 1],
            texels: vec![crate::receivers::Texel {
                tri: 0,
                chart: 0,
                position: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
                flat: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            }],
            footprints: None,
        };
        let baked = acc.finish(&page, None);
        assert!(near(baked.ambient[0][0], 2.0 * pi, 1e-4), "{:?}", baked.ambient[0]);
        let v = baked.sh[0][0];
        assert!(v[0].abs() < 0.01 && v[1].abs() < 0.01, "{v:?}");
        // vec = g / (ambient * SH_SCALE) = 1/2 / SH_SCALE.
        assert!(near(v[2], 0.5 / SH_SCALE, 0.05), "{v:?}");
    }

    /// The slim sums are the full L2's: the gradient of the fit over the 9
    /// coefficients, and the luminance's coefficients rebuilt from `g` and
    /// four sums, are what summing all 9 gives.
    #[test]
    fn the_slim_sums_give_the_full_l2_fit() {
        let mut a = Sums::default();
        let mut full = [0.0f32; SH9];
        for i in 0..400 {
            let xi = (i as f32 + 0.5) / 400.0;
            let z = (1.0 - xi).sqrt();
            let r = xi.sqrt();
            let phi = i as f32 * 2.399_963;
            let dir = [r * phi.cos(), r * phi.sin(), z];
            let l = 0.5 + (i % 7) as f32 * 0.3 + 2.0 * dir[0].max(0.0);
            add_to(&mut a, &Sample { dir, radiance: [l; 3], buried: false });
            let y = sh9(dir);
            for k in 0..SH9 {
                full[k] += l * y[k] / z.max(COSINE_FLOOR);
            }
        }
        let k = std::f32::consts::PI / 400.0;
        let full = full.map(|v| v * k);
        let want = fit(&full, 1.0, 1.0);
        let g: V3 = scale(a.grad[0], k);
        for j in 0..3 {
            assert!(near(g[j], want[1 + j], 1e-3), "{g:?} {want:?}");
        }
        // The luminance of grey is the grey: its coefficients come back.
        let cl = luminance_coeffs(g, a.lum_sh.map(|v| v * k));
        for j in [0, 1, 2, 3, 5, 6, 7] {
            assert!(near(cl[j], full[j], 1e-3), "coefficient {j}: {cl:?} {full:?}");
        }
        // Valid samples counted, and the variance of the mean is finite.
        assert!(a.m2 >= 0.0);
    }

    /// Texel validity: a texel two of whose five samples started inside a
    /// wall keeps the mean of the other three, not a mean darkened by two
    /// zeros; one with three of five is invalid, and done.
    #[test]
    fn back_face_samples_are_left_out_of_the_mean() {
        let mut acc = Accumulator::new(2);
        for k in 0..5 {
            acc.add(0, &sample(1.0, k < 2));
            acc.add(1, &sample(1.0, k < 3));
        }
        let pi = std::f32::consts::PI;
        assert_eq!(acc.count(0), 5);
        assert!((acc.ambient(0)[0] - pi).abs() < 1e-5, "{:?}", acc.ambient(0));
        assert!((acc.buried(0) - 0.4).abs() < 1e-6);
        assert!(acc.buried(0) <= crate::finish::BURIED);
        assert!(acc.buried(1) > crate::finish::BURIED);
        // The valid samples agree exactly: no error.
        assert!(acc.standard_error(0) < 1e-6);
        assert!(acc.done(1, -1.0), "an invalid texel takes no more samples");
        assert!(!acc.done(0, -1.0));
    }
}
