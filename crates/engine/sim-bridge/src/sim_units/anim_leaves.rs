//! The callees of the unit animation state `111650` that are typed, as
//! entries marked `replaces_guest` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Unit callouts"). The kernels are `sim_objects::unit_update::anim_leaves`
//! and `anim_state`, over [`Rt`] (guest memory, guest calls below the kernel's frame):
//!
//! | Entry | In | Out | Kernel | Guest calls |
//! |---|---|---|---|---|
//! | `10dc70` | `eax` unit | `al` | `scales_step` | |
//! | `10eaf0` | `eax` unit | `al` | `weights_blend` | |
//! | `10ee70` | `edx` vector | `eax` | `vector_tail` | |
//! | `10eea0` | `ecx` bit, `edx` vector | `al` | `vector_bit` | |
//! | `110fc0` | `eax` unit | `al` | `channel_name_test` | |
//! | `111010` | `ecx` unit | `al` | `overlay_allows` | `c7070 (ecx unit) -> al` |
//! | `113910` | `eax` unit | `al` | `timers_tick` | `1d9320 (ecx timer) -> al`, five times |
//! | `10ee20` | `ecx` block | `al` | `block_done` (`e6800` inline) | |
//! | `10eef0` | `eax` unit, `dl` byte, stack: arg; `ret 4` | `eax` | `default_name` (`10f630` inline) | `1ce180 (ecx, edx 7000101, edi block; name, 1, 0)` |
//! | `1103a0` | stack: unit, name, byte; `ret 0xc` | `eax` | `anim_state::name_allowed` | `c7070 (eax as retail leaves it, ecx unit) -> al`, at `E-1c` |
//! | `10ff40` | `ecx` slot, stack: unit, a, b, out, c, d; `ret 0x18` | `al` | `anim_request::slot_request` (`1103a0` and `10f430` as Rust) | `c8fc0`, `e70b0`, `e4050`, `1c6390`, `1cbb50`, `1cbcb0`, at `E-48`; `1103a0`'s at `E-74` and `10f430`'s at `E-7c`, under retail's call frames |
//! | `114330` | `eax` unit | none | `anim_request::channel_restart` | `1dbc80`, `1cb410` |
//! | `10f430` | `eax` flags, stack: object, a1..a6; `ret 0x1c` | `eax` | `anim_notice::notice` (`1137b0` as Rust, under its call's frame) | `1cd070`, `113740`, `1cc0a0`, `ba350`, `113410`, at `E-14` |
//!
//! `111650` runs the kernels directly (`super::anim`), each at the `ESP`
//! retail's call gives it; these entries answer the guest calls left: the
//! biped's post state (`113e40`, `sim_biped`) calls `10ee20`, the
//! vehicle's `ea8e0` calls `10eef0` with `arg` 1, the lifted `c98a0`
//! calls `10ff40`, and the script runtime and lifted code call `10f430`. Where the table says `al`, `eax` past it is not
//! retail's (no caller reads it); `1103a0`'s whole `eax` is. No entry runs
//! a lifted body.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::{Datum, points};
use hooks::Builder;
use sim_objects::unit_update::anim_leaves::{self, callee};
use sim_objects::unit_update::{anim_notice, anim_request, anim_state};

use super::kernels::Rt;

/// The label of the entries.
pub const LABEL: &str = "unit animation leaves: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 13] = [
    &points::UNIT_ANIM_SCALES_STEP,
    &points::UNIT_ANIM_WEIGHTS_BLEND,
    &points::ANIM_VECTOR_TAIL,
    &points::ANIM_VECTOR_BIT,
    &points::UNIT_CHANNEL_NAME_TEST,
    &points::UNIT_OVERLAY_ALLOWS,
    &points::UNIT_ANIM_TIMERS_TICK,
    &points::ANIM_BLOCK_DONE,
    &points::UNIT_DEFAULT_ANIM_NAME,
    &points::UNIT_ANIM_NAME_ALLOWED,
    &points::UNIT_ANIM_SLOT_REQUEST,
    &points::UNIT_ANIM_CHANNEL_RESTART,
    &points::UNIT_ANIM_NOTICE,
];

/// The guest functions the kernels call.
pub const GUEST_CALLS: &[u32] = &[
    callee::TIMER_STEP,
    callee::OVERLAY_LINK,
    callee::REQUEST,
    anim_request::callee::UNIT_C8FC0,
    anim_request::callee::UNIT_E70B0,
    anim_request::callee::LANDING_TEST,
    anim_request::callee::CHANNEL_COPY,
    anim_request::callee::CHANNEL_START,
    anim_request::callee::BLOCK_START,
    anim_notice::callee::START,
    anim_notice::callee::RESET,
    anim_notice::callee::BUSY,
    anim_notice::callee::RATE,
    anim_notice::callee::UPDATE,
    anim_request::callee::GRAPH_FIND,
    anim_request::callee::CHANNEL_RESTART,
];

/// `10dc70 (unit: eax) -> al`.
pub async fn scales_step_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    Ok(Ret::new(u32::from(anim_leaves::scales_step(&mut rt, Datum(e.eax))), 0))
}

/// `10eaf0 (unit: eax) -> al`.
pub async fn weights_blend_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    Ok(Ret::new(u32::from(anim_leaves::weights_blend(&mut rt, Datum(e.eax))), 0))
}

