//! Halo 1 image -> `gfx::TextureDesc` -> RGBA8, through Halo 2's decoder.
//!
//! A Halo 1 bitmap data element carries the same pixel format numbers as a
//! Halo 2 image (0..=17), the same swizzled/linear/compressed flag bits and
//! the same type numbers (2D, 3D, cube). [`h2_image`] restates it as a
//! `tags::Image` and [`assets::texture_desc`] builds the descriptor, so the
//! rules Halo 2's bitmaps were checked against (DXT chains stop at one
//! block, linear rows pad to 64 bytes, cube faces align to 128 bytes, the
//! descriptor validation) apply unchanged. The disc check
//! (`tests/real_disc.rs`) confirms each rule for Halo 1 by size: every
//! image's pixel size equals the layout's size rounded up to 128 bytes.

use assets::Level;
use gfx::texture::TextureDesc;
use h1_map::H1Map;
use h1_map::bitmap::{Bitmap, FLAG_EXTERNAL, FLAG_LINEAR, FLAG_SWIZZLED, Image, ImageKind, PixelFormat};
use tags::records::BitmapImage;
use tags::wire::{BinaryRecord, Flags16};

use crate::bitmaps::{Error, Result};

/// One decoded mip level, RGBA8 rows. Cube faces (+X, -X, +Y, -Y, +Z, -Z)
/// and volume slices are stacked top to bottom, so `height` is the level's
/// height times six (cube) or its depth (volume).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba8Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels, all faces or slices.
    pub height: u32,
    /// `width * height * 4` bytes, `R, G, B, A`.
    pub rgba: Vec<u8>,
}

/// A Halo 1 image restated as the Halo 2 image record Halo 2's decoder
/// takes: format, type, size, mip count and flags. Its LODs are empty: the
/// pixels come from the Halo 1 map.
pub fn h2_image(img: &Image) -> Result<tags::Image> {
    // A packed image (see [`packed`]) is sized as a swizzled one: both store
    // each level tightly, one after the other.
    // DXT first: [`packed`] sizes a DXT image through this function.
    let flags = if !img.format.is_dxt() && packed(img) { img.flags | FLAG_SWIZZLED } else { img.flags };
    let kind = match img.kind {
        ImageKind::D2 => tags::TextureKind::D2,
        ImageKind::D3 => tags::TextureKind::D3,
        ImageKind::Cube => tags::TextureKind::Cube,
        k => return Err(Error::Unsupported(format!("image type {k:?}"))),
    };
    let depth =
        u8::try_from(img.depth).map_err(|_| Error::Unsupported(format!("depth {}", img.depth)))?;
    let mut wire = BitmapImage::decode(&[0u8; BitmapImage::SIZE]).expect("zeroed record");
    wire.flags = Flags16(flags);
    Ok(tags::Image {
        format: tags::PixelFormat::from(img.format.raw()),
        kind,
        dimensions: [img.width, img.height, u16::from(depth)],
        mip_count: img.mip_count,
        lods: [None; 3],
        low_detail: None,
        wire,
    })
}

/// The descriptor of the whole stored chain (every mip level, every face).
pub fn texture_desc(img: &Image) -> Result<TextureDesc> {
    Ok(assets::texture_desc(&h2_image(img)?, 0)?)
}

/// Whether this is a Custom Edition (PC) image: its pixels are in
/// `bitmaps.map` ([`FLAG_EXTERNAL`]), or it is uncompressed and neither
/// swizzled nor linear. The PC build stores every mip level down to 1x1 (a
/// DXT level below 4x4 is one block), tight, one level after the other, and
/// each cube face's whole chain after the one before, with no row pad and no
/// face alignment (V: all 1467 images of `bitmaps.map`, DXT and not).
/// Xbox images are swizzled, linear or compressed without the external flag.
///
/// A Custom Edition DXT image kept in the map itself (no external flag) is
/// packed too when its stored pixel size says so ([`stored_tight`]).
pub fn packed(img: &Image) -> bool {
    img.flags & FLAG_EXTERNAL != 0
        || (!img.format.is_dxt() && !img.swizzled() && !img.linear())
        || stored_tight(img)
}

