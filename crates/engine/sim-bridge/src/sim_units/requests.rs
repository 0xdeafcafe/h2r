//! Unit functions the lifted code and the Rust ports call as guest
//! functions, as typed entries marked `replaces_guest`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Unit animation
//! requests"), over [`Rt`] (guest memory, guest calls below the kernel's
//! frame):
//!
//! | Entry | In | Out | Kernel | Guest calls |
//! |---|---|---|---|---|
//! | `cd0c0` | stack: unit, weapon, mode; `ret 0xc` | `al` | `unit_update::weapon_add::add_weapon` (`101640` as Rust) | `cd6a0`, `ccff0`, `cbd50`, `e6900`, `cd7b0`, `cd4e0`, `e68c0`, `cbe60`, `cd620`, `b9a90`, `cea70`, `cdeb0`, `1520f0`, `a8a30` |
//! | `c5740` | `eax` unit, stack: on; `ret 4` | `eax` | `unit_update::camo_switch::camo_set` (`c5340` and `c5890` as Rust) | `189210`, at `E-28` |
//! | `c5890` | `ax` state, `ebx` and `esi` passed on; `ret` | `eax` | `unit_update::camo_switch::state_sound` | `189210`, at `E-14` |
//!
//! Each answers every caller, lifted or Rust; no entry runs a lifted body.
//! The unit update's light (`c50a0`, `UnitHost::light_state` and
//! `camo_set`) reaches `c5740` and `c5890` as guest calls, which these
//! entries answer.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::unit_update::{camo_switch, weapon_add};

use super::kernels::Rt;

/// The label of the entries.
pub const LABEL: &str = "unit requests: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 3] = [&points::UNIT_ADD_WEAPON, &points::UNIT_CAMO_SET, &points::UNIT_STATE_SOUND];

/// The guest functions the kernels call.
pub const GUEST_CALLS: &[u32] = &[
    weapon_add::callee::MAY_TAKE,
    weapon_add::callee::DROP_HELD,
    weapon_add::callee::SLOT_WEAPON,
    weapon_add::callee::REQUEST,
    weapon_add::callee::FITS,
    weapon_add::callee::SWAP,
    weapon_add::callee::ACTION,
    weapon_add::callee::SECOND_WEAPON,
    weapon_add::callee::FREE_SLOT,
    weapon_add::callee::DETACH,
    weapon_add::callee::ATTACH,
    weapon_add::callee::READY_SLOT,
    weapon_add::callee::ACTOR_NOTICE,
    weapon_add::callee::PICKUP_NOTICE,
    camo_switch::callee::SOUND,
];

/// `cd0c0 (unit, weapon, mode: stack) -> al`; `ret 0xc`. Callers read `al`.
pub async fn add_weapon_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (unit, weapon, mode) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)? as u16);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(weapon_add::FRAME));
    let al = weapon_add::add_weapon(&mut rt, e.esp, unit, weapon, mode).await;
    Ok(Ret::new(u32::from(al), 12))
}

/// `c5740 (unit: eax; on: stack 0)`; `ret 4`. No caller reads `eax`.
pub async fn camo_set_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let on = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(camo_switch::CAMO_FRAME));
    let eax = camo_switch::camo_set(&mut rt, e.esp, e.eax, on, e.ecx, e.ebx).await;
    Ok(Ret::new(eax, 4))
}

/// `c5890 (state: ax)`; `ret`. `ebx` and `esi` go on to `189210`.
pub async fn state_sound_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(camo_switch::STATE_FRAME));
    let eax = camo_switch::state_sound(&mut rt, e.esp, e.eax as u16, e.ebx, e.esi).await;
    Ok(Ret::new(eax, 0))
}

/// The entries run no guest body: [`REPLACED`]'s guest code is left out
/// of the lift.
pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::UNIT_ADD_WEAPON, LABEL, |cx| -> EntryFuture { Box::pin(add_weapon_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::UNIT_CAMO_SET, LABEL, |cx| -> EntryFuture { Box::pin(camo_set_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::UNIT_STATE_SOUND, LABEL, |cx| -> EntryFuture { Box::pin(state_sound_entry(cx)) }).replaces_guest();
}
