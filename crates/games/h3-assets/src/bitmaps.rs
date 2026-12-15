//! Halo 3 `bitm` -> Halo 2 `bitm`, as a [`Converted`] block tree
//! (`docs/games/h3/bitmaps.md`).
//!
//! Halo 2's image record holds what a Halo 3 image has, but Halo 2 stores
//! pixels in the Xbox's own layout: DXT blocks, or swizzled (or linear)
//! texels, one chain per image. So each level [`h3_map::bitmap`] untiled is
//! laid out again the Halo 2 way: formats Halo 2 has pass through
//! ([`Conversion::Same`]), the ones it has under another number are retyped
//! ([`Conversion::Retyped`]), and the rest are decoded and stored as the
//! nearest Halo 2 format ([`Conversion::Decoded`], named in [`target`]). An
//! image Halo 2 cannot hold is [`Error::Unsupported`], by name.
//!
//! Every image gets the flags a retail Halo 2 image has (`IMAGE_CACHED`), its
//! own tag's datum as runtime ID, and "none" in the words the texture cache
//! reads (`h1_assets::bitmaps::convert`, which says why).

use h1_assets::bitmaps::convert::{IMAGE_CACHED, IMAGE_NONE_WORDS, LOD_ALIGN};
use h1_assets::models::{Converted, SELF_ID};
use h3_map::bitmap::{Bitmap, Format, Image, Kind, Level};
use map::FourCC;
use map::build::{Block, RawId, RawRef};
use tags::rebuild::BITMAP_RAW_ALIGN;
use tags::records::{BitmapHeader, BitmapImage, BitmapSequence, BitmapSprite};
use tags::wire::{BinaryRecord, Flags16};

use crate::{Error, Result};

/// Halo 2 bitmap root and image offsets used here.
mod h2 {
    pub const SEQUENCES: u32 = 0x3c;
    pub const IMAGES: u32 = 0x44;
    pub const SPRITES: u32 = 0x34;
    pub const LOD_POINTERS: usize = 0x1c;
    pub const LOD_SIZES: usize = 0x34;
    pub const RUNTIME_ID: usize = 0x4c;
}

/// Raised when a converted bitmap's bytes change for the same source
/// bitmap: this module's conversion, the untiling and texel decoding
/// (`h3_map::bitmap`, `h3_map::texel`), [`crate::store::to_store`] or the tag
/// layout (`h1_store::Built`). The import's bitmap memo keys on it, not on
/// the import's converter version, so a bitmap met again is not decoded
/// again (docs/games/h3/import.md, "Sound and bitmap memos").
pub const OUTPUT_VERSION: u32 = 1;

/// Halo 2 image flag bits (`docs/formats/map/map-format.md`).
const FLAG_POWER_OF_TWO: u16 = 0x1;
const FLAG_COMPRESSED: u16 = 0x2;
const FLAG_SWIZZLED: u16 = 0x8;
const FLAG_LINEAR: u16 = 0x10;

/// Halo 2 pixel format numbers used here.
mod fmt {
    pub const A8: u16 = 0;
    pub const Y8: u16 = 1;
    pub const AY8: u16 = 2;
    pub const A8Y8: u16 = 3;
    pub const R5G6B5: u16 = 6;
    pub const A1R5G5B5: u16 = 8;
    pub const A4R4G4B4: u16 = 9;
    pub const X8R8G8B8: u16 = 10;
    pub const A8R8G8B8: u16 = 11;
    pub const DXT1: u16 = 14;
    pub const DXT3: u16 = 15;
    pub const DXT5: u16 = 16;
}

/// How an image's texels get into the Halo 2 format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conversion {
    /// The same format: the bytes pass through.
    Same,
    /// The same texels under Halo 2's number for them (what changes is
    /// named).
    Retyped(&'static str),
    /// Decoded, and stored as the nearest Halo 2 format (what is lost is
    /// named).
    Decoded(&'static str),
}

/// The Halo 2 format a Halo 3 one becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// Halo 2's pixel format number.
    pub h2: u16,
    /// How the texels get there.
    pub how: Conversion,
}