/// Whether a DXT image without the external flag holds a tight chain: its
/// stored pixel size is the tight chain's size and neither the Xbox
/// layout's size nor that rounded up to 128 bytes. Custom Edition's tools
/// write a DXT image a map keeps inside itself the way `bitmaps.map` holds
/// one (V, Yoyorast Island V2 tag 2174: a 64x64 DXT1 cube with 6 mips
/// stores 16464 bytes, six faces of 2744; the Xbox layout is 16808). Every
/// Xbox image's pixel size is its layout's rounded up to 128
/// (`tests/real_disc.rs`), so no Xbox image reads as tight.
pub fn stored_tight(img: &Image) -> bool {
    if !img.format.is_dxt() || img.flags & FLAG_EXTERNAL != 0 {
        return false;
    }
    let Ok(levels) = packed_levels(img) else { return false };
    let faces = if img.kind == ImageKind::Cube { 6 } else { 1 };
    let tight = levels.iter().map(|l| l.4).sum::<usize>() * faces;
    let Some(xbox) = texture_desc(img).ok().and_then(|d| d.layout().ok()).map(|l| l.total_size)
    else {
        return false;
    };
    let stored = img.pixel_size as usize;
    stored == tight && stored != xbox && stored != xbox.next_multiple_of(128)
}

/// One level of a [packed] image's chain: `(level, width, height, depth,
/// bytes)`.
pub(crate) fn packed_levels(img: &Image) -> Result<Vec<(u32, u32, u32, u32, usize)>> {
    let bytes_per_texel = if img.format.is_dxt() {
        None
    } else {
        let mut plain = img.clone();
        plain.flags = (img.flags & !FLAG_LINEAR) | FLAG_SWIZZLED;
        plain.mip_count = 0;
        plain.kind = ImageKind::D2;
        plain.depth = 1;
        let desc = texture_desc(&plain)?;
        Some(desc.format.bytes_per_texel().ok_or_else(|| Error::Unsupported("texel size".into()))? as usize)
    };
    let depth = if img.kind == ImageKind::D3 { u32::from(img.depth).max(1) } else { 1 };
    let mut out = Vec::new();
    for level in 0..=u32::from(img.mip_count) {
        let w = (u32::from(img.width) >> level).max(1);
        let h = (u32::from(img.height) >> level).max(1);
        let d = (depth >> level).max(1);
        let size = match bytes_per_texel {
            Some(b) => w as usize * h as usize * d as usize * b,
            None => {
                let block = if img.format == h1_map::bitmap::PixelFormat::Dxt1 { 8 } else { 16 };
                w.div_ceil(4) as usize * h.div_ceil(4) as usize * block
            }
        };
        out.push((level, w, h, d, size));
    }
    Ok(out)
}

/// Bytes the descriptor's layout covers (for a [packed] image, its tight
/// chain of every face).
pub fn layout_len(img: &Image) -> Result<usize> {
    if packed(img) {
        let faces = if img.kind == ImageKind::Cube { 6 } else { 1 };
        return Ok(packed_levels(img)?.iter().map(|l| l.4).sum::<usize>() * faces);
    }
    Ok(texture_desc(img)?.layout()?.total_size)
}

/// Decodes an image's stored chain from its pixel bytes: every face, then
/// every level, as Halo 2's [`assets::bitmap::decode_bytes`] returns them.
/// The pixel bytes must cover the layout.
pub fn decode_image(img: &Image, pixels: &[u8]) -> Result<Vec<Level>> {
    if packed(img) {
        return decode_packed(img, pixels);
    }
    let desc = texture_desc(img)?;
    let need = desc.layout()?.total_size;
    if pixels.len() < need {
        return Err(Error::Invalid(format!(
            "{} pixel bytes, the layout needs {need}",
            pixels.len()
        )));
    }
    Ok(assets::bitmap::decode_bytes(&desc, &pixels[..need])?)
}

