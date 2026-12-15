//! The tag views lane 2 (perception, targeting, clumps, firing positions) reads
//! (docs/engine/sim-ai/ai-port-plan.md, "The store"): the character tags' blocks as raw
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
    pub(crate) chars: BTreeMap<u16, CharImage>,
    /// The scenario's zone block (`+0x1d8`, stride `0x80`): `None` before a scenario is loaded.
    /// For the first zone, the element count of each of its areas' point block (`+0x20` of each
    /// `0x30`-byte element of the zone's block at `+0`); `None` when the scenario has no zone.
    pub(crate) zone0_point_counts: Option<Option<Vec<i32>>>,
    /// The first zone's points as four words each: the `0x10` bytes at `+0x20` of each `0x3c`-byte
    /// element of an area's point block (`+0x24`), by area; the position and the frame word (`+0xc`).
    pub(crate) zone0_points: Vec<Vec<[u32; 4]>>,
    /// The structure bsp's sound tables; `None` before a bsp is loaded.
    pub(crate) bsp_sound: Option<BspSound>,
}

impl Lane2Tags {
    /// Reads the character tag at `at` (`char` group, slot `index`).
    pub fn read_char(&mut self, src: &dyn TagBytes, index: u16, at: u32) -> Result<(), Fault> {
        let head = bytes(src, at, 0xec)?; // through the block at 0xe4 (its address at 0xe8)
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
        let mut points = Vec::new();
        for i in 0..n.clamp(0, 0x1000) as u32 {
            let a = bytes(src, areas + i * 0x30 + 0x20, 8)?;
            let (count, at) = (i32_at(&a, 0), u32_at(&a, 4));
            counts.push(count);
            let mut area = Vec::new();
            if at != 0 {
                for j in 0..count.clamp(0, 0x1000) as u32 {
                    let p = bytes(src, at + j * 0x3c + 0x20, 0x10)?;
                    area.push([u32_at(&p, 0), u32_at(&p, 4), u32_at(&p, 8), u32_at(&p, 12)]);
                }
            }
            points.push(area);
        }
        self.zone0_point_counts = Some(Some(counts));
        self.zone0_points = points;
        Ok(())
    }

    /// The count of the block at `off` (one of [`CHAR_BLOCKS`]) of the character tag `tag`: the view's,
    /// else what retail reads at `[tag + off]` of whatever tag it is ([`crate::tags::retail`]).
    pub fn char_count(&self, tag: u32, off: u32) -> i32 {
        match self.chars.get(&(tag as u16)).and_then(|c| c.blocks.get(&off)) {
            Some(b) => b.count,
            None => {
                logging::gap!((), "sim-ai: Lane2Tags::char_count: a tag that is no loaded character; read as retail reads it");
                crate::tags::retail::i32(crate::tags::retail::definition(tag).wrapping_add(off))
            }
        }
    }

