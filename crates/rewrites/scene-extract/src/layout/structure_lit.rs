//! The streams a structure-lit record's draw adds (Code, `h2 disasm`).
//!
//! The object draw (`0x0004d0b0`, draw 3) adds two streams for a record
//! whose key word (`+0xc`) bits 18..28 are not `0x7ff` and whose
//! implementation is not 2 or 3 (`0x0004d29c`..`0x0004d362`): the
//! active structure's geometry block (`[[0x004e0344] + 0x84]`) holds an
//! element list at `+0x64`, and the element the key's bits 18..28 name
//! (stride 12) holds the stream's index (u16 at `+2`) and the per-section
//! u16s (`+8`). The stream record (the `+0x44` list, stride `0x38`) names
//! its descriptor block through `+0x34` (then `+4`), which holds the two
//! stream descriptors `0x20` apart:
//!
//! - the lighting vector stream, at the block's start: `0x0001c8c0`
//!   declares it with type `0x30`'s format record whatever its own type
//!   byte (`0x0001c9e0`), its vertex offset the per-section u16 times 4
//!   (the record's byte 0 bit 0, written at `0x0004d326`), its data
//!   pointer at `+0x10`;
//! - the colour stream, at `+0x20`: its own type (`0x2e` a `D3DCOLOR`,
//!   `0x2f` three packed bytes, both semantic 14, the stream format
//!   table `0x0043f408`), its vertex offset the u16 times 4 for `0x2e`
//!   and 3 otherwise (`0x0004dc60`), its data pointer at `+0x30`.
//!
//! The BSP's own instanced geometry (records without a model datum) reads
//! the element list at `+0x54` instead and adds no per-section offset;
//! those records draw on the world path, not this one. `0x0001c8c0`
//! fails while a semantic the classification lists has no stream, and the
//! draw then draws nothing (`0x0004d5a5`): what a per-pixel
//! classification (semantic 9, the lightmap coordinate) meets on the
//! model path, since no stream of a model draw carries it.

use crate::GuestRead;

/// The active structure.
pub const BSP: u32 = 0x004e_0344;
/// The structure's geometry block, at the structure's `+0x84`.
pub const GEOMETRY: u32 = 0x84;
/// The stream records, `0x38` bytes each.
pub const STREAMS: u32 = 0x44;
/// The elements a model record's draw names (stride 12).
pub const OBJECT_ELEMENTS: u32 = 0x64;
/// The stream type of the lighting vector, whose format `0x0001c8c0`
/// forces on the stream it is handed (`0x0001c9e0`): a normalised
/// 11:11:10 packed triple, semantic 8.
pub const LIGHTING_STREAM: u8 = 0x30;
/// The stream types of the colour (both semantic 14, the stream format
/// table `0x0043f408`): `0x2e` a `D3DCOLOR`, `0x2f` three packed bytes.
pub const COLOUR_STREAMS: [u8; 2] = [0x2e, 0x2f];

/// One added stream: its stream type, its data pointer and the byte
/// offset its per-section u16 gives its first drawn vertex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stream {
    pub kind: u8,
    pub data: u32,
    pub offset: u32,
}

/// The streams a structure-lit record's draw adds, as the walk above
/// reads them for the element its key names and the section it draws:
/// the lighting vector stream and the colour stream. `Ok(None)` when the
/// stream record has neither flag bit; an error names the first link
/// that did not read, or that one of the two streams is not flagged.
pub fn streams(
    mem: &dyn GuestRead,
    index: u16,
    section: u16,
) -> Result<Option<(Stream, Stream)>, String> {
    let word = |at: u32| {
        mem.read_u32(at)
            .ok_or_else(|| format!("{at:#010x} does not read"))?
    };
    let geo = word(word(BSP)? + GEOMETRY)?;
    let element = word(geo + OBJECT_ELEMENTS)? + u32::from(index) * 12;
    let named = word(element)?;
    let stream_i = (named >> 16) as u16;
    let per_section = word(element + 8)?;
    let vertex = (word(per_section + u32::from(section) * 2)? & 0xffff) as u32;
    let record = word(geo + STREAMS)? + u32::from(stream_i) * 0x38;
    let flags = (word(record)? & 0xff) as u8;
    if flags & 3 == 0 {
        return Ok(None);
    }
    let block = word(word(record + 0x34)? + 4)?;
    let lighting = (flags & 1 != 0).then_some(Stream {
        // Declared with type 0x30's format whatever the descriptor holds.
        kind: LIGHTING_STREAM,
        data: word(block + 0x10)?,
        offset: vertex * 4,
    });
    let kind = (word(block + 0x20)? & 0xff) as u8;
    let colour = (flags & 2 != 0).then_some(Stream {
        kind,
        data: word(block + 0x30)?,
        // 0x0004dc60: the u16 times the type's own width.
        offset: vertex
            * colour_stride(kind).ok_or_else(|| format!("colour stream type {kind:#x}"))?,
    });
    match (lighting, colour) {
        (Some(lighting), Some(colour)) => Ok(Some((lighting, colour))),
        _ => Err("the element gives only one of the draw's two streams".into()),
    }
}

