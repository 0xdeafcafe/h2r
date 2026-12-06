//! Meter ramp bitmaps for Halo 3's HUD meters (docs/tools/h3/hud.md,
//! "Meters").
//!
//! Halo 2's legacy meter shader fills where the texture's blue channel is
//! below `hud_input1`, so a meter needs a bitmap whose blue is the fill
//! order. [`meter_ramp`] makes one from the meter art's size alone: an
//! opaque A8R8G8B8 image of that size, grey, rising across its long side
//! (left to right on a wide sprite, bottom to top on a tall one). The fill
//! is therefore the sprite's rectangle; the art's own shape is not carried.

use h1_assets::models::Converted;
use h3map::bitmap::{Bitmap, Format, Image, Kind, Level, Sequence};

use crate::bitmaps::convert_with;
use crate::{Error, Result};

/// The ramp of a `width` by `height` meter sprite, as a Halo 2 `bitm`.
pub fn meter_ramp(width: u32, height: u32) -> Result<Converted> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(Error::Invalid(format!("a {width}x{height} meter")));
    }
    Ok(convert_with(&bitmap(width, height), |_| Ok(vec![level(width, height)]))?.0)
}

/// The ramp's blue at texel (`x`, `y`): 0 at the empty end, 255 at the full one.
pub fn fill_order(width: u32, height: u32, x: u32, y: u32) -> u8 {
    let (pos, span) = if width >= height { (x, width) } else { (height - 1 - y, height) };
    if span <= 1 { 0 } else { (pos * 255 / (span - 1)) as u8 }
}

fn level(width: u32, height: u32) -> Level {
    let mut data = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let v = fill_order(width, height, x, y);
            data.extend_from_slice(&[v, v, v, 255]);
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
        let l = level(37, 9);
        assert_eq!(l.data.len(), 37 * 9 * 4);
        assert!(l.data.chunks_exact(4).all(|p| p[3] == 255 && p[0] == p[1] && p[1] == p[2]));
        assert!(meter_ramp(0, 5).is_err());
    }
}
