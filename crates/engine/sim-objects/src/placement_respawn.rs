//! The placement re-create pass `0xd5640` (`OBJECT_PLACEMENTS_RESPAWN`,
//! `()`, `ret`) as a typed kernel over a [`RespawnHost`], transcribed from
//! `h2 disasm 0xd5640` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Objects, units, weapons, vehicles"; docs/tools/scenario-edit/scenario-editor.md
//! section 6). Its callers are the game's start (`0x6af26`), the round
//! reset (`0x15a084`) and `0xd4e51`; each runs it after a pass that deleted
//! or made objects.
//!
//! Retail marks, in a mask on its own stack, the placement of every live
//! object that came from one, then makes an object for each unnamed
//! placement whose bit is clear and which passes the placement's tests:
//!
//! 1. The layout: for each object type (13, `0x468630`) whose descriptor
//!    names a placement block (`+a`) and a palette (`+c`), its first bit is
//!    the sum of the slots before it; a type without is -1. Retail's slots
//!    are the table at `0x44074c`; here a type gets [`Limits::placements`]
//!    or its block's count, whichever is more ([`Layout`]).
//! 2. The marks: every live object (the iterator `0xbaeb0` over all types,
//!    flag byte 0) whose source byte (`+ab`) is 0 or 1 sets bit `base[+aa]
//!    + (i16)[+1a]`: its type's first bit plus its placement index. No
//!    index is checked. A placed object of a type whose index is not kept
//!    (`0xd5060` writes it for `0x1883` only) has -1 there and marks the
//!      last slot of the type before its own, as on retail.
//! 3. The pass: for each type with a block, `bf380` and `18e470(edi
//!    [4de2ec])`, then for each placement `i` of the block (count `[block]`
//!    and records `[block+4]`, stride `+e`, both read again each time): skip
//!    it when its bit is set, when its name word `+2` is not -1, when its
//!    palette entry (`d58a0`) names a tag for which `d5990` answers yes, or
//!    when its flags `+4` have bit 0. A record whose byte `+30` is 2 is made
//!    when its word `+26` has bit `[4686c4]`; any other when its word `+2c`
//!    is -1 or `[4686c4]`, or `d59f0` answers yes (asked in both cases).
//!    Making is `bf0f0(eax record; type, i, palette block, 1, 1)` then
//!    `bf380`.
//!
//! A map within [`Limits::RETAIL`] gets retail's layout, bit for bit (the
//! differential is `sim_bridge::sim_placement_respawn`'s). Past it, each
//! type keeps its own bits where retail's spill into the next type's (and,
//! past the mask's 162 words, into the frame). The one case this pass
//! answers otherwise inside the limits is a bit outside the mask: retail
//! writes the frame word there (an index of -1 on a type whose first bit is
//! 0 sets the top bit of the creature's first bit) and reads past it; here
//! the mark is dropped and the bit reads clear.
//!
//! The mask lives in the frame of one call and nothing outside it reads it:
//! no other function, no global and no checkpoint holds it.

use std::future::Future;

use map::limits::{Limits, OBJECT_TYPES};

use crate::damage::guest::GuestMem;

/// Retail's frame below the entry `ESP`: `sub esp, 2e8` and four pushes.
pub const FRAME_BYTES: u32 = 0x2f8;

/// The guest functions and globals.
pub mod addr {
    /// The pass itself.
    pub const RESPAWN: u32 = 0x000d_5640;
    /// `()`: object memory collection.
    pub const COLLECT: u32 = 0x000b_f380;
    /// `(edi: pool)`: compact the object memory pool.
    pub const COMPACT: u32 = 0x0018_e470;
    /// `(eax: record; type, index, palette block, 1, 1)`; `ret 14`.
    pub const CREATE: u32 = 0x000b_f0f0;
    /// The scenario's root: `[4e0350]`.
    pub const SCENARIO: u32 = 0x004e_0350;
    /// The 13 object type descriptors.
    pub const DESCRIPTORS: u32 = 0x0046_8630;
    /// The object array's pointer.
    pub const OBJECTS: u32 = 0x004e_0300;
    /// The object memory pool's pointer, `18e470`'s `edi`.
    pub const POOL: u32 = 0x004d_e2ec;
    /// A word the records compare with, and whose low byte is a bit index.
    pub const GLOBAL: u32 = 0x0046_86c4;
}
use addr::*;

/// Every guest function the pass calls.
pub const GUEST_CALLS: &[u32] = &[COLLECT, COMPACT, CREATE];