/// The Halo 2 format for a Halo 3 one; every row of the table in
/// `docs/games/h3/bitmaps.md`, "Formats".
pub fn target(f: Format) -> Result<Target> {
    let same = |h2| Ok(Target { h2, how: Conversion::Same });
    let decoded = |h2, what| Ok(Target { h2, how: Conversion::Decoded(what) });
    match f {
        Format::A8 => same(fmt::A8),
        Format::Y8 => same(fmt::Y8),
        Format::Ay8 => same(fmt::AY8),
        Format::A8Y8 => same(fmt::A8Y8),
        Format::R5G6B5 => same(fmt::R5G6B5),
        Format::A1R5G5B5 => same(fmt::A1R5G5B5),
        Format::A4R4G4B4 => same(fmt::A4R4G4B4),
        Format::X8R8G8B8 => same(fmt::X8R8G8B8),
        Format::A8R8G8B8 => same(fmt::A8R8G8B8),
        Format::Dxt1 => same(fmt::DXT1),
        Format::Dxt3 => same(fmt::DXT3),
        Format::Dxt5 => same(fmt::DXT5),
        Format::A4R4G4B4Font => Ok(Target {
            h2: fmt::A4R4G4B4,
            how: Conversion::Retyped("Halo 3's font variant is number 17, which Halo 2 gives to P8 bump"),
        }),
        Format::R8 => decoded(fmt::Y8, "the red channel becomes luminance"),
        Format::Dxt5AMono | Format::Dxt3AMono => decoded(fmt::Y8, "one 8-bit channel (4-bit for dxt3a) as luminance, 8 bits a texel instead of 4"),
        Format::Dxt5A | Format::Dxt5AAlpha | Format::Dxt3A | Format::Dxt3AAlpha => decoded(fmt::A8, "one channel as alpha, 8 bits a texel instead of 4"),
        Format::DxnMonoAlpha => decoded(fmt::A8Y8, "luminance and alpha, 16 bits a texel instead of 8"),
        Format::Dxn => decoded(fmt::A8R8G8B8, "x and y kept, z rebuilt from them into blue, alpha opaque; 32 bits a texel instead of 8"),
        Format::Ctx1 => decoded(fmt::A8R8G8B8, "x and y kept, z rebuilt from them into blue, alpha opaque; 32 bits a texel instead of 4"),
        Format::AbgrFp16 | Format::AbgrFp32 => decoded(fmt::A8R8G8B8, "floats clamped to 0..1 and rounded to 8 bits"),
        Format::V8U8 => decoded(fmt::A8R8G8B8, "signed u and v as x and y, z rebuilt from them into blue, alpha opaque; 32 bits a texel instead of 16"),
        f => Err(Error::Unsupported(format!("bitmap format {}: no Halo 2 format and no conversion", f.name()))),
    }
}

/// What one image became.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConvertedImage {
    /// The Halo 3 format.
    pub from: Format,
    /// Halo 2's format number.
    pub h2: u16,
    /// How the texels got there.
    pub how: Conversion,
    /// Mip levels below the base the Halo 2 image has.
    pub mips: u16,
    /// Mip levels Halo 3 gave that the image does not have: a linear image
    /// (a size that is not a power of two, uncompressed) has no chain.
    pub dropped_mips: u32,
    /// Bytes in its LOD 0 resource.
    pub lod_size: u32,
    /// Halo 2 flags the image got.
    pub flags: u16,
}

/// A decoded normal's texel as Halo 2's A8R8G8B8 (bytes B, G, R, A): `x` and
/// `y` stay where they are, as `0..=255` for `-1..=1`, and blue is the
/// unit-length `z`, as `0..=255` for `0..=1` of the same scale.
pub(crate) fn normal_texel(x: u8, y: u8) -> [u8; 4] {
    let (fx, fy) = (x as f32 / 255.0 * 2.0 - 1.0, y as f32 / 255.0 * 2.0 - 1.0);
    let z = (1.0 - fx * fx - fy * fy).max(0.0).sqrt();
    [((z * 0.5 + 0.5) * 255.0 + 0.5) as u8, y, x, 255]
}

/// A signed bump texel (`v8u8`: `u`, `v` each `-127..=127` for `-1..=1`,
/// -128 read as -1, as the GPU reads a signed byte) as Halo 2's A8R8G8B8
/// normal of [`normal_texel`]: x and y at `0..=255` for `-1..=1`, the
/// unit-length z in blue.
pub(crate) fn signed_normal_texel(u: i8, v: i8) -> [u8; 4] {
    let unit = |c: i8| (c as f32 / 127.0).max(-1.0);
    let (fx, fy) = (unit(u), unit(v));
    let z = (1.0 - fx * fx - fy * fy).max(0.0).sqrt();
    let byte = |f: f32| ((f * 0.5 + 0.5) * 255.0 + 0.5) as u8;
    [byte(z), byte(fy), byte(fx), 255]
}

