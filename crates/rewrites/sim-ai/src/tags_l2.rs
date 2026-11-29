//! The tag views lane 2 (perception, targeting, clumps, firing positions) reads
//! (docs/engine/ai-port-plan.md, "The store"): the character tags' blocks as raw
//! element bytes, read at map load by [`AiTags::load`](crate::tags::AiTags::load),
//! and the first zone's area table. Static: nothing here changes in a tick.
//!
//! A character's block is read through the parent chain as retail's helpers do
//! (`1e4a50`, `1e4990`): the nearest tag whose count is above zero.

use std::collections::BTreeMap;

use sim_tags::read::{bytes, i32_at, u32_at};
use sim_tags::{Fault, TagBytes};

/// The top-level blocks of a character tag (`char.txt`): the offset of the count (the address is
/// at `+4`) and the element size.
pub const CHAR_BLOCKS: &[(u32, u32)] = &[
    (0x2c, 0xc),
    (0x34, 0xc),
    (0x3c, 0x70),
    (0x44, 0x34),
    (0x4c, 0x34),
    (0x54, 0x50),
    (0x5c, 0x24),
    (0x64, 0x28),
    (0x6c, 0x8),
    (0x74, 0x10),
    (0x7c, 0x40),
    (0x84, 0x14),
    (0x8c, 0x40),
    (0x94, 0x4c),
    (0x9c, 0x14),
    (0xa4, 0x24),
    (0xac, 0xc),
    (0xb4, 0x8),
    (0xbc, 0x10),
    (0xc4, 0xc),
    (0xcc, 0xcc),
    (0xd4, 0x10),
    (0xdc, 0x3c),
    (0xe4, 0xb4),
];

/// One block of a tag: its element count and the elements' bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawBlock {
    pub count: i32,
    pub stride: u32,
    pub data: Vec<u8>,
}

impl RawBlock {
    /// Element `i`'s bytes, `None` past the block.
    pub fn element(&self, i: usize) -> Option<&[u8]> {
        let at = i.checked_mul(self.stride as usize)?;
        self.data.get(at..at + self.stride as usize)
    }
}

/// A character tag as lane 2 reads it: its parent (`+0x8`) and its blocks by count offset.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharImage {
    pub parent: u32,
    pub blocks: BTreeMap<u32, RawBlock>,
}

/// The raw views of lane 2.
#[derive(Clone, Debug, Default)]
pub struct Lane2Tags {
    chars: BTreeMap<u16, CharImage>,
    /// The scenario's zone block (`+0x1d8`, stride `0x80`): `None` before a scenario is loaded.
    /// For the first zone, the element count of each of its areas' point block (`+0x20` of each
    /// `0x30`-byte element of the zone's block at `+0`); `None` when the scenario has no zone.
    zone0_point_counts: Option<Option<Vec<i32>>>,
}

impl Lane2Tags {
    /// Reads the character tag at `at` (`char` group, slot `index`).
    pub fn read_char(&mut self, src: &dyn TagBytes, index: u16, at: u32) -> Result<(), Fault> {
        let head = bytes(src, at, 0xe8)?;
        let mut blocks = BTreeMap::new();
        for &(off, stride) in CHAR_BLOCKS {
            let count = i32_at(&head, off as usize);
            let addr = u32_at(&head, off as usize + 4);
            let data = if count > 0 && addr != 0 && count <= 0x1000 {
                bytes(src, addr, count as u32 * stride)?
            } else {
                Vec::new()
            };
            blocks.insert(off, RawBlock { count, stride, data });
        }
        self.chars.insert(index, CharImage { parent: u32_at(&head, 8), blocks });
        Ok(())
    }

    /// Reads the scenario's zone block at `scenario` (the address `[0x4e0350]` holds).
    pub fn read_scenario(&mut self, src: &dyn TagBytes, scenario: u32) -> Result<(), Fault> {
        let root = bytes(src, scenario + 0x1d8, 8)?;
        let (count, addr) = (i32_at(&root, 0), u32_at(&root, 4));
        if count <= 0 {
            self.zone0_point_counts = Some(None);
            return Ok(());
        }
        let zone = bytes(src, addr, 8)?;
        let (n, areas) = (i32_at(&zone, 0), u32_at(&zone, 4));
        let mut counts = Vec::new();
        for i in 0..n.clamp(0, 0x1000) as u32 {
            let a = bytes(src, areas + i * 0x30 + 0x20, 4)?;
            counts.push(i32_at(&a, 0));
        }
        self.zone0_point_counts = Some(Some(counts));
        Ok(())
    }

    /// A character tag, for a fixture: the tag in slot `character & 0xffff`.
    pub fn with_char(mut self, character: u32, image: CharImage) -> Self {
        self.chars.insert(character as u16, image);
        self
    }

    /// The scenario's first zone, for a fixture (`None`: no zone).
    pub fn with_zone0(mut self, point_counts: Option<Vec<i32>>) -> Self {
        self.zone0_point_counts = Some(point_counts);
        self
    }

    /// The nearest tag in `character`'s chain whose block at `off` has a count above zero, as the
    /// walk of `1e4a50` makes it: `None` for a character of none or a chain with no such block.
    pub fn chain_block(&self, character: u32, off: u32, addr: u32) -> Option<&RawBlock> {
        let mut at = character;
        let mut steps = 0;
        while at != u32::MAX {
            let Some(tag) = self.chars.get(&(at as u16)) else {
                panic!("sim-ai: Lane2Tags::chain_block ({addr:#x}): tag {at:#010x} is not a loaded character");
            };
            let block = tag.blocks.get(&off).unwrap_or_else(|| panic!("sim-ai: Lane2Tags::chain_block ({addr:#x}): +{off:#x} is not a character block"));
            if block.count > 0 {
                return Some(block);
            }
            steps += 1;
            if steps > 0x1_0000 {
                panic!("sim-ai: Lane2Tags::chain_block ({addr:#x}): the parent chain of {character:#010x} loops");
            }
            at = tag.parent;
        }
        None
    }

    /// `25ab50` (a handle: area in the high word, point in the low): whether the first zone has the
    /// point. The zone's area count is read as retail does, signed and unbounded by anything else.
    pub fn zone0_has_point(&self, handle: u32) -> bool {
        let Some(zone) = &self.zone0_point_counts else {
            panic!("sim-ai: Lane2Tags::zone0_has_point (0x25ab50): no scenario is loaded");
        };
        let Some(areas) = zone else { return false };
        let (area, point) = ((handle >> 16) as usize, (handle & 0xffff) as i32);
        match areas.get(area) {
            Some(&count) => point < count,
            None => false,
        }
    }
}
