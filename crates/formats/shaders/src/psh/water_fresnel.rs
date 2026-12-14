//! The water's mirror weighed by the angle it is seen at
//! (docs/engine/native-render/post/graphics-options.md, "Reflections",
//! "The ocean's Fresnel"): Reflections Full only.
//!
//! [`super::PixelOptions::water_fresnel`] marks the stage whose fetch is
//! the water's planar mirror (the ocean's target `0x15`, read through the
//! bump). The program keeps that fetch (`xps_mirror_refl`, the bump's
//! texel in `xps_mirror_bump`) and, after the final combiner, blends it
//! over the pass's own colour by Schlick's Fresnel term:
//!
//! ```text
//! colour.rgb = mix(retail.rgb, mirror.rgb, F)    F = F0 + (1 - F0) (1 - cos)^k
//! ```
//!
//! `cos` is the angle between the eye ray through the fragment and the
//! water's normal: world z, tilted by the bump's texel times
//! [`Block::tilt`]. A steep view (cos near 1) keeps the retail colour but
//! for `F0`; a grazing one is nearly the mirror. The colour's alpha is the
//! retail one.
//!
//! The eye ray is the fragment's pixel taken back through the view's clip
//! rows ([`eye_rows`]): its world direction is `K (x, y, 1)`, `K` the
//! three rows of [`Block::eye`]. The block is [`BINDING`] in group 0,
//! beside the vertex and pixel uniforms.

/// The block's binding in group 0, after the vertex and pixel uniforms
/// and a stereo program's eye rows (`vsh::EYE_VIEWS_BINDING`).
pub const BINDING: u32 = 3;

/// The reflectance seen straight on, art-directed (physical water is 0.02).
pub const WATER_F0: f32 = 0.04;

/// The exponent of the curve (physical Schlick's is 5). With
/// [`WATER_F0`] it gives about 0.06 at 30 degrees, 0.36 at 65, 0.50 at
/// 72, 0.84 at 85: a player above a lake sees the cliffs. The WGSL's
/// `XPS_MIRROR_K` is this value (`the_wgsl_takes_the_curves_exponent`).
pub const WATER_K: f32 = 2.0;

/// How far the bump's texel tilts the normal: its signed `rg` times this
/// are the normal's world x and y over z 1.
pub const TILT: f32 = 0.5;

/// The Fresnel term, Schlick's form with the exponent [`WATER_K`]:
/// `f0 + (1 - f0) (1 - cos)^k`, for the cosine `cos` of the angle to the
/// normal (clamped to 0..1).
pub fn schlick(f0: f32, cos: f32) -> f32 {
    let m = 1.0 - cos.clamp(0.0, 1.0);
    f0 + (1.0 - f0) * m.powf(WATER_K)
}

/// [`BINDING`]'s bytes: three rows, each a row of the pixel-to-eye-ray
/// matrix with a scalar in `w`, followed by the viewport transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// The rows taking a target pixel `(x, y, 1)` to the world direction
    /// of the eye ray through it ([`eye_rows`]).
    pub eye: [[f32; 3]; 3],
    /// The reflectance seen straight on (row 0's `w`).
    pub f0: f32,
    /// Whether the weight applies (row 1's `w`): false keeps the pass's
    /// own colour, as where the view gives no rows.
    pub on: bool,
    /// The bump's tilt of the normal (row 2's `w`), [`TILT`].
    pub tilt: f32,
    /// Scale and offset from a host fragment to its view's mirror UV.
    pub uv: [f32; 4],
}

impl Block {
    /// The block's size in bytes.
    pub const SIZE: usize = 64;

    /// The block for the view whose eye rows are `eye`, or the one that
    /// keeps the pass's own colour where there are none.
    pub fn water(eye: Option<[[f32; 3]; 3]>) -> Self {
        match eye {
            Some(eye) => Self { eye, f0: WATER_F0, on: true, tilt: TILT, uv: [0.; 4] },
            None => Self { eye: [[0.0; 3]; 3], f0: WATER_F0, on: false, tilt: TILT, uv: [0.; 4] },
        }
    }

