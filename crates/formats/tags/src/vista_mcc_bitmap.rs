//! A bitmap image's pixels between the Xbox cache form and the Halo 2 Vista and MCC
//! forms (Vista, MCC), both ways; see `docs/formats/tags/vista-mcc-bitmaps.md`.
//!
//! * [`to_vista_mcc`] takes one Xbox LOD chain (as stored: swizzled or linear
//!   with a 64-byte pitch, cube faces padded to 128 bytes) and gives the Vista/MCC
//!   chain: row-major, tightly packed, the 16-bit formats widened to
//!   `A8R8G8B8`, P8 bump and P8 to `X8R8G8B8` or `A8R8G8B8` through the
//!   game's scene palette ([`to_vista_mcc_with_bump_palette`]), `AY8` widened to
//!   `A8Y8`.
//! * [`from_vista_mcc`] goes the other way for loading a Vista/MCC map in this engine:
//!   the format is kept and the pixels laid out as the Xbox decoders read
//!   them (`assets::bitmap`).
//! * [`lightmap_from_vista_mcc`] and [`lightmap_to_vista_mcc`] take a lightmap page
//!   between Vista's `A8R8G8B8` and the Xbox's P8, through the palette its
//!   `ltmp` pairs it with.
//! * [`pack_vista`] / [`unpack_vista`] and [`pack_mcc`] / [`unpack_mcc`]
//!   are the containers a Vista/MCC LOD is stored in.
//!
//! The element's field layout (Xbox and Vista 0x74, MCC 0xa8) is not this
//! module's: an [`Image`] carries the Xbox element's field meanings.

use crate::records::BitmapImage;
use crate::{Error, PixelFormat, Result, TextureKind};
use std::io::{Read, Write};

/// Element `flags` bit 2: the pixels are palette indices.
pub const FLAG_PALETTIZED: u16 = 1 << 2;
/// Element `flags` bit 3: Xbox Morton-order storage.
pub const FLAG_SWIZZLED: u16 = 1 << 3;
/// Element `flags` bit 4: one level, row-major.
pub const FLAG_LINEAR: u16 = 1 << 4;
/// Element `flags` bit 12: set on every swizzled uncompressed image of the
/// Xbox maps checked (the P8 lightmap pages included) and on no Vista
/// lightmap page; what the engine makes of it is not known.
pub const FLAG_XBOX_12: u16 = 1 << 12;
/// Element `flags` bit 13, set on the Vista/MCC elements of most images.
pub const FLAG_VISTA_MCC: u16 = 1 << 13;
/// Xbox cube faces are padded to this many bytes (the last face is not).
pub const XBOX_FACE_ALIGN: usize = 128;
/// Xbox linear rows are padded to this many bytes.
pub const XBOX_PITCH_ALIGN: usize = 64;
/// Xbox LOD data is padded to this many bytes.
pub const XBOX_LOD_ALIGN: usize = 128;
/// What each MCC chunk inflates to, the last one excepted.
pub const MCC_CHUNK: usize = 0x40000;
/// The largest LOD this module inflates or lays out.
pub const MAX_LOD_BYTES: usize = 256 << 20;

/// One bitmap image's shape and one LOD chain of its pixels. The fields
/// mean what the Xbox element's fields of the same name mean
/// (`records::BitmapImage`); `pixels` is the chain starting at the LOD's
/// first level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u16,
    pub height: u16,
    /// Slices of a volume; 0 or 1 otherwise.
    pub depth: u8,
    pub kind: TextureKind,
    pub format: PixelFormat,
    /// Levels below the base.
    pub mip_count: u16,
    pub flags: u16,
    pub pixels: Vec<u8>,
}

impl Image {
    /// The shape of an element, with a chain of its pixels.
    pub fn from_wire(wire: &BitmapImage, pixels: Vec<u8>) -> Self {
        Self {
            width: wire.width,
            height: wire.height,
            depth: wire.depth,
            kind: wire.kind.0.into(),
            format: wire.format.0.into(),
            mip_count: wire.mip_count,
            flags: wire.flags.0,
            pixels,
        }
    }
}

