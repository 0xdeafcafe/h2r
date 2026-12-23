//! The projectile step's replica settle `b9b90` and component sync `1c4b00`
//! as typed kernels (docs/engine/sim-bridge/lifted-to-rust-map.md, "Projectile tree").
//! Both are read at their addresses with `h2 disasm`. They reach guest code
//! only through [`ReplicaHost`] and [`SyncHost`]: the effect-attachment
//! element helpers `1d1c60`, `1d1c10`, `1d0c00`, `1d0dd0` and `1d0e50`, the
//! changed mark `b7360` and the update-flag setter `b58c0`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `b9b90` | `dl` keep byte; stack: object | none; `ret 4` |
//! | `1c4b00` | `eax` object, `ebx` vector; stack: position vector, release byte | none; `ret 8` |
//!
//! An attachment element lies at `[[0x51e9b8] + 0x44] + index * 0xa0`; its
//! dword `+4` has flags (bit 5: live), the signed byte `+18` names a part,
//! `+70` is the array of parts (`0x60` bytes each, the part pointer at
//! `+40`), `+74` their count.

use std::future::Future;

use guest_layout::{Datum, DatumArray, ObjectHeader};

use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::object_core::{ObjectCore, PhysicsBodyEntry, PhysicsComponent};

/// The element pool's owner pointer; its `+44` is the data.
pub const POOL: u32 = guest_layout::points::PHYSICS_COMPONENTS.base;
/// Bytes an element takes.
pub const ELEMENT_SIZE: u32 = PhysicsComponent::SIZE;
/// Bytes a part entry takes; the part pointer lies at `+40`.
pub const PART_SIZE: u32 = PhysicsBodyEntry::SIZE;
/// The flag `b58c0` sets on a replica's update word.
pub const UPDATE_FLAG: u32 = 0x400;
/// The part kind the sync skips (the part's virtual `+18` answers it).
pub const SKIPPED_KIND: u32 = 6;

/// The body's fields these read, as offsets.
pub mod body {
    use crate::object_core::ObjectCore;

    pub const ELEMENT: u32 = ObjectCore::PHYSICS.offset;
    pub const FLAGS: u32 = ObjectCore::PHYSICS_FLAGS.offset;
    pub const CHANGED: u32 = ObjectCore::PHYSICS_FLAGS_2.offset;
    pub const REPLICA: u32 = ObjectCore::ENTITY.offset;
}

guest_layout::layout! {
    /// A part: only the words the sync reads.
    pub struct Part: 0x44 {
        /// What the sync asks the virtual `+18` of.
        TARGET target @ 0x3c: u32,
        /// Nonzero when the part is left out of the sync.
        LEFT_OUT left_out @ 0x40: u8,
    }
}

/// The object types whose body has an element: bits of `1 << type`.
const WITH_ELEMENT: u32 = 0x1883;
/// The types whose replica word is flagged: the low byte of `1 << type`.
const WITH_REPLICA: u32 = 0x3c;

/// What `b9b90` calls.
pub trait ReplicaHost: GuestMem {
    /// `1d1c60 (esi: element)`.
    fn release(&mut self, element: u32) -> impl Future<Output = ()> + Send;
    /// `b7360 (eax: object)`: the object and its parents marked changed.
    fn mark_changed(&mut self, object: Datum) -> impl Future<Output = ()> + Send;
    /// `b58c0 (stack: replica, flag)`.
    fn set_update_flag(&mut self, replica: u32, flag: u32) -> impl Future<Output = ()> + Send;
}

/// `b9b90 (dl: keep; stack: object)`; `ret 4`. A body of a type with an
/// element, with bit 6 of its flags byte `+c0` and an element handle,
/// releases the element when `keep` is 0 (clearing its changed bit `+c1` and
/// marking the object changed); any other body clears the changed bit and
/// marks the object on 0, and sets the bit on `keep`. Bodies of types 2 to 5
/// then flag their replica word.
pub async fn replica_physics<H: ReplicaHost>(h: &mut H, object: Datum, keep: u8) {
    let kind = h.field(h.header(object), ObjectHeader::KIND);
    let body = h.body(object);
    let bit = 1u32 << (kind & 31);
    let flags = h.field(body, ObjectCore::PHYSICS_FLAGS);
    let element = h.field(body, ObjectCore::PHYSICS);
    let at = ObjectCore::PHYSICS_FLAGS_2.at(body);
    if bit & WITH_ELEMENT != 0 && (flags >> 6) & 1 != 0 && element != u32::MAX {
        if keep == 0 {
            let pool = h.field(h.read_u32(POOL), DatumArray::DATA);
            h.release(PhysicsComponent::address(pool, element)).await;
            let v = h.read_u8(at);
            h.write_u8(at, v & 0xfe);
            h.mark_changed(object).await;
        }
    } else if keep == 0 {
        let v = h.read_u8(at);
        h.write_u8(at, v & 0xfe);
        h.mark_changed(object).await;
    } else {
        let v = h.read_u8(at);
        h.write_u8(at, v | 1);
    }
    if bit & WITH_REPLICA != 0 {
        let replica = h.field(h.body(object), ObjectCore::ENTITY);
        if replica != u32::MAX {
            h.set_update_flag(replica, UPDATE_FLAG).await;
        }
    }
}