/// One level's texels as `to` holds them, rows tight.
fn texels(to: Target, level: &Level) -> Result<Vec<u8>> {
    if !matches!(to.how, Conversion::Decoded(_)) {
        return Ok(level.data.clone());
    }
    if (to.h2, level.format) == (fmt::A8R8G8B8, Format::V8U8) {
        // The signed bytes, not the reader's biased RGBA: u then v.
        return Ok(level.data.chunks_exact(2).flat_map(|t| signed_normal_texel(t[0] as i8, t[1] as i8)).collect());
    }
    let rgba = level.to_rgba8()?;
    let px = rgba.chunks_exact(4);
    Ok(match (to.h2, level.format) {
        (fmt::Y8, _) => px.map(|p| p[0]).collect(),
        (fmt::A8, _) => px.map(|p| p[3]).collect(),
        (fmt::A8Y8, _) => px.flat_map(|p| [p[0], p[3]]).collect(),
        (fmt::A8R8G8B8, Format::Dxn | Format::Ctx1) => px.flat_map(|p| normal_texel(p[0], p[1])).collect(),
        (fmt::A8R8G8B8, _) => px.flat_map(|p| [p[2], p[1], p[0], p[3]]).collect(),
        (h2, f) => return Err(Error::Unsupported(format!("decoding {} to Halo 2 format {h2}", f.name()))),
    })
}

/// A Halo 2 image record, for Halo 2's layout rules.
fn h2_image(h2: u16, kind: tags::TextureKind, w: u32, h: u32, mips: u16, flags: u16) -> Result<tags::Image> {
    let dim = |v: u32| u16::try_from(v).map_err(|_| Error::Unsupported(format!("dimension {v} over 65535")));
    let mut wire = BitmapImage::decode(&[0u8; BitmapImage::SIZE]).expect("zeroed record");
    wire.flags = Flags16(flags);
    Ok(tags::Image {
        format: tags::PixelFormat::from(h2),
        kind,
        dimensions: [dim(w)?, dim(h)?, 1],
        mip_count: mips,
        lods: [None; 3],
        low_detail: None,
        wire,
    })
}

/// Lays one image's levels out as Halo 2 stores them. `levels` are the
/// image's [`h3_map::bitmap::Image::levels`]. Gives the LOD 0 bytes (the
/// layout rounded up to [`LOD_ALIGN`]) and the record of what happened.
pub fn convert_image(img: &Image, levels: &[Level]) -> Result<(Vec<u8>, ConvertedImage)> {
    let to = target(img.format)?;
    let kind = match img.kind {
        Kind::D2 => tags::TextureKind::D2,
        Kind::Cube => tags::TextureKind::Cube,
        Kind::Array => return Err(Error::Array("Halo 2 has no texture array".into())),
        Kind::D3 => return Err(Error::Unsupported("volume bitmap: Halo 3 volumes are not read".into())),
    };
    let faces: u32 = if kind == tags::TextureKind::Cube { 6 } else { 1 };
    let compressed = (fmt::DXT1..=fmt::DXT5).contains(&to.h2);
    let (w, h) = (img.width, img.height);
    let pow2 = w.is_power_of_two() && h.is_power_of_two();
    let linear = !compressed && !pow2;

    // Each face's base level, and the 2D chain: levels 0, 1, 2, ... without a gap.
    let face = |f: u32, l: u32| levels.iter().find(|x| x.face == f && x.level == l);
    let mut chain = 0u32;
    while face(0, chain).is_some() {
        chain += 1;
    }
    if chain == 0 {
        return Err(Error::Invalid("image has no levels".into()));
    }
    for f in 0..faces {
        if face(f, 0).is_none() {
            return Err(Error::Invalid(format!("no base level for face {f}")));
        }
    }
    for l in 0..chain {
        let x = face(0, l).expect("counted");
        let (ew, eh) = ((w >> l).max(1), (h >> l).max(1));
        if (x.width, x.height) != (ew, eh) {
            return Err(Error::Invalid(format!("level {l} is {}x{}, a {w}x{h} image has {ew}x{eh}", x.width, x.height)));
        }
    }
    let wanted = if faces > 1 || linear { 0 } else { chain - 1 };
    let mips = u16::try_from(wanted.min(gfx::texture::max_levels(w, h, 1) - 1)).expect("a few");
    let dropped = if faces == 1 { chain - 1 - u32::from(mips) } else { 0 };

    let flags = IMAGE_CACHED
        | if compressed { FLAG_COMPRESSED } else if linear { FLAG_LINEAR } else { FLAG_SWIZZLED }
        | if pow2 { FLAG_POWER_OF_TWO } else { 0 };
    let desc = assets::texture_desc(&h2_image(to.h2, kind, w, h, mips, flags)?, 0)?;
    let layout = desc.layout().map_err(|e| Error::Invalid(format!("layout: {e}")))?;
    let bpt = desc.format.bytes_per_texel().map(|b| b as usize);

    let mut out = vec![0u8; layout.total_size.next_multiple_of(LOD_ALIGN)];
    for f in 0..faces {
        for at in &layout.levels {
            let src = face(f, if faces > 1 { 0 } else { at.level }).ok_or_else(|| Error::Invalid(format!("no level {} of face {f}", at.level)))?;
            if (src.width, src.height) != (at.width, at.height) {
                return Err(Error::Invalid(format!("level {} is {}x{}, the layout has {}x{}", at.level, src.width, src.height, at.width, at.height)));
            }
            let bytes = texels(to, src)?;
            let dst = &mut out[layout.face_stride * f as usize + at.offset..][..at.size];
            if compressed {
                if bytes.len() != at.size {
                    return Err(Error::Invalid(format!("level {} is {} bytes, the layout needs {}", at.level, bytes.len(), at.size)));
                }
                dst.copy_from_slice(&bytes);
            } else {
                let bpt = bpt.ok_or_else(|| Error::Unsupported("texel size".into()))?;
                if bytes.len() != src.width as usize * src.height as usize * bpt {
                    return Err(Error::Invalid(format!("level {} is {} bytes for {bpt} a texel", at.level, bytes.len())));
                }
                if linear {
                    let row = src.width as usize * bpt;
                    for (y, r) in bytes.chunks_exact(row).enumerate() {
                        dst[y * desc.pitch as usize..][..row].copy_from_slice(r);
                    }
                } else {
                    dst.copy_from_slice(&gfx::swizzle::swizzle(&bytes, at.width, at.height, 1, bpt)?);
                }
            }
        }
    }
    let lod_size = u32::try_from(out.len()).map_err(|_| Error::Invalid("LOD over 4 GiB".into()))?;
    Ok((out, ConvertedImage { from: img.format, h2: to.h2, how: to.how, mips, dropped_mips: dropped, lod_size, flags }))
}

