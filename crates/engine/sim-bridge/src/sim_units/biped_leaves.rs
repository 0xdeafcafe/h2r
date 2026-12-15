//! Biped and item functions the lifted code and the Rust ports call as
//! guest functions, as typed entries marked `replaces_guest`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Biped leaves"), over
//! [`Rt`] (guest memory, guest calls below the kernel's frame):
//!
//! | Entry | In | Out | Kernel | Guest calls |
//! |---|---|---|---|---|
//! | `df5f0` | `eax` object, `ecx` out, stack: height, radius; `ret 8` | | `biped::clearance::clearance` | `b9dd0`, at `E-10` |
//! | `e18d0` | `eax` object, stack: push; `ret 4` | | `biped::fallback::fallback` (`10f430`, `df5f0`, `30bf0` as Rust) | `bfa40`, `ba350`, `b9b90`, `1c3770`, `c5460`, `ba1d0`, `b75a0`, at `E-28`; the notice's and the clearance's too |
//! | `e6f90` | `eax` object | `eax` | `biped::state_steps::state4_finish` | `ec0d0`, at `E-4` |
//! | `e5930` | `eax` object | `eax` | `biped::state_steps::state_timer` | `e5980` at `E-4`; `1e54d0` at `E-8`, `e5750` or `e5790` at `E-4` |
//! | `df380` | `eax` object, stack: point, from, arg; `ret 0xc` | | `biped::seat_aim::seat_aim` | `a74c0` (twice), `322bd8`, `17ca10`, `de080`, at `E-38` |
//! | `10b360` | stack: item; `ret 4` | | `item::upright::upright` (`30bf0` as Rust) | `b75a0`, at `E-10` |
//!
//! Each answers every caller, lifted or Rust; no entry runs a lifted body.
//! The biped's state 3 step (`state3_step`), seat aim (`movement_input`)
//! and movement step (`movement_step`) still reach `e18d0`, `df5f0`,
//! `df380`, `e6f90` and `e5930` as guest calls, which these entries answer.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::biped::{clearance, fallback, seat_aim, state_steps};
use sim_objects::item::upright;
use sim_objects::unit_update::anim_notice;

use super::kernels::Rt;

/// The label of the entries.
pub const LABEL: &str = "biped leaves: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 6] = [
    &points::BIPED_CLEARANCE,
    &points::BIPED_STATE_FALLBACK,
    &points::BIPED_STATE4_FINISH,
    &points::BIPED_STATE_TIMER,
    &points::BIPED_SEAT_AIM,
    &points::ITEM_UPRIGHT,
];

/// The guest functions the kernels call.
pub const GUEST_CALLS: &[u32] = &[
    clearance::addr::POSITION,
    fallback::addr::UNWAKE,
    fallback::addr::RATE,
    fallback::addr::B9B90,
    fallback::addr::C3770,
    fallback::addr::C5460,
    fallback::addr::VELOCITY,
    fallback::addr::B75A0,
    anim_notice::addr::START,
    anim_notice::addr::RESET,
    anim_notice::addr::BUSY,
    anim_notice::addr::UPDATE,
    state_steps::addr::REQUEST,
    state_steps::addr::KIND,
    state_steps::addr::MACHINE,
    state_steps::addr::KIND2,
    state_steps::addr::OTHER,
    seat_aim::addr::A74C0,
    seat_aim::addr::ACOS,
    seat_aim::addr::CURVE,
    seat_aim::addr::BASIS,
    upright::addr::SET_FRAME,
];

/// `df5f0 (object: eax, out: ecx; height, radius: stack)`; `ret 8`.
pub async fn clearance_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (height, radius) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(clearance::FRAME));
    let eax = clearance::clearance(&mut rt, Some(e.esp), e.eax, e.ecx, height, radius).await;
    Ok(Ret::new(eax, 8))
}

/// `e18d0 (object: eax; push: stack 0)`; `ret 4`.
pub async fn fallback_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let push = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(fallback::FRAME));
    let eax = fallback::fallback(&mut rt, e.esp, e.eax, push, e.ebx).await;
    Ok(Ret::new(eax, 4))
}

/// `e6f90 (object: eax)`; `ret`.
pub async fn state4_finish_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let eax = state_steps::state4_finish(&mut rt, e.esp, e.eax, e.ebx, e.edi).await;
    Ok(Ret::new(eax, 0))
}

/// `e5930 (object: eax)`; `ret`.
pub async fn state_timer_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let eax = state_steps::state_timer(&mut rt, e.esp, e.eax, e.esi, e.edi).await;
    Ok(Ret::new(eax, 0))
}

/// `df380 (object: eax; point, from, arg: stack)`; `ret 0xc`.
pub async fn seat_aim_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (point, from, arg) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(seat_aim::FRAME));
    let eax = seat_aim::seat_aim(&mut rt, e.esp, e.eax, point, from, arg).await;
    Ok(Ret::new(eax, 12))
}

/// `10b360 (item: stack 0)`; `ret 4`.
pub async fn upright_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let item = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(upright::FRAME));
    let eax = upright::upright(&mut rt, item).await;
    Ok(Ret::new(eax, 4))
}

/// The entries run no guest body: [`REPLACED`]'s guest code is left out
/// of the lift.
pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::BIPED_CLEARANCE, LABEL, |cx| -> EntryFuture { Box::pin(clearance_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_STATE_FALLBACK, LABEL, |cx| -> EntryFuture { Box::pin(fallback_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_STATE4_FINISH, LABEL, |cx| -> EntryFuture { Box::pin(state4_finish_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_STATE_TIMER, LABEL, |cx| -> EntryFuture { Box::pin(state_timer_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_SEAT_AIM, LABEL, |cx| -> EntryFuture { Box::pin(seat_aim_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::ITEM_UPRIGHT, LABEL, |cx| -> EntryFuture { Box::pin(upright_entry(cx)) }).replaces_guest();
}
