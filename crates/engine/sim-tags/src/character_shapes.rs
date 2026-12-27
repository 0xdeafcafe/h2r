//! Collision shape selection within a character physics definition.

use crate::Decode;
use crate::generated::{BipdPillShapes, BipdSphereShapes};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeBlock {
    Pills,
    Spheres,
}

/// The record displacement is kept wide until it is applied to a tag block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeLocation {
    pub block: ShapeBlock,
    pub record_offset: u64,
    pub member_offset: u32,
}

impl ShapeLocation {
    pub fn in_block(self, base: u32) -> u32 {
        base.wrapping_add(self.record_offset as u32)
            .wrapping_add(self.member_offset)
    }
}

/// A character with pills uses the embedded capsule. Otherwise its live
/// sphere is reached through the transform, past the sphere's own header.
/// The shape type is an unchecked index, even for malformed definitions.
pub fn character_shape(pill_count: i32, shape_type: u32) -> ShapeLocation {
    let (block, stride, member_offset) = if pill_count == 0 {
        (ShapeBlock::Spheres, BipdSphereShapes::SIZE, 0x30)
    } else {
        (ShapeBlock::Pills, BipdPillShapes::SIZE, 0x20)
    };
    ShapeLocation {
        block,
        record_offset: u64::from(shape_type) * u64::from(stride),
        member_offset,
    }
}
