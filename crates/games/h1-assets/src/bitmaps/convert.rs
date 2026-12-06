//! Halo 1 `bitm` -> Halo 2 `bitm`, as a [`Converted`] block tree.
//!
//! Halo 2's image record has room for everything a Halo 1 data element
//! holds, with the same format, type and flag numbers, and both games store
//! a chain the same way (checked on the disc by size and by decoding both).
//! So an image converts **without re-encoding**: its pixel bytes, cut to the
//! Halo 2 layout's size rounded up to 128 bytes (the size every Halo 2 LOD
//! has), become one raw resource, and LOD 0 points at it. LODs 1 and 2 (the
//! chains from mip 1 and 2) stay absent, as Halo 2 leaves them for small
//! textures. Each image's runtime ID (`+0x4c`) is the tag's own datum, as
//! in every retail Halo 2 image, and the flags gain [`IMAGE_CACHED`] as
//! every retail image has; the other runtime bytes (`+0x09`, `+0x16`,
//! `+0x17`), the pixel offset and the low-detail fields stay zero.
//!
//! Halo 2 layouts: `tags::records::{BitmapHeader, BitmapSequence,
//! BitmapSprite, BitmapImage}` (the schema in `crates/formats/tags/schema.rs`) and
//! `tags::rebuild::relocate_bitmap`, which expresses retail Halo 2 bitmaps
//! the same way.

use h1_map::bitmap::{
    Bitmap, FLAG_COMPRESSED, FLAG_EXTERNAL, FLAG_LINEAR, FLAG_PALETTIZED, FLAG_SWIZZLED, Image, ImageKind,
    PixelFormat,
};
use h1_map::bsp::StructureBsp;
use h1_map::{BumpPalette, H1Map, Tag, TagRef};
use crate::models::{Converted, SELF_ID};
use map::FourCC;
use map::build::{Block, RawId, RawRef};
use tags::rebuild::BITMAP_RAW_ALIGN;
use tags::records::{BitmapHeader, BitmapImage, BitmapSequence, BitmapSprite};
use tags::wire::BinaryRecord;

use crate::bitmaps::decode::{h2_image, layout_len, packed, packed_levels, texture_desc};
use crate::bitmaps::{Error, Result};

/// Halo 2 bitmap root offsets used here.
mod h2 {
    pub const SEQUENCES: u32 = 0x3c;
    pub const IMAGES: u32 = 0x44;
    pub const SPRITES: u32 = 0x34;
    pub const LOD_POINTERS: usize = 0x1c;
    pub const LOD_SIZES: usize = 0x34;
    pub const RUNTIME_ID: usize = 0x4c;
    /// The texture cache's handle for each LOD, `0xffffffff` (not
    /// resident) on every retail image (V: all 1,686 of Coagulation's).
    pub const CACHE_HANDLES: usize = 0x28;
}

/// Image words that are "none" (`0xffffffff`) on disc: LOD pointers 1 and
/// 2 (`+0x20`, `+0x24`; only LOD 0 is written) and the three texture cache
/// handles (`+0x28..+0x34`). The texture cache reads a handle other than
/// -1 as "this LOD is already resident in that cache slot" and never loads
/// the pixels (E `0x0012c9fb`..`0x0012ca28`, and the predictor at
/// `0x0012cc23`), so a zero there draws whatever slot 0 holds: Halo 1's
/// textures and lightmap drew as one flat colour.
pub const IMAGE_NONE_WORDS: [usize; 5] = [0x20, 0x24, h2::CACHE_HANDLES, 0x2c, 0x30];

/// Image flag `0x200`: the pixels are a resource the texture cache loads.
/// Every retail Halo 2 image has it (V: all 1,686 of Coagulation's and
/// 2,231 of Delta Approach's: `0x203` DXT, `0x1209` swizzled, `0x290`
/// linear); Halo 1's never do. Without it the cache takes the image as
/// already built and hands back its runtime texture (`+0x50`), which is
/// null, so nothing is bound (E `0x0012cd26`, `0x0012ce81`: `test byte
/// [image+0Fh], 2`). That was the dark Halo 1 lightmap: the stage stayed
/// empty and the lighting pass multiplied by zero.
pub const IMAGE_CACHED: u16 = 0x200;

/// Halo 2 LOD sizes are the layout rounded up to this.
pub const LOD_ALIGN: usize = 128;

