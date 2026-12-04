//! `sgla`, transparent glass (the page's "The nine groups"): a flat root of
//! seven bitmap slots (the diffuse, bump and reflection maps), no block.

use super::{Fields, Group, Maps, Ref, Result, Shape, bitmap, named};

/// Root length (V: every `sgla` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x1e0;

/// Flags (`u16`).
pub const FLAGS: usize = 0x28;
/// The bitmap slots, in the order of the roots: the first of the page's
/// `0x64` is null on the disc's glass.
pub const SLOTS: [usize; 7] = [0x64, 0xac, 0xc0, 0x158, 0x16c, 0x1a0, 0x1b4];
/// The diffuse map (`+0xac`); some glass names only [`DIFFUSE_SECOND`].
pub const DIFFUSE: usize = 0xac;
/// The second diffuse map.
pub const DIFFUSE_SECOND: usize = 0x158;

/// Every reference of an `sgla` (V: `tests/disc.rs`).
pub const SHAPE: Shape = Shape {
    refs: &[
        bitmap(0x64, "map +0x64"),
        bitmap(DIFFUSE, "diffuse"),
        bitmap(0xc0, "map +0xc0"),
        bitmap(DIFFUSE_SECOND, "map +0x158"),
        bitmap(0x16c, "map +0x16c"),
        bitmap(0x1a0, "map +0x1a0"),
        bitmap(0x1b4, "map +0x1b4"),
    ],
    blocks: &[],
};

/// An `sgla`'s root as the converter and the renderer read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    /// [`FLAGS`].
    pub flags: u16,
    /// The slots of [`SLOTS`], `None` where null.
    pub maps: [Option<Ref>; 7],
}

impl Glass {
    /// Reads an `sgla` root.
    pub fn read(d: &[u8]) -> Result<Self> {
        let f = Fields::new(Group::Glass, d, ROOT_LEN)?;
        let mut maps = [None; 7];
        for (m, s) in maps.iter_mut().zip(SHAPE.refs) {
            *m = named(f.reference(*s)?);
        }
        Ok(Self {
            flags: f.u16(FLAGS),
            maps,
        })
    }

    /// The diffuse map, else the second.
    pub fn maps(&self) -> Maps {
        Maps {
            base: self.maps[1].or(self.maps[3]),
            ..Maps::default()
        }
    }
}
