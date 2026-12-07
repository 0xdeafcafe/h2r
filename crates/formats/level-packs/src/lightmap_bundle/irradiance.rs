//! The CPU reference of the lighting arm's evaluator: the irradiance a
//! bundle texel gives a normal, in either basis
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "The evaluator";
//! Halo 3's maths is docs/games/h3/lighting.md). `shaders::psh::LIGHTMAP_WGSL`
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

/// Hazel's non-linear L1 (docs/engine/native-render/notes/2026-12-07-research-directional-lightmaps.md,
/// C6): the linear `r0 + 2 r1 . n` rebuilt as
/// `r0 (a + (1 - a) (p + 1) q^p)` with `q = (1 + r1hat . n) / 2`,
/// `p = 1 + 2 rho`, `a = (1 - rho) / (1 + rho)` and `rho = |r1| / r0` held
/// to 1. Never negative; its mean over the sphere is `r0`, the linear
/// form's; at small `rho` its slope is the linear form's. A mean at or
/// under zero has no ratio: the clamped linear form.
/// `xps_lm_hazel` in `shaders::psh::LIGHTMAP_WGSL` is the same function.
pub fn hazel(r0: f32, r1: [f32; 3], n: [f32; 3]) -> f32 {
    let l = dot(r1, r1).sqrt();
    if r0 <= 1e-6 {
        return (r0 + 2.0 * dot(r1, n)).max(0.0);
    }
    if l < 1e-6 {
        return r0;
    }
    let rho = (l / r0).min(1.0);
    let p = 1.0 + 2.0 * rho;
    let a = (1.0 - rho) / (1.0 + rho);
    let q = (0.5 + 0.5 * dot(r1, n) / l).clamp(0.0, 1.0);
    r0 * (a + (1.0 - a) * (p + 1.0) * q.powf(p))
}

/// A Halo 2 channel's irradiance in Hazel's form: its linear form is
/// `A + g . (n - z)` with `A` the `ambient` (`E(z)`) and `g = A s vec`, so
/// the mean `r0 = A - g_z` and `r1 = g / 2` (the bundle stores no L0 of
/// its own).
pub fn halo2_soft(ambient: f32, vector: [f32; 3], n: [f32; 3]) -> f32 {
    let g = vector.map(|v| ambient * HALO2_VECTOR_SCALE * v);
    hazel(ambient - g[2], g.map(|v| 0.5 * v), n)
}

impl Sample {
    /// The irradiance on unit `normal` (the basis's frame: tangent for
    /// Halo 2, world for Halo 3). `sun_colours[i]` is sun `i`'s colour
    /// times power (`k`), the scene's; a sun past the slice adds nothing.
    /// Halo 2's suns are shaded by their baked `V` (Retail). Halo 2's
    /// vectors are linear: [`Sample::irradiance_look`] with `soft` false.
    pub fn irradiance(&self, normal: [f32; 3], sun_colours: &[[f32; 3]]) -> [f32; 3] {
        self.irradiance_look(normal, sun_colours, false)
    }

