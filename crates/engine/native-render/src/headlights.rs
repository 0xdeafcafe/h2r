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
/// `headlights.scale`'s default: the lamp's colour A times 6, in three
/// draws for a lamp at 0.5. A dark interior keeps the day's exposure band
/// (adaptive-exposure.md), and the road meets the beam at a grazing angle
/// (N·L about 0.2 at 5 units ahead of a lamp 1 unit up), so the floor
/// needs several times the tag's colour to read (headlights.md, "Reach
/// and strength").
pub const DEFAULT_SCALE: f32 = 6.0;
pub const MAX_SCALE: f32 = 16.0;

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

/// A headlight's beam: its constants and how many times its stage draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beam {
    pub constants: LightConstants,
    /// The beam's stage draws this many times over the same parts. The
    /// gel program blends `ONE, ONE`, so `n` draws light `n` times as
    /// much, with no colour word over 1 and no change of mode.
    pub passes: u32,
}

/// The most draws one beam takes: [`MAX_SCALE`] times a lamp at full
/// colour 0.5.
pub const MAX_PASSES: u32 = 8;

/// The beam of `light`:
///
/// - Its gel, or the soft disc ([`GEL`]) where the tag has none.
/// - Its reach times `range`: the gel rows `c[33]`, `c[34]` and the depth
///   row `c[35]` (frame words 8 to 19) over `range`. The fog word
///   (`oFog = dph(c[32] - v, c[35])`, which implementation 3 lights by as
///   `1 - fog`) is 0 at the same depth and reaches 1 `range` times as
///   far, and the gel's projective coordinates (`c[33]`, `c[34]` over
///   `c[35]`) are unchanged, so is the cone. The front test `c[36]` and
///   the origin `c[32]` stay.
/// - Its colour A times `scale` in the light's own mode
///   (`[0x00485a2c]`, which picks the program variant: the beam never
///   changes it), split over [`Beam::passes`] draws so that no word is
///   over 1. The draws together light as `0x000497a0` would encode the
///   scaled colour. Colour B is the tag's: implementation 3 reads none.
pub fn beam(mut light: LightConstants, range: f32, scale: f32) -> Beam {
    if light.gel.is_none() {
        light.gel = Some(GEL);
    }
    if range.is_finite() && range > 0.0 && range != 1.0 {
        for w in &mut light.frame[8..20] {
            *w = (f32::from_bits(*w) / range).to_bits();
        }
    }
    let mut passes = 1;
    if scale.is_finite() && scale >= 0.0 && scale != 1.0 {
        let scaled = light.colour_a.map(|w| f32::from_bits(w) * scale);
        let max = scaled.into_iter().fold(0.0_f32, f32::max);
        passes = (max.ceil() as u32).clamp(1, MAX_PASSES);
        let n = passes as f32;
        light.colour_a = scaled.map(|v| (v / n).clamp(0.0, 1.0).to_bits());
        light.frame[24..27].copy_from_slice(&light.colour_a);
    }
    Beam { constants: light, passes }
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
        assert_eq!(b.passes, 1);
        let b = b.constants;
        assert_eq!(b.gel, Some(GEL), "no gel of its own: the disc");
        assert_eq!(b.frame, c.frame, "range 1 and scale 1 keep the rest");
        let own = LightConstants { gel: Some(0xe100_0906), ..c };
        assert_eq!(beam(own, 1.0, 1.0).constants.gel, Some(0xe100_0906), "its own gel is kept");

        let b = beam(c, 2.0, 1.0).constants;
        let f = |l: &LightConstants, i: usize| f32::from_bits(l.frame[i]);
        for i in 8..20 {
            assert_eq!(f(&b, i), f(&c, i) / 2.0, "word {i} of c[33]..c[35]");
        }
        // The gel's projective coordinate along the beam is unchanged.
        let p = [3.0_f32, -1.0, 2.0];
        let dph = |l: &LightConstants, row: usize, v: [f32; 3]| {
            (0..3).map(|k| v[k] * f(l, row + k)).sum::<f32>() + f(l, row + 3)
        };
        assert!((dph(&b, 8, p) / dph(&b, 16, p) - dph(&c, 8, p) / dph(&c, 16, p)).abs() < 1e-6);
        // The fog word `dph(c[32] - v, c[35])`, which the program lights
        // by as `1 - fog`: half the tag's everywhere, so it is 0 where the
        // tag's is (full light up to there) and reaches 1 (dark) twice as
        // far past it.
        let lamp = [4, 5, 6].map(|i| f(&c, i));
        let fog = |l: &LightConstants, v: [f32; 3]| dph(l, 16, [0, 1, 2].map(|k| lamp[k] - v[k]));
        for v in [p, [10.0, 4.0, -3.0], lamp] {
            assert!((fog(&b, v) - fog(&c, v) / 2.0).abs() <= 1e-5 * fog(&c, v).abs().max(1.0), "{v:?}");
        }
        for i in (0..8).chain(20..36) {
            assert_eq!(b.frame[i], c.frame[i], "word {i}: origin, front test and colours stay");
        }
    }

    /// What `0x000497a0` writes for a linear colour
    /// (`engine::light_constants`, the colour block of `light_frame`):
    /// over 2 quartered (mode 2), over 1 halved (mode 1), clamped.
    fn retail_encode(linear: [f32; 3]) -> ([f32; 3], u32) {
        let max = linear.into_iter().fold(0.0_f32, f32::max);
        let (q, mode) = if max > 2.0 {
            (0.25, 2)
        } else if max > 1.0 {
            (0.5, 1)
        } else {
            (1.0, 0)
        };
        (linear.map(|v| (v * q).clamp(0.0, 1.0)), mode)
    }

    /// What a mode's words light at: the program variant of mode 1 doubles
    /// them, of mode 2 quadruples them.
    fn lit(words: [f32; 3], mode: u32) -> [f32; 3] {
        words.map(|w| w * [1.0, 2.0, 4.0][mode as usize])
    }

    #[test]
    fn a_beam_scales_its_colour_as_retail_would_encode_it_and_keeps_its_mode() {
        let c = light();
        let tag = c.colour_a.map(f32::from_bits);
        let words = |b: &Beam| b.constants.colour_a.map(f32::from_bits);
        for (scale, passes, pass_words, retail_words, retail_mode) in [
            (1.0, 1, [0.4, 0.41, 0.48], [0.4, 0.41, 0.48], 0),
            (2.0, 1, [0.8, 0.82, 0.96], [0.8, 0.82, 0.96], 0),
            (4.0, 2, [0.8, 0.82, 0.96], [0.8, 0.82, 0.96], 1),
        ] {
            let b = beam(c, 1.0, scale);
            let (want, mode) = retail_encode(tag.map(|v| v * scale));
            assert_eq!((want, mode), (retail_words, retail_mode), "0x000497a0 at scale {scale}");
            assert_eq!(b.constants.mode, 0, "scale {scale}: the light's own mode, never re-encoded");
            assert_eq!(b.passes, passes, "scale {scale}");
            assert_eq!(words(&b), pass_words, "scale {scale}");
            assert_eq!(b.constants.frame[24..27], b.constants.colour_a);
            let total = words(&b).map(|w| w * passes as f32);
            assert_eq!(total, lit(want, mode), "scale {scale}: the draws together light as retail's words would");
        }
        // A lamp in mode 1 keeps mode 1: its words are halves.
        let bright = LightConstants { mode: 1, ..c };
        let b = beam(bright, 1.0, 4.0);
        assert_eq!((b.constants.mode, b.passes), (1, 2));
        assert_eq!(lit(words(&b).map(|w| w * 2.0), 1), lit(retail_encode(tag.map(|v| v * 2.0 * 4.0)).0, 2));
        // Colour B is the tag's; 0 is dark; the draws are capped.
        assert_eq!(beam(c, 1.0, 4.0).constants.colour_b, c.colour_b);
        assert_eq!(beam(c, 1.0, 0.0).constants.colour_a, [0; 3], "0 is dark");
        let b = beam(c, 1.0, 100.0);
        assert_eq!(b.passes, MAX_PASSES);
        assert!(words(&b).iter().all(|&w| w <= 1.0));
        let b = beam(c, 1.0, DEFAULT_SCALE);
        assert_eq!(b.passes, 3, "the default: 2.88 in three draws");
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