    /// Element `i` of the block at `off` of the character tag `tag`: the view's bytes, else (a tag
    /// the views do not hold, an element they hold no bytes of) what retail reads at
    /// `[tag + off + 4] + i * stride`.
    pub fn char_element(&self, tag: u32, off: u32, i: i32) -> Vec<u8> {
        let view = self.chars.get(&(tag as u16)).and_then(|c| c.blocks.get(&off));
        if let Some(e) = usize::try_from(i).ok().and_then(|i| view?.element(i)) {
            return e.to_vec();
        }
        logging::gap!((), "sim-ai: Lane2Tags::char_element: an element of a character block the views do not hold; read as retail reads it");
        use crate::tags::retail;
        let stride = CHAR_BLOCKS.iter().find(|(o, _)| *o == off).map_or(0, |(_, s)| *s);
        let base = retail::u32(retail::definition(tag).wrapping_add(off + 4));
        let mut out = vec![0; stride as usize];
        crate::guest::guest_bytes(base.wrapping_add((i as u32).wrapping_mul(stride)), &mut out);
        out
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

    /// The first zone's points, for a fixture: one list for each area, whose lengths are the counts.
    pub fn with_zone0_points(mut self, areas: Vec<Vec<[u32; 4]>>) -> Self {
        self.zone0_point_counts = Some(Some(areas.iter().map(|a| a.len() as i32).collect()));
        self.zone0_points = areas;
        self
    }

    /// The point a handle names (area in the high word, point in the low): its four words, as the
    /// guest's tag data holds them at `+0x20` of the element. A point the views do not hold reads what
    /// retail reads there: `[[[[0x4e0350] + 0x1dc] + 4] + area * 0x30 + 0x24] + point * 0x3c + 0x20`.
    pub fn zone0_point(&self, handle: u32, _addr: u32) -> [u32; 4] {
        match self.zone0_points.get((handle >> 16) as usize).and_then(|a| a.get((handle & 0xffff) as usize)) {
            Some(p) => *p,
            None => {
                logging::gap!((), "sim-ai: Lane2Tags::zone0_point: a point the first zone's views do not hold; read as retail reads it");
                use crate::tags::retail;
                let zones = retail::u32(retail::u32(retail::SCENARIO).wrapping_add(0x1dc));
                let area = retail::u32(zones.wrapping_add(4)).wrapping_add((handle >> 16).wrapping_mul(0x30));
                let p = retail::u32(area.wrapping_add(0x24)).wrapping_add((handle & 0xffff) * 0x3c + 0x20);
                std::array::from_fn(|i| retail::u32(p.wrapping_add(4 * i as u32)))
            }
        }
    }

    /// The nearest tag in `character`'s chain whose block at `off` has a count above zero, as the
    /// walk of `1e4a50` makes it: `None` for a character of none or a chain with no such block.
    ///
    /// Three ends retail's walk does not have, each a gap: a tag in the chain that is no loaded
    /// character (retail reads its words as a character's; the views hold no block of it to lend, so
    /// the walk ends there, as [`crate::tags::AiTags`]'s chain does), an `off` that is no block of
    /// [`CHAR_BLOCKS`] (every caller passes one), and a chain that loops (retail walks it for ever).
    pub fn chain_block(&self, character: u32, off: u32, _addr: u32) -> Option<&RawBlock> {
        let mut at = character;
        let mut steps = 0;
        while at != u32::MAX {
            let Some(tag) = self.chars.get(&(at as u16)) else {
                return logging::gap!(None, "sim-ai: Lane2Tags::chain_block: a tag in the chain is no loaded character; the walk ends");
            };
            let Some(block) = tag.blocks.get(&off) else {
                return logging::gap!(None, "sim-ai: Lane2Tags::chain_block: an offset that is no character block");
            };
            if block.count > 0 {
                return Some(block);
            }
            steps += 1;
            if steps > 0x1_0000 {
                return logging::gap!(None, "sim-ai: Lane2Tags::chain_block: a character's parent chain loops; the walk ends");
            }
            at = tag.parent;
        }
        None
    }

    /// `25ab50` (a handle: area in the high word, point in the low): whether the first zone has the
    /// point. The zone's area count is read as retail does, signed and unbounded by anything else.
    pub fn zone0_has_point(&self, handle: u32) -> bool {
        let Some(zone) = &self.zone0_point_counts else {
            // Views read with no scenario: the zone's counts as retail reads them.
            logging::gap!((), "sim-ai: Lane2Tags::zone0_has_point (0x25ab50): the views hold no scenario; read as retail reads it");
            use crate::tags::retail;
            if handle == u32::MAX {
                return false;
            }
            let s = retail::u32(retail::SCENARIO);
            if retail::i32(s.wrapping_add(0x1d8)) <= 0 {
                return false;
            }
            let zone = retail::u32(s.wrapping_add(0x1dc));
            let area = (handle >> 16) as i32;
            if area >= retail::i32(zone) {
                return false;
            }
            let count = retail::i32(retail::u32(zone.wrapping_add(4)).wrapping_add(area as u32 * 0x30 + 0x20));
            return ((handle & 0xffff) as i32) < count;
        };
        let Some(areas) = zone else { return false };
        let (area, point) = ((handle >> 16) as usize, (handle & 0xffff) as i32);
        match areas.get(area) {
            Some(&count) => point < count,
            None => false,
        }
    }
}

/// The structure bsp's sound reach tables (`sbsp+0x224` and `+0xe4`), as `249c20`, `249d60` and
/// `249ed0` read them. Cluster pairs `a < b` are numbered row by row, `(n-1)*a - a*(a+1)/2 + b - 1`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BspSound {
    /// The cluster count (`+0x9c`).
    pub clusters: i32,
    /// The first element of the audibility block (`+0x224`, address `+0x228`); `None` when its count is 0.
    pub fine: Option<FineAudibility>,
    /// The coarse bytes at `+0xe8`, one a pair; `None` when the pointer is null (retail then reads page 0).
    pub coarse: Option<Vec<u8>>,
    /// The coarse bytes' guest address (`+0xe8`), 0 when null: a pair past them is read there.
    pub coarse_at: u32,
    /// The cluster adjacency rows the pointer at `+0x58` holds: a cluster's row is `(clusters + 31) >> 5`
    /// words, bit `b` of it set when the cluster reaches cluster `b`; empty when the pointer is null.
    pub rows: Vec<u32>,
}