/// The object array's count and data (`+38`, `+44`), and a slot's width.
const ARRAY_COUNT: u32 = 0x38;
const ARRAY_DATA: u32 = 0x44;
const SLOT: u32 = 12;
/// The object body's source byte, type byte and placement index.
const SOURCE: u32 = 0xab;
const TYPE: u32 = 0xaa;
const INDEX: u32 = 0x1a;
/// The sources whose objects came from a placement: 0 and 1.
const PLACED: u32 = 3;

/// What the pass reads and calls beyond guest memory.
pub trait RespawnHost: GuestMem {
    /// `bf380`.
    fn collect(&mut self) -> impl Future<Output = ()> + Send;
    /// `18e470 (edi: pool)`.
    fn compact(&mut self, pool: u32) -> impl Future<Output = ()> + Send;
    /// `bf0f0 (eax: record; object type, index, palette block, 1, 1)`.
    fn create(&mut self, record: u32, object_type: u32, index: u32, palette: u32) -> impl Future<Output = ()> + Send;
    /// `d58a0 (eax: record; base) -> eax`: the placement's palette entry, or 0.
    fn palette_entry(&mut self, record: u32, base: u32) -> u32;
    /// `d5990 (eax: tag, cl: kind, edx: tag) -> al`.
    fn kind_live(&mut self, kind: u8, tag: u32) -> bool;
    /// `d59f0 (esi: record) -> eax`.
    fn ready(&mut self, record: u32) -> bool;
}

/// Where each object type's bits start in the placed-object mask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The first bit of each type, -1 for a type with no placement block
    /// (retail's frame table at `ESP+3c`).
    pub bases: [i32; OBJECT_TYPES],
    /// The slots each type has; 0 for a type with no block.
    pub sizes: [u32; OBJECT_TYPES],
    /// The mask's dwords: the slots' sum rounded up.
    pub words: usize,
}

impl Layout {
    /// The layout for blocks of `counts` (`None` for a type with no
    /// block): each type gets `limits`' slots or its count, whichever is
    /// more. A count is taken up to the most an index names
    /// ([`map::limits::PLACEMENT_INDEX_MAX`] and one more).
    pub fn new(limits: &Limits, counts: &[Option<i32>; OBJECT_TYPES]) -> Layout {
        let cap = map::limits::PLACEMENT_INDEX_MAX as u32 + 1;
        let mut bases = [-1; OBJECT_TYPES];
        let mut sizes = [0; OBJECT_TYPES];
        let mut next = 0u32;
        for t in 0..OBJECT_TYPES {
            let Some(count) = counts[t] else { continue };
            let size = (limits.placements[t] as u32).max(count.clamp(0, cap as i32) as u32);
            bases[t] = next as i32;
            sizes[t] = size;
            next += size;
        }
        Layout { bases, sizes, words: next.div_ceil(32) as usize }
    }

    /// The bit retail sets for an object of `object_type` with placement
    /// index `index`: the type's first bit plus the index, unchecked;
    /// `None` outside the mask or for a type outside the table.
    pub fn bit(&self, object_type: i8, index: i16) -> Option<usize> {
        let base = *self.bases.get(usize::try_from(object_type).ok()?)?;
        let bit = base.wrapping_add(i32::from(index));
        usize::try_from(bit).ok().filter(|&b| b < self.words * 32)
    }
}

/// The placed-object mask over a [`Layout`].
#[derive(Clone, Debug)]
pub struct Mask {
    pub layout: Layout,
    pub words: Vec<u32>,
}

impl Mask {
    pub fn new(layout: Layout) -> Mask {
        Mask { words: vec![0; layout.words], layout }
    }

    /// Marks the object of `object_type` with placement index `index`;
    /// false when its bit is outside the mask.
    pub fn mark(&mut self, object_type: i8, index: i16) -> bool {
        let Some(bit) = self.layout.bit(object_type, index) else { return false };
        self.words[bit / 32] |= 1 << (bit % 32);
        true
    }

    /// Whether placement `index` of `object_type` (a type with a block) is
    /// marked: the bit at its type's first bit plus the index. An index at
    /// or past the type's slots reads clear.
    pub fn is_set(&self, object_type: usize, index: u32) -> bool {
        let (Some(&base), Some(&size)) = (self.layout.bases.get(object_type), self.layout.sizes.get(object_type)) else {
            return false;
        };
        if base < 0 || index >= size {
            return false;
        }
        let bit = base as usize + index as usize;
        self.words.get(bit / 32).is_some_and(|w| w & (1 << (bit % 32)) != 0)
    }
}

