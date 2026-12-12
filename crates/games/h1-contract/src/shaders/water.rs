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

/// A ripple's contribution to the water's slope (`f32`, a fraction). **S**:
/// the element's layout is the community tag definition's (the contribution
/// at `+0x00`, 32 bytes of padding, then the animation); no disc test
/// reads it yet.
pub const RIPPLE_CONTRIBUTION: usize = 0x00;
/// A ripple's animation angle (`f32`, radians). **S**.
pub const RIPPLE_ELEMENT_ANGLE: usize = 0x24;
/// A ripple's animation velocity (`f32`). **S**.
pub const RIPPLE_ELEMENT_VELOCITY: usize = 0x28;
/// How many times a ripple tiles the ripple map (`u16`). **S**. The
/// element's map offset (two `f32` at `+0x2c`) is not read: it only shifts
/// the pattern's phase.
pub const RIPPLE_ELEMENT_REPEATS: usize = 0x34;

/// The ripples the converted shader carries and the renderer reads.
pub const MAX_RIPPLES: usize = 4;
/// The converted `water_pool` shader's vector holding the root ripple,
/// `[angle, velocity, scale, ripple count]` (vector 0 is the tile). The
/// ripples follow, one vector each, `[contribution, angle, velocity,
/// repeats]` ([`Ripple::vector`]), from `RIPPLE_VECTOR + 1`. A shader with
/// only vector 0 carries none (a Halo 2 pool's).
pub const RIPPLE_VECTOR: usize = 1;

/// One element of the ripples block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ripple {
    /// [`RIPPLE_CONTRIBUTION`].
    pub contribution: f32,
    /// [`RIPPLE_ELEMENT_ANGLE`].
    pub angle: f32,
    /// [`RIPPLE_ELEMENT_VELOCITY`].
    pub velocity: f32,
    /// [`RIPPLE_ELEMENT_REPEATS`].
    pub repeats: u16,
}

impl Ripple {
    /// The first [`MAX_RIPPLES`] elements of `bytes` (the block's elements,
    /// [`ripples`]'s answer).
    pub fn read_all(bytes: &[u8]) -> Vec<Ripple> {
        bytes
            .chunks_exact(RIPPLE_STRIDE)
            .take(MAX_RIPPLES)
            .filter_map(|e| {
                let f = Fields::new(Group::Water, e, RIPPLE_STRIDE).ok()?;
                Some(Ripple {
                    contribution: f.f32(RIPPLE_CONTRIBUTION),
                    angle: f.f32(RIPPLE_ELEMENT_ANGLE),
                    velocity: f.f32(RIPPLE_ELEMENT_VELOCITY),
                    repeats: f.u16(RIPPLE_ELEMENT_REPEATS),
                })
            })
            .collect()
    }

    /// The vector the converted shader carries it in.
    pub fn vector(&self) -> [f32; 4] {
        [self.contribution, self.angle, self.velocity, f32::from(self.repeats)]
    }

    /// A ripple from its vector.
    pub fn from_vector(v: [f32; 4]) -> Ripple {
        Ripple { contribution: v[0], angle: v[1], velocity: v[2], repeats: v[3].clamp(0.0, f32::from(u16::MAX)) as u16 }
    }
}

/// The root ripple of a converted shader's vector [`RIPPLE_VECTOR`]:
/// `(angle, velocity, scale)`.
pub fn root_from_vector(v: [f32; 4]) -> (f32, f32, f32) {
    (v[0], v[1], v[2])
}
