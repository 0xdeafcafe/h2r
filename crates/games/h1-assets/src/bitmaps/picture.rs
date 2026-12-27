//! A decoded picture of our own as a Halo 2 `bitm`: a mip chain boxed down
//! from it, every level DXT5, laid out as retail's are (power of two,
//! compressed, cached, LOD 0 one raw resource with the whole chain).

use h1_map::bitmap::{Bitmap, FLAG_COMPRESSED, FLAG_POWER_OF_TWO, IMAGE_LEN, Image, ImageKind, PixelFormat};

use super::convert::convert_with;
use super::decode::texture_desc;
use super::mask::{INTERPOLATED_ALPHA, cutout_bump, encode_dxt5};
use super::{Error, Result};
use crate::models::Converted;

/// The bitmap header's usage word for an ordinary colour map.
const USAGE_DEFAULT: u16 = 1;
/// The smallest side a mip level is boxed down to: one DXT block.
pub const SMALLEST_SIDE: u32 = 4;
/// The largest side a picture has.
pub const LARGEST_SIDE: u32 = 2048;

/// The next mip level of a `width` x `height` RGBA8 picture: each texel the
/// mean of the four above it.
pub fn halve(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    let (w, h) = ((width / 2).max(1), (height / 2).max(1));
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    let at = |x: u32, y: u32, c: usize| {
        let (x, y) = (x.min(width - 1), y.min(height - 1));
        u32::from(rgba[((y * width + x) * 4) as usize + c])
    };
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let sum = at(2 * x, 2 * y, c)
                    + at(2 * x + 1, 2 * y, c)
                    + at(2 * x, 2 * y + 1, c)
                    + at(2 * x + 1, 2 * y + 1, c);
                pixels.push(((sum + 2) / 4) as u8);
            }
        }
    }
    (w, h, pixels)
}

/// How many mip levels below the base a picture of this size gets: halved
/// until its shorter side is one DXT block.
pub fn mip_count(width: u32, height: u32) -> u16 {
    let mut n = 0;
    let mut side = width.min(height);
    while side > SMALLEST_SIDE {
        side /= 2;
        n += 1;
    }
    n
}

/// The `bitm` of a picture whose sides are powers of two. Its alpha is kept
/// when `covers`, and all of it is opaque otherwise.
pub fn dxt5(width: u32, height: u32, rgba: &[u8], covers: bool) -> Result<Converted> {
    let (header, chain) = stored(width, height, rgba, covers)?;
    convert(&header, chain)
}

/// The `bitm`s of a picture that is holes where its alpha is under
/// [`super::mask::CUTOUT_THRESHOLD`], for the alpha-tested stem: the picture
/// with its alpha, and the flat bump the stem's depth and shadow are cut by
/// ([`cutout_bump`]).
pub fn cut_out(width: u32, height: u32, rgba: &[u8]) -> Result<[Converted; 2]> {
    let (header, chain) = stored(width, height, rgba, true)?;
    let mut bump = header.clone();
    let (image, bytes) = cutout_bump(&header.images[0], &chain)?;
    bump.images[0] = image;
    Ok([convert(&header, chain)?, convert(&bump, bytes)?])
}

fn convert(header: &Bitmap, chain: Vec<u8>) -> Result<Converted> {
    let mut chain = Some(chain);
    let (converted, _) = convert_with(header, |_| Ok(chain.take().unwrap_or_default()))?;
    Ok(converted)
}

/// The picture's header, of one image, and its chain of levels.
fn stored(width: u32, height: u32, rgba: &[u8], covers: bool) -> Result<(Bitmap, Vec<u8>)> {
    let side = |s: u32| s.is_power_of_two() && (SMALLEST_SIDE..=LARGEST_SIDE).contains(&s);
    if !side(width) || !side(height) {
        return Err(Error::Invalid(format!(
            "a picture of {width}x{height}: both sides are powers of two from {SMALLEST_SIDE} to {LARGEST_SIDE}"
        )));
    }
    if rgba.len() != (width * height * 4) as usize {
        return Err(Error::Invalid(format!("{} bytes for {width}x{height} in RGBA", rgba.len())));
    }
    let mut image = Image {
        width: width as u16,
        height: height as u16,
        depth: 1,
        kind: ImageKind::D2,
        format: PixelFormat::Dxt5,
        flags: FLAG_POWER_OF_TWO | FLAG_COMPRESSED,
        registration: [(width / 2) as i16, (height / 2) as i16],
        mip_count: mip_count(width, height),
        pixel_offset: 0,
        pixel_size: 0,
        raw: [0; IMAGE_LEN],
    };
    let layout = texture_desc(&image)?.layout()?;
    let mut chain = vec![0u8; layout.total_size];
    let mut level = (width, height, rgba.to_vec());
    for l in &layout.levels {
        while level.0 > l.width || level.1 > l.height {
            level = halve(level.0, level.1, &level.2);
        }
        if (level.0, level.1) != (l.width, l.height) {
            return Err(Error::Invalid(format!(
                "mip level {} is {}x{}, the chain has {}x{}",
                l.level, l.width, l.height, level.0, level.1
            )));
        }
        let alpha: Vec<u8> = level.2.chunks_exact(4).map(|p| if covers { p[3] } else { 255 }).collect();
        let blocks = encode_dxt5(level.0, level.1, &level.2, &alpha);
        let n = blocks.len().min(l.size);
        chain[l.offset..l.offset + n].copy_from_slice(&blocks[..n]);
    }
    image.pixel_size = chain.len() as u32;
    let header = Bitmap {
        kind: 0,
        encoding: INTERPOLATED_ALPHA,
        usage: USAGE_DEFAULT,
        flags: 0,
        detail_fade: 0.0,
        sharpen: 0.0,
        bump_height: 0.0,
        sprite_budget: [0, 0],
        color_plate: [width as u16, height as u16],
        blur: 0.0,
        alpha_bias: 0.0,
        mipmap_count: 0,
        sprite_usage: 0,
        sprite_spacing: 0,
        sequences: Vec::new(),
        images: vec![image],
    };
    Ok((header, chain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_cover_only_when_it_is_asked_to() {
        let half: Vec<u8> = [90, 120, 200, 128].repeat(16 * 8);
        // The first block's alpha endpoints are the first bytes of the chain.
        let alpha = |covers| dxt5(16, 8, &half, covers).expect("a bitmap").raw[0].0[0];
        assert_eq!((alpha(true), alpha(false)), (128, 255));
        assert_eq!((mip_count(16, 8), mip_count(4, 4)), (1, 0));
        // Holes where the cover is under a half: at a half it is whole.
        let [_, bump] = cut_out(16, 8, &half).expect("two bitmaps");
        assert_eq!(bump.raw[0].0[..2], [255, 255]);
        let gone: Vec<u8> = [90, 120, 200, 127].repeat(16 * 8);
        let [picture, bump] = cut_out(16, 8, &gone).expect("two bitmaps");
        assert_eq!((picture.raw[0].0[0], &bump.raw[0].0[..2]), (127, &[0, 0][..]));
        assert_eq!(bump.raw[0].0[8..16], super::super::mask::FLAT_NORMAL_BLOCK);
        assert!(dxt5(12, 8, &half, true).is_err(), "not a power of two");
        assert!(dxt5(16, 16, &half, true).is_err(), "half of its rows");
    }
}