    /// [`Sample::irradiance`], with Halo 2's vectors as Hazel's non-linear
    /// L1 ([`halo2_soft`]) where `soft` (Evolved and Dynamic); Retail is
    /// linear. Not read for Halo 3.
    pub fn irradiance_look(&self, normal: [f32; 3], sun_colours: &[[f32; 3]], soft: bool) -> [f32; 3] {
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
                    if soft {
                        halo2_soft(ambient[c], vectors[c], normal)
                    } else {
                        ambient[c] * (1.0 + HALO2_VECTOR_SCALE * dot(vectors[c], off))
                    }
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
/// (docs/engine/native-render/lighting/live-sun-facing.md, "The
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
    live_sun_on(stored, baked, live, normal, normal, to_eye)
}

/// [`live_sun`] with the frame about `normal`, the texel's smooth shading
/// normal (the `.h2lb`'s `texel_normal`, the normal the bake's tangent
/// frame is about), on the side of the geometric normal `side` the eye
/// sees. Lit on the smooth normal, the facets of a faceted surface take
/// the live sun as one smooth surface: the facing never steps at a
/// triangle's edge (live-sun-facing.md, "The facing"). A zero `side`
/// takes `normal`'s side from the eye too.
pub fn live_sun_on(stored: [f32; 4], baked: [f32; 3], live: [f32; 3], normal: [f32; 3], side: [f32; 3], to_eye: [f32; 3]) -> [f32; 4] {
    let nl = dot(normal, normal).sqrt();
    if nl < 1e-12 || dot(live, live) < 0.25 {
        return stored;
    }
    let mut n = normal.map(|c| c / nl);
    let mut s = if dot(side, side) > 0.0 { side } else { n };
    if dot(s, to_eye) < 0.0 {
        s = s.map(|c| -c);
    }
    if dot(n, s) < 0.0 {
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

/// A texel's tangent frame in world space: what a [`Sample::Halo2`]'s
/// vectors and suns are stored about (the bake's receivers: the tangent
/// along the lightmap's `u`, `bitangent = cross(normal, tangent) * w`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub tangent: [f32; 3],
    pub bitangent: [f32; 3],
    pub normal: [f32; 3],
}

impl Frame {
    /// The frame about world `+z`: a floor's.
    pub const UP: Self = Self { tangent: [1.0, 0.0, 0.0], bitangent: [0.0, 1.0, 0.0], normal: [0.0, 0.0, 1.0] };

    /// A vector in this frame, in world space.
    pub fn to_world(&self, v: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|k| self.tangent[k] * v[0] + self.bitangent[k] * v[1] + self.normal[k] * v[2])
    }
}

/// The one common form of the light at a point
/// (docs/engine/native-render/lighting/gpu-lightmaps.md, "Other games"):
/// world-space linear SH a colour channel (`L00`, `L1-1`, `L10`, `L11`)
/// with one dominant light folded in, and that light's intensity, as a
/// Halo 3 texel holds it. Every bundle's texel converts to it
/// ([`Sample::world_sh`]), so an object probe, a Halo 3 family's page and
/// our bake of a converted level read one form, whichever bundle the
/// Lighting row draws.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorldSh {
    pub sh: [[f32; 3]; 4],
    pub dominant: [f32; 3],
}

impl WorldSh {
    /// The irradiance on unit world `normal`: Halo 3's evaluator
    /// ([`Sample::irradiance`] of a [`Sample::Halo3`]).
    pub fn irradiance(&self, normal: [f32; 3]) -> [f32; 3] {
        Sample::Halo3 { sh: self.sh, dominant: self.dominant }.irradiance(normal, &[])
    }

    /// The four layers a Halo 3 texel and a probe hold: `rgb` coefficient
    /// `k`, `w` of the first three the dominant light's red, green, blue.
    pub fn layers(&self) -> [[f32; 4]; 4] {
        std::array::from_fn(|k| {
            let w = if k < 3 { self.dominant[k] } else { 0.0 };
            [self.sh[k][0], self.sh[k][1], self.sh[k][2], w]
        })
    }

    /// The form of a texel's or a probe's four layers ([`Self::layers`]).
    pub fn from_layers(l: [[f32; 4]; 4]) -> Self {
        Self { sh: l.map(|v| [v[0], v[1], v[2]]), dominant: [l[0][3], l[1][3], l[2][3]] }
    }

    /// Adds `colour` arriving from unit world direction `to_light` as the
    /// dominant light, `colour * max(0, n·d)` on a normal `n`, its
    /// projection folded into the SH as Halo 3 stores it.
    fn add_dominant(&mut self, to_light: [f32; 3], colour: [f32; 3]) {
        let d = colour.map(|c| c / (std::f32::consts::PI * HALO3_DOMINANT));
        let y = [SH_Y0, -SH_Y1 * to_light[1], SH_Y1 * to_light[2], -SH_Y1 * to_light[0]];
        for k in 0..4 {
            for c in 0..3 {
                self.sh[k][c] += y[k] * d[c];
            }
        }
        for c in 0..3 {
            self.dominant[c] += d[c];
        }
    }

