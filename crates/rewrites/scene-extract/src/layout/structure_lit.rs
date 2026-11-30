//! The streams the object draw adds for a model record lit by the
//! structure's lightmap (Code, `h2 disasm`; docs/rewrites/native-render/objects/native-objects-programs.md,
//! "The vertex streams").
//!
//! - **The class.** The record writer (`0x0002cf29`) stores `0x0002d000`'s
//!   answer in the record word's bits 29..31. For a model record it is 1
//!   when the record's lightmap placement (`+0xc` bits 18..28, not
//!   `0x7ff`) names this model in the active lightmap's group and the
//!   placement's block is resident (`0x0012de70(block + 0xc, 3)`); 2 or 3
//!   otherwise. 0 is only for a record without a model (the BSP's
//!   instances) and 4 is never written.
//! - **The streams.** The object draw (`0x0004d0b0`, `0x0004d2e4`..
//!   `0x0004d362`), for a record with a model whose implementation is not 2
//!   or 3 and whose placement is not `0x7ff`, takes the lightmap
//!   `[0x004e0344]`'s group (`+0x84`), its placement map (`+0x64`, 12 bytes
//!   a placement: `+2` the block index, `+8` the per-section u16s) and
//!   the block (`+0x44`, `0x38` bytes). The block's flags byte `+0` gates
//!   two stream headers, `0x20` bytes apart at `[[block + 0x34] + 4]`
//!   (`+0` the type, `+1` the stride, `+4` and `+8` the offset, `+0x10` the
//!   D3D vertex buffer):
//!   - bit 0, the lighting vector: the first header, its offset the
//!     section's u16 times 4 (`0x0004d326`). The stream setup declares it
//!     with type `0x30`'s format whatever its type byte (`0x0001c9e0`):
//!     semantic 8, a normalised 11:11:10 triple.
//!   - bit 1, the vertex colour: the second header (`0x0004dc60`), its
//!     offset the u16 times 4 for type `0x2e` and times 3 for any other;
//!     declared with its own type's format (`0x0001ca25`): `0x2e` a
//!     `D3DCOLOR`, `0x2f` three bytes, both semantic 14.
//!
//! `0x0001c8c0` binds the colour, then the lighting vector, after the
//! section's own streams, and fails while a semantic the classification
//! lists has no stream; the draw then skips the part (`0x0004d5a5`). No
//! stream of a model draw carries the lightmap coordinate (semantic 9).

use crate::GuestRead;
use crate::layout::decorators::{RESIDENT, RESOURCE_DATA, STREAM_BUFFER, STREAM_STRIDE};

/// The active lightmap (`0x0002d005`, `0x0004d2e4`).
pub const LIGHTMAP: u32 = 0x004e_0344;
/// The lightmap's group.
pub const GROUP: u32 = 0x84;
/// The group's blocks, [`BLOCK_SIZE`] bytes each.
pub const BLOCKS: u32 = 0x44;
pub const BLOCK_SIZE: u32 = 0x38;
/// The group's placement map: [`PLACEMENT_SIZE`] bytes a placement,
/// `+2` the block index (u16), `+8` the per-section u16s.
pub const PLACEMENT_MAP: u32 = 0x64;
pub const PLACEMENT_SIZE: u32 = 12;
/// A block's geometry resource (`0x0012de70`'s block), and the pointer
/// whose `+4` holds its stream headers.
pub const BLOCK_RESOURCE: u32 = 0xc;
pub const BLOCK_HEADERS: u32 = 0x34;
/// Bytes between the two stream headers.
pub const HEADER_SIZE: u32 = 0x20;
/// The placement no lightmap lights.
pub const NO_PLACEMENT: u16 = 0x7ff;
/// The stream type the lighting vector is declared with (`0x0001c9e0`).
pub const LIGHTING_STREAM: u8 = 0x30;
/// The colour stream type whose offset is four bytes a vertex.
pub const COLOUR_STREAM: u8 = 0x2e;
/// The colour stream type of three bytes a vertex.
pub const PACKED_COLOUR_STREAM: u8 = 0x2f;

/// Whether a model record's draw adds the structure's streams: its
/// implementation (record word bits 29..31, `object_nodes::record_implementation`)
/// is not 2 or 3 and its placement is not [`NO_PLACEMENT`]
/// (`0x0004d29c`..`0x0004d2de`).
pub fn adds_streams(implementation: usize, placement: u16) -> bool {
    !matches!(implementation, 2 | 3) && placement != NO_PLACEMENT
}

