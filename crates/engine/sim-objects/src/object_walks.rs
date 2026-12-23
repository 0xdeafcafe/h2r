//! The three object walks `b6f10` (pre-physics), `b7060` (post-physics)
//! and `b7150` (finalize), and the type update dispatch `108c60`, as typed
//! Rust over [`WalkHost`] and [`TypeHost`] (docs/engine/sim-objects/object-update.md, "Typed guest callouts").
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
//! once per uninterrupted scan, never cached across a callout.
//!
//! Each walk returns the `eax` retail leaves (the last scan's value, or
//! the last callee's) so the differential against the lifted body can
//! compare it; no caller reads it.
//!
//! | Callee | Registers in | Stack |
//! |---|---|---|
//! | `bc470` | `ebx`, `esi`, `edi` from the current visit | handle |
//! | `109580` | `ebx` mover list | handle |
//! | `bc820` | | handle |
//! | `109660` | `eax` handle, `ecx` list index | |
//! | `fd910` | | |
//! | `b83b0`, `b8460` | | handle, 1 |
//! | `bf380` | restored `ebx` | |
//! | the type slot `+40` | | object |

use std::future::Future;

use guest_layout::datum::layout;
use guest_layout::memory::{GuestMemory, MemFault};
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

/// The three pre-update call sites carry different parts of the current
/// traversal. Preserve the addresses from the scan across guest callouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreVisit {
    Mover { list: u32, header: u32 },
    Live { objects: u32, slot: u32 },
    New { slot: u32, header: u32 },
}

/// Both dispatchers release the borrow before the next callback.
pub trait WalkRead {
    /// Lends memory for one synchronous visit. The borrow ends before a callback.
    fn read<T>(&self, visit: impl FnOnce(&dyn GuestMemory) -> T) -> T;
}

/// The type update only reads the descriptor chain and calls its slots.
pub trait TypeHost: WalkRead {
    /// A type slot's function, called `(object)`; its `eax`.
    fn type_slot(&mut self, target: u32, object: u32) -> impl Future<Output = u32> + Send;
}

/// The storage and callback boundary for the walk.
pub trait WalkHost: WalkRead {
    /// The comparison path releases the memory borrow after every live slot.
    fn batch_reads(&self) -> bool {
        true
    }

    fn set_u8(&mut self, at: u32, v: u8);
    /// `bc470(handle)`.
    fn pre_object(&mut self, handle: u32, visit: PreVisit) -> impl Future<Output = ()> + Send;
    /// `109580(handle)`.
    fn early_mover(&mut self, handle: u32, list: u32) -> impl Future<Output = ()> + Send;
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
}

fn read<T>(h: &impl WalkRead, visit: impl FnOnce(&dyn GuestMemory) -> Result<T, MemFault>) -> T {
    h.read(visit).unwrap_or_else(|e| panic!("object walks: read at {:#x}: {e:?}", e.addr))
}

struct Slot {
    index: u32,
    header: u32,
}

impl Slot {
    fn handle(&self, m: &dyn GuestMemory) -> Result<u32, MemFault> {
        Ok((u32::from(m.u16(self.header)?) << 16) | self.index)
    }

    fn flags(&self, m: &dyn GuestMemory) -> Result<u8, MemFault> {
        m.u8(self.header + HEADER_FLAGS)
    }
}

/// Header lookup by handle uses the retail 12-byte stride.
fn header_of(m: &dyn GuestMemory, objects: u32, handle: u32) -> Result<u32, MemFault> {
    Ok(m.u32(objects.wrapping_add(layout::DATA))?.wrapping_add((handle & 0xffff).wrapping_mul(HEADER_BYTES)))
}

/// Scan through skipped slots with one borrow. The array can change at
/// every callback, including within a bitmap word. Stop before a callback
/// and start a fresh scan on return. Err is the EAX of the exhausted scan.
fn visit_next<T>(
    h: &impl WalkHost,
    objects: u32,
    last: u32,
    mut visit: impl FnMut(&dyn GuestMemory, Slot) -> Result<Option<T>, MemFault>,
) -> Result<(u32, T), u32> {
    let mut from = last.wrapping_add(1);
    if (from as i32) < 0 {
        return Err(from);
    }
    let batch = h.batch_reads();
    loop {
        let found = read(h, |m| {
            let high = m.u32(objects.wrapping_add(layout::HIGH_WATER))?;
            if from as i32 >= high as i32 {
                return Ok(Err(from));
            }
            let bitmap = m.u32(objects.wrapping_add(layout::BITMAP))?;
            let mut shape = None;
            while let Some(index) = walk::next_live(from..high, |at| m.u32(bitmap.wrapping_add(4 * (at >> 5))))? {
                let (stride, data) = match shape {
                    Some(pair) => pair,
                    None => {
                        let pair = (m.u32(objects.wrapping_add(layout::ELEMENT_SIZE))?, m.u32(objects.wrapping_add(layout::DATA))?);
                        shape = Some(pair);
                        pair
                    }
                };
                let header = data.wrapping_add(stride.wrapping_mul(index));
                if let Some(value) = visit(m, Slot { index, header })? {
                    return Ok(Ok(Some((index, value))));
                }
                from = index + 1;
                if !batch {
                    return Ok(Ok(None));
                }
            }
            Ok(Err(high))
        })?;
        if let Some(visit) = found {
            return Ok(visit);
        }
    }
}

fn phase(h: &mut impl WalkHost, on: bool) {
    let state = read(h, |m| m.u32(PHASE_STATE));
    h.set_u8(state.wrapping_add(3), u8::from(on));
}

