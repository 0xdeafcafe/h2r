//! One decal record, `0x40` bytes in retail's array at `[[0x4ea950]+0x44]`,
//! and its guest bytes.
//!
//! | Offset | Field | Written by |
//! |---|---|---|
//! | `+0` | salt | the datum array |
//! | `+2` | flags: bit 0 kept, bit 1 permanent | `record_new`, `record_clone`, the trims, the frees |
//! | `+3` | mode (the tag's layer) | link |
//! | `+4` | vertex allocation | `record_new` |
//! | `+8` | frame mark, `0xffff` at link | link; the render callback `0x44040` |
//! | `+0xa` | cluster, `0xffff` none | link, the unplace `0x17d440` |
//! | `+0xc` | position | emit |
//! | `+0x18` | creation tick | emit |
//! | `+0x1c`, `+0x20` | lifetime, decay window (`f32`) | emit |
//! | `+0x24` | colour; its top byte (`+0x27`) the opacity | emit, the lifetime step |
//! | `+0x28` | a byte nothing writes | |
//! | `+0x29` | image | emit |
//! | `+0x2a` | quads | emit |
//! | `+0x2c` | the `deca` tag datum (emit stores its own tag argument); the draw reads the bitmap through it (`deca +0x8c`, `0x4409c..0x440b9`) | emit |
//! | `+0x30`, `+0x34` | bucket links, previous and next | link, unlink |
//! | `+0x38` | root: the record itself for a root | `record_new`, `record_clone` |
//! | `+0x3c` | chain: the next record of the root's spread | `record_new`, `spread_clusters` |

use level_geo::ids::{Narrow, narrow_u16, widen_u16};
use level_geo::ClusterId;

/// Bytes of a record.
pub const RECORD_SIZE: usize = 0x40;
/// A link to no record.
pub const NONE: u32 = u32::MAX;

/// Flag bit 0: the record counts against the keep limits; trims and
/// expiry clear it.
pub const KEPT: u8 = 1;
/// Flag bit 1: the record never decays (a scenario decal); only the
/// cluster's release (`0x17d710`) and the map's end clear it.
pub const PERMANENT: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecalRecord {
    pub salt: u16,
    pub flags: u8,
    pub mode: u8,
    pub allocation: u32,
    pub frame_mark: u16,
    pub cluster: ClusterId,
    pub position: [u32; 3],
    pub tick: u32,
    pub lifetime: u32,
    pub decay: u32,
    pub colour: u32,
    pub unused_28: u8,
    pub image: u8,
    pub quads: u16,
    /// `+0x2c`: the `deca` tag datum, not a bitmap: the draw reads the
    /// bitmap through it (`0x4409c..0x440b9`).
    pub bitmap: u32,
    pub prev: u32,
    pub next: u32,
    pub root: u32,
    pub chain: u32,
}

impl Default for DecalRecord {
    /// All bytes zero, as `datum_new` leaves an element (cluster 0).
    fn default() -> Self {
        Self {
            salt: 0,
            flags: 0,
            mode: 0,
            allocation: 0,
            frame_mark: 0,
            cluster: ClusterId::new(0),
            position: [0; 3],
            tick: 0,
            lifetime: 0,
            decay: 0,
            colour: 0,
            unused_28: 0,
            image: 0,
            quads: 0,
            bitmap: 0,
            prev: 0,
            next: 0,
            root: 0,
            chain: 0,
        }
    }
}

impl DecalRecord {
    /// Whether the slot holds a record (its salt is set).
    pub fn live(&self) -> bool {
        self.salt != 0
    }

    /// The guest's bytes. A cluster past a `u16` refuses by name.
    pub fn to_guest(&self) -> Result<[u8; RECORD_SIZE], Narrow> {
        let mut b = [0u8; RECORD_SIZE];
        let mut put = |off: usize, bytes: &[u8]| b[off..off + bytes.len()].copy_from_slice(bytes);
        put(0, &self.salt.to_le_bytes());
        put(2, &[self.flags, self.mode]);
        put(4, &self.allocation.to_le_bytes());
        put(8, &self.frame_mark.to_le_bytes());
        put(0xa, &narrow_u16("decal record", "cluster", self.cluster.get())?.to_le_bytes());
        for (i, w) in self.position.iter().enumerate() {
            put(0xc + 4 * i, &w.to_le_bytes());
        }
        put(0x18, &self.tick.to_le_bytes());
        put(0x1c, &self.lifetime.to_le_bytes());
        put(0x20, &self.decay.to_le_bytes());
        put(0x24, &self.colour.to_le_bytes());
        put(0x28, &[self.unused_28, self.image]);
        put(0x2a, &self.quads.to_le_bytes());
        put(0x2c, &self.bitmap.to_le_bytes());
        put(0x30, &self.prev.to_le_bytes());
        put(0x34, &self.next.to_le_bytes());
        put(0x38, &self.root.to_le_bytes());
        put(0x3c, &self.chain.to_le_bytes());
        Ok(b)
    }

    /// A record from the guest's bytes.
    pub fn from_guest(b: &[u8; RECORD_SIZE]) -> Self {
        let u16_at = |off: usize| u16::from_le_bytes([b[off], b[off + 1]]);
        let u32_at = |off: usize| u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]]);
        Self {
            salt: u16_at(0),
            flags: b[2],
            mode: b[3],
            allocation: u32_at(4),
            frame_mark: u16_at(8),
            cluster: ClusterId::new(widen_u16(u16_at(0xa))),
            position: [u32_at(0xc), u32_at(0x10), u32_at(0x14)],
            tick: u32_at(0x18),
            lifetime: u32_at(0x1c),
            decay: u32_at(0x20),
            colour: u32_at(0x24),
            unused_28: b[0x28],
            image: b[0x29],
            quads: u16_at(0x2a),
            bitmap: u32_at(0x2c),
            prev: u32_at(0x30),
            next: u32_at(0x34),
            root: u32_at(0x38),
            chain: u32_at(0x3c),
        }
    }
}
