//! One structure of a level, and whether a place is in it.

use map::TagId;

/// One of the scenario's structure BSPs, in block order: the index is the
/// game's.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenarioBsp {
    pub index: u16,
    pub tag: TagId,
    /// `bsp_02`: the tag name's last part.
    pub name: String,
    /// The bounds of its clusters and instanced geometry, when read.
    pub bounds: Option<([f32; 3], [f32; 3])>,
}

/// Whether `p` is inside the bounds, with a margin.
pub(crate) fn inside((min, max): ([f32; 3], [f32; 3]), p: [f32; 3]) -> bool {
    const SLACK: f32 = 0.5;
    (0..3).all(|k| p[k] >= min[k] - SLACK && p[k] <= max[k] + SLACK)
}
