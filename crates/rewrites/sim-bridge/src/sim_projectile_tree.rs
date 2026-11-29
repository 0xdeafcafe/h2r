//! The rest of the projectile step's callees as typed entries
//! (docs/engine/lifted-to-rust-map.md, "Projectile tree"), over
//! `sim_objects::projectile_sync`: the replica settle `b9b90` and the
//! component sync `1c4b00` and, over `sim_objects::projectile_collide`, the collision test `fc030`. Each is also what the lifted callers reach
//! through the hook.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `b9b90` | `dl` keep byte; stack: object | none |
//! | `1c4b00` | `eax` object, `ebx` vector; stack: position vector, release byte | none |
//! | `fc030` | `ecx` object, `edi` position; stack: record | `al` hit |
//!
//! The guest callees they run are the element helpers `1d1c60`, `1d1c10`,
//! `1d0c00`, `1d0dd0`, `1d0e50`, a part's virtual `+18`, the changed mark
//! `b7360` and the update-flag setter `b58c0`.

use guest_layout::Datum;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::projectile_collide as collision;
use sim_objects::projectile_sync as sync;

use crate::sim_damage_appliers::callees::Rt;

/// The label of the entries.
pub const LABEL: &str = "projectile tree: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 3] =
    [&points::CREATURE_PROBE_REPLICA_PHYSICS, &points::PROJECTILE_COMPONENT_SYNC, &points::PROJECTILE_COLLIDE];

pub(crate) const ELEMENT_RELEASE: u32 = 0x001d_1c60;
pub(crate) const ELEMENT_WANTS: u32 = 0x001d_1c10;
pub(crate) const PART_SKIPPED: u32 = 0x001d_0c00;
pub(crate) const SYNC_VECTOR: u32 = 0x001d_0dd0;
pub(crate) const SYNC_POSITION: u32 = 0x001d_0e50;
pub(crate) const MARK_CHANGED: u32 = 0x000b_7360;
pub(crate) const UPDATE_FLAG: u32 = 0x000b_58c0;
pub(crate) const SWEEP: u32 = 0x0016_97c0;
pub(crate) const NORMALIZE: u32 = 0x0003_0bf0;

/// The guest callees of the entries here.
pub(crate) const CALLS: &[u32] = &[ELEMENT_RELEASE, ELEMENT_WANTS, PART_SKIPPED, SYNC_VECTOR, SYNC_POSITION, MARK_CHANGED, UPDATE_FLAG, SWEEP, NORMALIZE];

impl sync::ReplicaHost for Rt {
    async fn release(&mut self, element: u32) {
        self.go("element release 1d1c60", GuestCall::new(ELEMENT_RELEASE).esi(element)).await;
    }

    async fn mark_changed(&mut self, object: Datum) {
        self.go("mark changed b7360", GuestCall::new(MARK_CHANGED).eax(object.raw())).await;
    }

    async fn set_update_flag(&mut self, replica: u32, flag: u32) {
        self.go("update flag b58c0", GuestCall::new(UPDATE_FLAG).args([replica, flag])).await;
    }
}

impl sync::SyncHost for Rt {
    async fn wants_sync(&mut self, element: u32) -> bool {
        self.go("element wants sync 1d1c10", GuestCall::new(ELEMENT_WANTS).esi(element)).await.eax & 0xff != 0
    }

    async fn part_skipped(&mut self, index: u32, element: u32) -> bool {
        self.go("part skipped 1d0c00", GuestCall::new(PART_SKIPPED).eax(index).ecx(element)).await.eax & 0xff != 0
    }

    async fn part_kind(&mut self, part: u32) -> u32 {
        let table = self.read_u32(part);
        let target = self.read_u32(table.wrapping_add(0x18));
        self.go("part kind (virtual 18)", GuestCall::new(target).ecx(part)).await.eax
    }

    async fn sync_vector(&mut self, vector: u32, index: u32, element: u32) {
        self.go("sync vector 1d0dd0", GuestCall::new(SYNC_VECTOR).eax(vector).ecx(index).args([element])).await;
    }

    async fn sync_position(&mut self, index: u32, vector: u32, element: u32) {
        self.go("sync position 1d0e50", GuestCall::new(SYNC_POSITION).eax(index).ecx(vector).args([element])).await;
    }

    async fn release_element(&mut self, element: u32) {
        self.go("element release 1d1c60", GuestCall::new(ELEMENT_RELEASE).esi(element)).await;
    }
}

impl collision::CollideHost for Rt {
    async fn sweep(&mut self, args: [u32; 6]) -> bool {
        self.go("collision sweep 1697c0", GuestCall::new(SWEEP).args(args)).await.eax & 0xff != 0
    }

    async fn normalize(&mut self, vector: u32) -> f32 {
        f32::from_bits(self.go("normalise 30bf0", GuestCall::new(NORMALIZE).eax(vector)).await.xmm0 as u32)
    }
}

use sim_objects::damage::guest::GuestMem;

/// `b9b90 (dl: keep; stack: object)`; `ret 4`. `eax` is whatever the last
/// callee left, which no caller reads.
pub async fn replica_physics(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    sync::replica_physics(&mut rt, Datum(object), e.edx as u8).await;
    Ok(Ret::new(e.eax, 4))
}

/// `1c4b00 (eax: object, ebx: vector; stack: position, release byte)`;
/// `ret 8`.
pub async fn component_sync(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (position, release) = (cx.arg(0)?, cx.arg(1)? as u8);
    let mut rt = Rt::new(&cx, e.esp);
    sync::component_sync(&mut rt, Datum(e.eax), e.ebx, position, release).await;
    Ok(Ret::new(e.eax, 8))
}

/// `fc030 (ecx: object, edi: to; stack: record) -> al`; `ret 4`.
pub async fn collide(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let record = cx.arg(0)?;
    let f = e.esp.wrapping_sub(collision::FRAME_BYTES);
    let mut rt = Rt::new(&cx, f);
    let hit = collision::collide(&mut rt, f, Datum(e.ecx), e.edi, record).await;
    Ok(Ret::new(u32::from(hit), 4))
}

macro_rules! boxed {
    ($f:path) => {
        |cx: Cx| -> EntryFuture { Box::pin($f(cx)) }
    };
}

pub(crate) fn install(b: &mut Builder) {
    b.calls_guest_slice(CALLS);
    b.raw().implement_async(&points::CREATURE_PROBE_REPLICA_PHYSICS, LABEL, boxed!(replica_physics)).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_COMPONENT_SYNC, LABEL, boxed!(component_sync)).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_COLLIDE, LABEL, boxed!(collide)).replaces_guest();
}

#[cfg(test)]
mod tests;