/// One added stream: the type it is declared with, its stride, and the
/// guest address of the section's first vertex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stream {
    pub kind: u8,
    pub stride: u8,
    pub data: u32,
}

/// The streams the draw adds for one record: each `None` where the
/// block's flag leaves it out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Streams {
    pub colour: Option<Stream>,
    pub lighting: Option<Stream>,
}

fn word(mem: &dyn GuestRead, at: u32) -> Result<u32, String> {
    mem.read_u32(at).ok_or_else(|| format!("{at:#010x} does not read"))
}

fn byte(mem: &dyn GuestRead, at: u32) -> Result<u8, String> {
    Ok((word(mem, at & !3)? >> (8 * (at & 3))) as u8)
}

fn half(mem: &dyn GuestRead, at: u32) -> Result<u16, String> {
    if at & 3 == 3 {
        return Ok(u16::from_le_bytes([byte(mem, at)?, byte(mem, at.wrapping_add(1))?]));
    }
    Ok((word(mem, at & !3)? >> (8 * (at & 3))) as u16)
}

/// A stream header's stream: its type and stride, and its vertex
/// buffer's data (a physical address, read through `0x80000000`) past
/// `offset` bytes.
fn header_stream(mem: &dyn GuestRead, header: u32, kind: Option<u8>, offset: u32) -> Result<Stream, String> {
    let own = byte(mem, header)?;
    let stride = byte(mem, header.wrapping_add(STREAM_STRIDE))?;
    let buffer = word(mem, header.wrapping_add(STREAM_BUFFER))?;
    let data = (0x8000_0000 | (word(mem, buffer.wrapping_add(RESOURCE_DATA))? & 0x0fff_ffff)).wrapping_add(offset);
    Ok(Stream { kind: kind.unwrap_or(own), stride, data })
}

