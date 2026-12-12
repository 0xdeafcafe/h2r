//! Meter ramp bitmaps for Halo 3's HUD meters (docs/games/h3/hud.md,
//! "Meters").
//!
//! Halo 2's legacy meter shader fills where the texture's blue channel is
//! below `hud_input1`, so a meter needs a bitmap whose blue is the fill
//! order. [`meter_ramp`] makes one of the meter art's size: an A8R8G8B8
//! image, grey, rising across its long side (left to right on a wide
//! sprite, bottom to top on a tall one). [`meter_ramp_masked`] takes the
//! art's own shape ([`mask`]), so a meter of bullet ticks fills tick by
//! tick; [`meter_ramp`] is the sprite's rectangle.
//!
//! Which channel carries the shape depends on the shader ([`Shader`]).
//! Halo 2's legacy meter shader (`ammo_meter`) shows a texel's alpha plus,
//! on the filled side, its green (`h1hud::legacy_meter_alpha`, V), so its
//! ramp splits the shape between the two: the unfilled side shows a
//! quarter of it and the filled side all of it. A ramp whose alpha held
//! the whole shape would show the same on both sides, a meter that never
//! reads as filled or empty.

use h1_assets::models::Converted;
use h3_map::bitmap::{Bitmap, Format, Image, Kind, Level, Sequence};

use crate::bitmaps::convert_with;
use crate::{Error, Result};

mod conduit;
pub use conduit::{DigitSheet, digits};

/// The Halo 2 shader a ramp is for, which decides how it carries the
/// meter's shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shader {
    /// The legacy meter shader (`ui\hud\shaders\ammo_meter`): alpha plus,
    /// on the filled side, green ([`legacy_split`]).
    Legacy,
    /// The legacy meter shader for a meter that shows nothing while empty
    /// (the scoreboard's score bars: Halo 3 draws them only with a score):
    /// the whole shape is the green, the alpha 0 ([`legacy_split`]'s
    /// unfilled share is none).
    LegacyFilledOnly,
    /// A shader that takes the texel's alpha as the shape: the grey ramp is
    /// the fill order. No Halo 2 shader the plan uses needs it now; kept
    /// for a shader that is known to ignore green.
    Plain,
}

/// The green and alpha of a legacy meter texel of `shape` (0 to 255): the
/// alpha shows on both sides of the fill, a quarter of the shape, and the
/// green adds the rest on the filled side, so a filled texel's alpha
/// (`alpha + green`, at most 255) is the shape and an unfilled one's a
/// quarter of it.
pub fn legacy_split(shape: u8) -> (u8, u8) {
    let alpha = shape / 4;
    (shape - alpha, alpha)
}

/// The ramp of a `width` by `height` meter sprite, as a Halo 2 `bitm`.
pub fn meter_ramp(width: u32, height: u32, shader: Shader) -> Result<Converted> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(Error::Invalid(format!("a {width}x{height} meter")));
    }
    Ok(convert_with(&bitmap(width, height), |_| Ok(vec![level(width, height, None, shader)]))?.0)
}

/// The ramp of a `width` by `height` meter sprite under the art's shape:
/// `mask` (one byte a texel, rows top down) is the shape.
pub fn meter_ramp_masked(width: u32, height: u32, mask: &[u8], shader: Shader) -> Result<Converted> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(Error::Invalid(format!("a {width}x{height} meter")));
    }
    if mask.len() != width as usize * height as usize {
        return Err(Error::Invalid(format!("a {width}x{height} meter with a mask of {} texels", mask.len())));
    }
    Ok(convert_with(&bitmap(width, height), |_| Ok(vec![level(width, height, Some(mask), shader)]))?.0)
}

/// A `width` by `height` sprite of RGBA8 texels (rows top down) as a
/// Halo 2 `bitm` of one A8R8G8B8 image: a HUD sprite baked in its Halo 3
/// colours (`h3_convert::hud::tinted`, docs/games/h3/hud.md "Colours").
pub fn baked(width: u32, height: u32, rgba: &[u8]) -> Result<Converted> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 || rgba.len() != width as usize * height as usize * 4 {
        return Err(Error::Invalid(format!("a {width}x{height} sprite of {} bytes", rgba.len())));
    }
    // A8R8G8B8 is stored B, G, R, A (`h3_map::texel`).
    let data = rgba.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
    let level = Level { level: 0, face: 0, width, height, format: Format::A8R8G8B8, data };
    Ok(convert_with(&bitmap(width, height), |_| Ok(vec![level.clone()]))?.0)
}

