//! The readers the generated decoders call: one bulk read of an element,
//! then little-endian fields out of the buffer.

use crate::{Decode, Fault, TagBytes};

/// A block's element count above which the tag is taken as corrupt: no
/// retail block is within an order of magnitude of it.
pub const MAX_ELEMENTS: i32 = 1 << 20;

/// `len` bytes at `at`.
pub fn bytes(r: &dyn TagBytes, at: u32, len: u32) -> Result<Vec<u8>, Fault> {
    let mut buf = vec![0u8; len as usize];
    r.read(at, &mut buf)?;
    Ok(buf)
}

/// The root of a group with an engine extension area whose only format is
/// Halo 3 (docs/formats/tags/tag-definitions.md, "Engine extensions"):
/// [`extended_by`] with Halo 3's root reaching `len` and no Halo 1 area.
pub fn extended(r: &dyn TagBytes, at: u32, retail: u32, len: u32) -> Result<Vec<u8>, Fault> {
    extended_by(r, at, retail, len, len, len)
}

/// The root of a group with engine extension areas, `len` bytes: the bytes
/// of the area the tag's own format has, by the loaded map's format table
/// ([`TagBytes::format_at`]), and zeros for the rest. A Halo 3 tag's root
/// reaches `h3_end` (`retail` for a group with no Halo 3 area); a Halo 1
/// tag's reaches `len` when Halo 1's area starts at `h1_from` below `len`,
/// and the bytes between `retail` and `h1_from` (Halo 3's area) are zeros
/// for it; any other tag's root ends at `retail`. The bytes past a root
/// are another block's or tag's, so they are never read for it.
pub fn extended_by(r: &dyn TagBytes, at: u32, retail: u32, h3_end: u32, h1_from: u32, len: u32) -> Result<Vec<u8>, Fault> {
    let mut buf = match r.format_at(at) {
        tags::repo::TagFormat::Halo3 => bytes(r, at, h3_end)?,
        tags::repo::TagFormat::Halo1 if h1_from < len => {
            let mut buf = bytes(r, at, len)?;
            buf[retail as usize..h1_from as usize].fill(0);
            buf
        }
        _ => bytes(r, at, retail)?,
    };
    buf.resize(len as usize, 0);
    Ok(buf)
}

pub fn u8_at(b: &[u8], o: usize) -> u8 {
    b[o]
}

pub fn i8_at(b: &[u8], o: usize) -> i8 {
    b[o] as i8
}

pub fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

pub fn i16_at(b: &[u8], o: usize) -> i16 {
    u16_at(b, o) as i16
}

pub fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

pub fn i32_at(b: &[u8], o: usize) -> i32 {
    u32_at(b, o) as i32
}

pub fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_bits(u32_at(b, o))
}

/// The elements of the block whose count and address are at `o` in `b`. A
/// count of zero or less, or a null address, is an empty block (retail has
/// both: a count with no address).
pub fn block<T: Decode>(r: &dyn TagBytes, b: &[u8], o: usize) -> Result<Vec<T>, Fault> {
    let count = i32_at(b, o);
    let at = u32_at(b, o + 4);
    if count <= 0 || at == 0 {
        return Ok(Vec::new());
    }
    if count > MAX_ELEMENTS {
        return Err(Fault::Count { at, count });
    }
    (0..count as u32)
        .map(|n| T::decode(r, at.wrapping_add(n * T::SIZE)))
        .collect()
}