/// What one image became.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConvertedImage {
    /// Bytes in its LOD 0 resource.
    pub lod_size: u32,
    /// Halo 1 pixel bytes beyond the Halo 2 LOD size (dropped), or short of
    /// it (zero-filled, negative).
    pub trimmed: i64,
}

/// Converts a Halo 1 bitmap. `pixels(i)` gives image `i`'s stored bytes
/// ([`Bitmap::pixels`] over its map).
pub fn convert_with(
    bm: &Bitmap,
    mut pixels: impl FnMut(usize) -> Result<Vec<u8>>,
) -> Result<(Converted, Vec<ConvertedImage>)> {
    let mut root = Block::zeroed(BitmapHeader::SIZE);
    root.put_u16(0, bm.kind)
        .put_u16(2, bm.encoding)
        .put_u16(4, bm.usage)
        .put_u16(6, bm.flags)
        .put_f32(8, bm.detail_fade)
        .put_f32(0xc, bm.sharpen)
        .put_f32(0x10, bm.bump_height)
        .put_u16(0x14, bm.sprite_budget[0])
        .put_u16(0x16, bm.sprite_budget[1])
        .put_u16(0x18, bm.color_plate[0])
        .put_u16(0x1a, bm.color_plate[1])
        .put_f32(0x2c, bm.blur)
        .put_f32(0x30, bm.alpha_bias)
        .put_u16(0x34, bm.mipmap_count)
        .put_u16(0x36, bm.sprite_usage)
        .put_u16(0x38, bm.sprite_spacing);

    let mut sequences = Block::zeroed(bm.sequences.len() * BitmapSequence::SIZE);
    for (i, s) in bm.sequences.iter().enumerate() {
        let at = i * BitmapSequence::SIZE;
        let name = s.name.as_bytes();
        let n = name.len().min(31);
        sequences.bytes[at..at + n].copy_from_slice(&name[..n]);
        sequences
            .put_u16(at + 0x20, s.first_image as u16)
            .put_u16(at + 0x22, s.image_count as u16);
        let mut sprites = Block::zeroed(s.sprites.len() * BitmapSprite::SIZE);
        for (j, p) in s.sprites.iter().enumerate() {
            let at = j * BitmapSprite::SIZE;
            sprites.put_u16(at, p.image as u16);
            for (k, v) in p.bounds.iter().chain(&p.registration).enumerate() {
                sprites.put_f32(at + 8 + 4 * k, *v);
            }
        }
        sequences.block(at as u32 + h2::SPRITES, s.sprites.len() as u32, sprites);
    }
    root.block(h2::SEQUENCES, bm.sequences.len() as u32, sequences);

    let mut raw = Vec::new();
    let mut report = Vec::new();
    let mut images = Block::zeroed(bm.images.len() * BitmapImage::SIZE);
    for (i, img) in bm.images.iter().enumerate() {
        let at = i * BitmapImage::SIZE;
        let (img, px) = halo2_layout(img, pixels(i)?)?;
        let (bytes, r) = lod_bytes(&img, px)?;
        put_image(&mut images, at, &img);
        for w in IMAGE_NONE_WORDS {
            images.put_u32(at + w, u32::MAX);
        }
        images.put_u32(at + h2::LOD_SIZES, r.lod_size);
        // Every retail Halo 2 image holds its own tag's datum here.
        images.tag_id((at + h2::RUNTIME_ID) as u32, SELF_ID);
        images.raw(
            (at + h2::LOD_POINTERS) as u32,
            RawRef::Local(RawId(raw.len())),
        );
        raw.push((bytes, BITMAP_RAW_ALIGN));
        report.push(r);
    }
    root.block(h2::IMAGES, bm.images.len() as u32, images);
    Ok((
        Converted {
            group: FourCC(*b"bitm"),
            root,
            raw,
        },
        report,
    ))
}

/// Converts the Halo 1 `bitm` tag `tag` of `map`. A P8 bump image becomes
/// `A8R8G8B8` through the map's bump palette ([`expand_bump`]).
pub fn convert_bitmap(map: &H1Map, tag: &Tag) -> Result<(Bitmap, Converted, Vec<ConvertedImage>)> {
    let (bm, src) = read_expanded(map, tag)?;
    let (out, report) = convert_with(&bm, |i| src.pixels(map, i))?;
    Ok((bm, out, report))
}

