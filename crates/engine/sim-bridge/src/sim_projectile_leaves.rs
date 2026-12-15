//! The projectile step's small callees as typed entries
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Projectile leaves"), over
//! `sim_objects::projectile_leaves`: `fd410`, `fd460`, `faa30`, `11d000`
//! and `b9d20`. They call no guest code. Each is also what the lifted
//! callers reach through the hook.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `fd410` | `eax` object | `eax` the attachment handle, all ones for none |
//! | `fd460` | `eax` object; stack: handle | `eax` the body, or the slot's index when set |
//! | `faa30` | `eax` object, `cx` state | `eax` the body |
//! | `11d000` | `eax` out vector, `ecx` vector | the out vector |
//! | `b9d20` | `eax` object | `eax` 0 or 1 |
//! | `17bbd0` | `esi` effect; stack: reset byte, elapsed | none |
//!
//! `17bbd0` calls the effect's counter `17c040` (guest; typed in the engine's
//! `sim_effects`) and runner `17c0e0` (typed, `sim_projectile_tree`).

use guest_layout::Datum;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::projectile_leaves as leaves;

use crate::sim_damage_appliers::callees::Rt;

/// The label of the entries.
pub const LABEL: &str = "projectile leaves: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 6] = [
    &points::PROJECTILE_ATTACHMENT,
    &points::PROJECTILE_ATTACHMENT_SET,
    &points::PROJECTILE_RAISE_STATE,
    &points::VECTOR_PERPENDICULAR,
    &points::OBJECT_ROOT_FLAG,
    &points::ATTACHMENT_UPDATE,
];

/// The guest callees of `17bbd0` that stay lifted: the entry's frame keeps
/// clear of them. The runner `RUN` is a typed entry, called through its hook.
pub(crate) const COUNT: u32 = 0x0017_c040;
pub(crate) const RUN: u32 = 0x0017_c0e0;
pub(crate) const CALLS: &[u32] = &[COUNT];

/// What the guest calls of `17bbd0` are, over the live host.
impl leaves::AttachmentHost for Rt {
    async fn effect_count(&mut self, effect: u32, elapsed: f32) -> u16 {
        self.go("effect count 17c040", GuestCall::new(COUNT).eax(effect).args([elapsed.to_bits()])).await.eax as u16
    }

    async fn effect_run(&mut self, effect: u32, count: u32) {
        self.go("effect run 17c0e0", GuestCall::new(RUN).eax(effect).args([count, 0])).await;
    }
}

/// The memory the leaves read; they make no guest call, so no frame lies
/// below it.
fn mem(cx: &Cx) -> Rt {
    Rt::new(cx, cx.entry().esp)
}

/// `fd410 (object: eax) -> eax`.
pub async fn attachment(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    Ok(Ret::new(leaves::attachment(&mem(&cx), Datum(object)), 0))
}

/// `fd460 (object: eax; stack: handle) -> eax`; `ret 4`.
pub async fn attachment_set(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let handle = cx.arg(0)?;
    Ok(Ret::new(leaves::attachment_set(&mut mem(&cx), Datum(object), handle), 4))
}

/// `faa30 (object: eax, state: cx) -> eax`. `xmm0` is the caller's.
pub async fn raise_state(cx: Cx) -> EntryResult {
    let e = cx.entry();
    Ok(Ret::new(leaves::raise_state(&mut mem(&cx), Datum(e.eax), e.ecx as u16), 0))
}

/// `11d000 (out: eax, vector: ecx)`. `eax` is the out vector's address.
pub async fn perpendicular(cx: Cx) -> EntryResult {
    let e = cx.entry();
    leaves::perpendicular(&mut mem(&cx), e.eax, e.ecx);
    Ok(Ret::new(e.eax, 0))
}

/// `b9d20 (object: eax) -> eax`.
pub async fn root_flag(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    Ok(Ret::new(leaves::root_flag(&mem(&cx), Datum(object)), 0))
}

/// `17bbd0 (effect: esi; stack: reset byte, elapsed)`; `ret 8`.
pub async fn attachment_update(cx: Cx) -> EntryResult {
    let effect = cx.entry().esi;
    let (reset, elapsed) = (cx.arg(0)? as u8, f32::from_bits(cx.arg(1)?));
    let mut rt = Rt::new(&cx, cx.entry().esp);
    leaves::attachment_update(&mut rt, effect, reset, elapsed).await;
    Ok(Ret::new(cx.entry().eax, 8))
}

macro_rules! boxed {
    ($f:path) => {
        |cx: Cx| -> EntryFuture { Box::pin($f(cx)) }
    };
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::PROJECTILE_ATTACHMENT, LABEL, boxed!(attachment)).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_ATTACHMENT_SET, LABEL, boxed!(attachment_set)).replaces_guest();
    b.raw().implement_async(&points::PROJECTILE_RAISE_STATE, LABEL, boxed!(raise_state)).replaces_guest();
    b.raw().implement_async(&points::VECTOR_PERPENDICULAR, LABEL, boxed!(perpendicular)).replaces_guest();
    b.raw().implement_async(&points::OBJECT_ROOT_FLAG, LABEL, boxed!(root_flag)).replaces_guest();
    b.raw().implement_async(&points::ATTACHMENT_UPDATE, LABEL, boxed!(attachment_update)).replaces_guest();
}

#[cfg(test)]
mod tests;