/// One object type's descriptor: its placement block's and palette's
/// offsets from the scenario root, and the record's stride.
#[derive(Clone, Copy, Debug)]
struct Descriptor {
    block: u16,
    palette: u16,
    stride: i16,
}

impl Descriptor {
    fn of<H: GuestMem>(h: &H, object_type: usize) -> Descriptor {
        let at = h.read_u32(DESCRIPTORS + 4 * object_type as u32);
        Descriptor { block: h.read_u16(at + 0xa), palette: h.read_u16(at + 0xc), stride: h.read_u16(at + 0xe) as i16 }
    }

    fn has_block(self) -> bool {
        self.block != 0xffff && self.palette != 0xffff
    }
}

fn offset(base: u32, word: u16) -> u32 {
    base.wrapping_add(i32::from(word as i16) as u32)
}

/// The mask of the live objects that came from a placement, laid out for
/// the scenario at `scenario` (step 1 and 2).
pub fn marks<H: GuestMem>(h: &H, limits: &Limits, scenario: u32) -> Mask {
    let counts: [Option<i32>; OBJECT_TYPES] = std::array::from_fn(|t| {
        let d = Descriptor::of(&*h, t);
        d.has_block().then(|| h.read_u32(offset(scenario, d.block)) as i32)
    });
    let mut mask = Mask::new(Layout::new(limits, &counts));
    let array = h.read_u32(OBJECTS);
    let count = h.read_u32(array + ARRAY_COUNT) as i32;
    let data = h.read_u32(array + ARRAY_DATA);
    for slot in 0..count.max(0) as u32 {
        let header = data.wrapping_add(slot * SLOT);
        if h.read_u16(header) == 0 {
            continue;
        }
        let body = h.read_u32(header + 8);
        let source = h.read_u8(body + SOURCE);
        if (1u32 << (source & 31)) & PLACED == 0 {
            continue;
        }
        let object_type = h.read_u8(body + TYPE) as i8;
        let index = h.read_u16(body + INDEX) as i16;
        mask.mark(object_type, index);
    }
    mask
}

/// `0xd5640()`: steps 1 to 3 with `limits` as each type's least slots
/// ([`Limits::RETAIL`] in the game). Answers the `eax` retail leaves, which
/// no caller reads: the last block's count as last read, 0 with no block.
pub async fn respawn<H: RespawnHost>(h: &mut H, limits: &Limits) -> u32 {
    let scenario = h.read_u32(SCENARIO);
    let mask = marks(&*h, limits, scenario);
    let mut eax = 0;
    for t in 0..OBJECT_TYPES {
        let d = Descriptor::of(&*h, t);
        if !d.has_block() {
            continue;
        }
        let block = offset(scenario, d.block);
        let palette = offset(scenario, d.palette);
        let stride = i32::from(d.stride);
        h.collect().await;
        let pool = h.read_u32(POOL);
        h.compact(pool).await;
        let mut i = 0i32;
        loop {
            eax = h.read_u32(block);
            if i >= eax as i32 {
                break;
            }
            if !mask.is_set(t, i as u32) {
                let record = h.read_u32(block + 4).wrapping_add(i.wrapping_mul(stride) as u32);
                if placeable(h, record) {
                    h.create(record, t as u32, i as u32, palette).await;
                    h.collect().await;
                }
            }
            i += 1;
        }
    }
    eax
}

/// Whether the pass makes an object for the placement record at `record`
/// (step 3's tests, in retail's order).
fn placeable<H: RespawnHost>(h: &mut H, record: u32) -> bool {
    if h.read_u16(record + 2) != 0xffff {
        return false;
    }
    let base = h.read_u32(SCENARIO);
    let entry = h.palette_entry(record, base);
    if entry != 0 {
        let tag = h.read_u32(entry + 4);
        if tag != u32::MAX {
            let kind = h.read_u8(record + 0x2e);
            if h.kind_live(kind, tag) {
                return false;
            }
        }
    }
    if h.read_u8(record + 4) & 1 != 0 {
        return false;
    }
    if h.read_u8(record + 0x30) == 2 {
        let bit = 1u32 << (h.read_u8(GLOBAL) & 31);
        return u32::from(h.read_u16(record + 0x26)) & bit != 0;
    }
    let word = h.read_u16(record + 0x2c);
    let near = word == 0xffff || word == h.read_u16(GLOBAL);
    let ready = h.ready(record);
    near || ready
}

#[cfg(test)]
mod tests;