    /// Adds irradiance `e0 + dot(w, n)` per channel on world normal `n`.
    fn add_linear(&mut self, e0: [f32; 3], w: [[f32; 3]; 3]) {
        for c in 0..3 {
            self.sh[0][c] += e0[c] / SH_E0;
            self.sh[1][c] -= w[c][1] / SH_E1;
            self.sh[2][c] += w[c][2] / SH_E1;
            self.sh[3][c] -= w[c][0] / SH_E1;
        }
    }
}

impl Sample {
    /// The texel in the common form ([`WorldSh`]). A [`Sample::Halo3`] is
    /// it already. A [`Sample::Halo2`] needs its texel's `frame`: its
    /// ambient and vectors become the linear SH exactly, its first sun
    /// (`sun_colours[0]` times the baked `V`) the dominant light, and any
    /// later sun its clamped cosine's linear part, `k V (1/4 + n·d / 2)`.
    /// Halo 3's evaluator takes the dominant direction from the SH's
    /// luminance: the sun's exactly where the sun is the texel's only
    /// directional light, near it where the sun dominates (**S**).
    /// `None` for a Halo 2 texel with no frame.
    pub fn world_sh(&self, frame: Option<&Frame>, sun_colours: &[[f32; 3]]) -> Option<WorldSh> {
        match self {
            Self::Halo3 { sh, dominant } => Some(WorldSh { sh: *sh, dominant: *dominant }),
            Self::Halo2 { ambient, vectors, suns } => {
                let f = frame?;
                let mut out = WorldSh::default();
                // a (1 + s v·(n - z)) = a (1 - s v_z) + dot(a s F v, n_world)
                let e0: [f32; 3] = std::array::from_fn(|c| ambient[c] * (1.0 - HALO2_VECTOR_SCALE * vectors[c][2]));
                let w: [[f32; 3]; 3] =
                    std::array::from_fn(|c| f.to_world(vectors[c]).map(|v| v * ambient[c] * HALO2_VECTOR_SCALE));
                out.add_linear(e0, w);
                let mut first = true;
                for (sun, k) in suns.iter().zip(sun_colours) {
                    let Some(to_sun) = unit_of(f.to_world([sun[0], sun[1], sun[2]])) else { continue };
                    let kv = k.map(|c| c * sun[3].max(0.0));
                    if first {
                        out.add_dominant(to_sun, kv);
                        first = false;
                    } else {
                        let half: [[f32; 3]; 3] = std::array::from_fn(|c| to_sun.map(|d| 0.5 * kv[c] * d));
                        out.add_linear(kv.map(|c| 0.25 * c), half);
                    }
                }
                Some(out)
            }
        }
    }
}

fn unit_of(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(v, v).sqrt();
    (l > 1e-6 && l.is_finite()).then(|| v.map(|c| c / l))
}

#[cfg(test)]
mod hazel_tests {
    use super::*;

    fn sphere() -> Vec<[f32; 3]> {
        // A Fibonacci sphere: near-uniform.
        let n = 4000;
        (0..n)
            .map(|i| {
                let z = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
                let r = (1.0 - z * z).sqrt();
                let phi = i as f32 * 2.399_963;
                [r * phi.cos(), r * phi.sin(), z]
            })
            .collect()
    }

    /// Never negative, whatever the ratio (even past the linear form's
    /// limit), and its mean over the sphere is `r0`.
    #[test]
    fn hazel_is_never_negative_and_keeps_the_energy() {
        for (r0, r1) in [(1.0, [0.0, 0.0, 0.0]), (1.0, [0.3, 0.2, -0.4]), (1.0, [0.0, 0.0, 0.9]), (2.0, [0.0, 1.9, 0.6]), (0.5, [3.0, 0.0, 0.0])] {
            let (mut sum, mut min) = (0.0, f32::MAX);
            for n in sphere() {
                let e = hazel(r0, r1, n);
                sum += e;
                min = min.min(e);
            }
            assert!(min >= 0.0, "r0 {r0} r1 {r1:?}: min {min}");
            let rho = (dot(r1, r1).sqrt() / r0).min(1.0);
            // The mean is r0 (the held ratio does not change it).
            let mean = sum / sphere().len() as f32;
            assert!((mean - r0).abs() < 0.01 * r0, "r0 {r0} r1 {r1:?} rho {rho}: mean {mean}");
        }
    }

