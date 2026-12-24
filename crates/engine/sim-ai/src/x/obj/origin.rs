//! World position (`b9dd0`), basis (`b9fc0`) and ultimate parent (`baf80`) over the AI's object table
//! (docs/engine/sim-ai/ai-port-plan.md, "How `x::` is bound").
//!
//! The arithmetic is `sim_objects::transforms::{scaled, rows}`, the kernel `b9dd0`'s Rust port
//! (`transforms::world_position_of`) runs: an object with no parent answers its position (body `+0x64`);
//! a child's goes through its parent's node matrix, scaled first unless the matrix scale is the image's
//! `1.0`. This reads the bodies the AI holds instead of guest memory, finds a slot as the original does
//! (`handle & 0xffff`, the salt not compared) and answers only what the held bytes settle: any read that
//! would leave a body, or a slot the table does not hold live, is `None` and the caller makes the guest
//! call.

use sim_objects::ObjectCore;
use sim_objects::bounds::NodeMatrix;
use sim_objects::sse::Sse;
use sim_objects::transforms::{FORWARD, NODE_MATRIX_BYTES, NONE, POSITION, UP, rows, scaled};
use sim_objects::wake_table;

use crate::cx::Objects;

/// The image's `1.0` (`0x45dbc0`) the matrix scale is compared with.
const ONE: u32 = 0x3f80_0000;

/// The little-endian word at `at` in `body`, if the body holds it.
fn word(body: &[u8], at: usize) -> Option<u32> {
    let b = body.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn vector(body: &[u8], at: usize) -> Option<[u32; 3]> {
    Some([word(body, at)?, word(body, at + 4)?, word(body, at + 8)?])
}

/// Both offsets are signed. Check the actual words used by the caller, since the basis
/// reads only the rotation and a call with both outputs null still resolves the node offset.
fn parent_matrix(objects: &Objects, body: &[u8], parent: u32, read: std::ops::Range<usize>) -> Option<NodeMatrix> {
    let node = i8::from_le_bytes([*body.get(ObjectCore::PARENT_NODE.offset as usize)?]);
    let (_, held) = objects.at_slot_of(parent)?;
    let at = ObjectCore::NODES_OFFSET.offset as usize;
    let nodes = i16::from_le_bytes([*held.body.get(at)?, *held.body.get(at + 1)?]);
    let start = i64::from(nodes) + i64::from(node) * i64::from(NODE_MATRIX_BYTES);
    let mut words = [0u32; 13];
    for i in read {
        words[i] = word(&held.body, usize::try_from(start + 4 * i as i64).ok()?)?;
    }
    Some(NodeMatrix::from_words(words))
}

/// `b9dd0`'s three words (`f32` bit patterns) for `object`, when `objects` holds everything the original
/// reads; else `None`.
pub fn object_origin(objects: &Objects, object: u32) -> Option<[u32; 3]> {
    let (_, record) = objects.at_slot_of(object)?;
    let body = &record.body;
    let local = vector(body, POSITION.offset as usize)?;
    let parent = word(body, ObjectCore::PARENT.offset as usize)?;
    if parent == NONE {
        return Some(local);
    }
    let matrix = parent_matrix(objects, body, parent, 0..13)?;
    let mut sse = Sse::new();
    let v = scaled(&mut sse, &matrix, local, ONE);
    Some(rows(&mut sse, &matrix, v, true))
}

/// `b9fc0` rotates each requested axis by the immediate parent's node, without scale or translation.
/// Resolve both reads before writing either output so a guest fallback sees the original arguments.
pub fn object_basis(objects: &Objects, object: u32, forward: Option<&mut [f32; 3]>, up: Option<&mut [f32; 3]>) -> Option<()> {
    let (_, record) = objects.at_slot_of(object)?;
    let body = &record.body;
    let parent = word(body, ObjectCore::PARENT.offset as usize)?;
    let matrix = if parent == NONE {
        None
    } else {
        let read = if forward.is_some() || up.is_some() { 1..10 } else { 0..0 };
        Some(parent_matrix(objects, body, parent, read)?)
    };
    let mut sse = Sse::new();
    let mut axis = |at| {
        let v = vector(body, at)?;
        Some(matrix.as_ref().map_or(v, |m| rows(&mut sse, m, v, false)).map(f32::from_bits))
    };
    let f = if forward.is_some() { Some(axis(FORWARD.offset as usize)?) } else { None };
    let u = if up.is_some() { Some(axis(UP.offset as usize)?) } else { None };
    if let Some((out, v)) = forward.zip(f) {
        *out = v;
    }
    if let Some((out, v)) = up.zip(u) {
        *out = v;
    }
    Some(())
}

/// `baf80` returns the last link verbatim, including its salt. Use the walk behind
/// `wake_table::root` with a fallible read because a partial AI body may lack the parent field.
pub fn object_ultimate_parent(objects: &Objects, object: u32) -> Option<u32> {
    let mut remaining = objects.len();
    wake_table::root_with(object, |at| {
        remaining = remaining.checked_sub(1).ok_or(())?;
        let (_, record) = objects.at_slot_of(at).ok_or(())?;
        word(&record.body, ObjectCore::PARENT.offset as usize).ok_or(())
    }).ok()
}

#[cfg(test)]
mod tests;
