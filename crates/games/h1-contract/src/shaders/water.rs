//! `swat`, transparent water (the page's "The nine groups"): a base map, a
//! reflection cube and a ripple map scrolled at an angle, with a block of
//! four more ripples.

use super::{BlockShape, Fields, Group, Maps, Ref, Resolve, Result, Shape, bitmap, named};

/// Root length (V: every `swat` of the disc and of Custom Edition).
pub const ROOT_LEN: usize = 0x140;

/// Bit 0 selects the masked reflection pass (0x650c0).
pub const FLAGS: usize = 0x28;
/// Flag bit 1: a pass multiplies the scene behind by the base map's colour
/// (0x652f1: colour writes RGB, blend `ZERO`, `SRCCOLOR`), before the
/// reflection is added.
pub const FLAG_MODULATE_BACKGROUND: u8 = 2;

/// Whether the base map's colour multiplies the scene behind the water
/// ([`FLAG_MODULATE_BACKGROUND`]).
pub fn modulates_background(data: &[u8]) -> bool {
    data.get(FLAGS).is_some_and(|f| f & FLAG_MODULATE_BACKGROUND != 0)
}
/// Facing and grazing reflection brightness followed by RGB tint
/// (0x65243, 0x6526f and 0x657e9..0x65815). The brightnesses make the
/// masked pass's destination alpha, which weighs the reflection the last
/// pass adds to the scene (`DESTALPHA`, `ONE`); the tints mix the cube
/// between its eighth power and itself.
pub const FACING: usize = 0x6c;
pub const GRAZING: usize = 0x7c;
/// Ripple texture mip count, fade to a flat normal, and sampler bias.
/// See 0x6542d, 0x64dfd and 0x65841.
pub const RIPPLE_MIPS: usize = 0xd8;
pub const RIPPLE_FADE: usize = 0xdc;
pub const RIPPLE_BIAS: usize = 0xe0;
/// The converted pool's unused third bitmap carries the coverage map.
pub const MASK_BITMAP: usize = 2;

/// Return the two reflection endpoints in GPU order (RGB, opacity).
pub fn reflection_ramp(data: &[u8]) -> Option<[[f32; 4]; 2]> {
    if data.get(FLAGS)? & 1 == 0 {
        return None;
    }
    let read = |at: usize| {
        let v = f32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?);
        v.is_finite().then_some(v.clamp(0.0, 1.0))
    };
    let end = |at: usize| Some([read(at + 4)?, read(at + 8)?, read(at + 12)?, read(at)?]);
    Some([end(FACING)?, end(GRAZING)?])
}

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

/// Fields in the 0x4c-byte element, checked against b30 in tests/disc.rs.
/// The first word precedes the contribution.
pub const RIPPLE_CONTRIBUTION: usize = 0x04;
/// Animation angle in radians.
pub const RIPPLE_ELEMENT_ANGLE: usize = 0x28;
/// Animation velocity.
pub const RIPPLE_ELEMENT_VELOCITY: usize = 0x2c;
/// Initial UV offset, two floats.
pub const RIPPLE_ELEMENT_OFFSET: usize = 0x30;
/// Signed tile count (`movsx` at 0x64c07).
pub const RIPPLE_ELEMENT_REPEATS: usize = 0x38;

/// The ripples the converted shader carries and the renderer reads.
pub const MAX_RIPPLES: usize = 4;
/// The converted `water_pool` shader's vector holding the root ripple,
/// `[angle, velocity, scale, ripple count]` (vector 0 is the tile). The
/// ripples follow, one vector each, `[contribution, angle, velocity,
/// repeats]` ([`Ripple::vector`]), from `RIPPLE_VECTOR + 1`. The offsets follow
/// the layer vectors in pairs, [u0, v0, u1, v1]. A shader with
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
    /// [`RIPPLE_ELEMENT_OFFSET`].
    pub offset: [f32; 2],
    /// [`RIPPLE_ELEMENT_REPEATS`].
    pub repeats: i16,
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
                    offset: [
                        f.f32(RIPPLE_ELEMENT_OFFSET),
                        f.f32(RIPPLE_ELEMENT_OFFSET + 4),
                    ],
                    repeats: f.i16(RIPPLE_ELEMENT_REPEATS),
                })
            })
            .collect()
    }

    /// The vector the converted shader carries it in.
    pub fn vector(&self) -> [f32; 4] {
        [
            self.contribution,
            self.angle,
            self.velocity,
            f32::from(self.repeats),
        ]
    }

    /// Append the layer vectors followed by their paired UV offsets.
    pub fn append_layers(layers: &[Self], vectors: &mut Vec<[f32; 4]>) {
        let layers = &layers[..layers.len().min(MAX_RIPPLES)];
        vectors.extend(layers.iter().map(Self::vector));
        for pair in layers.chunks(2) {
            let [u, v] = pair[0].offset;
            let [x, y] = pair.get(1).map_or([0.0; 2], |r| r.offset);
            vectors.push([u, v, x, y]);
        }
    }

    /// Read the vectors following the root. Older shaders omit the offsets.
    pub fn layers(count: usize, vectors: &[[f32; 4]]) -> Vec<Self> {
        let count = count.min(MAX_RIPPLES);
        vectors
            .iter()
            .take(count)
            .enumerate()
            .map(|(i, v)| {
                let pair = vectors.get(count + i / 2).copied().unwrap_or_default();
                let at = 2 * (i % 2);
                Ripple {
                    contribution: v[0],
                    angle: v[1],
                    velocity: v[2],
                    repeats: v[3] as i16,
                    offset: [pair[at], pair[at + 1]],
                }
            })
            .collect()
    }
}

/// The root ripple of a converted shader's vector [`RIPPLE_VECTOR`]:
/// `(angle, velocity, scale)`.
pub fn root_from_vector(v: [f32; 4]) -> (f32, f32, f32) {
    (v[0], v[1], v[2])
}
