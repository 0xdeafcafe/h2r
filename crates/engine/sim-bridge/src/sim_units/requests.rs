//! Unit functions the lifted code and the Rust ports call as guest
//! functions, as typed entries marked `replaces_guest`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Unit animation
//! requests"), over [`Rt`] (guest memory, guest calls below the kernel's
//! frame):
//!
//! | Entry | In | Out | Kernel | Guest calls |
//! |---|---|---|---|---|
//! | `cd0c0` | stack: unit, weapon, mode; `ret 0xc` | `al` | `unit_update::weapon_add::add_weapon` (`101640` as Rust) | `cd6a0`, `ccff0`, `cbd50`, `e6900`, `cd7b0`, `cd4e0`, `e68c0`, `cbe60`, `cd620`, `b9a90`, `cea70`, `cdeb0`, `1520f0`, `a8a30` |
//!
//! Each answers every caller, lifted or Rust; no entry runs a lifted body.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::unit_update::weapon_add;

use super::kernels::Rt;

/// The label of the entries.
pub const LABEL: &str = "unit requests: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 1] = [&points::UNIT_ADD_WEAPON];

/// The guest functions the kernels call.
pub const GUEST_CALLS: &[u32] = &[
    weapon_add::addr::MAY_TAKE,
    weapon_add::addr::DROP_HELD,
    weapon_add::addr::SLOT_WEAPON,
    weapon_add::addr::REQUEST,
    weapon_add::addr::FITS,
    weapon_add::addr::SWAP,
    weapon_add::addr::ACTION,
    weapon_add::addr::SECOND_WEAPON,
    weapon_add::addr::FREE_SLOT,
    weapon_add::addr::DETACH,
    weapon_add::addr::ATTACH,
    weapon_add::addr::READY_SLOT,
    weapon_add::addr::ACTOR_NOTICE,
    weapon_add::addr::PICKUP_NOTICE,
];

/// `cd0c0 (unit, weapon, mode: stack) -> al`; `ret 0xc`. Callers read `al`.
pub async fn add_weapon_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (unit, weapon, mode) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)? as u16);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(weapon_add::FRAME));
    let al = weapon_add::add_weapon(&mut rt, e.esp, unit, weapon, mode).await;
    Ok(Ret::new(u32::from(al), 12))
}

/// The entries run no guest body: [`REPLACED`]'s guest code is left out
/// of the lift.
pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::UNIT_ADD_WEAPON, LABEL, |cx| -> EntryFuture { Box::pin(add_weapon_entry(cx)) }).replaces_guest();
}