/// The element's `format` value of a pixel format.
pub fn format_id(format: PixelFormat) -> u16 {
    use PixelFormat as F;
    match format {
        F::A8 => 0,
        F::Y8 => 1,
        F::Ay8 => 2,
        F::A8Y8 => 3,
        F::Rgb565 => 6,
        F::Argb1555 => 8,
        F::Argb4444 => 9,
        F::Xrgb8888 => 10,
        F::Argb8888 => 11,
        F::Dxt1 => 14,
        F::Dxt3 => 15,
        F::Dxt5 => 16,
        F::P8Bump => 17,
        F::P8 => 18,
        F::ArgbF32 => 19,
        F::RgbF32 => 20,
        F::RgbF16 => 21,
        F::V8U8 => 22,
        F::G8B8 => 23,
        F::Unknown(n) => n,
    }
}

/// How a format stores its texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Texel {
    /// Bytes per texel.
    Bytes(usize),
    /// Bytes per 4x4 block.
    Block(usize),
}

fn texel(format: PixelFormat) -> Result<Texel> {
    use PixelFormat as F;
    Ok(match format {
        F::A8 | F::Y8 | F::Ay8 | F::P8Bump | F::P8 => Texel::Bytes(1),
        F::A8Y8 | F::Rgb565 | F::Argb1555 | F::Argb4444 | F::V8U8 | F::G8B8 => Texel::Bytes(2),
        F::Xrgb8888 | F::Argb8888 => Texel::Bytes(4),
        F::Dxt1 => Texel::Block(8),
        F::Dxt3 | F::Dxt5 => Texel::Block(16),
        F::ArgbF32 | F::RgbF32 | F::RgbF16 => return Err(Error::Invalid("float bitmap formats are not converted")),
        F::Unknown(_) => return Err(Error::Invalid("unknown bitmap format")),
    })
}

/// Bytes of one tightly packed level.
fn level_bytes(t: Texel, w: u32, h: u32, d: u32) -> usize {
    let (w, h, d) = (w as usize, h as usize, d as usize);
    match t {
        Texel::Bytes(b) => w * h * d * b,
        Texel::Block(b) => w.div_ceil(4) * h.div_ceil(4) * d * b,
    }
}

/// Whether the Xbox decoders read this format in linear storage
/// (`assets::bitmap::FORMAT_TABLE`'s linear column).
fn has_linear_form(format: PixelFormat) -> bool {
    use PixelFormat as F;
    matches!(
        format,
        F::A8 | F::Y8 | F::Ay8 | F::A8Y8 | F::Rgb565 | F::Argb1555 | F::Argb4444 | F::Xrgb8888 | F::Argb8888 | F::V8U8 | F::G8B8
    )
}

/// The levels a 2D or cube DXT chain stores on the Xbox: it stops at the
/// first level that fits one 4x4 block (`assets::bitmap::stored_dxt_levels`).
fn stored_dxt_levels(mut w: u32, mut h: u32) -> u32 {
    let mut n = 1;
    while w > 4 || h > 4 {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        n += 1;
    }
    n
}

/// An image's dimensions, faces and declared level count.
#[derive(Clone, Copy, Debug)]
struct Shape {
    w: u32,
    h: u32,
    d: u32,
    faces: u32,
    levels: u32,
}

impl Shape {
    fn of(image: &Image) -> Result<Self> {
        let (w, h) = (u32::from(image.width), u32::from(image.height));
        if w == 0 || h == 0 {
            return Err(Error::Invalid("bitmap image with a zero dimension"));
        }
        let depth = u32::from(image.depth);
        let (d, faces) = match image.kind {
            TextureKind::D2 if depth <= 1 => (1, 1),
            TextureKind::D2 => return Err(Error::Invalid("2D bitmap image with depth above 1")),
            TextureKind::D3 if depth >= 1 => (depth, 1),
            TextureKind::D3 => return Err(Error::Invalid("volume bitmap image with zero depth")),
            TextureKind::Cube if w == h && depth <= 1 => (1, 6),
            TextureKind::Cube => return Err(Error::Invalid("cube bitmap image is not square or has depth")),
            TextureKind::Unknown(_) => return Err(Error::Invalid("unknown bitmap image kind")),
        };
        let levels = u32::from(image.mip_count) + 1;
        let max = 32 - w.max(h).max(d).leading_zeros();
        if levels > max {
            return Err(Error::Invalid("bitmap image has more levels than its size allows"));
        }
        Ok(Self { w, h, d, faces, levels })
    }

