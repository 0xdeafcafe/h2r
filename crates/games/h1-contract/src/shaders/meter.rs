//! `smet`, transparent meter (the page's "The nine groups"): a flat root
//! with one map, no block.

use super::{Fields, Group, Maps, Ref, Result, Shape, bitmap, named};

/// Root length (V: every `smet` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x104;

/// The meter's map: its blue is the fill threshold, its alpha the shape
/// (V: the disc's `heat gauge`, `pp display` and `meter speedometer`).
pub const MAP: usize = 0x4c;

/// The flags (`u16`): bit 0 decal, 1 two-sided, 2 flash colour is
/// negative, 3 tint mode 2, 4 unfiltered (S). The Xbox draw reads bits 1
/// to 4 (E `0x6915a`, `0x6934b`, `0x69112`, `0x68faf`); bit 0 is not read
/// there.
pub const FLAGS: usize = 0x28;
/// The colours (`f32` RGB each, S; E the draw reads them at
/// `0x68f5f`..`0x690c3`): the gradient's two ends, the background, the
/// flash and the tint.
pub const GRADIENT_MIN: usize = 0x7c;
/// See [`GRADIENT_MIN`].
pub const GRADIENT_MAX: usize = 0x88;
/// See [`GRADIENT_MIN`].
pub const BACKGROUND: usize = 0x94;
/// See [`GRADIENT_MIN`].
pub const FLASH: usize = 0xa0;
/// See [`GRADIENT_MIN`].
pub const TINT: usize = 0xac;
/// The meter's and the background's transparency (`f32` each, S), read
/// only in tint mode 2 (E `0x68fc6`, `0x68fd2`).
pub const METER_TRANSPARENCY: usize = 0xb8;
/// See [`METER_TRANSPARENCY`].
pub const BACKGROUND_TRANSPARENCY: usize = 0xbc;
/// The five function sources (`u16` each: 0 none, 1 to 4 the object's A
/// to D output; E `0x68ec7`..`0x68f57`, a source outside 1 to 4 reads 1):
/// meter brightness, flash brightness, value, gradient, flash extension.
pub const METER_BRIGHTNESS_SOURCE: usize = 0xd8;
/// See [`METER_BRIGHTNESS_SOURCE`].
pub const FLASH_BRIGHTNESS_SOURCE: usize = 0xda;
/// See [`METER_BRIGHTNESS_SOURCE`].
pub const VALUE_SOURCE: usize = 0xdc;
/// See [`METER_BRIGHTNESS_SOURCE`].
pub const GRADIENT_SOURCE: usize = 0xde;
/// See [`METER_BRIGHTNESS_SOURCE`].
pub const FLASH_EXTENSION_SOURCE: usize = 0xe0;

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
