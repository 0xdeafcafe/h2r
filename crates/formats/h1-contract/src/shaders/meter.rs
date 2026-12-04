//! `smet`, transparent meter (the page's "The nine groups"): a flat root
//! with one map, no block.

use super::{Fields, Group, Maps, Ref, Result, Shape, bitmap, named};

/// Root length (V: every `smet` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x104;

/// The meter's map.
pub const MAP: usize = 0x4c;

/// Every reference of an `smet` (V: `tests/disc.rs`).
pub const SHAPE: Shape = Shape {
    refs: &[bitmap(MAP, "map")],
    blocks: &[],
};

/// An `smet`'s root as the converter and the renderer read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meter {
    /// The meter's map.
    pub map: Option<Ref>,
}

impl Meter {
    /// Reads an `smet` root.
    pub fn read(d: &[u8]) -> Result<Self> {
        let f = Fields::new(Group::Meter, d, ROOT_LEN)?;
        Ok(Self {
            map: named(f.reference(SHAPE.refs[0])?),
        })
    }

    /// The map as the base.
    pub fn maps(&self) -> Maps {
        Maps {
            base: self.map,
            ..Maps::default()
        }
    }
}
