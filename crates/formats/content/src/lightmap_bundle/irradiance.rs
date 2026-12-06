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

use super::{Basis, Bundle, HALO2_VECTOR_SCALE, SHADE_SPREAD, f16_unpack, rgb9e5_unpack, snorm8_unpack};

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

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn sub_scaled(a: [f32; 3], k: f32, b: [f32; 3]) -> [f32; 3] {
    [a[0] - k * b[0], a[1] - k * b[1], a[2] - k * b[2]]
}

/// The live sun in a texel's tangent frame, with the baked `V`
/// (docs/rewrites/native-render/lighting/live-sun-facing.md, "The
/// facing"): the CPU reference of `shaders::psh`'s `xps_lm_live_sun`, which
/// Lighting Dynamic's arm hands [`Sample::irradiance`] as the sun in place
/// of the stored one.
///
/// `stored` is the sun layer's texel (`baked` in the tangent frame, and
/// `V`), `baked` the world direction towards the sun the layer was baked
/// with ([`super::Sun::direction`]), `live` the sun drawn now, `normal` the
/// surface's geometric normal in world space and `to_eye` a vector from
/// the surface towards the eye, which picks the normal's side. The world
/// frame (the normal, `baked` along the surface) maps onto the tangent
/// frame (`z`, `stored.xy`) right-handed and carries `live` across; its
/// `z` is `dot(live, normal)`, so a face turned from the live sun takes
/// none of it. A zero normal or live sun keeps `stored`.
pub fn live_sun(stored: [f32; 4], baked: [f32; 3], live: [f32; 3], normal: [f32; 3], to_eye: [f32; 3]) -> [f32; 4] {
    let nl = dot(normal, normal).sqrt();
    if nl < 1e-12 || dot(live, live) < 0.25 {
        return stored;
    }
    let mut n = normal.map(|c| c / nl);
    if dot(n, to_eye) < 0.0 {
        n = n.map(|c| -c);
    }
    let a = dot(live, n);
    let pl = sub_scaled(live, a, n);
    let pd = sub_scaled(baked, dot(baked, n), n);
    let st = [stored[0], stored[1]];
    let (pd2, st2) = (dot(pd, pd), st[0] * st[0] + st[1] * st[1]);
    if pd2 < 1e-8 || st2 < 1e-8 {
        // The bake's sun stood on the normal: no azimuth to carry, so the
        // live sun's tilt goes along the tangent's x.
        return [dot(pl, pl).sqrt(), 0.0, a, stored[3]];
    }
    let e2 = pd.map(|c| c / pd2.sqrt());
    let e3 = cross(n, e2);
    let t2 = [st[0] / st2.sqrt(), st[1] / st2.sqrt()];
    let t3 = [-t2[1], t2[0]];
    let (b, c) = (dot(pl, e2), dot(pl, e3));
    [b * t2[0] + c * t3[0], b * t2[1] + c * t3[1], a, stored[3]]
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

/// `smoothstep(a, b, x)` as WGSL has it.
pub fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The `t` in `0..=1` whose `3 t^2 - 2 t^3` is `v` (clamped to `0..=1`).
pub fn inverse_smoothstep(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    0.5 - ((1.0 - 2.0 * v).asin() / 3.0).sin()
}

/// The shade the arm draws from a `shade` texel's `[d, p]`, both in `0..=1`
/// (lighting-tiers.md, "The arm"): `sd = (d - 0.5) * 2 * SPREAD` shade
/// texels, lit side positive, `half = max(p * SPREAD * edge, floor)`, and
/// `smoothstep(-half, half, sd)`. `edge` is the tier's (1 at Retail);
/// `floor` is the screen pixel's half footprint in shade texels
/// (`0.5 * fwidth(uv * shade_size)`). A half of 0 is a step at the edge.
pub fn shade_of(dp: [f32; 2], edge: f32, floor: f32) -> f32 {
    let sd = (dp[0] - 0.5) * 2.0 * SHADE_SPREAD;
    let half = (dp[1] * SHADE_SPREAD * edge).max(floor);
    if half > 0.0 {
        smoothstep(-half, half, sd)
    } else if sd > 0.0 {
        1.0
    } else if sd < 0.0 {
        0.0
    } else {
        0.5
    }
}

/// The `[d, p]` of a soft texel, one whose edge is wider than the layer
/// resolves: `p` at `SPREAD` and the `d` that [`shade_of`] (edge 1, no
/// floor) turns into visibility `v`.
pub fn soft_texel(v: f32) -> [f32; 2] {
    [inverse_smoothstep(v), 1.0]
}

/// A `shade` texel's stored bytes as `[d, p]` in `0..=1`.
pub fn unorm_pair(t: [u8; 2]) -> [f32; 2] {
    t.map(|b| f32::from(b) / 255.0)
}

/// `[d, p]` in `0..=1` as `Rg8Unorm` stores it, to the nearest step.
pub fn unorm_pack(dp: [f32; 2]) -> [u8; 2] {
    dp.map(|v| if v.is_nan() { 0 } else { (v.clamp(0.0, 1.0) * 255.0).round() as u8 })
}

impl Bundle {
    /// Sun `sun`'s `[d, p]` on `page` at page coordinates `uv` (`[0, 1]`
    /// over the page), filtered bilinearly over mip 0 of the shade layer
    /// as the arm's sampler does, clamped at the crop's edge; `None` where
    /// the page has no shade layer or no such sun.
    pub fn shade_at(&self, page: u32, sun: usize, uv: [f32; 2]) -> Option<[f32; 2]> {
        let p = self.pages.iter().find(|p| p.index == page)?;
        let s = p.shade.as_ref()?;
        let layer = s.mips.first()?.get(sun)?;
        let at = |x: u32, y: u32| unorm_pair(layer[(y * s.width + x) as usize]);
        if (s.width, s.height) == (1, 1) {
            return Some(at(0, 0));
        }
        let density = s.width / s.crop[2].max(1);
        let d = density as f32;
        let coord = |k: usize, size: u32, origin: u32, n: u32| {
            let texel = uv[k] * size as f32;
            ((texel - origin as f32) * d - 0.5).clamp(0.0, (n - 1) as f32)
        };
        let (x, y) = (coord(0, p.width, s.crop[0], s.width), coord(1, p.height, s.crop[1], s.height));
        let (x0, y0) = (x.floor() as u32, y.floor() as u32);
        let (x1, y1) = ((x0 + 1).min(s.width - 1), (y0 + 1).min(s.height - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let lerp = |a: [f32; 2], b: [f32; 2], f: f32| [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
        Some(lerp(lerp(at(x0, y0), at(x1, y0), fx), lerp(at(x0, y1), at(x1, y1), fx), fy))
    }

    /// The shade the arm draws for sun `sun` on `page` at page coordinates
    /// `uv`: [`shade_of`] the filtered `[d, p]`, or, for a page with no
    /// shade layer, the baked `V` of the page texel `uv` is in (`sun.w`,
    /// which a one-texel layer returns). `None` for a page or sun the
    /// bundle does not have.
    pub fn drawn_shade(&self, page: u32, sun: usize, uv: [f32; 2], edge: f32, floor: f32) -> Option<f32> {
        if let Some(dp) = self.shade_at(page, sun, uv) {
            return Some(shade_of(dp, edge, floor));
        }
        let p = self.pages.iter().find(|p| p.index == page)?;
        let layer = p.mips.first()?.suns.get(sun)?;
        let texel = |k: usize, n: u32| ((uv[k] * n as f32).floor().max(0.0) as u32).min(n - 1);
        let i = (texel(1, p.height) * p.width + texel(0, p.width)) as usize;
        Some(snorm8_unpack(layer.get(i)?[3]))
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

#[cfg(test)]
mod live_sun_tests {
    use super::*;

    fn unit(v: [f32; 3]) -> [f32; 3] {
        let l = dot(v, v).sqrt();
        v.map(|c| c / l)
    }

    /// A floor texel (world normal +z) whose tangent frame is world x and y
    /// turned 30 degrees about z, right-handed, baked with the sun at
    /// `to_sun`, `V` 0.75.
    fn floor(to_sun: [f32; 3]) -> [f32; 4] {
        let (s, c) = 30f32.to_radians().sin_cos();
        let (t, b) = ([c, s, 0.0], [-s, c, 0.0]);
        [dot(to_sun, t), dot(to_sun, b), to_sun[2], 0.75]
    }

    fn texel(sun: [f32; 4]) -> Sample {
        Sample::Halo2 { ambient: [0.1; 3], vectors: [[0.0; 3]; 3], suns: vec![sun] }
    }

    const UP: [f32; 3] = [0.0, 0.0, 1.0];
    const EYE: [f32; 3] = [0.0, 0.0, 10.0];

    #[test]
    fn the_baked_sun_gives_the_stored_texel_back() {
        let baked = unit([0.3, -0.5, 0.8]);
        let stored = floor(baked);
        let got = live_sun(stored, baked, baked, UP, EYE);
        for i in 0..4 {
            assert!((got[i] - stored[i]).abs() < 1e-5, "{got:?} {stored:?}");
        }
    }

    #[test]
    fn two_live_suns_shade_the_same_texel_and_normal_differently() {
        let baked = unit([0.3, -0.5, 0.8]);
        let stored = floor(baked);
        // A bump normal in the tangent frame, leaning along the tangent.
        let n = unit([0.4, 0.0, 0.9]);
        let k = [[1.0, 0.9, 0.8]];
        let shade = |live: [f32; 3]| texel(live_sun(stored, baked, live, UP, EYE)).irradiance(n, &k);
        let high = shade([0.0, 0.0, 1.0]);
        let low = shade(unit([1.0, 0.0, 0.2]));
        let behind = shade(unit([-1.0, 0.0, 0.2]));
        assert!((high[0] - low[0]).abs() > 0.05, "{high:?} {low:?}");
        assert!((low[0] - behind[0]).abs() > 0.05, "{low:?} {behind:?}");
    }

    #[test]
    fn the_live_sun_carries_into_the_tangent_frame() {
        let baked = unit([0.3, -0.5, 0.8]);
        let stored = floor(baked);
        // The live sun's tangent coordinates are its dots with the bake's
        // frame, which the arm never sees.
        for live in [unit([1.0, 0.0, 0.2]), unit([-0.4, 0.7, 0.3]), unit([0.0, -1.0, 0.05])] {
            let want = floor(live);
            let got = live_sun(stored, baked, live, UP, EYE);
            for i in 0..3 {
                assert!((got[i] - want[i]).abs() < 1e-5, "{live:?}: {got:?} against {want:?}");
            }
        }
    }

    #[test]
    fn a_wall_the_sun_turns_onto_lights_up() {
        // A wall facing +x, its tangent frame (y, z, x), baked with the sun
        // behind it: in shade.
        let wall = [1.0, 0.0, 0.0];
        let frame = |d: [f32; 3]| [d[1], d[2], d[0], 1.0];
        let baked = unit([-0.6, 0.2, 0.7]);
        let stored = frame(baked);
        let k = [[1.0; 3]];
        let flat = [0.0, 0.0, 1.0];
        let eye = [5.0, 0.0, 1.0];
        let front = unit([0.6, 0.2, 0.7]);
        let before = texel(live_sun(stored, baked, baked, wall, eye)).irradiance(flat, &k);
        let after = texel(live_sun(stored, baked, front, wall, eye)).irradiance(flat, &k);
        assert!(before[0] < 0.1 + 1e-5, "{before:?}");
        assert!(after[0] > 0.1 + 0.5, "{after:?}");
        // The normal's side is the eye's, not the triangle's winding.
        let flipped = texel(live_sun(stored, baked, front, wall.map(|c: f32| -c), eye)).irradiance(flat, &k);
        assert_eq!(after, flipped);
    }

    #[test]
    fn no_normal_or_no_live_sun_keeps_the_baked_facing() {
        let baked = unit([0.3, -0.5, 0.8]);
        let stored = floor(baked);
        assert_eq!(live_sun(stored, baked, [1.0, 0.0, 0.0], [0.0; 3], EYE), stored);
        assert_eq!(live_sun(stored, baked, [0.0; 3], UP, EYE), stored);
    }
}
