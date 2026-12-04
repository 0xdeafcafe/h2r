//! `spla`, transparent plasma (the page's "The nine groups"): a flat root
//! with two noise maps, no block.

use super::{Fields, Group, Maps, Ref, Result, Shape, bitmap, named};

/// Root length (V: every `spla` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x14c;

/// The first noise map.
pub const MAP: usize = 0xd4;
/// The second noise map.
pub const SECOND_MAP: usize = 0x11c;

/// Every reference of an `spla` (V: `tests/disc.rs`).
pub const SHAPE: Shape = Shape {
    refs: &[bitmap(MAP, "noise"), bitmap(SECOND_MAP, "second noise")],
    blocks: &[],
};

/// An `spla`'s root as the converter and the renderer read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plasma {
    /// The first noise map.
    pub map: Option<Ref>,
    /// The second noise map.
    pub second_map: Option<Ref>,
}

impl Plasma {
    /// Reads an `spla` root.
    pub fn read(d: &[u8]) -> Result<Self> {
        let f = Fields::new(Group::Plasma, d, ROOT_LEN)?;
        Ok(Self {
            map: named(f.reference(SHAPE.refs[0])?),
            second_map: named(f.reference(SHAPE.refs[1])?),
        })
    }

    /// The first noise map as the base.
    pub fn maps(&self) -> Maps {
        Maps {
            base: self.map,
            ..Maps::default()
        }
    }
}
