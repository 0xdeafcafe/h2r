//! `soso`, model: every object surface (the page's "The nine groups"). One
//! flat root, no block.

use super::{Fields, Group, Maps, Ref, Result, Shape, bitmap, named};

/// Root length (V: every `soso` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x1b8;

/// Flags (`u16`): bit 1 two-sided, bit 2 not alpha-tested, bit 3
/// alpha-blended decal, bit 6 the multipurpose map uses Xbox channel order
/// ([`XBOX_CHANNEL_ORDER`]).
pub const FLAGS: usize = 0x28;
/// Not alpha-tested.
pub const NOT_ALPHA_TESTED: u16 = 1 << 2;
/// The flag a stored tag carries to say its multipurpose map is in Xbox
/// channel order. The Xbox executable has one order and reads no flag;
/// the flag is a PC tag bit the converter sets on every Xbox-origin tag
/// (the page's "Multipurpose channel order").
pub const XBOX_CHANNEL_ORDER: u16 = 1 << 6;
/// Change colour source (`i16`): 0 none, 1 to 4 the object's change colour
/// A to D.
pub const CHANGE_COLOUR: usize = 0x4c;
/// Base map.
pub const BASE: usize = 0xa4;
/// Multipurpose map.
pub const MULTIPURPOSE: usize = 0xbc;
/// Detail map; its scale is the `f32` before it ([`DETAIL_SCALE`]).
pub const DETAIL: usize = 0xdc;
/// Detail map scale (`f32`).
pub const DETAIL_SCALE: usize = 0xd8;
/// Detail map v multiplier (`f32`, after the reference).
pub const DETAIL_V_SCALE: usize = 0xec;
/// Reflection brightness facing the eye (`f32`).
pub const PERPENDICULAR_BRIGHTNESS: usize = 0x144;
/// Reflection tint facing the eye (RGB `f32`).
pub const PERPENDICULAR_COLOR: usize = 0x148;
/// Reflection brightness at a grazing angle (`f32`).
pub const PARALLEL_BRIGHTNESS: usize = 0x154;
/// Reflection tint at a grazing angle (RGB `f32`).
pub const PARALLEL_COLOR: usize = 0x158;
/// Reflection cube map.
pub const CUBE: usize = 0x164;

/// Every reference of a `soso` (V: `tests/disc.rs`).
pub const SHAPE: Shape = Shape {
    refs: &[
        bitmap(BASE, "base"),
        bitmap(MULTIPURPOSE, "multipurpose"),
        bitmap(DETAIL, "detail"),
        bitmap(CUBE, "reflection cube"),
    ],
    blocks: &[],
};

/// A `soso`'s fields as the converter and the renderer read them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Model {
    /// [`FLAGS`].
    pub flags: u16,
    /// [`CHANGE_COLOUR`].
    pub change_colour: i16,
    /// The base map.
    pub base: Option<Ref>,
    /// The multipurpose map.
    pub multipurpose: Option<Ref>,
    /// The detail map.
    pub detail: Option<Ref>,
    /// Detail scale in u, and its multiplier in v.
    pub detail_scale: [f32; 2],
    /// The reflection cube map.
    pub cube: Option<Ref>,
    /// [`PERPENDICULAR_BRIGHTNESS`].
    pub perpendicular_brightness: f32,
    /// [`PERPENDICULAR_COLOR`].
    pub perpendicular_color: [f32; 3],
    /// [`PARALLEL_BRIGHTNESS`].
    pub parallel_brightness: f32,
    /// [`PARALLEL_COLOR`].
    pub parallel_color: [f32; 3],
}

impl Model {
    /// Reads a `soso` root.
    pub fn read(d: &[u8]) -> Result<Self> {
        let f = Fields::new(Group::Model, d, ROOT_LEN)?;
        let map = |at: usize, role: &'static str| f.reference(bitmap(at, role)).map(named);
        Ok(Self {
            flags: f.u16(FLAGS),
            change_colour: f.i16(CHANGE_COLOUR),
            base: map(BASE, "base")?,
            multipurpose: map(MULTIPURPOSE, "multipurpose")?,
            detail: map(DETAIL, "detail")?,
            detail_scale: [f.f32(DETAIL_SCALE), f.f32(DETAIL_V_SCALE)],
            cube: map(CUBE, "reflection cube")?,
            perpendicular_brightness: f.f32(PERPENDICULAR_BRIGHTNESS),
            perpendicular_color: f.rgb(PERPENDICULAR_COLOR),
            parallel_brightness: f.f32(PARALLEL_BRIGHTNESS),
            parallel_color: f.rgb(PARALLEL_COLOR),
        })
    }

    /// Base and detail.
    pub fn maps(&self) -> Maps {
        Maps {
            base: self.base,
            detail: self.detail,
            bump: None,
        }
    }

    /// Whether the multipurpose map is in Xbox channel order.
    pub fn xbox_channel_order(&self) -> bool {
        self.flags & XBOX_CHANNEL_ORDER != 0
    }
}