    /// With no vector it is the flat ambient, the linear form's; a small
    /// vector agrees with the linear form to first order.
    #[test]
    fn hazel_matches_linear_where_the_vector_is_small_or_zero() {
        for n in sphere().into_iter().step_by(97) {
            assert_eq!(hazel(1.7, [0.0; 3], n), 1.7);
            let r1 = [0.002, -0.001, 0.003];
            let linear = 1.7 + 2.0 * dot(r1, n);
            assert!((hazel(1.7, r1, n) - linear).abs() < 1e-4, "{n:?}");
        }
    }

    /// Retail's vectors stay linear; Evolved's and Dynamic's are Hazel's,
    /// and a vector the linear form takes negative is not.
    #[test]
    fn the_look_picks_the_evaluator() {
        let s = Sample::Halo2 { ambient: [1.0; 3], vectors: [[0.5, 0.0, 0.0]; 3], suns: Vec::new() };
        let n = [-1.0, 0.0, 0.0];
        assert!(s.irradiance(n, &[])[0] < 0.0, "the linear form rings negative");
        assert_eq!(s.irradiance(n, &[]), s.irradiance_look(n, &[], false));
        let soft = s.irradiance_look(n, &[], true);
        assert!(soft.iter().all(|e| *e >= 0.0), "{soft:?}");
    }
}

