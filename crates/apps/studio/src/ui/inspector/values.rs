//! How the inspectors read and step a placement's fields: an angle in
//! degrees, a field of bits, the axes of a turn, and the keys that make one
//! step of Undo of a drag.
use std::hash::{Hash, Hasher};

use scenario_edit::BlockKind;
use scenario_edit::layout::{FieldDef, FieldType};

/// Degrees shown for an angle in radians, in (-180, 180].
pub fn degrees(rad: f32) -> f32 {
    let d = rad.to_degrees() % 360.0;
    if d > 180.0 {
        d - 360.0
    } else if d <= -180.0 {
        d + 360.0
    } else {
        d
    }
}

/// Whether a field is drawn as a checkbox per bit.
pub fn is_flags(f: &FieldDef) -> bool {
    f.ty == FieldType::U32 && f.name.contains("flags")
}

pub(crate) fn merge_key(selection: &[(BlockKind, usize)], field: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ("studio-inspector", selection, field).hash(&mut h);
    h.finish()
}

/// The merge key of area edits to flag `index`: a drag is one undo step.
pub(crate) fn area_merge_key(index: usize) -> u64 {
    0xa7ea_0000_0000 | index as u64
}

pub(crate) fn axis_component(rotation: bool, axis: usize) -> (usize, f32) {
    if rotation { [(2, 1.0), (1, -1.0), (0, 1.0)][axis] } else { (axis, 1.0) }
}
