//! The three object walks `b6f10` (pre-physics), `b7060` (post-physics)
//! and `b7150` (finalize), and the type update dispatch `108c60`, as typed
//! Rust over [`WalkHost`] (docs/rewrites/sim-objects/object-update.md, "Typed guest callouts").
//!
//! Each reads the objects array (the global `4e0300`: element size `+24`,
//! high-water mark `+38`, data `+44`, occupancy bitmap `+48`) and the
//! early-mover list of the list owner (`5107f0`: handles at `+1d00`, count
//! at `+1d80`) through the host, in retail's order, and makes each callee
//! one awaited call: the per-object updates `bc470` and `bc820`, the
//! early-mover wake `109580`, the post list visit `109660`, the deferred
//! fire `fd910`, the delete `b83b0` and its tree pass `b8460`, and the
//! collector `bf380`. Callbacks add, delete and relink objects during any
//! pass, so the high-water mark, the bitmap and the data pointer are read
//! where retail reads them (once per scan or per visited slot), never
//! cached across a callout.
//!
//! Each walk returns the `eax` retail leaves (the last scan's value, or
//! the last callee's) so the differential against the lifted body can
//! compare it; no caller reads it.
//!
//! | Callee | Registers in | Stack |
//! |---|---|---|
//! | `bc470` | | handle |
//! | `109580` | | handle |
//! | `bc820` | | handle |
//! | `109660` | `eax` handle, `ecx` list index | |
//! | `fd910` | | |
//! | `b83b0`, `b8460` | | handle, 1 |
//! | `bf380` | | |
//! | the type slot `+40` | | object |

use std::future::Future;

use guest_layout::datum::layout;
use guest_layout::object::header;

use crate::walk;

/// The list owner, the phase state and the objects global.
pub const LIST_OWNER: u32 = 0x0051_07f0;
pub const PHASE_STATE: u32 = 0x004d_e2f4;
pub const OBJECTS: u32 = 0x004e_0300;
/// The type descriptor table, indexed by the body's type byte (`+aa`).
pub const DESCRIPTORS: u32 = 0x0046_8630;
const LIST: u32 = 0x1d00;
const LIST_COUNT: u32 = 0x1d80;
const HEADER_FLAGS: u32 = 2;
const HEADER_BODY: u32 = 8;
const HEADER_BYTES: u32 = 12;
/// Body `+c0` bit 3: the object's pre and post updates are skipped in the
/// occupancy walks.
const PHYSICS_FLAGS: u32 = 0xc0;
const SKIP_BIT: u8 = 1 << 3;
/// The descriptor's ancestry list (`+84`, one pointer per level, null
/// ends it) and the level's slot.
const ANCESTRY: u32 = 0x84;
const TYPE_SLOT: u32 = 0x40;
/// The byte of a body that names its type.
const TYPE_BYTE: u32 = 0xaa;

/// The host: reads and writes of guest memory at named words, and the
/// callees.
pub trait WalkHost {
    fn u8(&self, at: u32) -> u8;
    fn u16(&self, at: u32) -> u16;
    fn u32(&self, at: u32) -> u32;
    fn set_u8(&mut self, at: u32, v: u8);
    /// `bc470(handle)`.
    fn pre_object(&mut self, handle: u32) -> impl Future<Output = ()> + Send;
    /// `109580(handle)`.
    fn early_mover(&mut self, handle: u32) -> impl Future<Output = ()> + Send;
    /// `bc820(handle)`.
    fn post_object(&mut self, handle: u32) -> impl Future<Output = ()> + Send;
    /// `109660(eax: handle, ecx: index)`.
    fn post_visit(&mut self, handle: u32, index: u32) -> impl Future<Output = ()> + Send;
    /// `fd910()`; its `eax`.
    fn deferred_fire(&mut self) -> impl Future<Output = u32> + Send;
    /// `b83b0(handle, 1)`.
    fn delete_tree(&mut self, handle: u32) -> impl Future<Output = ()> + Send;
    /// `b8460(handle, 1)`.
    fn delete_finish(&mut self, handle: u32) -> impl Future<Output = ()> + Send;
    /// `bf380()`; its `eax`.
    fn collect(&mut self) -> impl Future<Output = u32> + Send;
    /// The object finalize's delete pass is about to delete (the tick's
    /// event buffer), with the header's address.
    fn deleted(&mut self, handle: u32, header: u32);
    /// A type slot's function, called `(object)`; its `eax`.
    fn type_slot(&mut self, target: u32, object: u32) -> impl Future<Output = u32> + Send;
}