    /// Level `n`'s dimensions.
    fn mip(&self, n: u32) -> (u32, u32, u32) {
        ((self.w >> n).max(1), (self.h >> n).max(1), (self.d >> n).max(1))
    }

    fn pow2(&self) -> bool {
        self.w.is_power_of_two() && self.h.is_power_of_two() && self.d.is_power_of_two()
    }
}

fn is_dxt(format: PixelFormat) -> bool {
    matches!(format, PixelFormat::Dxt1 | PixelFormat::Dxt3 | PixelFormat::Dxt5)
}

fn cap(len: usize) -> Result<usize> {
    if len > MAX_LOD_BYTES {
        return Err(Error::Invalid("bitmap LOD exceeds the size cap"));
    }
    Ok(len)
}

/// Bytes of a Vista/MCC LOD chain starting at level `lod`: every face, every level
/// from `lod` to the last, tightly packed, no padding. The length an
/// unpacked Vista/MCC LOD has.
pub fn vista_mcc_lod_len(image: &Image, lod: u32) -> Result<usize> {
    let s = Shape::of(image)?;
    if lod >= s.levels {
        return Err(Error::Invalid("bitmap LOD beyond its levels"));
    }
    let t = texel(image.format)?;
    let face: usize = (lod..s.levels)
        .map(|n| {
            let (w, h, d) = s.mip(n);
            level_bytes(t, w, h, d)
        })
        .sum();
    cap(face * s.faces as usize)
}

/// Morton-order texel index tables for one `w x h x d` power-of-two level:
/// address bits are handed out from the bottom, round-robin x, y, z,
/// skipping an axis whose bits are used up.
struct Morton {
    x: Vec<u32>,
    y: Vec<u32>,
    z: Vec<u32>,
}

impl Morton {
    fn new(w: u32, h: u32, d: u32) -> Result<Self> {
        if !(w.is_power_of_two() && h.is_power_of_two() && d.is_power_of_two()) {
            return Err(Error::Invalid("swizzled bitmap level is not a power of two"));
        }
        if w.trailing_zeros() + h.trailing_zeros() + d.trailing_zeros() > 31 {
            return Err(Error::Invalid("swizzled bitmap level is too large"));
        }
        let mut left = [w.trailing_zeros(), h.trailing_zeros(), d.trailing_zeros()];
        let mut masks = [0u32; 3];
        let mut bit = 0;
        while left.iter().any(|&n| n > 0) {
            for axis in 0..3 {
                if left[axis] > 0 {
                    masks[axis] |= 1 << bit;
                    bit += 1;
                    left[axis] -= 1;
                }
            }
        }
        let spread = |size: u32, mask: u32| -> Vec<u32> {
            (0..size)
                .map(|v| {
                    let (mut out, mut src, mut m) = (0u32, v, mask);
                    while m != 0 {
                        let low = m.isolate_lowest_one();
                        if src & 1 != 0 {
                            out |= low;
                        }
                        src >>= 1;
                        m &= m - 1;
                    }
                    out
                })
                .collect()
        };
        Ok(Self { x: spread(w, masks[0]), y: spread(h, masks[1]), z: spread(d, masks[2]) })
    }

    /// Calls `f(row_major_index, swizzled_index)` for every texel.
    fn each(&self, mut f: impl FnMut(usize, usize)) {
        let mut i = 0;
        for &z in &self.z {
            for &y in &self.y {
                for &x in &self.x {
                    f(i, (x | y | z) as usize);
                    i += 1;
                }
            }
        }
    }
}

/// A swizzled level, row-major.
fn unswizzle(src: &[u8], w: u32, h: u32, d: u32, bpt: usize) -> Result<Vec<u8>> {
    let m = Morton::new(w, h, d)?;
    let mut out = vec![0; src.len()];
    m.each(|i, s| out[i * bpt..(i + 1) * bpt].copy_from_slice(&src[s * bpt..(s + 1) * bpt]));
    Ok(out)
}

