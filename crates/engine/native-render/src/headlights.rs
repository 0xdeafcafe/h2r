//! Vehicle headlights under Lighting Dynamic
//! (docs/engine/native-render/lighting/headlights.md): the beam's
//! constants made from the light's own ([`beam`]), the sphere its parts are
//! picked by ([`reach`]), and the soft disc a gel-less headlight projects
//! ([`gel_image`], bound under the datum [`GEL`]). The light host picks the
//! lights (`engine::light_passes::takes_headlight`); the params live with
//! the other Dynamic lights' (`crate::glow_lights`: `headlights.beam`,
//! `headlights.range`, `headlights.scale`).

use crate::lights::LightConstants;

/// The datum the soft disc is bound under in the world's gels. A tag datum
/// is `salt << 16 | index`; no map has a tag at index `0xfffe`, and -1 is
/// "no gel".
pub const GEL: u32 = 0xfffe_fffe;
/// The disc's side in texels, level 0.
pub const GEL_SIZE: u32 = 64;
/// The share of the disc's radius at full strength; it falls smoothly to
/// nothing at the rim.
pub const GEL_CORE: f32 = 0.35;

/// `headlights.range`'s default: a lamp of falloff 3 and cutoff 6 world
/// units fades from 7.5 and ends at 15 (headlights.md, "Reach and
/// strength").
pub const DEFAULT_RANGE: f32 = 2.5;
pub const MAX_RANGE: f32 = 4.0;
/// `headlights.scale`'s default: a lamp at brightness 0.5 lights at about
/// its full colour, still under 1, so the colour scale mode stays 0
/// (headlights.md, "Reach and strength").
pub const DEFAULT_SCALE: f32 = 2.0;
pub const MAX_SCALE: f32 = 8.0;

/// The disc's strength at `r`, the distance from its centre over its
/// radius: 1 inside [`GEL_CORE`], a smoothstep down to 0 at the rim and
/// beyond.
pub fn disc(r: f32) -> f32 {
    let t = ((1.0 - r) / (1.0 - GEL_CORE)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// One level of the disc, `size` square, as a `Y8` gel decodes (grey,
/// alpha 255): each texel the disc at its centre.
pub fn gel_level(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(size as usize * size as usize * 4);
    let half = size as f32 * 0.5;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5 - half) / half;
            let dy = (y as f32 + 0.5 - half) / half;
            let v = (disc((dx * dx + dy * dy).sqrt()) * 255.0).round() as u8;
            out.extend_from_slice(&[v, v, v, 255]);
        }
    }
    out
}

/// The soft disc with its whole mip chain, each level sampled at its own
/// texel centres.
#[cfg(feature = "gpu")]
pub fn gel_image() -> crate::gpu::Image {
    let mut mips = Vec::new();
    let mut size = GEL_SIZE / 2;
    while size >= 1 {
        mips.push(gel_level(size));
        size /= 2;
    }
    crate::gpu::Image::from_rgba(GEL_SIZE, GEL_SIZE, gel_level(GEL_SIZE), mips)
}

/// The constants of `light`'s beam:
///
/// - Its gel, or the soft disc ([`GEL`]) where the tag has none.
/// - Its reach times `range`: the gel rows `c[33]`, `c[34]` and the depth
///   row `c[35]` (frame words 8 to 19) over `range`. The fog word
///   (`oFog = dph(c[32] - v, c[35])`) then reaches a depth `range` times
///   as far, and the gel's projective coordinates (`c[33]`, `c[34]` over
///   `c[35]`) are unchanged, so is the cone. The front test `c[36]` and
///   the origin `c[32]` stay.
/// - Its colours A and B times `scale`, encoded again as `0x000497a0`
///   encodes them: over 2 quartered (mode 2), over 1 halved (mode 1),
///   clamped to `[0, 1]`.
pub fn beam(mut light: LightConstants, range: f32, scale: f32) -> LightConstants {
    if light.gel.is_none() {
        light.gel = Some(GEL);
    }
    if range.is_finite() && range > 0.0 && range != 1.0 {
        for w in &mut light.frame[8..20] {
            *w = (f32::from_bits(*w) / range).to_bits();
        }
    }
    if scale.is_finite() && scale >= 0.0 && scale != 1.0 {
        let unit = [1.0, 2.0, 4.0][light.mode.min(2) as usize];
        let linear = |c: [u32; 3]| c.map(|w| f32::from_bits(w) * unit * scale);
        let (a, b) = (linear(light.colour_a), linear(light.colour_b));
        let max = a.into_iter().chain(b).fold(0.0_f32, f32::max);
        let (mode, quantum) = if max > 2.0 {
            (2, 0.25)
        } else if max > 1.0 {
            (1, 0.5)
        } else {
            (0, 1.0)
        };
        let encode = |c: [f32; 3]| c.map(|v| (v * quantum).clamp(0.0, 1.0).to_bits());
        light.mode = mode;
        light.colour_a = encode(a);
        light.colour_b = encode(b);
        light.frame[24..27].copy_from_slice(&light.colour_a);
        light.frame[28..31].copy_from_slice(&light.colour_b);
    }
    light
}

