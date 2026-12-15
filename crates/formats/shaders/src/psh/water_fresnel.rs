//! The ocean's projected mirror (docs/engine/native-render/post/graphics-options.md,
//! "Reflections", "The ocean's mirror"), and the art-directed Fresnel
//! curve Halo 3's water takes under Reflections Full.
//!
//! [`super::PixelOptions::water_fresnel`] marks the stage whose fetch is
//! the ocean's planar mirror (target `0x15`, read through the bump). Under
//! Planar and Full the mirror is drawn from the view's own camera
//! reflected about the water, so the program reads it at the fragment's
//! own pixel (a point on the plane lands on the same pixel in both
//! cameras) moved by the bump's offset alone ([`Block`], `xps_mirror_uv`).
//! The fetch stays in its stage: the retail combiners weigh it (the
//! Fresnel ramp's alpha times the water plane's alpha) and the final
//! combiner fogs it, as retail does with its sky in the target.

/// The block's binding in group 0, after the vertex and pixel uniforms
/// and a stereo program's eye rows (`vsh::EYE_VIEWS_BINDING`).
pub const BINDING: u32 = 3;

/// The reflectance seen straight on of Halo 3's water under Reflections
/// Full, art-directed (physical water is 0.02).
pub const WATER_F0: f32 = 0.04;

/// The exponent of Halo 3's Full curve (physical Schlick's is 5). With
/// [`WATER_F0`] it gives about 0.06 at 30 degrees, 0.36 at 65, 0.50 at
/// 72, 0.84 at 85. `water.wgsl`'s `WATER_FULL_K` is this value.
pub const WATER_K: f32 = 2.0;

/// The Fresnel term, Schlick's form with the exponent [`WATER_K`]:
/// `f0 + (1 - f0) (1 - cos)^k`, for the cosine `cos` of the angle to the
/// normal (clamped to 0..1).
pub fn schlick(f0: f32, cos: f32) -> f32 {
    let m = 1.0 - cos.clamp(0.0, 1.0);
    f0 + (1.0 - f0) * m.powf(WATER_K)
}

/// [`BINDING`]'s bytes: the scale and offset taking a host fragment to
/// its view's mirror coordinates. A scale of zero (a view whose viewport
/// constants make no window) keeps the stage's own coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Block {
    pub uv: [f32; 4],
}

impl Block {
    /// The block's size in bytes.
    pub const SIZE: usize = 16;

    /// The uniform buffer bytes in WGSL member order.
    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let mut out = [0u8; Self::SIZE];
        for (dst, value) in out.chunks_exact_mut(4).zip(self.uv) {
            dst.copy_from_slice(&value.to_le_bytes());
        }
        out
    }

    /// Whether the block moves the fetch onto the view's mirror.
    pub fn on(&self) -> bool {
        self.uv[0] > 0.0 && self.uv[1] > 0.0
    }
}

/// The block and the function a program with
/// [`super::PixelOptions::water_fresnel`] adds; the marked stage's
/// coordinates go through `xps_mirror_uv`.
pub const WGSL: &str = r#"
struct XpsMirror {
    // xy: host pixel to mirror uv scale; zw: offset.
    uv: vec4f,
}
@group(0) @binding(3) var<uniform> xps_mirror: XpsMirror;

// A point on the reflection plane projects to the same screen pixel in
// both cameras. Only the normal map displaces that lookup.
fn xps_mirror_uv(pixel: vec2f, shift: vec2f, original: vec2f) -> vec2f {
    let uv = xps_mirror.uv;
    if (uv.x <= 0.0 || uv.y <= 0.0) { return original; }
    return clamp(pixel * uv.xy + uv.zw + shift, vec2f(0.0), vec2f(1.0));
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
        assert!((0.04..0.07).contains(&at(30.0)), "{}", at(30.0));
        assert!((0.33..0.40).contains(&at(65.0)), "{}", at(65.0));
        assert!((0.47..0.58).contains(&at(72.0)), "{}", at(72.0));
        assert!((0.80..0.90).contains(&at(85.0)), "{}", at(85.0));
        // Out of range cosines clamp.
        assert_eq!(schlick(WATER_F0, 2.0), schlick(WATER_F0, 1.0));
        assert_eq!(schlick(WATER_F0, -1.0), schlick(WATER_F0, 0.0));
    }

    #[test]
    fn the_block_lays_its_scale_and_offset_out_as_the_shader_reads_them() {
        let b = Block { uv: [0.5, 0.25, 0., -1.] };
        let bytes = b.to_bytes();
        let f = |i: usize| f32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap());
        assert_eq!([f(0), f(1), f(2), f(3)], b.uv);
        assert!(b.on());
        assert!(!Block::default().on(), "no window: the stage's own coordinates");
    }
}