/// The handle of the slot `slot` whose header is at `header`: the header's
/// salt over the slot.
fn handle_at<H: WalkHost>(h: &H, header: u32, slot: u32) -> u32 {
    (u32::from(h.u16(header)) << 16) | slot
}

/// The header address of `handle` in the objects array at `objects`, with
/// retail's 12-byte stride (`lea eax,[eax+eax*2]`, `*4`).
fn header_of<H: WalkHost>(h: &H, objects: u32, handle: u32) -> u32 {
    h.u32(objects.wrapping_add(layout::DATA)).wrapping_add((handle & 0xffff).wrapping_mul(HEADER_BYTES))
}

/// The next live slot after `last` in the objects array at `objects`:
/// `Ok(slot)`, or `Err(eax)` with the value retail's scan leaves in `eax`
/// when there is none. The high-water mark and the bitmap are read once.
fn next_slot<H: WalkHost>(h: &H, objects: u32, last: u32) -> Result<u32, u32> {
    let from = last.wrapping_add(1);
    if (from as i32) < 0 {
        return Err(from);
    }
    let high = h.u32(objects.wrapping_add(layout::HIGH_WATER));
    if from as i32 >= high as i32 {
        return Err(from);
    }
    let bitmap = h.u32(objects.wrapping_add(layout::BITMAP));
    let slot = walk::next_live(from..high, |at| Ok::<_, ()>(h.u32(bitmap.wrapping_add(4 * (at >> 5)))))
        .expect("the host's reads do not fail");
    slot.ok_or(high)
}

fn phase<H: WalkHost>(h: &mut H, on: bool) {
    let state = h.u32(PHASE_STATE);
    h.set_u8(state.wrapping_add(3), u8::from(on));
}

/// `b6f10`: the early-mover list, then the live headers in slot order.
pub async fn pre_physics<H: WalkHost>(h: &mut H) -> u32 {
    let owner = h.u32(LIST_OWNER);
    let state = h.u32(PHASE_STATE);
    let count = h.u32(owner.wrapping_add(LIST_COUNT)) as i32;
    h.set_u8(state.wrapping_add(3), 1);
    for i in 0..count.max(0) as u32 {
        let handle = h.u32(owner.wrapping_add(LIST).wrapping_add(4 * i));
        let objects = h.u32(OBJECTS);
        let header = header_of(h, objects, handle);
        let flags = h.u8(header + HEADER_FLAGS);
        if flags & header::ACTIVE == 0 || flags & header::AWAKE == 0 || flags & header::NEW != 0 {
            continue;
        }
        h.pre_object(handle).await;
        let flags = h.u8(header + HEADER_FLAGS);
        if flags & header::POST != 0 && flags & header::NEW == 0 {
            h.early_mover(handle).await;
        }
    }
    let objects = h.u32(OBJECTS);
    let mut last = u32::MAX;
    let eax = loop {
        let slot = match next_slot(h, objects, last) {
            Ok(slot) => slot,
            Err(eax) => break eax,
        };
        let stride = h.u32(objects.wrapping_add(layout::ELEMENT_SIZE));
        let header = h.u32(objects.wrapping_add(layout::DATA)).wrapping_add(stride.wrapping_mul(slot));
        let handle = handle_at(h, header, slot);
        let flags = h.u8(header + HEADER_FLAGS);
        last = slot;
        if flags & header::ACTIVE == 0 || flags & header::AWAKE == 0 || flags & header::NEW != 0 {
            continue;
        }
        let body = h.u32(header_of(h, objects, handle) + HEADER_BODY);
        if h.u8(body + PHYSICS_FLAGS) & SKIP_BIT != 0 {
            continue;
        }
        h.pre_object(handle).await;
    };
    phase(h, false);
    eax
}