#[cfg(test)]
mod world_sh_tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3], tol: f32) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol * (1.0 + y.abs()))
    }

    /// A tilted texel frame: tangent and bitangent about a normal that
    /// leans off `+z`.
    fn tilted() -> Frame {
        let n = unit_of([0.3, -0.2, 0.93]).unwrap();
        let t = unit_of(cross([0.0, 1.0, 0.0], n)).unwrap();
        Frame { tangent: t, bitangent: cross(n, t), normal: n }
    }

    fn normals() -> Vec<[f32; 3]> {
        [[0.0, 0.0, 1.0], [1.0, 0.0, 0.2], [-0.4, 0.8, 0.5], [0.1, -0.9, 0.3], [0.5, 0.5, -0.2]]
            .into_iter()
            .map(|n| unit_of(n).unwrap())
            .collect()
    }

    /// Our Halo 2 texel with no sun is the common form exactly: the same
    /// irradiance on every normal, the Halo 2 one in its tangent frame,
    /// the common one in the world.
    #[test]
    fn a_halo2_texel_without_a_sun_converts_exactly() {
        let f = tilted();
        let s = Sample::Halo2 {
            ambient: [0.6, 0.4, 0.3],
            vectors: [[0.05, -0.02, 0.1], [0.0, 0.08, 0.03], [-0.06, 0.01, 0.02]],
            suns: Vec::new(),
        };
        let w = s.world_sh(Some(&f), &[]).unwrap();
        for nt in normals() {
            let (got, want) = (w.irradiance(f.to_world(nt)), s.irradiance(nt, &[]));
            assert!(close(got, want, 1e-4), "{nt:?}: {got:?} against {want:?}");
        }
        let flat = Sample::Halo2 { ambient: [1.0; 3], vectors: [[0.0; 3]; 3], suns: Vec::new() };
        assert_eq!(flat.world_sh(None, &[]), None, "a Halo 2 texel needs its frame");
    }

    /// A texel lit by its sun alone: the sun becomes the dominant light,
    /// Halo 3's evaluator finds its direction, and the light on every
    /// normal is the Halo 2 texel's.
    #[test]
    fn a_sun_alone_becomes_the_dominant_light() {
        let f = tilted();
        let to_sun = unit_of([0.4, 0.2, 0.89]).unwrap();
        let s = Sample::Halo2 { ambient: [0.0; 3], vectors: [[0.0; 3]; 3], suns: vec![[to_sun[0], to_sun[1], to_sun[2], 0.75]] };
        let k = [[2.0, 1.8, 1.5]];
        let w = s.world_sh(Some(&f), &k).unwrap();
        let d = dominant_direction(&w.sh).unwrap();
        assert!(close(d, f.to_world(to_sun), 1e-4), "{d:?}");
        for nt in normals() {
            let (got, want) = (w.irradiance(f.to_world(nt)), s.irradiance(nt, &k));
            assert!(close(got, want, 1e-3), "{nt:?}: {got:?} against {want:?}");
        }
    }

    /// The one probe seam: a Halo 3 texel is its own common form and its
    /// layers round trip; a Halo 2 texel of the same light on a floor
    /// (its ambient alone) answers with the same light on every normal
    /// the form's linear part reaches.
    #[test]
    fn every_basis_answers_in_the_one_form() {
        let h3 = Sample::Halo3 { sh: [[0.5, 0.4, 0.3], [0.0; 3], [0.0; 3], [0.0; 3]], dominant: [0.0; 3] };
        let a = h3.world_sh(None, &[]).unwrap();
        assert_eq!(WorldSh::from_layers(a.layers()), a);
        let e = a.irradiance([0.0, 0.0, 1.0]);
        let h2 = Sample::Halo2 { ambient: e, vectors: [[0.0; 3]; 3], suns: Vec::new() };
        let b = h2.world_sh(Some(&Frame::UP), &[]).unwrap();
        for n in normals() {
            assert!(close(a.irradiance(n), b.irradiance(n), 1e-4), "{n:?}");
        }
    }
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

    /// Two facets of one gently curved floor, tilted 15 degrees either way
    /// about y, share the smooth normal +z. Lit on their own geometric
    /// normals they take a low sun from +x differently, a step at their
    /// edge; lit on the smooth normal (the side still the geometric one's)
    /// both draw the same facing, the floor's.
    #[test]
    fn facets_lit_on_the_smooth_normal_take_the_sun_alike() {
        let baked = unit([0.3, -0.5, 0.8]);
        let stored = floor(baked);
        let (s, c) = 15f32.to_radians().sin_cos();
        let (a, b) = ([s, 0.0, c], [-s, 0.0, c]);
        let live = unit([1.0, 0.0, 0.6]);
        let k = [[1.0; 3]];
        let lit = |n: [f32; 3], side: [f32; 3]| texel(live_sun_on(stored, baked, live, n, side, EYE)).irradiance(UP, &k)[0];
        let (fa, fb) = (lit(a, a), lit(b, b));
        assert!((fa - fb).abs() > 0.1, "on the facets' own normals they step: {fa} {fb}");
        let (sa, sb) = (lit(UP, a), lit(UP, b));
        assert!((sa - sb).abs() < 1e-6, "on the smooth normal they agree: {sa} {sb}");
        let want = texel(live_sun(stored, baked, live, UP, EYE)).irradiance(UP, &k)[0];
        assert!((sa - want).abs() < 1e-6, "and draw the floor's facing: {sa} {want}");
        // The smooth normal stored with the winding's other sign still
        // faces the eye's side of the facet.
        assert!((lit(UP.map(|c: f32| -c), a) - sa).abs() < 1e-6);
        // With the side equal to the normal it is live_sun.
        assert_eq!(live_sun_on(stored, baked, live, a, a, EYE), live_sun(stored, baked, live, a, EYE));
    }

    #[test]
    fn no_normal_or_no_live_sun_keeps_the_baked_facing() {
        let baked = unit([0.3, -0.5, 0.8]);
        let stored = floor(baked);
        assert_eq!(live_sun(stored, baked, [1.0, 0.0, 0.0], [0.0; 3], EYE), stored);
        assert_eq!(live_sun(stored, baked, [0.0; 3], UP, EYE), stored);
    }
}
