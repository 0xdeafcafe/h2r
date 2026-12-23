//! The vehicle contact forces `VEHICLE_CONTACT_FORCES` (`0x206090`) as a
//! typed entry (slice K4 of docs/engine/sim-world/sim-world-design.md):
//! the kernel `sim_objects::vehicle_physics::forces` over guest memory, its
//! guest callees below its frame. The contact solver kernel
//! (`vehicle_physics::solve`, `sim_bridge::sim_vehicle`) calls the kernel
//! directly; this entry answers the guest callers.
//!
//! The guest callees it declares are [`GUEST_CALLS`]; the rigid body's
//! motion type (`[vtable + 18h]`) is a Havok virtual, called at the address
//! its table holds. The contact setup `207ab0` runs in Rust
//! (`forces::friction::setup`).
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::vehicle_physics::forces::{self, callee};

use crate::sim_damage_appliers::callees::Rt;

/// The label of the entry.
pub const LABEL: &str = "vehicle contact forces: typed";

/// Every guest function the entry calls (the kernel's, and so the
/// solver's through it).
pub const GUEST_CALLS: &[u32] = &[
    callee::ROOT_VELOCITY,
    callee::NOISE,
    callee::PROBE,
    callee::CONTACT_RECORDS,
    callee::PUSH,
    callee::HOLD_FEED,
    callee::HOLD_RELEASE,
    callee::HOLD_LOOKUP,
    callee::HOLD_RUN,
    callee::HOLD_END,
];

/// `206090 (contacts, force, torque: stack 0 to 2) -> al`; `ret 0Ch`: the
/// kernel `vehicle_physics::forces`.
pub async fn forces_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (buffer, force, torque) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp);
    let eax = forces::forces(&mut rt, e.esp, buffer, force, torque).await;
    Ok(Ret::new(eax, 0xc))
}

/// The point this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::VEHICLE_CONTACT_FORCES];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    // No arm runs the guest body: the kernel has every path, and the
    // callees are declared in [`TYPED`].
    b.raw()
        .implement_async(&points::VEHICLE_CONTACT_FORCES, LABEL, |cx| -> EntryFuture { Box::pin(forces_entry(cx)) })
        .replaces_guest();
}