/// The shape of meter art from its RGBA8 texels: the alpha, or, when the
/// alpha is the same everywhere or nearly nothing (an opaque sprite whose
/// shape is in its colour), the brighter of red and green. Blue is never
/// the shape: Halo 3's meter shaders read it as the fill order (`chud_meter`
/// fills where `255 B - sa < 0.5`), a ramp across the whole sprite that
/// would make a bullet-tick row a gradient plate.
pub fn mask(rgba: &[u8]) -> Vec<u8> {
    let alpha = rgba.chunks_exact(4).map(|p| p[3]);
    let (lo, hi) = (alpha.clone().min().unwrap_or(0), alpha.clone().max().unwrap_or(0));
    if lo == hi || hi < 8 {
        rgba.chunks_exact(4).map(|p| p[0].max(p[1])).collect()
    } else {
        alpha.collect()
    }
}

/// The ramp's blue at texel (`x`, `y`): 0 at the empty end, 255 at the full one.
pub fn fill_order(width: u32, height: u32, x: u32, y: u32) -> u8 {
    let (pos, span) = if width >= height { (x, width) } else { (height - 1 - y, height) };
    if span <= 1 { 0 } else { (pos * 255 / (span - 1)) as u8 }
}

fn level(width: u32, height: u32, mask: Option<&[u8]>, shader: Shader) -> Level {
    let mut data = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let v = fill_order(width, height, x, y);
            let shape = mask.map_or(255, |m| m[(y * width + x) as usize]);
            // Stored B, G, R, A: the blue is the fill order for both.
            let texel = match shader {
                Shader::Plain => [v, v, v, shape],
                Shader::Legacy => {
                    let (green, alpha) = legacy_split(shape);
                    [v, green, green, alpha]
                }
                Shader::LegacyFilledOnly => [v, shape, shape, 0],
            };
            data.extend_from_slice(&texel);
        }
    }
    Level { level: 0, face: 0, width, height, format: Format::A8R8G8B8, data }
}