/// The audibility element: the distance range (`+4`, `+8`), one deafening bit a pair (`+0x20`) and one
/// distance byte a pair (`+0x28`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FineAudibility {
    pub near: f32,
    pub far: f32,
    pub bits: Vec<u32>,
    pub distance: Vec<u8>,
    /// The guest addresses of the bits (`+0x20`) and the distance bytes (`+0x28`): a pair past them
    /// is read there.
    pub bits_at: u32,
    pub dist_at: u32,
}

/// The index of the pair `a`, `b` (any order): `(n-1)*lo - lo*(lo+1)/2 + hi - 1`, as the compiled code
/// computes it in 32 bits (the half rounds toward zero).
pub fn pair_index(a: i32, b: i32, clusters: i32) -> i32 {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let t = lo.wrapping_add(1).wrapping_mul(lo);
    let t = t.wrapping_sub(t >> 31) >> 1;
    clusters.wrapping_sub(1).wrapping_mul(lo).wrapping_sub(t).wrapping_add(hi).wrapping_sub(1)
}

impl Lane2Tags {
    /// Reads the structure bsp's sound tables at `bsp` (the address `[0x4e0348]` holds).
    pub fn read_bsp(&mut self, src: &dyn TagBytes, bsp: u32) -> Result<(), Fault> {
        let head = bytes(src, bsp, 0xec)?;
        let clusters = i32_at(&head, 0x9c);
        let pairs = (i64::from(clusters) * (i64::from(clusters) - 1) / 2).clamp(0, 0x100_0000) as usize;
        let tail = bytes(src, bsp + 0x224, 8)?;
        let fine = if i32_at(&tail, 0) > 0 {
            let e = bytes(src, u32_at(&tail, 4), 0x2c)?;
            let words = pairs.div_ceil(32);
            let bits_at = u32_at(&e, 0x20);
            let dist_at = u32_at(&e, 0x28);
            let bits = if bits_at == 0 { Vec::new() } else { bytes(src, bits_at, words as u32 * 4)? };
            let distance = if dist_at == 0 { Vec::new() } else { bytes(src, dist_at, pairs as u32)? };
            Some(FineAudibility {
                near: f32::from_bits(u32_at(&e, 4)),
                far: f32::from_bits(u32_at(&e, 8)),
                bits: bits.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(),
                distance,
                bits_at,
                dist_at,
            })
        } else {
            None
        };
        let coarse_at = u32_at(&head, 0xe8);
        let coarse = if coarse_at == 0 { None } else { bytes(src, coarse_at, pairs as u32).ok() };
        let rows_at = u32_at(&head, 0x58);
        let words = (i64::from(clusters.max(0)) + 31) >> 5;
        let rows_len = (i64::from(clusters.max(0)) * words * 4).min(0x100_0000) as u32;
        let rows = if rows_at == 0 || rows_len == 0 { Vec::new() } else { bytes(src, rows_at, rows_len).unwrap_or_default() };
        let rows = rows.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        self.bsp_sound = Some(BspSound { clusters, fine, coarse, coarse_at, rows });
        Ok(())
    }

    /// The structure bsp's sound tables, for a fixture.
    pub fn with_bsp_sound(mut self, sound: BspSound) -> Self {
        self.bsp_sound = Some(sound);
        self
    }

    /// The loaded sound tables. Views read with no bsp answer tables of no cluster whose guest
    /// addresses are 0, as retail reads a null `[0x4e0348]`: every pair outside them reads zero.
    pub fn bsp_sound(&self, _addr: u32) -> &BspSound {
        static NO_BSP: BspSound = BspSound { clusters: 0, fine: None, coarse: None, coarse_at: 0, rows: Vec::new() };
        match &self.bsp_sound {
            Some(s) => s,
            None => logging::gap!(&NO_BSP, "sim-ai: Lane2Tags::bsp_sound: the views hold no structure bsp; read as retail reads a null one"),
        }
    }
}