/// The colour stream's stride over its vertices: `0x2e` a `D3DCOLOR`
/// (4 bytes), `0x2f` three packed bytes (`0x0004dc60`).
pub fn colour_stride(kind: u8) -> Option<u32> {
    match kind {
        0x2e => Some(4),
        0x2f => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Mem;

    const GEO: u32 = 0x0060_0000;
    const ELEMENTS: u32 = 0x0061_0000;
    const STREAMS_AT: u32 = 0x0062_0000;
    const BLOCK: u32 = 0x0063_0000;
    const THIRTY_FOUR: u32 = 0x0064_0000;
    const PER_SECTION: u32 = 0x0065_0000;

    fn guest() -> Mem {
        let mut m = Mem::default();
        m.w(BSP, 0x005f_0000);
        m.w(0x005f_0000 + GEOMETRY, GEO);
        m.w(GEO + OBJECT_ELEMENTS, ELEMENTS);
        m.w(GEO + STREAMS, STREAMS_AT);
        // Element 7: stream 3 in its high half, its per-section u16s at +8.
        m.w(ELEMENTS + 7 * 12, 3 << 16);
        m.w(ELEMENTS + 7 * 12 + 8, PER_SECTION);
        m.w(PER_SECTION + 2 * 2, 17);
        // Stream record 3: both flags, its descriptor block.
        m.w(STREAMS_AT + 3 * 0x38, 3);
        m.w(STREAMS_AT + 3 * 0x38 + 0x34, THIRTY_FOUR);
        m.w(THIRTY_FOUR + 4, BLOCK);
        m.w(BLOCK + 0x10, 0x8000_1000);
        m.w(BLOCK + 0x20, 0x2e);
        m.w(BLOCK + 0x30, 0x8000_2000);
        m
    }

    /// The walk the draw makes: element 7, section 2, both streams with
    /// the offsets `0x0004d326` and `0x0004dc60` write (17 x 4 for the
    /// lighting and the `0x2e` colour).
    #[test]
    fn the_elements_streams_read_as_the_draw_adds_them() {
        let m = guest();
        let (lighting, colour) = streams(&m, 7, 2).unwrap().unwrap();
        assert_eq!(
            lighting,
            Stream {
                kind: LIGHTING_STREAM,
                data: 0x8000_1000,
                offset: 68
            }
        );
        assert_eq!(
            colour,
            Stream {
                kind: 0x2e,
                data: 0x8000_2000,
                offset: 68
            }
        );
        // A packed colour: the offset scales by 3.
        let mut packed = guest();
        packed.w(BLOCK + 0x20, 0x2f);
        let (_, colour) = streams(&packed, 7, 2).unwrap().unwrap();
        assert_eq!(colour.kind, 0x2f);
        assert_eq!(colour.offset, 51);
        // Another type names itself; the draw's stream setup would fail
        // on it, so the walk refuses to give a stream pair.
        packed.w(BLOCK + 0x20, 0x1e);
        assert!(streams(&packed, 7, 2).unwrap_err().contains("type 0x1e"));
    }

    /// Neither flag: the element adds nothing (and the draw's stream
    /// setup then fails, so the part draws nothing). One alone is the
    /// same for the port: the draw needs both.
    #[test]
    fn an_element_without_both_flags_adds_no_stream_pair() {
        let mut m = guest();
        m.w(STREAMS_AT + 3 * 0x38, 0);
        assert_eq!(streams(&m, 7, 2), Ok(None));
        m.w(STREAMS_AT + 3 * 0x38, 1);
        assert!(streams(&m, 7, 2).unwrap_err().contains("only one"));
        m.w(STREAMS_AT + 3 * 0x38, 2);
        assert!(streams(&m, 7, 2).unwrap_err().contains("only one"));
    }

    /// An element past the list, or a chain that does not read, is an
    /// error, not a silent nothing.
    #[test]
    fn a_chain_that_does_not_read_is_an_error() {
        let m = Mem::default();
        assert!(streams(&m, 0, 0).is_err());
        let mut m = guest();
        m.w(ELEMENTS + 7 * 12 + 8, 0x9000_0000);
        assert!(streams(&m, 7, 2).is_err());
    }
}