/// `b7060`: the early-mover list's post updates, then the live headers
/// due a post update.
pub async fn post_physics<H: WalkHost>(h: &mut H) -> u32 {
    let owner = h.u32(LIST_OWNER);
    let count = h.u32(owner.wrapping_add(LIST_COUNT)) as i32;
    phase(h, true);
    for i in 0..count.max(0) as u32 {
        let handle = h.u32(owner.wrapping_add(LIST).wrapping_add(4 * i));
        let objects = h.u32(OBJECTS);
        let flags = h.u8(header_of(h, objects, handle) + HEADER_FLAGS);
        if flags & header::POST == 0 || flags & header::NEW != 0 {
            continue;
        }
        h.post_object(handle).await;
        h.post_visit(handle, i).await;
    }
    let objects = h.u32(OBJECTS);
    let mut last = u32::MAX;
    loop {
        let slot = match next_slot(h, objects, last) {
            Ok(slot) => slot,
            Err(_) => break,
        };
        let stride = h.u32(objects.wrapping_add(layout::ELEMENT_SIZE));
        let header = h.u32(objects.wrapping_add(layout::DATA)).wrapping_add(stride.wrapping_mul(slot));
        let handle = handle_at(h, header, slot);
        let flags = h.u8(header + HEADER_FLAGS);
        last = slot;
        if flags & header::POST == 0 || flags & header::NEW != 0 {
            continue;
        }
        let body = h.u32(header + HEADER_BODY);
        if h.u8(body + PHYSICS_FLAGS) & SKIP_BIT != 0 {
            continue;
        }
        h.post_object(handle).await;
    }
    let eax = h.deferred_fire().await;
    phase(h, false);
    eax
}

/// `b7150`: pass A clears `DEFER` on every live header and runs the new
/// objects' two updates; the deferred fire; pass B deletes the flagged
/// objects; the collector.
pub async fn finalize<H: WalkHost>(h: &mut H) -> u32 {
    let state = h.u32(PHASE_STATE);
    let objects = h.u32(OBJECTS);
    h.set_u8(state.wrapping_add(3), 1);
    let mut last = u32::MAX;
    while let Ok(slot) = next_slot(h, objects, last) {
        let stride = h.u32(objects.wrapping_add(layout::ELEMENT_SIZE));
        let header = h.u32(objects.wrapping_add(layout::DATA)).wrapping_add(stride.wrapping_mul(slot));
        let flags = h.u8(header + HEADER_FLAGS);
        let handle = handle_at(h, header, slot);
        let cleared = flags & !header::DEFER;
        last = slot;
        // The flag byte is ordinary pool memory. Preserve write-watch
        // coverage for actual changes without dirtying idle header pages.
        if cleared != flags {
            h.set_u8(header + HEADER_FLAGS, cleared);
        }
        let flags = cleared;
        let due = header::NEW | header::ACTIVE | header::AWAKE;
        if flags & due != due || flags & header::DELETE != 0 {
            continue;
        }
        h.set_u8(header + HEADER_FLAGS, flags & !header::NEW);
        h.pre_object(handle).await;
        if h.u8(header + HEADER_FLAGS) & header::POST != 0 {
            h.post_object(handle).await;
        }
    }
    h.deferred_fire().await;
    let objects = h.u32(OBJECTS);
    let mut last = u32::MAX;
    while let Ok(slot) = next_slot(h, objects, last) {
        let stride = h.u32(objects.wrapping_add(layout::ELEMENT_SIZE));
        let header = h.u32(objects.wrapping_add(layout::DATA)).wrapping_add(stride.wrapping_mul(slot));
        let handle = handle_at(h, header, slot);
        last = slot;
        if h.u8(header + HEADER_FLAGS) & header::DELETE == 0 {
            continue;
        }
        h.deleted(handle, header);
        h.delete_tree(handle).await;
        h.delete_finish(handle).await;
    }
    phase(h, false);
    h.collect().await
}

/// `108c60 (object: stack 0) -> al`: slot `+40` of every level of the
/// object's type descriptor's ancestry, called `(object)`; `al` the OR of
/// the results. The `eax` retail leaves is the address of the list's
/// terminating entry with `al` that OR.
pub async fn type_update<H: WalkHost>(h: &mut H, object: u32) -> u32 {
    let objects = h.u32(OBJECTS);
    let body = h.u32(header_of(h, objects, object) + HEADER_BODY);
    let kind = i32::from(h.u8(body + TYPE_BYTE) as i8);
    let descriptor = h.u32(DESCRIPTORS.wrapping_add((kind as u32).wrapping_mul(4)));
    let mut result = 0u8;
    let mut level = 0i16;
    let end = loop {
        let at = descriptor.wrapping_add(ANCESTRY).wrapping_add((i32::from(level) as u32).wrapping_mul(4));
        let entry = h.u32(at);
        if entry == 0 {
            break at;
        }
        let slot = h.u32(entry.wrapping_add(TYPE_SLOT));
        if slot != 0 {
            result |= h.type_slot(slot, object).await as u8;
        }
        level = level.wrapping_add(1);
    };
    (end & !0xff) | u32::from(result)
}

#[cfg(test)]
mod tests;