/// `10ee70 (vector: edx) -> eax`.
pub async fn vector_tail_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let rt = Rt::new(&cx, e.esp);
    Ok(Ret::new(anim_leaves::vector_tail(&rt, e.edx), 0))
}

/// `10eea0 (bit: ecx, vector: edx) -> al`.
pub async fn vector_bit_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let rt = Rt::new(&cx, e.esp);
    Ok(Ret::new(u32::from(anim_leaves::vector_bit(&rt, e.ecx, e.edx)), 0))
}

/// `110fc0 (unit: eax) -> al`.
pub async fn channel_name_test_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let rt = Rt::new(&cx, e.esp);
    Ok(Ret::new(u32::from(anim_leaves::channel_name_test(&rt, Datum(e.eax))), 0))
}

/// `111010 (unit: ecx) -> al`.
pub async fn overlay_allows_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(anim_leaves::OVERLAY_FRAME));
    Ok(Ret::new(anim_leaves::overlay_allows(&mut rt, Datum(e.ecx)).await, 0))
}

/// `113910 (unit: eax) -> al`.
pub async fn timers_tick_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(anim_leaves::TIMERS_FRAME));
    Ok(Ret::new(u32::from(anim_leaves::timers_tick(&mut rt, Datum(e.eax)).await), 0))
}

/// `10ee20 (block: ecx) -> al`.
pub async fn block_done_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let rt = Rt::new(&cx, e.esp);
    Ok(Ret::new(u32::from(anim_leaves::block_done(&rt, e.ecx)), 0))
}

/// `10eef0 (unit: eax, byte: dl, arg: stack 0) -> eax`; `ret 4`.
pub async fn default_name_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let arg = cx.arg(0)? as u8;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(anim_leaves::NAME_FRAME));
    let name = anim_leaves::default_name(&mut rt, Some(e.esp), Datum(e.eax), e.edx as u8, arg).await;
    Ok(Ret::new(name, 4))
}

/// `1103a0 (unit, name, byte: stack) -> eax`; `ret 0xc`.
pub async fn name_allowed_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (unit, name, byte) = (Datum(cx.arg(0)?), cx.arg(1)?, cx.arg(2)? as u8);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(anim_state::FRAME));
    let eax = anim_state::name_allowed(&mut rt, Some(e.esp), unit, name, byte).await;
    Ok(Ret::new(eax, 12))
}

/// `10ff40 (slot: ecx; stack: unit, a, b, out, c, d) -> al`; `ret 0x18`. Its
/// caller reads `al`.
pub async fn slot_request_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut args = [0u32; 6];
    for i in 0..6u32 {
        args[i as usize] = cx.arg(i)?;
    }
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(anim_request::FRAME));
    let al = anim_request::slot_request(&mut rt, e.esp, e.ecx, args).await;
    Ok(Ret::new(u32::from(al), 24))
}

/// `114330 (unit: eax)`; no caller reads `eax`.
pub async fn channel_restart_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(anim_request::RESTART_FRAME));
    anim_request::channel_restart(&mut rt, e.esp, Datum(e.eax), e.ecx, e.ebx).await;
    Ok(Ret::new(e.eax, 0))
}

/// `10f430 (flags: eax; stack: object, a1..a6) -> al`; `ret 0x1c`. Callers
/// read `al`; `eax` is retail's whole.
pub async fn notice_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut a = [0u32; 6];
    for i in 0..6u32 {
        a[i as usize] = cx.arg(i + 1)?;
    }
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(anim_notice::FRAME));
    let eax = anim_notice::notice(&mut rt, Some(e.esp), e.eax, object, a).await;
    Ok(Ret::new(eax, 28))
}

/// The thirteen run no guest body: [`REPLACED`]'s guest code is left out of
/// the lift.
pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::UNIT_ANIM_SCALES_STEP, LABEL, |cx| -> EntryFuture { Box::pin(scales_step_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::UNIT_ANIM_WEIGHTS_BLEND, LABEL, |cx| -> EntryFuture { Box::pin(weights_blend_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::ANIM_VECTOR_TAIL, LABEL, |cx| -> EntryFuture { Box::pin(vector_tail_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::ANIM_VECTOR_BIT, LABEL, |cx| -> EntryFuture { Box::pin(vector_bit_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::UNIT_CHANNEL_NAME_TEST, LABEL, |cx| -> EntryFuture { Box::pin(channel_name_test_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::UNIT_OVERLAY_ALLOWS, LABEL, |cx| -> EntryFuture { Box::pin(overlay_allows_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::UNIT_ANIM_TIMERS_TICK, LABEL, |cx| -> EntryFuture { Box::pin(timers_tick_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::ANIM_BLOCK_DONE, LABEL, |cx| -> EntryFuture { Box::pin(block_done_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::UNIT_DEFAULT_ANIM_NAME, LABEL, |cx| -> EntryFuture { Box::pin(default_name_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::UNIT_ANIM_NAME_ALLOWED, LABEL, |cx| -> EntryFuture { Box::pin(name_allowed_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::UNIT_ANIM_SLOT_REQUEST, LABEL, |cx| -> EntryFuture { Box::pin(slot_request_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::UNIT_ANIM_CHANNEL_RESTART, LABEL, |cx| -> EntryFuture { Box::pin(channel_restart_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::UNIT_ANIM_NOTICE, LABEL, |cx| -> EntryFuture { Box::pin(notice_entry(cx)) }).replaces_guest();
}
