//! `sgla`, transparent glass (the page's "The nine groups"): a flat root of
//! seven bitmap slots (background tint, reflection, bump, diffuse and
//! specular maps with their details), no block.
//!
//! The fields between the slots, in root order: background tint colour
//! (`+0x54`, RGB) and map scale, the tint map; the reflection type
//! (`+0x8a`, which the Xbox draw reads first: **E** case 8 at `0x68274`),
//! perpendicular brightness and colour (`+0x8c`, `+0x90`), parallel
//! brightness and colour (`+0x9c`, `+0xa0`), the reflection map; the bump
//! map's scale and map; the diffuse map's and its detail's; the specular
//! map's and its detail's. **V** (Blood Gulch): the slot at `+0xac` is a
//! cube map on the Warthog's windshield and the powerups' glass (`cube
//! map forerunner interiors`), and `+0x158` their 2D picture (`warthog
//! reflection mask`, `powerups`, which the powerups' edge `soso` also
//! draws).

use super::{Fields, Group, Maps, Ref, Result, Shape, bitmap, named};

/// Root length (V: every `sgla` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x1e0;

/// Flags (`u16`).
pub const FLAGS: usize = 0x28;
/// The bitmap slots, in the order of the root: background tint,
/// reflection, bump, diffuse, diffuse detail, specular, specular detail.
pub const SLOTS: [usize; 7] = [
    BACKGROUND_TINT_MAP,
    REFLECTION,
    BUMP,
    DIFFUSE,
    DIFFUSE_DETAIL,
    SPECULAR,
    SPECULAR_DETAIL,
];
/// The background tint map, which tints what is behind the glass.
pub const BACKGROUND_TINT_MAP: usize = 0x64;
/// The reflection map (a cube map on the disc's glass).
pub const REFLECTION: usize = 0xac;
/// The bump map.
pub const BUMP: usize = 0xc0;
/// The diffuse map, the glass's own picture; its scale is the `f32`
/// before it.
pub const DIFFUSE: usize = 0x158;
/// The diffuse detail map.
pub const DIFFUSE_DETAIL: usize = 0x16c;
/// The specular map.
pub const SPECULAR: usize = 0x1a0;
/// The specular detail map.
pub const SPECULAR_DETAIL: usize = 0x1b4;

/// Every reference of an `sgla` (V: `tests/disc.rs`).
pub const SHAPE: Shape = Shape {
    refs: &[
        bitmap(BACKGROUND_TINT_MAP, "background tint map"),
        bitmap(REFLECTION, "reflection map"),
        bitmap(BUMP, "bump map"),
        bitmap(DIFFUSE, "diffuse map"),
        bitmap(DIFFUSE_DETAIL, "diffuse detail map"),
        bitmap(SPECULAR, "specular map"),
        bitmap(SPECULAR_DETAIL, "specular detail map"),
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

    /// The reflection map ([`REFLECTION`]).
    pub fn reflection(&self) -> Option<Ref> {
        self.maps[1]
    }

    /// The diffuse map ([`DIFFUSE`]).
    pub fn diffuse(&self) -> Option<Ref> {
        self.maps[3]
    }

    /// The diffuse map as the base.
    pub fn maps(&self) -> Maps {
        Maps {
            base: self.diffuse(),
            ..Maps::default()
        }
    }
}
