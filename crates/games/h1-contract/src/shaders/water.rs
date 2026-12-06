//! `swat`, transparent water (the page's "The nine groups"): a base map, a
//! reflection cube and a ripple map scrolled at an angle, with a block of
//! four more ripples.

use super::{BlockShape, Fields, Group, Maps, Ref, Resolve, Result, Shape, bitmap, named};

/// Root length (V: every `swat` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x140;

/// Base map.
pub const BASE: usize = 0x4c;
/// Reflection map (a cube on every `swat` of the disc).
pub const REFLECTION: usize = 0x9c;
/// Ripple angle (`f32`, radians).
pub const RIPPLE_ANGLE: usize = 0xbc;
/// Ripple velocity (`f32`).
pub const RIPPLE_VELOCITY: usize = 0xc0;
/// Ripple scale (`f32`).
pub const RIPPLE_SCALE: usize = 0xc4;
/// Ripple map: a single-image 2D bump.
pub const RIPPLE_MAP: usize = 0xc8;
/// The ripples block: each scrolls the ripple map again at its own angle
/// and velocity.
pub const RIPPLES: usize = 0x124;
/// Bytes per ripple element.
pub const RIPPLE_STRIDE: usize = 0x4c;

/// Every reference and block of a `swat` (V: `tests/disc.rs`).
pub const SHAPE: Shape = Shape {
    refs: &[
        bitmap(BASE, "base"),
        bitmap(REFLECTION, "reflection"),
        bitmap(RIPPLE_MAP, "ripple"),
    ],
    blocks: &[BlockShape {
        at: RIPPLES,
        stride: RIPPLE_STRIDE,
        role: "ripples",
        refs: &[],
        blocks: &[],
    }],
};

/// A `swat`'s root as the converter and the renderer read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    /// The base map.
    pub base: Option<Ref>,
    /// The reflection map.
    pub reflection: Option<Ref>,
    /// The ripple map.
    pub ripple_map: Option<Ref>,
    /// [`RIPPLE_ANGLE`].
    pub ripple_angle: f32,
    /// [`RIPPLE_VELOCITY`].
    pub ripple_velocity: f32,
    /// [`RIPPLE_SCALE`].
    pub ripple_scale: f32,
    /// How many ripples the block holds.
    pub ripples: u32,
}

impl Water {
    /// Reads a `swat` root.
    pub fn read(d: &[u8]) -> Result<Self> {
        let f = Fields::new(Group::Water, d, ROOT_LEN)?;
        let map = |at: usize, role: &'static str| f.reference(bitmap(at, role)).map(named);
        Ok(Self {
            base: map(BASE, "base")?,
            reflection: map(REFLECTION, "reflection")?,
            ripple_map: map(RIPPLE_MAP, "ripple")?,
            ripple_angle: f.f32(RIPPLE_ANGLE),
            ripple_velocity: f.f32(RIPPLE_VELOCITY),
            ripple_scale: f.f32(RIPPLE_SCALE),
            ripples: f.u32(RIPPLES),
        })
    }

    /// The base map.
    pub fn maps(&self) -> Maps {
        Maps {
            base: self.base,
            ..Maps::default()
        }
    }
}

/// One ripple of the ripples block: its fields are read by the family that
/// draws them; the element is `RIPPLE_STRIDE` bytes.
pub fn ripples<'r>(d: &[u8], resolve: &Resolve<'r>) -> Result<Option<&'r [u8]>> {
    Fields::new(Group::Water, d, ROOT_LEN)?.elements(&SHAPE.blocks[0], resolve)
}
