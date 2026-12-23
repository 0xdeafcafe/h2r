//! `b9dd0`'s answer over the AI's own object table: the object's world position, with no guest call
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
use sim_objects::transforms::{NODE_MATRIX_BYTES, NONE, POSITION, rows, scaled};

use crate::cx::Objects;

/// The image's `1.0` (`0x45dbc0`) the matrix scale is compared with.
const ONE: u32 = 0x3f80_0000;

/// The little-endian word at `at` in `body`, if the body holds it.
fn word(body: &[u8], at: usize) -> Option<u32> {
    let b = body.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// `b9dd0`'s three words (`f32` bit patterns) for `object`, when `objects` holds everything the original
/// reads; else `None`.
pub fn object_origin(objects: &Objects, object: u32) -> Option<[u32; 3]> {
    let (_, record) = objects.at_slot_of(object)?;
    let body = &record.body;
    let at = POSITION.offset as usize;
    let local = [word(body, at)?, word(body, at + 4)?, word(body, at + 8)?];
    let parent = word(body, ObjectCore::PARENT.offset as usize)?;
    if parent == NONE {
        return Some(local);
    }
    let node = i8::from_le_bytes([*body.get(ObjectCore::PARENT_NODE.offset as usize)?]);
    let (_, held) = objects.at_slot_of(parent)?;
    let at = ObjectCore::NODES_OFFSET.offset as usize;
    let nodes = i16::from_le_bytes([*held.body.get(at)?, *held.body.get(at + 1)?]);
    // The matrix lies at the parent's body plus the signed nodes offset plus `node * 0x34`, all inside the body.
    let start = usize::try_from(i64::from(nodes) + i64::from(node) * i64::from(NODE_MATRIX_BYTES)).ok()?;
    let end = start.checked_add(NODE_MATRIX_BYTES as usize)?;
    held.body.get(start..end)?;
    let mut words = [0u32; 13];
    for (i, w) in words.iter_mut().enumerate() {
        *w = word(&held.body, start + 4 * i)?;
    }
    let matrix = NodeMatrix::from_words(words);
    let mut sse = Sse::new();
    let v = scaled(&mut sse, &matrix, local, ONE);
    Some(rows(&mut sse, &matrix, v, true))
}

#[cfg(test)]
mod tests;