/// Decodes a [packed] image: each level is an image of its own size, read
/// from the tight chain, face by face.
fn decode_packed(img: &Image, pixels: &[u8]) -> Result<Vec<Level>> {
    let levels = packed_levels(img)?;
    let faces = if img.kind == ImageKind::Cube { 6 } else { 1 };
    let chain: usize = levels.iter().map(|l| l.4).sum();
    let need = chain * faces as usize;
    if pixels.len() < need {
        return Err(Error::Invalid(format!(
            "{} pixel bytes, the layout needs {need}",
            pixels.len()
        )));
    }
    let dxt = img.format.is_dxt();
    let mut out = Vec::new();
    for face in 0..faces {
        let mut at = face as usize * chain;
        for &(level, w, h, d, size) in &levels {
            let src = &pixels[at..at + size];
            at += size;
            // A level is one 2D image `depth` slices tall.
            let rows = h * d;
            let mut one = img.clone();
            one.kind = ImageKind::D2;
            one.width = w as u16;
            one.height = rows as u16;
            one.depth = 1;
            one.mip_count = 0;
            one.flags &= !(FLAG_EXTERNAL | FLAG_SWIZZLED | FLAG_LINEAR);
            let data: std::borrow::Cow<[u8]> = if dxt {
                src.into()
            } else {
                // Linear rows pad to 64 bytes; the level is tight, so repad.
                one.flags |= FLAG_LINEAR;
                // P8 bump has no linear twin; as on the Xbox path (swizzled
                // `L8`), its index is read as luminance.
                if one.format == PixelFormat::P8Bump {
                    one.format = PixelFormat::Y8;
                }
                let pitch = texture_desc(&one)?.pitch as usize;
                let row = size / rows as usize;
                let mut padded = vec![0u8; pitch * rows as usize];
                for y in 0..rows as usize {
                    padded[y * pitch..y * pitch + row].copy_from_slice(&src[y * row..(y + 1) * row]);
                }
                padded.into()
            };
            if dxt {
                one.flags |= 0x2;
            }
            for mut l in decode_image(&one, &data)? {
                l.face = face;
                l.level = level;
                l.height = h;
                l.depth = d;
                out.push(l);
            }
        }
    }
    Ok(out)
}

/// Stacks one mip level's faces (or a volume's slices, already stacked by
/// the decoder) into one image.
pub fn stack(levels: &[Level], mip: u32) -> Result<Rgba8Image> {
    let faces: Vec<&Level> = levels.iter().filter(|l| l.level == mip).collect();
    let first = faces
        .first()
        .ok_or_else(|| Error::Invalid(format!("no mip level {mip}")))?;
    let (width, height) = (first.width, first.height * first.depth * faces.len() as u32);
    Ok(Rgba8Image {
        width,
        height,
        rgba: faces.iter().flat_map(|l| l.rgba.iter().copied()).collect(),
    })
}

/// Decoding straight from a [`Bitmap`] read out of its map.
pub trait BitmapExt {
    /// Image `index`, mip level `mip` (0 is the largest), as RGBA8.
    fn decode(&self, map: &H1Map, index: usize, mip: u32) -> Result<Rgba8Image>;
    /// Every level and face of image `index`.
    fn decode_levels(&self, map: &H1Map, index: usize) -> Result<Vec<Level>>;
}

impl BitmapExt for Bitmap {
    fn decode(&self, map: &H1Map, index: usize, mip: u32) -> Result<Rgba8Image> {
        stack(&self.decode_levels(map, index)?, mip)
    }

    /// A P8 bump image decodes through the map's bump palette when it has
    /// one (the normals, as converted), else as its index.
    fn decode_levels(&self, map: &H1Map, index: usize) -> Result<Vec<Level>> {
        let pixels = self.pixels(map, index)?;
        let img = &self.images[index];
        if img.format == PixelFormat::P8Bump
            && let Some(p) = map.bump_palette()
        {
            let (img, px) = crate::bitmaps::convert::expand_bump(img, pixels, Some(p))?;
            return decode_image(&img, &px);
        }
        decode_image(img, pixels)
    }
}