/// `b6f10`: the early-mover list, then the live headers in slot order.
pub async fn pre_physics<H: WalkHost>(h: &mut H) -> u32 {
    let (owner, state, count) = read(h, |m| {
        let owner = m.u32(LIST_OWNER)?;
        Ok((owner, m.u32(PHASE_STATE)?, m.i32(owner.wrapping_add(LIST_COUNT))?))
    });
    h.set_u8(state.wrapping_add(3), 1);
    for i in 0..count.max(0) as u32 {
        let (handle, header, flags) = read(h, |m| {
            let handle = m.u32(owner.wrapping_add(LIST).wrapping_add(4 * i))?;
            let header = header_of(m, m.u32(OBJECTS)?, handle)?;
            Ok((handle, header, m.u8(header + HEADER_FLAGS)?))
        });
        if flags & header::ACTIVE == 0 || flags & header::AWAKE == 0 || flags & header::NEW != 0 {
            continue;
        }
        let list = owner.wrapping_add(LIST);
        h.pre_object(handle, PreVisit::Mover { list, header }).await;
        let flags = read(h, |m| m.u8(header + HEADER_FLAGS));
        if flags & header::POST != 0 && flags & header::NEW == 0 {
            h.early_mover(handle, list).await;
        }
    }
    let objects = read(h, |m| m.u32(OBJECTS));
    let mut last = u32::MAX;
    let eax = loop {
        let object = visit_next(h, objects, last, |m, slot| {
            let handle = slot.handle(m)?;
            let flags = slot.flags(m)?;
            if flags & header::ACTIVE == 0 || flags & header::AWAKE == 0 || flags & header::NEW != 0 {
                return Ok(None);
            }
            let body = m.u32(header_of(m, objects, handle)? + HEADER_BODY)?;
            Ok((m.u8(body + PHYSICS_FLAGS)? & SKIP_BIT == 0).then_some(handle))
        });
        let (slot, handle) = match object {
            Ok(visit) => visit,
            Err(eax) => break eax,
        };
        last = slot;
        h.pre_object(handle, PreVisit::Live { objects, slot }).await;
    };
    phase(h, false);
    eax
}

/// `b7060`: the early-mover list's post updates, then the live headers
/// due a post update.
pub async fn post_physics<H: WalkHost>(h: &mut H) -> u32 {
    let (owner, count) = read(h, |m| {
        let owner = m.u32(LIST_OWNER)?;
        Ok((owner, m.i32(owner.wrapping_add(LIST_COUNT))?))
    });
    phase(h, true);
    for i in 0..count.max(0) as u32 {
        let (handle, flags) = read(h, |m| {
            let handle = m.u32(owner.wrapping_add(LIST).wrapping_add(4 * i))?;
            let header = header_of(m, m.u32(OBJECTS)?, handle)?;
            Ok((handle, m.u8(header + HEADER_FLAGS)?))
        });
        if flags & header::POST == 0 || flags & header::NEW != 0 {
            continue;
        }
        h.post_object(handle).await;
        h.post_visit(handle, i).await;
    }
    let objects = read(h, |m| m.u32(OBJECTS));
    let mut last = u32::MAX;
    while let Ok((slot, handle)) = visit_next(h, objects, last, |m, slot| {
        let handle = slot.handle(m)?;
        let flags = slot.flags(m)?;
        if flags & header::POST == 0 || flags & header::NEW != 0 {
            return Ok(None);
        }
        let body = m.u32(slot.header + HEADER_BODY)?;
        Ok((m.u8(body + PHYSICS_FLAGS)? & SKIP_BIT == 0).then_some(handle))
    }) {
        last = slot;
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
    let (state, objects) = read(h, |m| Ok((m.u32(PHASE_STATE)?, m.u32(OBJECTS)?)));
    h.set_u8(state.wrapping_add(3), 1);
    let mut last = u32::MAX;
    while let Ok((slot, (header, flags, handle))) = visit_next(h, objects, last, |m, slot| {
        let flags = slot.flags(m)?;
        let handle = slot.handle(m)?;
        Ok((flags & (header::DEFER | header::NEW) != 0).then_some((slot.header, flags, handle)))
    }) {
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
        h.pre_object(handle, PreVisit::New { slot, header }).await;
        if read(h, |m| m.u8(header + HEADER_FLAGS)) & header::POST != 0 {
            h.post_object(handle).await;
        }
    }
    h.deferred_fire().await;
    let objects = read(h, |m| m.u32(OBJECTS));
    let mut last = u32::MAX;
    while let Ok((slot, (header, handle))) = visit_next(h, objects, last, |m, slot| {
        let handle = slot.handle(m)?;
        Ok((slot.flags(m)? & header::DELETE != 0).then_some((slot.header, handle)))
    }) {
        last = slot;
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
pub async fn type_update<H: TypeHost>(h: &mut H, object: u32) -> u32 {
    let descriptor = read(h, |m| {
        let objects = m.u32(OBJECTS)?;
        let body = m.u32(header_of(m, objects, object)? + HEADER_BODY)?;
        let kind = i32::from(m.u8(body + TYPE_BYTE)? as i8);
        m.u32(DESCRIPTORS.wrapping_add((kind as u32).wrapping_mul(4)))
    });
    let mut result = 0u8;
    let mut level = 0i16;
    let end = loop {
        let at = descriptor.wrapping_add(ANCESTRY).wrapping_add((i32::from(level) as u32).wrapping_mul(4));
        let slot = read(h, |m| {
            let entry = m.u32(at)?;
            if entry == 0 {
                return Ok(None);
            }
            Ok(Some(m.u32(entry.wrapping_add(TYPE_SLOT))?))
        });
        let Some(slot) = slot else { break at };
        if slot != 0 {
            result |= h.type_slot(slot, object).await as u8;
        }
        level = level.wrapping_add(1);
    };
    (end & !0xff) | u32::from(result)
}

#[cfg(test)]
mod tests;