/// The Halo 1 bitmap `tag` with its P8 bump images restated as
/// [`expand_bump`] makes them, and where their pixels come from.
fn read_expanded(map: &H1Map, tag: &Tag) -> Result<(Bitmap, Expanded)> {
    let source = Bitmap::read(map, tag)?;
    let mut bm = source.clone();
    for img in &mut bm.images {
        if img.format == PixelFormat::P8Bump {
            *img = bump_image(img)?;
        }
    }
    Ok((bm, Expanded { source }))
}

/// A bitmap's stored pixels, a P8 bump image's expanded.
struct Expanded {
    source: Bitmap,
}

impl Expanded {
    fn pixels(&self, map: &H1Map, i: usize) -> Result<Vec<u8>> {
        let img = &self.source.images[i];
        let px = self.source.pixels(map, i)?;
        if img.format != PixelFormat::P8Bump {
            return Ok(px.to_vec());
        }
        if map.bump_palette().is_none()
            && let Some(why) = map.no_bump_palette()
        {
            return Err(Error::Invalid(format!("a P8 bump image needs Halo 1's bump palette: {why}")));
        }
        Ok(expand_bump(img, px, map.bump_palette())?.1)
    }
}

/// A P8 bump image's record as `A8R8G8B8`: the same size, mips and
/// swizzle, no palette flag, its pixel size the new layout's.
fn bump_image(img: &Image) -> Result<Image> {
    let mut out = img.clone();
    out.format = PixelFormat::A8R8G8B8;
    out.flags &= !FLAG_PALETTIZED;
    let need = layout_len(img)?;
    let len = layout_len(&out)?;
    if len != need * 4 {
        return Err(Error::Invalid(format!(
            "P8 bump layout {need} bytes, A8R8G8B8 {len}: not four bytes a texel"
        )));
    }
    out.pixel_size = u32::try_from(len.next_multiple_of(LOD_ALIGN))
        .map_err(|_| Error::Invalid("image over 4 GiB".into()))?;
    Ok(out)
}

/// A P8 bump image (`img`, its stored `pixels`) as `A8R8G8B8`: each index
/// through Halo 1's bump palette, the normal it stands for on the Xbox
/// (`h1_map::bump`). Halo 2 samples a P8 bump through its own palette,
/// whose entries are other normals, so the index can't be kept. The chain
/// keeps its shape: every level is four bytes a texel where it was one,
/// and the swizzle is the same order of texels. Fails without the palette
/// (a map opened without its disc) or for another format.
pub fn expand_bump(
    img: &Image,
    pixels: &[u8],
    palette: Option<&BumpPalette>,
) -> Result<(Image, Vec<u8>)> {
    if img.format != PixelFormat::P8Bump {
        return Err(Error::Invalid(format!("{:?} is not P8 bump", img.format)));
    }
    let palette = palette.ok_or_else(|| {
        Error::Invalid(
            "a P8 bump image needs Halo 1's bump palette, which only the Xbox disc's \
             default.xbe holds (h1_map::disc::Disc::bump_palette); this map was opened without it"
                .into(),
        )
    })?;
    let out = bump_image(img)?;
    let need = layout_len(img)?;
    let indices = pixels.get(..need).ok_or_else(|| {
        Error::Invalid(format!("{} pixel bytes, the layout needs {need}", pixels.len()))
    })?;
    let mut px = palette.expand(indices);
    px.resize(out.pixel_size as usize, 0);
    Ok((out, px))
}

/// [`convert_bitmap`] with every image's alpha made opaque
/// ([`force_opaque`]): for a picture whose stored alpha is not what Halo 1
/// draws it with (`h1_convert::sky_shaders`, Blood Gulch's clear blue sky).
pub fn convert_bitmap_opaque(
    map: &H1Map,
    tag: &Tag,
) -> Result<(Bitmap, Converted, Vec<ConvertedImage>)> {
    let (bm, src) = read_expanded(map, tag)?;
    let (out, report) = convert_with(&bm, |i| {
        let mut px = src.pixels(map, i)?;
        force_opaque(bm.images[i].format, &mut px);
        Ok(px)
    })?;
    Ok((bm, out, report))
}