    /// The uniform buffer bytes in WGSL member order.
    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let w = [self.f0, if self.on { 1.0 } else { 0.0 }, self.tilt];
        let mut out = [0u8; Self::SIZE];
        for (r, row) in self.eye.iter().enumerate() {
            for (k, v) in row.iter().chain(std::iter::once(&w[r])).enumerate() {
                out[16 * r + 4 * k..16 * r + 4 * k + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        for (dst, value) in out[48..].chunks_exact_mut(4).zip(self.uv) {
            dst.copy_from_slice(&value.to_le_bytes());
        }
        out
    }

    /// The weight the shader gives the mirror at target pixel `p` with
    /// the bump's texel `bump` (`xps_mirror_weight`).
    pub fn weight(&self, p: [f32; 2], bump: [f32; 2]) -> f32 {
        let q = [p[0], p[1], 1.0];
        let d = self.eye.map(|r| r[0] * q[0] + r[1] * q[1] + r[2] * q[2]);
        let n = [bump[0] * self.tilt, bump[1] * self.tilt, 1.0];
        let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let dl = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-20);
        let cos = (d[0] * n[0] + d[1] * n[1] + d[2] * n[2]).abs() / (nl * dl);
        schlick(self.f0, cos)
    }
}

/// The rows taking a target pixel `(x, y, 1)` (the fragment's position,
/// pixel centres at halves) to the world direction of the eye ray
/// through it, for a view whose clip rows are `x`, `y` and `w` (the
/// view's `c[0]`, `c[1]`, `c[3]`, over world positions), whose viewport
/// constants are `c10` and `c11` (clip over w to guest pixels:
/// `ndc * c10.xy + c11.xy`), drawn at `host` pixels for a guest target of
/// `guest`. The direction is scaled so the `w` row of it is 1. `None`
/// where the rows do not make a view (a zero scale, parallel rows).
pub fn eye_rows(x: [f32; 4], y: [f32; 4], w: [f32; 4], c10: [f32; 4], c11: [f32; 4], guest: (u32, u32), host: (u32, u32)) -> Option<[[f32; 3]; 3]> {
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (a, b, f) = ([x[0], x[1], x[2]], [y[0], y[1], y[2]], [w[0], w[1], w[2]]);
    let bf = cross(b, f);
    let det = dot(a, bf);
    let scale = a.iter().chain(&b).chain(&f).fold(0.0f32, |m, v| m.max(v.abs()));
    if !det.is_finite() || det.abs() <= 1e-6 * scale * scale * scale || c10[0] == 0.0 || c10[1] == 0.0 || host.0 == 0 || host.1 == 0 {
        return None;
    }
    // The clip rows' inverse, by columns: (b × f, f × a, a × b) / det.
    let cols = [bf, cross(f, a), cross(a, b)].map(|c| c.map(|v| v / det));
    // The pixel to (ndc.x, ndc.y, 1): host to guest pixels, then the
    // viewport constants undone.
    let sx = guest.0 as f32 / host.0 as f32 / c10[0];
    let sy = guest.1 as f32 / host.1 as f32 / c10[1];
    let ox = -c11[0] / c10[0];
    let oy = -c11[1] / c10[1];
    Some(std::array::from_fn(|r| [cols[0][r] * sx, cols[1][r] * sy, cols[0][r] * ox + cols[1][r] * oy + cols[2][r]]))
}

/// The block and the functions a program with
/// [`super::PixelOptions::water_fresnel`] adds. `xps_mirror_blend` takes
/// the fragment's pixel; the module sets `xps_mirror_refl` and
/// `xps_mirror_bump` at the marked stage.
pub const WGSL: &str = r#"
const XPS_MIRROR_K: f32 = 2.0;

struct XpsMirror {
    // xyz: the rows taking (pixel.x, pixel.y, 1) to the eye ray's world
    // direction. w: F0, 1 where the weight applies, the bump's tilt.
    k0: vec4f,
    k1: vec4f,
    k2: vec4f,
    uv: vec4f,
}
@group(0) @binding(3) var<uniform> xps_mirror: XpsMirror;
var<private> xps_mirror_refl: vec4f;
var<private> xps_mirror_bump: vec2f;

// A point on the reflection plane projects to the same screen pixel in
// both cameras. Only the normal map displaces that lookup.
fn xps_mirror_uv(pixel: vec2f, shift: vec2f, original: vec2f) -> vec2f {
    let uv = xps_mirror.uv;
    if (uv.x <= 0.0 || uv.y <= 0.0) { return original; }
    return clamp(pixel * uv.xy + uv.zw + shift, vec2f(0.0), vec2f(1.0));
}

fn xps_mirror_weight(p: vec2f, bump: vec2f) -> f32 {
    let q = vec3f(p, 1.0);
    let d = vec3f(dot(xps_mirror.k0.xyz, q), dot(xps_mirror.k1.xyz, q), dot(xps_mirror.k2.xyz, q));
    let n = normalize(vec3f(bump * xps_mirror.k2.w, 1.0));
    let c = clamp(abs(dot(d, n)) / max(length(d), 1e-20), 0.0, 1.0);
    let m = 1.0 - c;
    let f0 = xps_mirror.k0.w;
    return f0 + (1.0 - f0) * pow(m, XPS_MIRROR_K);
}

fn xps_mirror_blend(color: vec4f, p: vec2f) -> vec4f {
    if (xps_mirror.k1.w <= 0.5) {
        return color;
    }
    let f = xps_mirror_weight(p, xps_mirror_bump);
    return vec4f(mix(color.rgb, xps_mirror_refl.rgb, f), color.a);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    /// Straight on the weight is F0; it rises with the angle and is 1 at
    /// grazing.
    #[test]
    fn the_weight_runs_from_f0_straight_on_to_one_at_grazing() {
        assert!((schlick(WATER_F0, 1.0) - WATER_F0).abs() < 1e-7);
        assert!((schlick(WATER_F0, 0.0) - 1.0).abs() < 1e-6);
        let at = |deg: f32| schlick(WATER_F0, deg.to_radians().cos());
        let curve: Vec<f32> = [0.0, 30.0, 45.0, 60.0, 65.0, 72.0, 75.0, 85.0, 89.0].iter().map(|&d| at(d)).collect();
        assert!(curve.windows(2).all(|w| w[0] < w[1]), "rises with the angle: {curve:?}");
        // The art-directed targets: dark when steep, the cliffs from a
        // shore's height, nearly a mirror at grazing.
        assert!((0.04..0.07).contains(&at(30.0)), "{}", at(30.0));
        assert!((0.33..0.40).contains(&at(65.0)), "{}", at(65.0));
        assert!((0.47..0.58).contains(&at(72.0)), "{}", at(72.0));
        assert!((0.80..0.90).contains(&at(85.0)), "{}", at(85.0));
        // Out of range cosines clamp.
        assert_eq!(schlick(WATER_F0, 2.0), schlick(WATER_F0, 1.0));
        assert_eq!(schlick(WATER_F0, -1.0), schlick(WATER_F0, 0.0));
    }

    /// The shader's exponent is the CPU's.
    #[test]
    fn the_wgsl_takes_the_curves_exponent() {
        assert!(WGSL.contains(&format!("const XPS_MIRROR_K: f32 = {WATER_K:?};")));
    }

    #[test]
    fn the_block_lays_its_rows_and_scalars_out_as_the_shader_reads_them() {
        let b = Block { eye: [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]], f0: 0.04, on: true, tilt: 0.5, uv: [0.5, 0.25, 0., -1.] };
        let bytes = b.to_bytes();
        let f = |i: usize| f32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap());
        assert_eq!((0..12).map(f).collect::<Vec<_>>(), [1.0, 2.0, 3.0, 0.04, 4.0, 5.0, 6.0, 1.0, 7.0, 8.0, 9.0, 0.5]);
        assert_eq!([f(12), f(13), f(14), f(15)], b.uv);
        assert_eq!(Block::water(None).to_bytes()[28..32], 0f32.to_le_bytes(), "no rows: off");
    }

    /// A camera at the origin looking down +y, z up, 90 degrees both ways,
    /// on a 100 by 100 guest view drawn at 200 by 200: a point's pixel goes
    /// back to its direction.
    #[test]
    fn a_pixel_goes_back_to_the_ray_through_it() {
        // clip x = x, clip y = z, w = y (tan 45 = 1).
        let (x, y, w) = ([1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 1.0, 0.0, 0.0]);
        let (c10, c11) = ([50.0, -50.0, 0.0, 0.0], [50.5, 50.5, 0.0, 0.0]);
        let k = eye_rows(x, y, w, c10, c11, (100, 100), (200, 200)).unwrap();
        for p in [[0.3f32, 2.0, -0.5], [-1.0, 4.0, 1.5], [0.0, 1.0, 0.0]] {
            let ndc = [p[0] / p[1], p[2] / p[1]];
            let guest = [ndc[0] * c10[0] + c11[0], ndc[1] * c10[1] + c11[1]];
            let host = [guest[0] * 2.0, guest[1] * 2.0];
            let d = k.map(|r| r[0] * host[0] + r[1] * host[1] + r[2]);
            for i in 0..3 {
                assert!((d[i] - p[i] / p[1]).abs() < 1e-4, "{p:?} -> {d:?}");
            }
        }
        assert!(eye_rows(x, x, w, c10, c11, (100, 100), (200, 200)).is_none(), "parallel rows");
        assert!(eye_rows(x, y, w, [0.0; 4], c11, (100, 100), (200, 200)).is_none(), "no viewport");
    }

    /// Looking straight down the weight is F0; along the water nearly 1.
    #[test]
    fn the_blocks_weight_follows_the_view() {
        let down = Block::water(Some([[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, -1.0]]));
        assert!((down.weight([10.0, 10.0], [0.0, 0.0]) - WATER_F0).abs() < 1e-6);
        let along = Block::water(Some([[0.0, 0.0, 1.0], [0.0, 0.0, 0.0], [0.0, 0.0, -0.01]]));
        assert!(along.weight([0.0, 0.0], [0.0, 0.0]) > 0.9);
        // A bump that tilts the normal toward the ray lowers the weight.
        assert!(along.weight([0.0, 0.0], [1.0, 0.0]) < along.weight([0.0, 0.0], [0.0, 0.0]));
    }
}
