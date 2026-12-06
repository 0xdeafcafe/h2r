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

/// The root of a group with an engine extension area
/// (docs/formats/tags/tag-definitions.md, "Engine extensions"): the whole
/// root at `at` for a tag in the extension's format (Halo 3's, by the
/// loaded map's format table, [`TagBytes::format_at`]), whose root always
/// reaches `len`; for any other tag, `retail` bytes and zeros for the
/// area. A retail tag's root ends at `retail` and the bytes after it are
/// another block's or tag's, so they are never read for it.
pub fn extended(r: &dyn TagBytes, at: u32, retail: u32, len: u32) -> Result<Vec<u8>, Fault> {
    if r.format_at(at) == tags::defs::EXTENSION_FORMAT {
        return bytes(r, at, len);
    }
    let mut buf = bytes(r, at, retail)?;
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