/// The streams the draw adds for a record of lightmap placement
/// `placement` drawing section `section` (the module notes). An error
/// names the first link that does not read, or a block that is not
/// resident: the record writer gives class 1 only to a resident block.
pub fn streams(mem: &dyn GuestRead, placement: u16, section: u16) -> Result<Streams, String> {
    let at = |base: u32, offset: u32| base.wrapping_add(offset);
    let group = word(mem, at(word(mem, LIGHTMAP)?, GROUP))?;
    let map = at(word(mem, at(group, PLACEMENT_MAP))?, u32::from(placement) * PLACEMENT_SIZE);
    let block = at(word(mem, at(group, BLOCKS))?, u32::from(half(mem, at(map, 2))?) * BLOCK_SIZE);
    let vertex = u32::from(half(mem, at(word(mem, at(map, 8))?, u32::from(section) * 2))?);
    let flags = byte(mem, block)?;
    if flags & 3 == 0 {
        return Ok(Streams::default());
    }
    if byte(mem, at(block, BLOCK_RESOURCE + RESIDENT))? == 0 {
        return Err(format!("lightmap placement {placement}'s block {block:#010x} is not resident"));
    }
    let headers = word(mem, at(word(mem, at(block, BLOCK_HEADERS))?, 4))?;
    let lighting = if flags & 1 != 0 {
        Some(header_stream(mem, headers, Some(LIGHTING_STREAM), vertex * 4)?)
    } else {
        None
    };
    let colour = if flags & 2 != 0 {
        let header = at(headers, HEADER_SIZE);
        let per = if byte(mem, header)? == COLOUR_STREAM { 4 } else { 3 };
        Some(header_stream(mem, header, None, vertex * per)?)
    } else {
        None
    };
    Ok(Streams { colour, lighting })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Mem;

    const LIGHTMAP_AT: u32 = 0x005f_0000;
    const GROUP_AT: u32 = 0x0060_0000;
    const MAP_AT: u32 = 0x0061_0000;
    const BLOCKS_AT: u32 = 0x0062_0000;
    const RESOURCE_AT: u32 = 0x0063_0000;
    const HEADERS_AT: u32 = 0x0064_0000;
    const PER_SECTION: u32 = 0x0065_0000;
    const LIGHTING_VB: u32 = 0x0066_0000;
    const COLOUR_VB: u32 = 0x0066_1000;
    const BLOCK_AT: u32 = BLOCKS_AT + 3 * BLOCK_SIZE;

    /// Placement 7 maps to block 3; section 2's first vertex is 17.
    fn guest() -> Mem {
        let mut m = Mem::default();
        m.w(LIGHTMAP, LIGHTMAP_AT);
        m.w(LIGHTMAP_AT + GROUP, GROUP_AT);
        m.w(GROUP_AT + PLACEMENT_MAP, MAP_AT);
        m.w(GROUP_AT + BLOCKS, BLOCKS_AT);
        m.w(MAP_AT + 7 * PLACEMENT_SIZE, 3 << 16);
        m.w(MAP_AT + 7 * PLACEMENT_SIZE + 8, PER_SECTION);
        m.w(PER_SECTION + 4, 17);
        // Both flags; the resource resident (byte 0x2a).
        m.w(BLOCK_AT, 3);
        m.w(BLOCK_AT + 0x28, 1 << 16);
        m.w(BLOCK_AT + BLOCK_HEADERS, RESOURCE_AT);
        m.w(RESOURCE_AT + 4, HEADERS_AT);
        // The lighting header (its own type byte 0x1e), stride 4.
        m.w(HEADERS_AT, 0x0000_041e);
        m.w(HEADERS_AT + STREAM_BUFFER, LIGHTING_VB);
        m.w(LIGHTING_VB + RESOURCE_DATA, 0x0012_0000);
        // The colour header, type 0x2e, stride 4.
        m.w(HEADERS_AT + HEADER_SIZE, 0x0000_042e);
        m.w(HEADERS_AT + HEADER_SIZE + STREAM_BUFFER, COLOUR_VB);
        m.w(COLOUR_VB + RESOURCE_DATA, 0x0034_0000);
        m
    }

    /// The walk `0x0004d2e4`..`0x0004d362` makes: the lighting vector
    /// declared as type `0x30` whatever its header says, 17 x 4 bytes in;
    /// the `0x2e` colour 17 x 4 bytes in; each through its buffer's
    /// physical address.
    #[test]
    fn a_placements_streams_read_as_the_draw_adds_them() {
        let got = streams(&guest(), 7, 2).unwrap();
        assert_eq!(got.lighting, Some(Stream { kind: LIGHTING_STREAM, stride: 4, data: 0x8012_0000 + 68 }));
        assert_eq!(got.colour, Some(Stream { kind: COLOUR_STREAM, stride: 4, data: 0x8034_0000 + 68 }));
        // Three-byte colours: the offset scales by 3 (`0x0004dcbc`).
        let mut packed = guest();
        packed.w(HEADERS_AT + HEADER_SIZE, 0x0000_032f);
        let colour = streams(&packed, 7, 2).unwrap().colour.unwrap();
        assert_eq!(colour, Stream { kind: PACKED_COLOUR_STREAM, stride: 3, data: 0x8034_0000 + 51 });
    }

    /// Each flag gates its own stream; neither adds none.
    #[test]
    fn the_blocks_flags_gate_each_stream() {
        let mut m = guest();
        m.w(BLOCK_AT, 1);
        let got = streams(&m, 7, 2).unwrap();
        assert!(got.lighting.is_some() && got.colour.is_none());
        m.w(BLOCK_AT, 2);
        let got = streams(&m, 7, 2).unwrap();
        assert!(got.lighting.is_none() && got.colour.is_some());
        m.w(BLOCK_AT, 0);
        assert_eq!(streams(&m, 7, 2), Ok(Streams::default()));
    }

    /// A block that is not resident, or a chain that does not read, is a
    /// named error, not a silent nothing.
    #[test]
    fn an_unresident_block_or_an_unread_link_is_an_error() {
        let mut m = guest();
        m.w(BLOCK_AT + 0x28, 0);
        assert!(streams(&m, 7, 2).unwrap_err().contains("not resident"));
        assert!(streams(&Mem::default(), 0, 0).unwrap_err().contains("does not read"));
    }

    /// Only a record whose implementation is not 2 or 3 and which has a
    /// placement gets the streams.
    #[test]
    fn only_a_placed_record_outside_classes_2_and_3_adds_streams() {
        assert!(adds_streams(1, 7));
        assert!(!adds_streams(1, NO_PLACEMENT));
        assert!(!adds_streams(2, 7) && !adds_streams(3, 7));
    }
}
