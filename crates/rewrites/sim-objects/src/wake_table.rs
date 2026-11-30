//! The wake leaves of `wake.rs` (`b7360` wake, `baf80` root ancestor,
//! `bba20` wake for the post walk, `bc7b0` wake children) on the object
//! table through [`ObjectCore`] accessors (docs/rewrites/sim-world/sim-world-design.md,
//! slice O2): no guest memory, no registers, no stack stores. The guest
//! leaves keep the register contract for the lifted callers; a `World`
//! row's Rust callers use these.
//!
//! Like retail's, each indexes the table by `handle & 0xffff` and does not
//! compare the salt. A link that names a free slot is a [`WakeError`]
//! (retail reads whatever the header holds), and so is a child chain deeper
//! than the pool has slots (retail recurses until the guest stack ends).

use guest_layout::object::header;

use crate::object_core::ObjectCore;
use crate::table::ObjectTable;

const NONE: u32 = u32::MAX;

/// The type mask `bc7b0` wakes: bipd, vehi and crea.
const WAKES_WITH_PARENT: u32 = 0x1003;

/// How deep [`wake_children`] may nest: as [`crate::wake::MAX_DEPTH`].
const MAX_DEPTH: usize = crate::wake::MAX_DEPTH;

/// Why a wake could not be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeError {
    /// A handle (or a parent or child link) names a slot with no live
    /// object.
    Dangling { handle: u32 },
    /// The child links nest deeper than the pool has slots: a cycle.
    Cycle { at: u32 },
}

fn flags_of(table: &ObjectTable, handle: u32) -> Result<u8, WakeError> {
    table.at_slot_of(handle).map(|(_, r)| r.flags).ok_or(WakeError::Dangling { handle })
}

fn set_flags(table: &mut ObjectTable, handle: u32, flags: u8) -> Result<(), WakeError> {
    let (h, _) = table.at_slot_of(handle).ok_or(WakeError::Dangling { handle })?;
    table.set_flags(h, flags);
    Ok(())
}

/// `b7360`: AWAKE on the object and every ancestor up the parent chain.
/// Nothing when the object is already AWAKE or the handle is none. An
/// ancestor that is already AWAKE does not stop the walk.
pub fn wake(table: &mut ObjectTable, object: u32) -> Result<(), WakeError> {
    if object == NONE || flags_of(table, object)? & header::AWAKE != 0 {
        return Ok(());
    }
    let mut at = object;
    // A cycle in the parent links ends after as many hops as there are slots.
    for _ in 0..=table.capacity() {
        let (h, r) = table.at_slot_of(at).ok_or(WakeError::Dangling { handle: at })?;
        let (flags, parent) = (r.flags, r.field(ObjectCore::PARENT).raw());
        table.set_flags(h, flags | header::AWAKE);
        if parent == NONE {
            return Ok(());
        }
        at = parent;
    }
    Err(WakeError::Cycle { at })
}

/// `baf80`: the root ancestor, following parent links; none in, none out.
pub fn root(table: &ObjectTable, object: u32) -> Result<u32, WakeError> {
    let mut remaining = table.capacity() + 1;
    root_with(object, |at| {
        if remaining == 0 {
            return Err(WakeError::Cycle { at });
        }
        remaining -= 1;
        let (_, record) = table.at_slot_of(at).ok_or(WakeError::Dangling { handle: at })?;
        Ok(record.field(ObjectCore::PARENT).raw())
    })
}

/// Root ancestor with a fallible parent reader.
pub fn root_with<E>(mut object: u32, mut parent_of: impl FnMut(u32) -> Result<u32, E>) -> Result<u32, E> {
    while object != NONE {
        let parent = parent_of(object)?;
        if parent == NONE {
            break;
        }
        object = parent;
    }
    Ok(object)
}

/// `bba20`: wake an object for the post-physics walk. A CHILD is replaced
/// by its root ancestor first. When that is ACTIVE: [`wake`], then POST is
/// or-ed into its header. Then [`wake_children`] on it. Returns the object
/// the children were woken from.
pub fn wake_for_post(table: &mut ObjectTable, object: u32) -> Result<u32, WakeError> {
    let mut at = object;
    if flags_of(table, at)? & header::CHILD != 0 {
        at = root(table, at)?;
    }
    let flags = flags_of(table, at)?;
    if flags & header::ACTIVE != 0 {
        wake(table, at)?;
        let flags = flags_of(table, at)?;
        set_flags(table, at, flags | header::POST)?;
    }
    wake_children(table, at)?;
    Ok(at)
}

/// `bc7b0`: for a biped, vehicle or creature, [`wake`] it; then the same
/// for every child, depth first, reading each child's next sibling after
/// its subtree.
pub fn wake_children(table: &mut ObjectTable, object: u32) -> Result<(), WakeError> {
    // The child each open frame is visiting.
    let mut frames: Vec<u32> = Vec::new();
    let mut visit = object;
    'visit: loop {
        let (_, r) = table.at_slot_of(visit).ok_or(WakeError::Dangling { handle: visit })?;
        // `mov edx, 1; shl edx, cl`: the count is masked to five bits.
        let wakes = (1u32 << (r.kind & 31)) & WAKES_WITH_PARENT != 0;
        let first = r.field(ObjectCore::FIRST_CHILD).raw();
        if wakes {
            wake(table, visit)?;
        }
        if first != NONE {
            if frames.len() >= MAX_DEPTH {
                return Err(WakeError::Cycle { at: visit });
            }
            frames.push(first);
            visit = first;
            continue 'visit;
        }
        while let Some(&child) = frames.last() {
            let (_, r) = table.at_slot_of(child).ok_or(WakeError::Dangling { handle: child })?;
            let next = r.field(ObjectCore::NEXT_SIBLING).raw();
            if next != NONE {
                *frames.last_mut().expect("an open frame") = next;
                visit = next;
                continue 'visit;
            }
            frames.pop();
        }
        return Ok(());
    }
}

#[cfg(test)]
mod tests;