/// A row-major level, swizzled.
fn swizzle(src: &[u8], w: u32, h: u32, d: u32, bpt: usize) -> Result<Vec<u8>> {
    let m = Morton::new(w, h, d)?;
    let mut out = vec![0; src.len()];
    m.each(|i, s| out[s * bpt..(s + 1) * bpt].copy_from_slice(&src[i * bpt..(i + 1) * bpt]));
    Ok(out)
}

/// What a texel becomes on the way to Vista/MCC.
#[derive(Clone, Copy)]
enum Widen<'a> {
    Copy,
    Argb4444,
    Argb1555,
    Rgb565,
    Ay8,
    Palette(&'a [u32; 256]),
}

/// `n`-bit channel to 8 bits by repeating its top bits.
fn expand(v: u16, bits: u32) -> u8 {
    let v = u32::from(v) & ((1 << bits) - 1);
    let mut out = v << (8 - bits);
    let mut have = bits;
    while have < 8 {
        out |= out >> have;
        have *= 2;
    }
    out as u8
}

/// An `A8R8G8B8` texel as stored (little-endian: B, G, R, A).
fn argb(a: u8, r: u8, g: u8, b: u8) -> [u8; 4] {
    [b, g, r, a]
}

impl Widen<'_> {
    fn apply(self, src: &[u8], out: &mut Vec<u8>) {
        let words = || src.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p));
        match self {
            Self::Copy => out.extend_from_slice(src),
            Self::Argb4444 => {
                for v in words() {
                    out.extend(argb(expand(v >> 12, 4), expand(v >> 8, 4), expand(v >> 4, 4), expand(v, 4)));
                }
            }
            Self::Argb1555 => {
                for v in words() {
                    let a = if v & 0x8000 != 0 { 0xff } else { 0 };
                    out.extend(argb(a, expand(v >> 10, 5), expand(v >> 5, 5), expand(v, 5)));
                }
            }
            Self::Rgb565 => {
                for v in words() {
                    out.extend(argb(0xff, expand(v >> 11, 5), expand(v >> 5, 6), expand(v, 5)));
                }
            }
            // A8Y8 (D3D A8L8) stores luminance in the low byte.
            Self::Ay8 => {
                for &v in src {
                    out.extend([v, v]);
                }
            }
            Self::Palette(p) => {
                for &v in src {
                    out.extend(p[usize::from(v)].to_le_bytes());
                }
            }
        }
    }
}

/// An Xbox image's chain (its `pixels`) in the Vista/MCC form: unswizzled, the
/// pitch padding and face padding dropped, `A4R4G4B4`, `A1R5G5B5` and
/// `R5G6B5` widened to `A8R8G8B8`, `AY8` to `A8Y8`, DXT kept. `flags`
/// loses the swizzled bit and gains bit 13. A DXT chain keeps the levels
/// the Xbox stores, and `mip_count` says so.
///
/// P8 bump and P8 are refused here: their colours are the palette bound
/// at the sampling stage, which the tag does not hold. Use
/// [`to_vista_mcc_with_bump_palette`].
pub fn to_vista_mcc(xbox: &Image) -> Result<Image> {
    convert_to_vista_mcc(xbox, Through::Nothing)
}

/// [`to_vista_mcc`], with P8 bump and P8 widened through `palette` (the game's
/// bump colour table, `A8R8G8B8` entries: the scene palette of the disc's
/// `default.xbe`, `crate::lighting::scene_palette`, which the Xbox binds
/// at stages 0..2). The result is `X8R8G8B8` when every texel of the
/// chain takes an opaque entry and `A8R8G8B8` otherwise, as the Vista
/// maps store the same-named bump bitmaps. For P8 it is an approximation:
/// a P8 image sampled at stage 3 reads another palette, and no Vista
/// bitmap of a P8 image's name was compared
/// (docs/formats/tags/vista-mcc-bitmaps.md, "P8 on Vista").
pub fn to_vista_mcc_with_bump_palette(xbox: &Image, palette: &[u32; 256]) -> Result<Image> {
    convert_to_vista_mcc(xbox, Through::Bump(palette))
}