/// Sets the alpha of every texel of `px`, an image's stored bytes in
/// `format`, to opaque, in place: the bytes are per texel or per block,
/// so the swizzle and the mip chain don't matter. True when every texel
/// now samples opaque: the formats with an alpha byte, nibble or bit
/// (A8, A8R8G8B8, X8R8G8B8, A1R5G5B5, A4R4G4B4), DXT3's explicit and DXT5's
/// interpolated alpha (both endpoints 255, every code the first), and those with none (Y8,
/// R5G6B5, P8 bump). False, unchanged, for AY8 and A8Y8 (alpha shares or
/// sits beside the luminance) and for DXT1, whose transparent texels are a
/// colour code (one more than the block's opaque ones only when its first
/// endpoint is not above its second) that can't be made opaque without
/// re-encoding.
pub fn force_opaque(format: PixelFormat, px: &mut [u8]) -> bool {
    match format {
        PixelFormat::A8 => px.fill(0xff),
        PixelFormat::A8R8G8B8 | PixelFormat::X8R8G8B8 => {
            // B, G, R, A per texel.
            px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 0xff);
        }
        PixelFormat::A1R5G5B5 | PixelFormat::A4R4G4B4 => {
            let top = if format == PixelFormat::A1R5G5B5 {
                0x80
            } else {
                0xf0
            };
            px.iter_mut().skip(1).step_by(2).for_each(|b| *b |= top);
        }
        PixelFormat::Dxt3 => px.chunks_mut(16).for_each(|b| {
            let n = b.len().min(8);
            b[..n].fill(0xff);
        }),
        PixelFormat::Dxt5 => px.chunks_mut(16).for_each(|b| {
            // Endpoints 255 and 255, every texel code 0 (the first
            // endpoint; with equal endpoints code 6 would be 0).
            for (k, v) in b.iter_mut().take(8).enumerate() {
                *v = if k < 2 { 0xff } else { 0 };
            }
        }),
        PixelFormat::Y8 | PixelFormat::R5G6B5 | PixelFormat::P8Bump => {}
        PixelFormat::Ay8 | PixelFormat::A8Y8 | PixelFormat::Dxt1 | PixelFormat::Other(_) => {
            return false;
        }
    }
    true
}

/// An image laid out the way Halo 2 stores it, with the flags that say so.
///
/// A Halo PC (Custom Edition) image ([`packed`]) is a tight chain: every
/// level row-major down to 1x1, each cube face after the one before. Halo
/// 2's texture decoder (`assets::bitmap::texture_desc`) takes an
/// uncompressed image only swizzled or linear, and a DXT chain only down to
/// its first one-block level with cube faces 128-byte aligned. So a packed
/// image is restated:
///
/// | Halo PC image                    | Halo 2 image                         |
/// |----------------------------------|--------------------------------------|
/// | uncompressed, power-of-two sides | swizzled, every level and face       |
/// | uncompressed 2D, other sides     | linear, level 0, rows padded to 64 B |
/// | DXT                              | its blocks at Halo 2's level offsets |
///
/// The external flag (`0x100`, "pixels in `bitmaps.map`") goes. An Xbox
/// image (swizzled, linear or DXT, not external) is returned as it is. A
/// non-power-of-two cube or volume has no Halo 2 form and is refused.
pub fn halo2_layout(img: &Image, pixels: Vec<u8>) -> Result<(Image, Vec<u8>)> {
    if !packed(img) {
        return Ok((img.clone(), pixels));
    }
    let levels = packed_levels(img)?;
    let faces = if img.kind == ImageKind::Cube { 6 } else { 1 };
    let chain: usize = levels.iter().map(|l| l.4).sum();
    if pixels.len() < chain * faces {
        return Err(Error::Invalid(format!(
            "{} pixel bytes, the tight chain needs {}",
            pixels.len(),
            chain * faces
        )));
    }
    let mut out = img.clone();
    out.flags &= !(FLAG_EXTERNAL | FLAG_SWIZZLED | FLAG_LINEAR);
    let depth = if img.kind == ImageKind::D3 { img.depth.max(1) } else { 1 };
    let pow2 = [img.width, img.height, depth].iter().all(|v| v.is_power_of_two());
    let dxt = img.format.is_dxt();
    if dxt {
        out.flags |= FLAG_COMPRESSED;
    } else if pow2 {
        out.flags |= FLAG_SWIZZLED;
    } else if img.kind == ImageKind::D2 {
        // Halo 2's linear images have one level (`texture_desc`).
        out.flags |= FLAG_LINEAR;
        out.mip_count = 0;
    } else {
        return Err(Error::Unsupported(format!(
            "{:?} image {}x{}x{depth}: not powers of two, so neither swizzled nor linear",
            img.kind, img.width, img.height
        )));
    }
    let desc = texture_desc(&out)?;
    let layout = desc.layout()?;
    let mut px = vec![0u8; layout.total_size];
    for face in 0..faces {
        let mut from = face * chain;
        for (k, &(_, w, h, d, size)) in levels.iter().enumerate() {
            let src = &pixels[from..from + size];
            from += size;
            // Halo 2's DXT chain stops sooner; a linear image keeps level 0.
            let Some(l) = layout.levels.get(k) else { continue };
            let to = face * layout.face_stride + l.offset;
            if dxt {
                let n = l.size.min(size);
                px[to..to + n].copy_from_slice(&src[..n]);
            } else if pow2 {
                let bpt = size / (w as usize * h as usize * d as usize);
                let s = gfx::swizzle::swizzle(src, w, h, d, bpt)
                    .map_err(|e| Error::Invalid(format!("swizzle: {e}")))?;
                px[to..to + s.len()].copy_from_slice(&s);
            } else {
                let row = size / h as usize;
                let pitch = desc.pitch as usize;
                for y in 0..h as usize {
                    px[to + y * pitch..][..row].copy_from_slice(&src[y * row..][..row]);
                }
            }
        }
    }
    out.pixel_size = u32::try_from(px.len().next_multiple_of(LOD_ALIGN))
        .map_err(|_| Error::Invalid("image over 4 GiB".into()))?;
    Ok((out, px))
}

