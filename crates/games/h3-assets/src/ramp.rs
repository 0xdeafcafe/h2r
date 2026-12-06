//! Meter ramp bitmaps for Halo 3's HUD meters (docs/games/h3/hud.md,
//! "Meters").
//!
//! Halo 2's legacy meter shader fills where the texture's blue channel is
//! below `hud_input1`, so a meter needs a bitmap whose blue is the fill
//! order. [`meter_ramp`] makes one of the meter art's size: an A8R8G8B8
//! image, grey, rising across its long side (left to right on a wide
//! sprite, bottom to top on a tall one). [`meter_ramp_masked`] takes the
//! art's own shape as the ramp's alpha ([`mask`]), so a meter of bullet
//! ticks fills tick by tick; [`meter_ramp`] is opaque, the sprite's
//! rectangle.

use h1_assets::models::Converted;
use h3_map::bitmap::{Bitmap, Format, Image, Kind, Level, Sequence};

use crate::bitmaps::convert_with;
use crate::{Error, Result};

/// The ramp of a `width` by `height` meter sprite, as a Halo 2 `bitm`.
pub fn meter_ramp(width: u32, height: u32) -> Result<Converted> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(Error::Invalid(format!("a {width}x{height} meter")));
    }
    Ok(convert_with(&bitmap(width, height), |_| Ok(vec![level(width, height, None)]))?.0)
}

/// The ramp of a `width` by `height` meter sprite under the art's shape:
/// `mask` (one byte a texel, rows top down) is the ramp's alpha.
pub fn meter_ramp_masked(width: u32, height: u32, mask: &[u8]) -> Result<Converted> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(Error::Invalid(format!("a {width}x{height} meter")));
    }
    if mask.len() != width as usize * height as usize {
        return Err(Error::Invalid(format!("a {width}x{height} meter with a mask of {} texels", mask.len())));
    }
    Ok(convert_with(&bitmap(width, height), |_| Ok(vec![level(width, height, Some(mask))]))?.0)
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
/// alpha is the same everywhere (an opaque sprite whose shape is in its
/// colour), the brightest colour channel.
pub fn mask(rgba: &[u8]) -> Vec<u8> {
    let alpha = rgba.chunks_exact(4).map(|p| p[3]);
    let flat = alpha.clone().min() == alpha.clone().max();
    if flat {
        rgba.chunks_exact(4).map(|p| p[0].max(p[1]).max(p[2])).collect()
    } else {
        alpha.collect()
    }
}

/// The ramp's blue at texel (`x`, `y`): 0 at the empty end, 255 at the full one.
pub fn fill_order(width: u32, height: u32, x: u32, y: u32) -> u8 {
    let (pos, span) = if width >= height { (x, width) } else { (height - 1 - y, height) };
    if span <= 1 { 0 } else { (pos * 255 / (span - 1)) as u8 }
}

fn level(width: u32, height: u32, mask: Option<&[u8]>) -> Level {
    let mut data = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let v = fill_order(width, height, x, y);
            let a = mask.map_or(255, |m| m[(y * width + x) as usize]);
            data.extend_from_slice(&[v, v, v, a]);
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
        let c = meter_ramp(37, 9).unwrap();
        assert_eq!(&c.group.0, b"bitm");
        assert_eq!(c.raw.len(), 1, "one image");
        // 37 x 9 texels of four bytes, rounded up to the LOD alignment.
        assert!(c.raw[0].0.len() >= 37 * 9 * 4);
        let l = level(37, 9, None);
        assert_eq!(l.data.len(), 37 * 9 * 4);
        assert!(l.data.chunks_exact(4).all(|p| p[3] == 255 && p[0] == p[1] && p[1] == p[2]));
        assert!(meter_ramp(0, 5).is_err());
    }

    #[test]
    fn a_masked_ramp_keeps_the_arts_shape_as_its_alpha() {
        let mask: Vec<u8> = (0..6 * 2).map(|i| if i % 2 == 0 { 255 } else { 0 }).collect();
        let l = level(6, 2, Some(&mask));
        let alpha: Vec<u8> = l.data.chunks_exact(4).map(|p| p[3]).collect();
        assert_eq!(alpha, mask, "ticks stay ticks");
        assert_eq!(l.data[0], 0, "the fill order is the ramp's");
        assert_eq!(l.data[5 * 4], 255);
        assert!(meter_ramp_masked(6, 2, &mask).is_ok());
        assert!(meter_ramp_masked(6, 2, &mask[1..]).is_err(), "a mask of the wrong size");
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
        assert_eq!(mask(&opaque), [30, 200], "the brightest channel");
    }
}