/// The palette a P8 image widens through on the way to Vista/MCC.
#[derive(Clone, Copy)]
enum Through<'a> {
    /// None: P8 and P8 bump are refused.
    Nothing,
    /// The game's bump palette, for P8 bump and (approximated) P8.
    Bump(&'a [u32; 256]),
    /// The palette the `ltmp` pairs a lightmap page with, for P8.
    Lightmap(&'a [u32; 256]),
}

fn convert_to_vista_mcc(x: &Image, through: Through<'_>) -> Result<Image> {
    use PixelFormat as F;
    let s = Shape::of(x)?;
    let t = texel(x.format)?;
    let dxt = is_dxt(x.format);
    let swizzled = !dxt && x.flags & FLAG_SWIZZLED != 0;
    let linear = !dxt && x.flags & FLAG_LINEAR != 0;
    if dxt {
        if s.d > 1 {
            return Err(Error::Invalid("DXT volumes are not converted (Xbox chain layout unverified)"));
        }
    } else if swizzled == linear {
        return Err(Error::Invalid("uncompressed Xbox image must be exactly one of swizzled or linear"));
    }
    if linear && (s.levels != 1 || s.faces != 1 || s.d != 1) {
        return Err(Error::Invalid("linear Xbox image with levels, faces or slices"));
    }
    let lightmap = matches!(through, Through::Lightmap(_));
    let (mut format, widen) = match (x.format, through) {
        (F::P8, Through::Lightmap(p)) => (F::Argb8888, Widen::Palette(p)),
        (_, Through::Lightmap(_)) => return Err(Error::Invalid("a lightmap page that is not P8 has no palette to widen through")),
        (F::Argb4444, _) => (F::Argb8888, Widen::Argb4444),
        (F::Argb1555, _) => (F::Argb8888, Widen::Argb1555),
        (F::Rgb565, _) => (F::Argb8888, Widen::Rgb565),
        (F::Ay8, _) => (F::A8Y8, Widen::Ay8),
        (F::P8Bump, Through::Bump(p)) => (F::Argb8888, Widen::Palette(p)),
        (F::P8Bump, _) => return Err(Error::Invalid("P8 bump needs the game's bump palette (to_vista_mcc_with_bump_palette)")),
        // A P8 image no `ltmp` names: the scene palette, as an approximation.
        (F::P8, Through::Bump(p)) => (F::Argb8888, Widen::Palette(p)),
        (F::P8, _) => return Err(Error::Invalid("P8 has no palette in the tag; give the scene palette (to_vista_mcc_with_bump_palette; a lightmap page: lightmap_to_vista_mcc)")),
        (f, _) => (f, Widen::Copy),
    };
    let levels = if dxt { s.levels.min(stored_dxt_levels(s.w, s.h)) } else { s.levels };
    let mut out = Vec::new();
    let mut face_start = 0usize;
    for _ in 0..s.faces {
        let mut at = face_start;
        for n in 0..levels {
            let (w, h, d) = s.mip(n);
            let tight = level_bytes(t, w, h, d);
            let row = tight / (h * d) as usize;
            let stored = if linear { row.next_multiple_of(XBOX_PITCH_ALIGN) * h as usize } else { tight };
            let end = at.checked_add(stored).filter(|&e| e <= x.pixels.len());
            let src = &x.pixels[at..end.ok_or(Error::Invalid("Xbox pixels are shorter than their layout"))?];
            match t {
                Texel::Bytes(bpt) if swizzled => widen.apply(&unswizzle(src, w, h, d, bpt)?, &mut out),
                Texel::Bytes(_) if linear => {
                    for r in src.chunks(row.next_multiple_of(XBOX_PITCH_ALIGN)) {
                        widen.apply(&r[..row], &mut out);
                    }
                }
                _ => widen.apply(src, &mut out),
            }
            at += stored;
        }
        face_start += (at - face_start).next_multiple_of(XBOX_FACE_ALIGN);
        cap(out.len())?;
    }
    if lightmap {
        // Vista's lightmap pages: A8R8G8B8, bits 3, 12 and 13 clear.
        let flags = x.flags & !(FLAG_SWIZZLED | FLAG_XBOX_12 | FLAG_PALETTIZED);
        return Ok(x.reshaped(format, levels, flags, out));
    }
    let mut flags = (x.flags & !FLAG_SWIZZLED) | FLAG_VISTA_MCC;
    if matches!(widen, Widen::Palette(_)) {
        flags &= !FLAG_PALETTIZED;
        // Bump palette entries are opaque or clear; a chain that takes no
        // clear entry has no alpha to keep.
        if out.as_chunks::<4>().0.iter().all(|t| t[3] == 0xff) {
            format = F::Xrgb8888;
        }
    }
    Ok(x.reshaped(format, levels, flags, out))
}

impl Image {
    /// This image's shape with another format, level count, flags and pixels.
    fn reshaped(&self, format: PixelFormat, levels: u32, flags: u16, pixels: Vec<u8>) -> Self {
        Self {
            width: self.width,
            height: self.height,
            depth: self.depth,
            kind: self.kind,
            format,
            mip_count: (levels - 1) as u16,
            flags,
            pixels,
        }
    }
}

/// A Vista/MCC image's chain (its `pixels`, as [`unpack_vista`] gives them) in
/// the Xbox form this engine's decoders read: the format kept; an
/// uncompressed image whose sides are powers of two is swizzled, and only
/// a single 2D level that is not, of a format the decoders read linear, is
/// made linear (rows padded to 64 bytes); cube faces padded to 128 bytes,
/// the chain padded to 128. The Xbox maps swizzle every power-of-two image
/// outside the HUD and UI cache policies, and an object or structure pass
/// refuses a linear stage image (`native_render::stage_images`), so a
/// power-of-two picture made linear would draw nothing there. A DXT chain
/// is cut to the levels the Xbox stores, and `mip_count` says so.
pub fn from_vista_mcc(pc: &Image) -> Result<Image> {
    let s = Shape::of(pc)?;
    let t = texel(pc.format)?;
    let dxt = is_dxt(pc.format);
    if pc.flags & FLAG_SWIZZLED != 0 {
        return Err(Error::Invalid("Vista/MCC bitmap image is marked swizzled"));
    }
    if dxt && s.d > 1 {
        return Err(Error::Invalid("DXT volumes are not converted (Xbox chain layout unverified)"));
    }
    if !dxt && !has_linear_form(pc.format) && !matches!(pc.format, PixelFormat::P8 | PixelFormat::P8Bump) {
        return Err(Error::Invalid("bitmap format has no Xbox form"));
    }
    let levels = if dxt { s.levels.min(stored_dxt_levels(s.w, s.h)) } else { s.levels };
    let linear = !dxt && !s.pow2() && has_linear_form(pc.format) && levels == 1 && s.faces == 1 && s.d == 1;
    let swizzled = !dxt && !linear;
    if swizzled && !s.pow2() {
        return Err(Error::Invalid("bitmap image can be neither linear nor swizzled (not a power of two)"));
    }
    let vista_mcc_face = vista_mcc_lod_len(pc, 0)? / s.faces as usize;
    if pc.pixels.len() < vista_mcc_face * s.faces as usize {
        return Err(Error::Invalid("Vista/MCC pixels are shorter than their layout"));
    }
    let mut out = Vec::new();
    for face in 0..s.faces as usize {
        let face_start = out.len();
        let mut at = face * vista_mcc_face;
        for n in 0..levels {
            let (w, h, d) = s.mip(n);
            let tight = level_bytes(t, w, h, d);
            let src = &pc.pixels[at..at + tight];
            match t {
                Texel::Bytes(bpt) if swizzled => out.extend(swizzle(src, w, h, d, bpt)?),
                Texel::Bytes(_) if linear => {
                    let row = tight / h as usize;
                    let pitch = row.next_multiple_of(XBOX_PITCH_ALIGN);
                    for r in src.chunks(row) {
                        out.extend_from_slice(r);
                        out.resize(out.len() + pitch - row, 0);
                    }
                }
                _ => out.extend_from_slice(src),
            }
            at += tight;
        }
        if face + 1 < s.faces as usize {
            out.resize(face_start + (out.len() - face_start).next_multiple_of(XBOX_FACE_ALIGN), 0);
        }
        cap(out.len())?;
    }
    out.resize(out.len().next_multiple_of(XBOX_LOD_ALIGN), 0);
    let mut flags = pc.flags & !(FLAG_VISTA_MCC | FLAG_LINEAR | FLAG_SWIZZLED);
    if linear {
        flags |= FLAG_LINEAR;
    }
    if swizzled {
        flags |= FLAG_SWIZZLED;
    }
    Ok(pc.reshaped(pc.format, levels, flags, out))
}

/// An Xbox P8 lightmap page in Vista's form: each index widened to its
/// entry of `palette` (the `ltmp` palette the page's render infos name),
/// row-major `A8R8G8B8`; `flags` loses bits 2, 3 and 12 and does not gain
/// bit 13, as Vista's lightmap pages hold them. A page that is not P8 is
/// refused.
pub fn lightmap_to_vista_mcc(xbox: &Image, palette: &[u32; 256]) -> Result<Image> {
    convert_to_vista_mcc(xbox, Through::Lightmap(palette))
}

/// How a lightmap page's texels fit the palette [`lightmap_from_vista_mcc`] took
/// them through, over every level of the chain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaletteFit {
    /// Texels.
    pub texels: u32,
    /// Texels equal to their entry (all four bytes).
    pub exact: u32,
    /// Texels with alpha below 255: Vista's fill outside the page's charts.
    pub translucent: u32,
    /// The largest colour channel difference between an opaque texel and
    /// its entry.
    pub max_error: u8,
}