/// The sphere a beam's parts are picked by, from the light's posed
/// frustum (`frame_scene::LightVolume::Projected`: its apex, unit axis,
/// far depth and far half-extents) and the lamp's `position`: the
/// frustum `range` times as deep, apex to far face, in one sphere. The
/// record's bounds (`+0x18`, `+0x24`) are not read: the beam follows the
/// pose its constants were made from. `None` for a volume that is not
/// finite.
pub fn frustum_reach(
    apex: [f32; 3],
    axis: [f32; 3],
    position: [f32; 3],
    far: f32,
    far_extent: [f32; 2],
    range: f32,
) -> Option<([f32; 3], f32)> {
    let range = if range.is_finite() && range > 1.0 { range } else { 1.0 };
    let back = (0..3).map(|i| (position[i] - apex[i]).powi(2)).sum::<f32>().sqrt();
    let length = back + far * range;
    let half = length * 0.5;
    let centre = [0, 1, 2].map(|i| apex[i] + axis[i] * half);
    let [x, y] = far_extent.map(|e| e * range);
    let radius = (half * half + x * x + y * y).sqrt();
    (centre.iter().all(|v| v.is_finite()) && radius.is_finite() && radius > 0.0).then_some((centre, radius))
}

/// The sphere a beam's parts are picked by: the light's bounds
/// (`centre`, `radius`) scaled by `range` about its lamp (`c[32]`, frame
/// words 4 to 6). The beam's fog reaches a little short of `range` times
/// the tag's depth (the depth row's offset scales with it), so the scaled
/// bounds hold it.
pub fn reach(light: &LightConstants, centre: [f32; 3], radius: f32, range: f32) -> ([f32; 3], f32) {
    if !range.is_finite() || range <= 1.0 {
        return (centre, radius);
    }
    let lamp = [4, 5, 6].map(|i| f32::from_bits(light.frame[i]));
    let centre = [0, 1, 2].map(|i| lamp[i] + range * (centre[i] - lamp[i]));
    (centre, radius * range)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light() -> LightConstants {
        let mut frame = [0u32; 36];
        for (i, w) in frame.iter_mut().enumerate() {
            *w = (i as f32 + 1.0).to_bits();
        }
        let colour_a = [0.4_f32, 0.41, 0.48].map(f32::to_bits);
        let colour_b = [0.0_f32; 3].map(f32::to_bits);
        frame[24..27].copy_from_slice(&colour_a);
        frame[28..31].copy_from_slice(&colour_b);
        LightConstants {
            frame,
            flags: 0,
            colour_a,
            colour_b,
            mode: 0,
            definition_flags: 0,
            definition_8a: 0,
            definition_80: 0,
            falloff_0: 0,
            default_colour: [0; 3],
            gel: None,
            animated_gel: false,
        }
    }

    #[test]
    fn the_disc_is_whole_in_its_core_and_dark_at_its_rim() {
        assert_eq!(disc(0.0), 1.0);
        assert_eq!(disc(GEL_CORE), 1.0);
        assert!(disc(0.7) > 0.0 && disc(0.7) < 1.0);
        assert!(disc(0.6) > disc(0.8), "falls towards the rim");
        assert_eq!(disc(1.0), 0.0);
        assert_eq!(disc(1.5), 0.0, "the corners are dark, as the border is");
        let level = gel_level(4);
        assert_eq!(level.len(), 4 * 4 * 4);
        assert_eq!(&level[..4], &[0, 0, 0, 255], "a corner texel");
        let centre = 4 * (4 + 1);
        assert_eq!(level[centre], 255, "beside the centre");
        assert_eq!(gel_level(1), [255, 255, 255, 255]);
    }

    #[test]
    fn a_beam_takes_the_disc_and_reaches_further_with_the_same_cone() {
        let c = light();
        let b = beam(c, 1.0, 1.0);
        assert_eq!(b.gel, Some(GEL), "no gel of its own: the disc");
        assert_eq!(b.frame, c.frame, "range 1 and scale 1 keep the rest");
        let own = LightConstants { gel: Some(0xe100_0906), ..c };
        assert_eq!(beam(own, 1.0, 1.0).gel, Some(0xe100_0906), "its own gel is kept");

        let b = beam(c, 2.0, 1.0);
        let f = |l: &LightConstants, i: usize| f32::from_bits(l.frame[i]);
        for i in 8..20 {
            assert_eq!(f(&b, i), f(&c, i) / 2.0, "word {i} of c[33]..c[35]");
        }
        // The gel's projective coordinate along the beam is unchanged.
        let p = [3.0_f32, -1.0, 2.0];
        let dph = |l: &LightConstants, row: usize| {
            (0..3).map(|k| p[k] * f(l, row + k)).sum::<f32>() + f(l, row + 3)
        };
        assert!((dph(&b, 8) / dph(&b, 16) - dph(&c, 8) / dph(&c, 16)).abs() < 1e-6);
        for i in (0..8).chain(20..36) {
            assert_eq!(b.frame[i], c.frame[i], "word {i}: origin, front test and colours stay");
        }
    }

    #[test]
    fn a_beam_scales_its_colour_and_encodes_it_as_retail_does() {
        let c = light();
        let b = beam(c, 1.0, 2.0);
        assert_eq!(b.mode, 0, "0.96 at most: mode 0 kept");
        assert_eq!(b.colour_a.map(f32::from_bits), [0.8, 0.82, 0.96]);
        assert_eq!(b.frame[24..27], b.colour_a);
        let b = beam(c, 1.0, 4.0);
        assert_eq!(b.mode, 1, "over 1: halved");
        assert_eq!(b.colour_a.map(f32::from_bits), [0.8, 0.82, 0.96]);
        let b = beam(b, 1.0, 2.0);
        assert_eq!(b.mode, 2, "from mode 1, over 2: quartered");
        assert_eq!(b.colour_a.map(f32::from_bits), [0.8, 0.82, 0.96]);
        assert_eq!(beam(c, 1.0, 0.0).colour_a, [0; 3], "0 is dark");
    }

    #[test]
    fn the_frustum_reach_holds_the_deeper_frustum() {
        // A lamp at x = 1 pointing along +x, its apex half a unit behind,
        // 6 deep with half-extents 3 and 2 at the far face.
        let (centre, radius) = frustum_reach([0.5, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 6.0, [3.0, 2.0], 1.0).unwrap();
        assert_eq!(centre, [3.75, 0.0, 0.0]);
        assert_eq!(radius, (3.25_f32 * 3.25 + 9.0 + 4.0).sqrt());
        let (centre, radius) = frustum_reach([0.5, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 6.0, [3.0, 2.0], 2.0).unwrap();
        assert_eq!(centre, [6.75, 0.0, 0.0], "apex to 12 past the lamp");
        assert!(radius >= 6.25 && radius > (36.0_f32 + 16.0).sqrt(), "holds the far corners");
        assert!(frustum_reach([f32::NAN; 3], [1.0, 0.0, 0.0], [0.0; 3], 6.0, [1.0; 2], 1.0).is_none());
    }

    #[test]
    fn the_reach_grows_about_the_lamp() {
        let mut c = light();
        c.frame[4..7].copy_from_slice(&[1.0_f32, 0.0, 0.0].map(f32::to_bits));
        assert_eq!(reach(&c, [4.0, 0.0, 0.0], 3.0, 2.0), ([7.0, 0.0, 0.0], 6.0));
        assert_eq!(reach(&c, [4.0, 0.0, 0.0], 3.0, 1.0), ([4.0, 0.0, 0.0], 3.0));
    }
}