fn bitmap(width: u32, height: u32) -> Bitmap {
    Bitmap {
        usage: 0,
        flags: 0,
        // One sequence with no sprites: Halo 2 draws its first image whole.
        sequences: vec![Sequence { name: "ramp".into(), first_image: 0, image_count: 1, sprites: Vec::new() }],
        images: vec![Image {
            width,
            height,
            depth: 1,
            kind: Kind::D2,
            format: Format::A8R8G8B8,
            more_flags: 0,
            curve: 0,
            flags: 0,
            mip_count: 0,
            low_offset: 0,
            low_size: 0,
            high_offset: 0,
            high_size: 0,
            interleaved: (0, 0),
        }],
        hardware: Vec::new(),
        interleaved: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_meter_fills_left_to_right_and_a_tall_one_bottom_to_top() {
        assert_eq!(fill_order(100, 10, 0, 5), 0);
        assert_eq!(fill_order(100, 10, 99, 5), 255);
        assert!(fill_order(100, 10, 50, 0) > fill_order(100, 10, 49, 0));
        assert_eq!(fill_order(10, 100, 3, 99), 0, "the bottom is empty");
        assert_eq!(fill_order(10, 100, 3, 0), 255, "the top is full");
        assert_eq!(fill_order(1, 1, 0, 0), 0);
    }

    #[test]
    fn the_ramp_is_one_opaque_image_of_the_sprites_size() {
        let c = meter_ramp(37, 9, Shader::Plain).unwrap();
        assert_eq!(&c.group.0, b"bitm");
        assert_eq!(c.raw.len(), 1, "one image");
        // 37 x 9 texels of four bytes, rounded up to the LOD alignment.
        assert!(c.raw[0].0.len() >= 37 * 9 * 4);
        let l = level(37, 9, None, Shader::Plain);
        assert_eq!(l.data.len(), 37 * 9 * 4);
        assert!(l.data.chunks_exact(4).all(|p| p[3] == 255 && p[0] == p[1] && p[1] == p[2]));
        assert!(meter_ramp(0, 5, Shader::Plain).is_err());
        assert!(meter_ramp(37, 9, Shader::Legacy).is_ok());
    }

    #[test]
    fn a_masked_ramp_keeps_the_arts_shape_as_its_alpha() {
        let mask: Vec<u8> = (0..6 * 2).map(|i| if i % 2 == 0 { 255 } else { 0 }).collect();
        let l = level(6, 2, Some(&mask), Shader::Plain);
        let alpha: Vec<u8> = l.data.chunks_exact(4).map(|p| p[3]).collect();
        assert_eq!(alpha, mask, "ticks stay ticks");
        assert_eq!(l.data[0], 0, "the fill order is the ramp's");
        assert_eq!(l.data[5 * 4], 255);
        assert!(meter_ramp_masked(6, 2, &mask, Shader::Plain).is_ok());
        assert!(meter_ramp_masked(6, 2, &mask[1..], Shader::Plain).is_err(), "a mask of the wrong size");
    }

    /// Halo 2's legacy meter shows `alpha + green` on the filled side and
    /// `alpha` on the other (`h1hud::legacy_meter_alpha`): the shape must
    /// show whole where filled and dimmer where not, at every texel.
    #[test]
    fn a_legacy_ramp_shows_the_whole_shape_filled_and_a_quarter_of_it_empty() {
        for shape in 0..=255u8 {
            let (green, alpha) = legacy_split(shape);
            assert_eq!(alpha.saturating_add(green), shape, "filled shows the shape at {shape}");
            assert_eq!(alpha, shape / 4, "empty shows a quarter at {shape}");
        }
        assert_eq!(legacy_split(0), (0, 0), "a gap between ticks shows nothing either way");
    }

    #[test]
    fn a_legacy_ramp_texel_is_blue_fill_order_green_and_red_the_shape_and_alpha_the_rest() {
        // Two ticks and two gaps along a wide sprite.
        let mask = [255u8, 0, 255, 0];
        let l = level(4, 1, Some(&mask), Shader::Legacy);
        let texels: Vec<&[u8]> = l.data.chunks_exact(4).collect();
        // B, G, R, A.
        assert_eq!(texels[0], [0, 192, 192, 63]);
        assert_eq!(texels[1][1..], [0, 0, 0], "a gap carries no shape");
        assert_eq!(texels[3][0], 255, "the fill order still rises to the full end");
        assert!(texels.windows(2).all(|w| w[1][0] > w[0][0]), "blue rises across the long side");
        // Unmasked: the whole rectangle is the shape.
        let l = level(2, 1, None, Shader::Legacy);
        assert!(l.data.chunks_exact(4).all(|p| p[1] == 192 && p[3] == 63));
        // A meter shown only while filled carries no alpha at all.
        let l = level(4, 1, Some(&mask), Shader::LegacyFilledOnly);
        let texels: Vec<&[u8]> = l.data.chunks_exact(4).collect();
        assert_eq!(texels[0], [0, 255, 255, 0]);
        assert_eq!(texels[1], [85, 0, 0, 0]);
        assert!(texels.iter().all(|t| t[3] == 0), "empty shows nothing");
        // The plain shader keeps the old encoding.
        let l = level(4, 1, Some(&mask), Shader::Plain);
        assert_eq!(l.data[0..4], [0, 0, 0, 255]);
    }

    #[test]
    fn a_baked_sprite_is_its_texels_stored_b_g_r_a() {
        let c = baked(1, 1, &[10, 20, 30, 40]).unwrap();
        assert_eq!(&c.group.0, b"bitm");
        assert_eq!(c.raw.len(), 1, "one image");
        assert_eq!(&c.raw[0].0[..4], &[30, 20, 10, 40]);
        assert!(baked(2, 1, &[0; 4]).is_err(), "texels of the wrong size");
        assert!(baked(0, 1, &[]).is_err());
    }

    #[test]
    fn the_mask_is_the_alpha_unless_the_alpha_is_flat() {
        let shaped = [9, 9, 9, 0, 9, 9, 9, 200];
        assert_eq!(mask(&shaped), [0, 200]);
        let opaque = [10, 20, 30, 255, 200, 0, 0, 255];
        assert_eq!(mask(&opaque), [20, 200], "the brighter of red and green");
        // Blue is the fill order, not the shape: a tick row with blue rising
        // across it and ticks in green stays ticks.
        let ticks = [0, 255, 0, 255, 0, 0, 10, 255, 0, 255, 200, 255, 0, 0, 255, 255];
        assert_eq!(mask(&ticks), [255, 0, 255, 0]);
        // An alpha of next to nothing is no shape either.
        assert_eq!(mask(&[90, 40, 0, 0, 10, 80, 0, 3]), [90, 80]);
    }
}