/// What `1c4b00` calls.
pub trait SyncHost: GuestMem {
    /// `1d1c10 (esi: element) -> al`: whether a part wants syncing.
    fn wants_sync(&mut self, element: u32) -> impl Future<Output = bool> + Send;
    /// `1d0c00 (eax: index, ecx: element) -> al`: whether the part at
    /// `index` is of the skipped kind (a virtual call on it).
    fn part_skipped(&mut self, index: u32, element: u32) -> impl Future<Output = bool> + Send;
    /// A part's virtual `+18`, called on the part (`ecx`).
    fn part_kind(&mut self, part: u32) -> impl Future<Output = u32> + Send;
    /// `1d0dd0 (eax: vector, ecx: index; stack: element)`.
    fn sync_vector(&mut self, vector: u32, index: u32, element: u32) -> impl Future<Output = ()> + Send;
    /// `1d0e50 (eax: index, ecx: vector; stack: element)`.
    fn sync_position(&mut self, index: u32, vector: u32, element: u32) -> impl Future<Output = ()> + Send;
    /// `1d1c60 (esi: element)`.
    fn release_element(&mut self, element: u32) -> impl Future<Output = ()> + Send;
}

/// The part pointer of entry `index` of an element.
fn part_of<H: GuestMem + ?Sized>(h: &H, element: u32, index: u32) -> u32 {
    h.field(h.field(element, PhysicsComponent::BODIES).wrapping_add(index.wrapping_mul(PART_SIZE)), PhysicsBodyEntry::BODY)
}

/// `1c4b00 (eax: object, ebx: vector; stack: position, release)`; `ret 8`.
/// No element handle: nothing. Unless `release` is set, nothing unless a
/// part wants syncing. A type-1 object syncs the one part its element's
/// signed byte `+18` names (in range, its own byte `+40` clear, and not the
/// skipped kind by `1d0c00`); any other syncs every part whose byte `+40` is
/// clear and whose virtual `+18` is not the skipped kind. A synced part gets
/// `vector` and `position` when they are set. With `release` set and the
/// element's flags bit 5, the element is released.
pub async fn component_sync<H: SyncHost>(h: &mut H, object: Datum, vector: u32, position: u32, release: u8) {
    let handle = h.field(h.body(object), ObjectCore::PHYSICS);
    if handle == u32::MAX {
        return;
    }
    let pool = h.field(h.read_u32(POOL), DatumArray::DATA);
    let element = PhysicsComponent::address(pool, handle);
    if release == 0 && !h.wants_sync(element).await {
        return;
    }
    let kind = h.field(h.header(object), ObjectHeader::KIND);
    if (1u32 << (kind & 31)) & 2 != 0 {
        let named = h.field(element, PhysicsComponent::NAMED_BODY);
        let count = h.field(element, PhysicsComponent::COUNT);
        if named >= 0 && i32::from(named) < count {
            let index = named as u32;
            let part = part_of(h, element, index);
            if h.field(part, Part::LEFT_OUT) == 0 && !h.part_skipped(index, element).await {
                if vector != 0 {
                    h.sync_vector(vector, index, element).await;
                }
                if position != 0 {
                    h.sync_position(index, position, element).await;
                }
            }
        }
    } else {
        let mut index = 0u32;
        while (index as i32) < h.field(element, PhysicsComponent::COUNT) {
            let part = part_of(h, element, index);
            if h.field(part, Part::LEFT_OUT) == 0 {
                let target = h.field(part, Part::TARGET);
                if h.part_kind(target).await != SKIPPED_KIND {
                    if vector != 0 {
                        h.sync_vector(vector, index, element).await;
                    }
                    if position != 0 {
                        h.sync_position(index, position, element).await;
                    }
                }
            }
            index += 1;
        }
    }
    if release != 0 && (h.field(element, PhysicsComponent::FLAGS) >> 5) & 1 != 0 {
        h.release_element(element).await;
    }
}

#[cfg(test)]
mod tests;