impl PaletteFit {
    /// Whether every texel is its entry.
    pub fn is_exact(&self) -> bool {
        self.exact == self.texels
    }
}

/// The palette entry nearest `texel` (an `A8R8G8B8` word) by its colour:
/// the least squared distance over red, green and blue, alpha ignored; the
/// lowest index of equals.
fn nearest_entry(palette: &[u32; 256], texel: u32) -> u8 {
    let channel = |w: u32, s: u32| ((w >> s) & 0xff) as i32;
    let mut best = (i32::MAX, 0u8);
    for (i, &e) in palette.iter().enumerate() {
        let d: i32 = [0, 8, 16].iter().map(|&s| (channel(texel, s) - channel(e, s)).pow(2)).sum();
        if d < best.0 {
            best = (d, i as u8);
            if d == 0 {
                break;
            }
        }
    }
    best.1
}

/// A Vista lightmap page (row-major `A8R8G8B8` or `X8R8G8B8`, as
/// [`unpack_vista`] gives it) as the Xbox's P8 page through `palette`, the
/// `ltmp` palette its render infos name: each texel becomes the index of
/// its nearest entry by colour ([`PaletteFit`] says how near), the chain
/// swizzled and padded as [`from_vista_mcc`] lays out P8; `flags` gains bits 3
/// and 12, as the Xbox pages hold them. Vista's texels are mostly not
/// entries of the palette (docs/formats/tags/vista-mcc-bitmaps.md, "Lightmap
/// pages"), so the result is exact only when the fit says so.
pub fn lightmap_from_vista_mcc(pc: &Image, palette: &[u32; 256]) -> Result<(Image, PaletteFit)> {
    let opaque = match pc.format {
        PixelFormat::Argb8888 => false,
        PixelFormat::Xrgb8888 => true,
        _ => return Err(Error::Invalid("a lightmap page that is not A8R8G8B8 or X8R8G8B8 is not made P8")),
    };
    if pc.kind != TextureKind::D2 {
        return Err(Error::Invalid("a lightmap page that is not 2D is not made P8"));
    }
    let len = vista_mcc_lod_len(pc, 0)?;
    let texels = pc.pixels.get(..len).ok_or(Error::Invalid("Vista/MCC pixels are shorter than their layout"))?;
    let mut fit = PaletteFit::default();
    let mut found: std::collections::HashMap<u32, u8> = std::collections::HashMap::new();
    let mut indices = Vec::with_capacity(len / 4);
    for t in texels.as_chunks::<4>().0 {
        let mut word = u32::from_le_bytes(*t);
        if opaque {
            word |= 0xff00_0000;
        }
        let i = *found.entry(word & 0x00ff_ffff).or_insert_with(|| nearest_entry(palette, word));
        let entry = palette[usize::from(i)];
        fit.texels += 1;
        if entry == word {
            fit.exact += 1;
        }
        if word >> 24 != 0xff {
            fit.translucent += 1;
        } else {
            let error = [0, 8, 16].iter().map(|&s| ((word >> s) as u8).abs_diff((entry >> s) as u8)).max().unwrap_or(0);
            fit.max_error = fit.max_error.max(error);
        }
        indices.push(i);
    }
    let p8 = pc.reshaped(PixelFormat::P8, u32::from(pc.mip_count) + 1, pc.flags, indices);
    let mut x = from_vista_mcc(&p8)?;
    x.flags |= FLAG_XBOX_12;
    Ok((x, fit))
}

