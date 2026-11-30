//! The object walks `b6f10`, `b7060` and `b7150` and the type update
//! dispatch `108c60` as typed Rust over typed guest callouts
//! (docs/rewrites/sim-objects/object-update.md, "Typed guest callouts"), replacing the
//! register-level bodies of `engine::sim_objects::{walks, object}`.
//!
//! The kernels are `sim_objects::object_walks::{pre_physics, post_physics,
//! finalize, type_update}`; [`WalkCalls`] is the live host: it reads the
//! objects array, the early-mover list and the headers through the
//! entry's [`Cx`], and each callee is one awaited guest call
//! ([`crate::callouts`]). The per-object updates `bc470` and `bc820`, the
//! early-mover wake `109580`, the post list visit `109660`, the deferred
//! fire `fd910`, the deletes `b83b0` and `b8460`, the collector `bf380`
//! and each type slot are guest calls; the register bodies that still own
//! some of them answer there.
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_000b6.c`,
//! `shard_000b7.c` and `shard_00108.c`.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::events::{self, SimEvent};
use sim_objects::object_walks::{self, WalkHost};

use crate::callouts::call;

/// The label of the entries.
pub const LABEL: &str = "object walks: typed";

const PRE_OBJECT: u32 = 0x000b_c470;
const EARLY_MOVER: u32 = 0x0010_9580;
const POST_OBJECT: u32 = 0x000b_c820;
const POST_VISIT: u32 = 0x0010_9660;
const DEFERRED_FIRE: u32 = 0x000f_d910;
const DELETE_TREE: u32 = 0x000b_83b0;
const DELETE_FINISH: u32 = 0x000b_8460;
const COLLECT: u32 = 0x000b_f380;

/// Every guest function the entries call; the type slots are indirect and
/// are the type updates' own entries.
pub const GUEST_CALLS: &[u32] =
    &[PRE_OBJECT, EARLY_MOVER, POST_OBJECT, POST_VISIT, DEFERRED_FIRE, DELETE_TREE, DELETE_FINISH, COLLECT];

/// The live host.
pub struct WalkCalls {
    cx: Cx,
}

impl WalkCalls {
    pub fn new(cx: Cx) -> Self {
        WalkCalls { cx }
    }
}

fn fault<T>(what: &str, at: u32, r: Result<T, guest_layout::memory::MemFault>) -> T {
    r.unwrap_or_else(|e| panic!("object walks: {what} at {at:#x}: {e:?}"))
}

impl WalkHost for WalkCalls {
    fn u8(&self, at: u32) -> u8 {
        fault("read", at, self.cx.read(|m| m.u8(at)))
    }
    fn u16(&self, at: u32) -> u16 {
        fault("read", at, self.cx.read(|m| m.u16(at)))
    }
    fn u32(&self, at: u32) -> u32 {
        fault("read", at, self.cx.read(|m| m.u32(at)))
    }
    fn set_u8(&mut self, at: u32, v: u8) {
        fault("write", at, self.cx.write(|m| m.write(at, &[v])));
    }

    async fn pre_object(&mut self, handle: u32) {
        call(&self.cx, "object pre update bc470", GuestCall::new(PRE_OBJECT).args([handle])).await;
    }

    async fn early_mover(&mut self, handle: u32) {
        call(&self.cx, "early mover wake 109580", GuestCall::new(EARLY_MOVER).args([handle])).await;
    }

    async fn post_object(&mut self, handle: u32) {
        call(&self.cx, "object post update bc820", GuestCall::new(POST_OBJECT).args([handle])).await;
    }

    async fn post_visit(&mut self, handle: u32, index: u32) {
        call(&self.cx, "post list visit 109660", GuestCall::new(POST_VISIT).eax(handle).ecx(index)).await;
    }

    async fn deferred_fire(&mut self) -> u32 {
        call(&self.cx, "deferred fire fd910", GuestCall::new(DEFERRED_FIRE)).await.eax
    }

    async fn delete_tree(&mut self, handle: u32) {
        call(&self.cx, "delete tree b83b0", GuestCall::new(DELETE_TREE).args([handle, 1])).await;
    }

    async fn delete_finish(&mut self, handle: u32) {
        call(&self.cx, "delete finish b8460", GuestCall::new(DELETE_FINISH).args([handle, 1])).await;
    }

    async fn collect(&mut self) -> u32 {
        call(&self.cx, "collector bf380", GuestCall::new(COLLECT)).await.eax
    }

    fn deleted(&mut self, handle: u32, header: u32) {
        // Not retail's reads: a fault leaves the field unknown instead of
        // faulting the guest.
        let kind = self.cx.read(|m| m.u8(header.wrapping_add(3))).unwrap_or(u8::MAX);
        let definition = self
            .cx
            .read(|m| -> Result<u32, guest_layout::memory::MemFault> {
                let body = m.u32(header.wrapping_add(8))?;
                m.u32(body)
            })
            .unwrap_or(u32::MAX);
        events::push(SimEvent::ObjectDeleted {
            id: guest_layout::Datum(handle),
            kind,
            definition: guest_layout::Datum(definition),
        });
    }

    async fn type_slot(&mut self, target: u32, object: u32) -> u32 {
        call(&self.cx, "object type slot", GuestCall::new(target).args([object])).await.eax
    }
}

/// `b6f10 ()`; `ret`.
pub async fn pre_entry(cx: Cx) -> EntryResult {
    let eax = object_walks::pre_physics(&mut WalkCalls::new(cx)).await;
    Ok(Ret::new(eax, 0))
}

/// `b7060 ()`; `ret`.
pub async fn post_entry(cx: Cx) -> EntryResult {
    let eax = object_walks::post_physics(&mut WalkCalls::new(cx)).await;
    Ok(Ret::new(eax, 0))
}

/// `b7150 ()`; its last act is the jump to the collector `bf380`.
pub async fn finalize_entry(cx: Cx) -> EntryResult {
    let eax = object_walks::finalize(&mut WalkCalls::new(cx)).await;
    Ok(Ret::new(eax, 0))
}

/// `108c60 (object: stack 0) -> al`; `ret 4`.
pub async fn type_update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let eax = object_walks::type_update(&mut WalkCalls::new(cx), object).await;
    Ok(Ret::new(eax, 4))
}

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 4] = [
    &points::OBJECTS_PRE_PHYSICS,
    &points::OBJECTS_POST_PHYSICS,
    &points::OBJECTS_FINALIZE,
    &points::OBJECT_TYPE_UPDATE,
];

pub(crate) fn install(b: &mut Builder) {
    b.calls_guest_slice(GUEST_CALLS);
    b.raw().implement_async(&points::OBJECTS_PRE_PHYSICS, LABEL, |cx| -> EntryFuture { Box::pin(pre_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECTS_POST_PHYSICS, LABEL, |cx| -> EntryFuture { Box::pin(post_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECTS_FINALIZE, LABEL, |cx| -> EntryFuture { Box::pin(finalize_entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_TYPE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(type_update_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
