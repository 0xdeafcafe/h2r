//! Biped, item and unit damage functions the lifted code and the Rust ports call as
//! guest functions, as typed entries marked `replaces_guest`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Biped leaves"), over
//! [`Rt`] (guest memory, guest calls below the kernel's frame):
//!
//! | Entry | In | Out | Kernel | Guest calls |
//! |---|---|---|---|---|
//! | `df5f0` | `eax` object, `ecx` out, stack: height, radius; `ret 8` | | `biped::clearance::clearance` | `b9dd0`, at `E-10` |
//! | `e18d0` | `eax` object, stack: push; `ret 4` | | `biped::fallback::fallback` (`10f430`, `df5f0`, `30bf0` as Rust) | `bfa40`, `ba350`, `b9b90`, `1c3770`, `c5460`, `ba1d0`, `b75a0`, at `E-28`; the notice's at `E-5c` and the clearance's at `E-44`, under retail's call frames |
//! | `e6f90` | `eax` object | `eax` | `biped::state_steps::state4_finish` | `ec0d0`, at `E-4` |
//! | `e5930` | `eax` object | `eax` | `biped::state_steps::state_timer` | `e5980`, `e5790` at `E-4`; `1e54d0` at `E-8`; `e5750` by a tail jump at `E` |
//! | `df380` | `eax` object, stack: point, from, arg; `ret 0xc` | | `biped::seat_aim::seat_aim` | `a74c0` (twice), `322bd8`, `17ca10`, `de080`, at `E-38` |
//! | `10b360` | stack: item; `ret 4` | | `item::upright::upright` (`30bf0` as Rust) | `b75a0`, at `E-10` |
//! | `10c850` | `ecx` item | `eax` | `item::flags::drop_reset` | `b9b90`, at `E-4` |
//! | `10cf50` | `ecx` item | `al` | `item::flags::held` | |
//! | `10ca00` | stack: out; `ret 4` | `al` | `item::flags::first_counted` | `baeb0`, at `E-18` |
//! | `10ccc0` | `eax` item | | `item::flags::refresh` | `15e300`, at `E-c` |
//! | `10b010` | `esi` item, `xmm6` scale, stack: a, b; `ret 8` | | `item::push::push` | `b7740`, `1c4b00` at `E-14`; `b9b90`, `b7360`, `bba20` at `E-c` |
//! | `d8b50` | `edx` rates, `esi` count, `ebx` pending, `edi` sum, stack: flag; `ret 4` | `al` | `damage::recent::recent` | |
//! | `10ca80` | `eax` item, stack: unit; `ret 4` | | `item::set_unit::set_unit` (`10ccc0` as Rust) | `bfa40`, `b9d20`, `bef30`, `b8b70`, `bb950`, `10dad0`, `a7a60`, `15e250`, `1060a0`, `100f00`, `a7870`, `15e460`, at `E-1c` |
//!
//! Each answers every caller, lifted or Rust; no entry runs a lifted body.
//! The biped's state 3 step (`state3_step`), seat aim (`movement_input`)
//! and movement step (`movement_step`) still reach `e18d0`, `df5f0`,
//! `df380`, `e6f90` and `e5930` as guest calls, which these entries answer.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::biped::{clearance, fallback, seat_aim, state_steps};
use sim_objects::damage::recent;
use sim_objects::item::{flags, push, set_unit, upright};
use sim_objects::unit_update::anim_notice;

use super::kernels::Rt;