/// Converts a Halo 3 bitmap. `levels(i)` gives image `i`'s levels
/// ([`h3_map::bitmap::read_levels`] over its map).
pub fn convert_with(bm: &Bitmap, mut levels: impl FnMut(usize) -> Result<Vec<Level>>) -> Result<(Converted, Vec<ConvertedImage>)> {
    let mut root = Block::zeroed(BitmapHeader::SIZE);
    let first = bm.images.first().map(|i| i.kind.raw()).unwrap_or(0);
    root.put_u16(0, if first == 2 { 2 } else { 0 });

    let mut sequences = Block::zeroed(bm.sequences.len() * BitmapSequence::SIZE);
    for (i, s) in bm.sequences.iter().enumerate() {
        let at = i * BitmapSequence::SIZE;
        let name = s.name.as_bytes();
        let n = name.len().min(31);
        sequences.bytes[at..at + n].copy_from_slice(&name[..n]);
        sequences.put_u16(at + 0x20, s.first_image as u16).put_u16(at + 0x22, s.image_count as u16);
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
        let (bytes, r) = convert_image(img, &levels(i)?)?;
        images
            .put_u32(at, FourCC(*b"bitm").as_u32())
            .put_u16(at + 4, img.width as u16)
            .put_u16(at + 6, img.height as u16)
            .put_u16(at + 0xa, if img.kind == Kind::Cube { 2 } else { 0 })
            .put_u16(at + 0xc, r.h2)
            .put_u16(at + 0xe, r.flags)
            .put_u16(at + 0x14, r.mips);
        images.bytes[at + 8] = 1;
        for w in IMAGE_NONE_WORDS {
            images.put_u32(at + w, u32::MAX);
        }
        images.put_u32(at + h2::LOD_SIZES, r.lod_size);
        images.tag_id((at + h2::RUNTIME_ID) as u32, SELF_ID);
        images.raw((at + h2::LOD_POINTERS) as u32, RawRef::Local(RawId(raw.len())));
        raw.push((bytes, BITMAP_RAW_ALIGN));
        report.push(r);
    }
    let max_mips = report.iter().map(|r| r.mips).max().unwrap_or(0);
    root.put_u16(0x34, max_mips);
    root.block(h2::IMAGES, bm.images.len() as u32, images);
    Ok((Converted { group: FourCC(*b"bitm"), root, raw }, report))
}