fn inflate(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .take(limit as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|_| Error::Invalid("bitmap LOD zlib stream is corrupt"))?;
    if out.len() > limit {
        return Err(Error::Invalid("bitmap LOD inflates past its limit"));
    }
    Ok(out)
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(data).expect("writing to a Vec");
    z.finish().expect("writing to a Vec")
}

/// A Vista LOD: one zlib stream (`78 DA`).
pub fn pack_vista(lod: &[u8]) -> Vec<u8> {
    deflate(lod)
}

/// A Vista LOD's pixels.
pub fn unpack_vista(data: &[u8]) -> Result<Vec<u8>> {
    inflate(data, MAX_LOD_BYTES)
}

/// An MCC bitmap blob: `u32` chunk count, an `i32` size per chunk, then
/// the chunks. Each chunk holds 0x40000 bytes of the LOD (the last holds
/// the rest) as a zlib stream, or raw with its size negated when zlib
/// would not make it smaller.
pub fn pack_mcc(lod: &[u8]) -> Vec<u8> {
    let chunks: Vec<(bool, Vec<u8>)> = lod
        .chunks(MCC_CHUNK)
        .map(|c| {
            let z = deflate(c);
            if z.len() < c.len() { (true, z) } else { (false, c.to_vec()) }
        })
        .collect();
    let mut out = Vec::with_capacity(4 + 4 * chunks.len() + chunks.iter().map(|c| c.1.len()).sum::<usize>());
    out.extend((chunks.len() as u32).to_le_bytes());
    for (zlib, c) in &chunks {
        let n = c.len() as i32;
        out.extend((if *zlib { n } else { -n }).to_le_bytes());
    }
    for (_, c) in &chunks {
        out.extend_from_slice(c);
    }
    out
}