/// The label of the entries.
pub const LABEL: &str = "biped leaves: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 13] = [
    &points::BIPED_CLEARANCE,
    &points::BIPED_STATE_FALLBACK,
    &points::BIPED_STATE4_FINISH,
    &points::BIPED_STATE_TIMER,
    &points::BIPED_SEAT_AIM,
    &points::ITEM_UPRIGHT,
    &points::ITEM_DROP_RESET,
    &points::ITEM_HELD,
    &points::ITEM_FIRST_COUNTED,
    &points::ITEM_FLAGS_REFRESH,
    &points::ITEM_PUSH,
    &points::DAMAGE_RECENT_DECAY,
    &points::ITEM_SET_UNIT,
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
    flags::addr::B9B90,
    flags::addr::NEXT,
    flags::addr::NOTICE,
    push::addr::SET_VELOCITY,
    push::addr::C4B00,
    push::addr::WAKE,
    push::addr::WAKE_POST,
    set_unit::addr::B9D20,
    set_unit::addr::BEF30,
    set_unit::addr::B8B70,
    set_unit::addr::BB950,
    set_unit::addr::D_10DAD0,
    set_unit::addr::A7A60,
    set_unit::addr::TAKEN_NOTICE,
    set_unit::addr::WEAPON_UNIT,
    set_unit::addr::C_100F00,
    set_unit::addr::A7870,
    set_unit::addr::DROPPED_NOTICE,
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
    let eax = fallback::fallback(&mut rt, e.esp, e.eax, push, e.ebx, e.ebp).await;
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
    Ok(match state_steps::state_timer(&mut rt, e.esp, e.eax, e.ebx, e.esi, e.edi).await {
        state_steps::Exit::Ret(eax) => Ret::new(eax, 0),
        state_steps::Exit::Tail { eax, target } => Ret::tail(eax, target),
    })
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

/// `10c850 (item: ecx)`; `ret`.
pub async fn drop_reset_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let eax = flags::drop_reset(&mut rt, e.esp, e.ecx).await;
    Ok(Ret::new(eax, 0))
}

/// `10cf50 (item: ecx) -> al`; `ret`.
pub async fn held_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let rt = Rt::new(&cx, e.esp);
    Ok(Ret::new(flags::held(&rt, e.ecx, e.eax), 0))
}

/// `10ca00 (out: stack 0) -> al`; `ret 4`.
pub async fn first_counted_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let out = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    let eax = flags::first_counted(&mut rt, e.esp, out).await;
    Ok(Ret::new(eax, 4))
}

/// `10ccc0 (item: eax)`; `ret`.
pub async fn refresh_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let eax = flags::refresh(&mut rt, e.esp, e.eax, e.ecx).await;
    Ok(Ret::new(eax, 0))
}

/// `10b010 (item: esi, scale: xmm6; a, b: stack)`; `ret 8`.
pub async fn push_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (a, b) = (f32::from_bits(cx.arg(0)?), f32::from_bits(cx.arg(1)?));
    let scale = f32::from_bits(e.xmm_hi[3] as u32);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(0xc));
    let eax = push::push(&mut rt, e.esp, e.esi, scale, a, b, e.ebx, e.edi).await;
    Ok(Ret::new(eax, 8))
}

/// `d8b50 (rates: edx, count: esi, pending: ebx, sum: edi; flag: stack 0) -> al`;
/// `ret 4`.
pub async fn recent_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let flag = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(8));
    let eax = recent::recent(&mut rt, e.esp, e.eax, e.edx, e.esi, e.ebx, e.edi, flag);
    Ok(Ret::new(eax, 4))
}

/// `10ca80 (item: eax; unit: stack 0)`; `ret 4`. The bots' pickup observer
/// (`game-core`, `bot_glue`) wraps it.
pub async fn set_unit_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let unit = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(set_unit::FRAME));
    let eax = set_unit::set_unit(&mut rt, e.esp, e.eax, unit).await;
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
    b.raw().implement_async(&points::ITEM_DROP_RESET, LABEL, |cx| -> EntryFuture { Box::pin(drop_reset_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::ITEM_HELD, LABEL, |cx| -> EntryFuture { Box::pin(held_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::ITEM_FIRST_COUNTED, LABEL, |cx| -> EntryFuture { Box::pin(first_counted_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::ITEM_FLAGS_REFRESH, LABEL, |cx| -> EntryFuture { Box::pin(refresh_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::ITEM_PUSH, LABEL, |cx| -> EntryFuture { Box::pin(push_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_RECENT_DECAY, LABEL, |cx| -> EntryFuture { Box::pin(recent_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::ITEM_SET_UNIT, LABEL, |cx| -> EntryFuture { Box::pin(set_unit_entry(cx)) }).replaces_guest();
}