/// The image record's fields, Halo 1's values in Halo 2's places.
fn put_image(b: &mut Block, at: usize, img: &Image) {
    b.put_u32(at, FourCC(*b"bitm").as_u32())
        .put_u16(at + 4, img.width)
        .put_u16(at + 6, img.height)
        .put_u16(at + 0xa, img.kind.raw())
        .put_u16(at + 0xc, img.format.raw())
        .put_u16(at + 0xe, img.flags | IMAGE_CACHED)
        .put_u16(at + 0x10, img.registration[0] as u16)
        .put_u16(at + 0x12, img.registration[1] as u16)
        .put_u16(at + 0x14, img.mip_count);
    // Halo 2's depth is a byte; `h2_image` has refused anything larger.
    b.bytes[at + 8] = img.depth as u8;
}

/// LOD 0's bytes: the stored chain, cut or zero-padded to the Halo 2 layout
/// rounded up to [`LOD_ALIGN`].
pub fn lod_bytes(img: &Image, mut pixels: Vec<u8>) -> Result<(Vec<u8>, ConvertedImage)> {
    h2_image(img)?;
    let need = layout_len(img)?;
    if pixels.len() < need {
        return Err(Error::Invalid(format!(
            "{} pixel bytes, the layout needs {need}",
            pixels.len()
        )));
    }
    let size = need.next_multiple_of(LOD_ALIGN);
    let trimmed = pixels.len() as i64 - size as i64;
    pixels.resize(size, 0);
    let lod_size = u32::try_from(size).map_err(|_| Error::Invalid("LOD over 4 GiB".into()))?;
    Ok((pixels, ConvertedImage { lod_size, trimmed }))
}

/// What a structure BSP's lightmaps need from its lightmap bitmap: the
/// `bitm` tag, and per Halo 1 lightmap (the `sbsp` lightmaps block, in
/// order) the image (page) it samples, `None` when it has no lightmap.
#[derive(Debug, Clone, PartialEq)]
pub struct LightmapPages {
    /// The `sbsp`'s lightmap bitmap reference.
    pub bitmap: TagRef,
    /// That tag, when the reference names one.
    pub tag: Option<Tag>,
    /// Per lightmap, its image in [`Self::tag`]'s bitmap.
    pub pages: Vec<Option<u16>>,
}

/// The lightmap bitmap of a structure BSP and the page each lightmap uses.
/// Fails when a page index is outside the bitmap's images.
pub fn lightmap_pages(map: &H1Map, bsp: &StructureBsp) -> Result<LightmapPages> {
    let bitmap = bsp.lightmaps_bitmap();
    let tag = if bitmap.id.is_none() {
        None
    } else {
        Some(map.tag(bitmap.id)?.clone())
    };
    let images = match &tag {
        Some(t) => Bitmap::read(map, t)?.images.len(),
        None => 0,
    };
    let mut pages = Vec::new();
    for l in bsp.lightmaps()? {
        pages.push(match l.bitmap {
            i if i < 0 => None,
            i if (i as usize) < images => Some(i as u16),
            i => {
                return Err(Error::Invalid(format!(
                    "lightmap page {i} of {images} images"
                )));
            }
        });
    }
    Ok(LightmapPages { bitmap, tag, pages })
}