/// An MCC bitmap blob's pixels. Every chunk but the last must give 0x40000
/// bytes; bytes after the last chunk are refused.
pub fn unpack_mcc(data: &[u8]) -> Result<Vec<u8>> {
    let short = Error::Invalid("MCC bitmap blob is shorter than its chunk table");
    let n = u32::from_le_bytes(*data.first_chunk::<4>().ok_or(short)?) as usize;
    if n > MAX_LOD_BYTES / MCC_CHUNK + 1 {
        return Err(Error::Invalid("MCC bitmap blob has too many chunks"));
    }
    let table = data.get(4..4 + 4 * n).ok_or(Error::Invalid("MCC bitmap blob is shorter than its chunk table"))?;
    let mut at = 4 + 4 * n;
    let mut out = Vec::new();
    for (i, size) in table.as_chunks::<4>().0.iter().map(|s| i32::from_le_bytes(*s)).enumerate() {
        if size == 0 {
            return Err(Error::Invalid("MCC bitmap chunk of size zero"));
        }
        let len = size.unsigned_abs() as usize;
        let chunk = data.get(at..at + len).ok_or(Error::Invalid("MCC bitmap chunk runs past the blob"))?;
        at += len;
        let before = out.len();
        if size < 0 {
            if len > MCC_CHUNK {
                return Err(Error::Invalid("MCC raw bitmap chunk is larger than a chunk"));
            }
            out.extend_from_slice(chunk);
        } else {
            out.extend(inflate(chunk, MCC_CHUNK)?);
        }
        if i + 1 < n && out.len() - before != MCC_CHUNK {
            return Err(Error::Invalid("MCC bitmap chunk other than the last is not 0x40000 bytes"));
        }
    }
    if at != data.len() {
        return Err(Error::Invalid("MCC bitmap blob has bytes after its last chunk"));
    }
    Ok(out)
}

#[cfg(test)]
#[path = "vista_mcc_bitmap_tests.rs"]
mod tests;
