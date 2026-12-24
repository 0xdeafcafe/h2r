//! What every walk of [`super`] does to the visit marks and to the objects array, once
//! (docs/engine/sim-objects/object-update.md, "Visit marks"): start a walk, stamp an
//! object, end it, and find an object's body.
//!
//! | Helper | Retail's sequence |
//! |---|---|
//! | [`begin`] | `[generation] += 1`, the in-use byte set |
//! | [`stamp`] | the object's mark read; when it is not the generation, the generation stored |
//! | [`end`] | the in-use byte cleared |
//! | [`objects_data`] | `[[objects] + 44]`, the objects array's data |
//! | [`body_of`] | the body word of the object's slot in that data |

use guest_layout::{DatumArray, points};

use super::ObjectSlot;
use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::marks::{self, Marks};

/// The low half of `v` as a signed 16-bit value.
pub(super) fn i16_of(v: u32) -> i16 {
    v as u16 as i16
}

/// The low half of `v`, sign-extended to 32 bits.
pub(super) fn sx16(v: u32) -> u32 {
    v as u16 as i16 as i32 as u32
}

/// Starts a walk that reaches each object once: bumps the generation and holds the in-use byte.
/// The new generation.
pub(super) fn begin<H: GuestMem>(h: &mut H, marks: &Marks) -> u32 {
    let generation = h.read_u32(marks.generation).wrapping_add(1);
    h.write_u32(marks.generation, generation);
    h.write_u8(marks.active, 1);
    generation
}

/// Ends the walk [`begin`] started.
pub(super) fn end<H: GuestMem>(h: &mut H, marks: &Marks) {
    h.write_u8(marks.active, 0);
}

/// Marks `handle` with the current generation, and whether it was not marked yet. A slot past the
/// marks is a gap named `walk` (logged once) and counts as marked, so nothing is written past the
/// array.
pub(super) fn stamp<H: GuestMem>(h: &mut H, marks: &Marks, handle: u32, walk: &'static str) -> bool {
    let generation = h.read_u32(marks.generation);
    match marks::at_or_gap(marks, handle, walk) {
        Some(mark) if h.read_u32(mark) != generation => {
            h.write_u32(mark, generation);
            true
        }
        _ => false,
    }
}

/// The data of the objects array (`[[objects] + 44]`), read now.
pub(super) fn objects_data<H: GuestMem>(h: &H) -> u32 {
    h.field(h.read_u32(points::OBJECTS.base), DatumArray::DATA)
}

/// The body of the object `handle` names, in the objects array whose data is `data`.
pub(crate) fn object_body<H: GuestMem>(h: &H, data: u32, handle: u32) -> u32 {
    h.field(data.wrapping_add((handle & 0xffff).wrapping_mul(ObjectSlot::SIZE)), ObjectSlot::BODY)
}

/// The body of the object `handle` names, found in the objects array as it stands.
pub(super) fn body_of<H: GuestMem>(h: &H, handle: u32) -> u32 {
    object_body(h, objects_data(h), handle)
}

/// The root of the parent chain `object` hangs from (`object` itself with no parent), in the
/// objects array whose data is `data`: each body's parent read until it names none.
pub(super) fn root_parent<H: GuestMem>(h: &H, data: u32, object: u32) -> u32 {
    let mut root = object;
    loop {
        let parent = h.field(object_body(h, data, root), crate::object_core::ObjectCore::PARENT).0;
        if parent == super::NONE {
            return root;
        }
        root = parent;
    }
}

#[cfg(test)]
mod tests;
