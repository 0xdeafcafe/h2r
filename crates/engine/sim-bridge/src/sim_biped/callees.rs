//! Thirteen functions the biped update reaches as typed entries
//! (docs/engine/sim-world/sim-world-design.md, slice K3): the seat update
//! `e3380`, the seat exit `e3700`, the state 3 turn `e3910`, the post state
//! `113e40` and the root scale `e1670`, over `sim_objects::biped::{seat,
//! turn, queries}`; the animation start `e16b0`, periodic `e1a80`, tick
//! `e0e00` (`biped::state1`), which `e0ef0` runs, and the placement `e1b60`
//! (`biped::place`), which the first two run in Rust; the crouch gate `dfa60`,
//! vectors `e59e0`, crouch walk `e0c70` and state record `e2e90`
//! (`biped::movement_callees`), which `dc5c0` and `e24f0` run. The biped
//! host ([`super::BipedCalls`]) runs the first four kernels directly, and
//! the movement and state 3 kernels run the last seven; the entries answer
//! the guest calls the vehicle (`113e40`), unit (`e3700`) and pose
//! (`e1670`) ports still make, and any other caller. Each runs
//! its guest callees through [`Rt`], below the frame it keeps at retail's
//! offsets under the entry's `ESP`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `e3380` | stack: object, `ret 4` | none |
//! | `e3700` | `eax` object | none |
//! | `e3910` | `eax` object | none |
//! | `113e40` | `eax` object | `eax` 1 or 0 |
//! | `e1670` | `eax` object | `xmm0` |
//! | `e16b0` | stack: object, `ret 4` | `al` |
//! | `e1a80`, `e0e00` | `eax` object | none |
//! | `e1b60` | `edi` object, stack: `&position`, weight, `ret 8` | `eax` |
//! | `dfa60` | `eax` object | `xmm0` |
//! | `e59e0` | `eax` object, `ebx` `&look`, `esi` `&position` | the vectors |
//! | `e0c70` | `ecx` word, `ebx` object | none |
//! | `e2e90` | `eax` object, `ebx` record, `edi` `&word`, stack: kind, byte, `&out`, `ret 0xc` | the record |
//!
//! `eax` after the first three is whatever their last callee left in
//! retail, which no caller reads; so is `e1670`'s, and that of the last
//! six. `e16b0` answers in `al` only; `e1b60` with the whole `eax` of its
//! last callee, or 0.
//!
//! | Callee | In | Out |
//! |---|---|---|
//! | `b9dd0` | `eax` object, `esi` `&out` | the out vector |
//! | `1697c0` | stack: flags, `&start`, `&delta`, -1, -1, `&record` | `al`; the record |
//! | `30bf0` | `eax` `&vector` | the vector, `xmm0` its length |
//! | `24590` | `eax` `&vector` | `st(0)` its length |
//! | `1fb7e0` | `eax` event, `ecx` target, `edx` 0, stack: -1, -1 | |
//! | `ba1d0` | `eax` object, `ecx` `&out`, stack: 0 | the out vector |
//! | `dd8e0` | `edi` object, stack: `&out` | `al`; the out float |
//! | `109e00` | stack: object, `&out`, 0 | `al`; the out vector |
//! | `155b60` | `eax` object | |
//! | `d6660` | `edx` `&packet`, stack: effect | the packet |
//! | `d66d0` | stack: object, `&packet + 8` | |
//! | `d7b80` | `eax` from `d66d0`, `ecx` `&packet`, `ebx` its flags, `esi` body, `edi` object, stack: `&packet`, object, -1, -1, -1, 0 | |
//! | `a7670` | `eax` object | `al` |
//! | `b8540` | stack: object | |
//! | `1ec640` | `eax` `&record` | `xmm0` |
//! | `b8840` | `eax` object, `ebx` body, `edi` unit | |
//! | `1c3770` | stack: object, 0 | |
//! | `181bd0` | `eax`, `edi` object, `ebx`, `esi`, stack: `&record`; `ret 4` | the record |
//! | `e1c40` | `edi` object, `ebx` weight, `esi` record, stack: object, `&position`, weight, record, -1, -1, 0; `ret 0x1c` | `al` |
//! | `e23e0` | `eax` answer, `ecx` `&mask`, `edx` `&record`, `ebx` weight, `esi` record, `edi` object, stack: object, `&position`, weight, `&record`, `&mask`, record, answer; `ret 0x1c` | `eax` |
//! | `1d1540` | `ecx` unit, `eax`, `ebx`, `esi`, `edi` | |
//! | `1d1230` | `eax` record, `ecx` unit | `xmm0` |
//! | `1ec5f0` | `eax` `&record` | `xmm0` |
//! | `1d35d0` | `eax` channel, `ecx` unit, `ebx` weight, `esi` unit, `edi` channel, stack: weight; `ret 4` | |
//! | `17ca10` | `eax` 1, `esi` element, `xmm0` | `xmm0` |
//! | `ba160` | `eax` object, stack: `&matrix`; `ret 4` | the matrix |
//! | `1cdcd0` | `edi` block, `ebx`, `esi`, stack: `&position`, `&look`; `ret 8` | `al` |
//! | `1d5120` | `eax` byte, `ecx` unit, `edx` record, `ebx` object, `esi` body, `edi` table, stack: unit, record, 9, table, scale, `&out`; `ret 0x18` | `al`; the out byte |
//! | `1cb920` | `eax` block, `ebx` record, `esi` `06000542`, `edi` `&word` | `al` |

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Regs, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::biped::{movement_callees as mc, place, queries, seat, state1, turn};
use sim_objects::xmm::Xmm;

use crate::sim_damage_appliers::callees::Rt;

/// The label of the entries.
pub const LABEL: &str = "biped callees: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 12] = [
    &points::BIPED_SEAT_UPDATE,
    &points::BIPED_SEAT_EXIT,
    &points::BIPED_STATE3_TURN,
    &points::BIPED_POST_STATE,
    &points::BIPED_ROOT_SCALE,
    &points::BIPED_ANIMATION_START,
    &points::BIPED_STATE1_PERIODIC,
    &points::BIPED_STATE1_TICK,
    &points::BIPED_CROUCH_GATE,
    &points::BIPED_MOVEMENT_VECTORS,
    &points::BIPED_CROUCH_WALK,
    &points::BIPED_STATE_RECORD,
];

/// The guest functions the kernels call, declared so the lift keeps them.
pub(crate) const CALLS: &[u32] = &[
    seat::callee::WORLD_POSITION,
    seat::callee::SWEEP,
    seat::callee::NORMALIZE,
    seat::callee::LENGTH,
    seat::callee::SEAT_EVENT,
    seat::callee::ROOT_VELOCITY,
    seat::callee::CROUCH_HEIGHT,
    seat::callee::SUPPORT_VELOCITY,
    seat::callee::PLAYER_DROP,
    seat::callee::DAMAGE_INIT,
    seat::callee::DAMAGE_OWNER,
    seat::callee::DAMAGE_SEND,
    seat::callee::KEEP,
    seat::callee::DELETE,
    turn::callee::NORMALIZE,
    queries::callee::FADE,
    state1::callee::POSITION,
    state1::callee::UNIT_RELEASE,
    state1::callee::REQUEST,
    place::callee::SELECT,
    place::callee::TRY,
    place::callee::APPLY,
    state1::callee::UNIT_RESET,
    state1::callee::RECORD_WEIGHT,
    state1::callee::FADE,
    state1::callee::CHANNEL_WEIGHT,
    mc::callee::CURVE,
    mc::callee::WORLD_MATRIX,
    mc::callee::BLOCK_FRAME,
    mc::callee::WALK,
    mc::callee::BLOCK_HAS,
];

/// `e3380 (object: stack 0)`; `ret 4`.
pub async fn seat_update(cx: Cx) -> EntryResult {
    let esp = cx.entry().esp;
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx, esp);
    seat::seat_update(&mut rt, esp, object).await;
    Ok(Ret::new(0, 4))
}

/// `e3700 (object: eax)`, under the tick's jetpack cheat (`sim_game::cheats`).
pub async fn seat_exit(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    seat::seat_exit(&mut rt, e.esp, e.eax, sim_game::cheats::active().jetpack).await;
    Ok(Ret::new(0, 0))
}

/// `e3910 (object: eax)`.
pub async fn state3_turn(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    turn::state3_turn(&mut rt, e.esp, e.eax).await;
    Ok(Ret::new(0, 0))
}

/// `113e40 (object: eax) -> eax`.
pub async fn post_state(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let answer = queries::post_state(&mut rt, e.eax).await;
    Ok(Ret::new(u32::from(answer), 0))
}

/// `e1670 (object: eax) -> xmm0`.
pub async fn root_scale(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let scale = queries::root_scale(&mut rt, e.eax).await;
    Ok(Ret::new(0, 0).with_xmm0(scale))
}

/// `xmm0` and `xmm3..xmm7` as the caller left them, for the kernels that
/// carry retail's SSE registers.
fn xmm_of(e: &Regs) -> Xmm {
    let mut x = Xmm::new();
    x.r[0] = f32::from_bits(e.xmm0 as u32);
    for (i, v) in e.xmm_hi.iter().enumerate() {
        x.r[3 + i] = f32::from_bits(*v as u32);
    }
    x
}

/// `e16b0 (object: stack 0) -> al`; `ret 4`.
pub async fn animation_start(cx: Cx) -> EntryResult {
    let esp = cx.entry().esp;
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx, esp);
    let al = state1::animation_start(&mut rt, esp, object).await;
    Ok(Ret::new(u32::from(al), 4))
}

/// `e1a80 (object: eax)`.
pub async fn state1_periodic(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    state1::periodic(&mut rt, e.esp, e.eax).await;
    Ok(Ret::new(0, 0))
}

/// `e0e00 (object: eax)`.
pub async fn state1_tick(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    state1::tick(&mut rt, e.esp, e.eax).await;
    Ok(Ret::new(0, 0))
}

/// `e1b60 (object: edi, position, weight: stack) -> eax`; `ret 8`.
pub async fn state1_place(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (position, weight) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp);
    let eax = place::place(&mut rt, e.esp, e.edi, e.ebx, e.esi, position, weight).await;
    Ok(Ret::new(eax, 8))
}

/// `dfa60 (object: eax) -> xmm0`.
pub async fn crouch_gate(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let mut x = xmm_of(&e);
    mc::crouch_gate(&mut rt, e.esp, e.eax, &mut x).await;
    Ok(Ret::new(0, 0).with_xmm0(x.r[0]))
}

/// `e59e0 (object: eax, look: ebx, position: esi)`.
pub async fn movement_vectors(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let mut x = xmm_of(&e);
    mc::vectors(&mut rt, e.esp, e.eax, e.ebx, e.esi, &mut x).await;
    Ok(Ret::new(0, 0))
}

/// `e0c70 (word: ecx, object: ebx)`.
pub async fn crouch_walk(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let mut x = xmm_of(&e);
    mc::crouch_walk(&mut rt, e.esp, e.ecx, e.ebx, &mut x).await;
    Ok(Ret::new(0, 0))
}

/// `e2e90 (object: eax, record: ebx, word: edi, kind, byte, out: stack)`;
/// `ret 0xc`.
pub async fn state_record(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (kind, byte, out) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp);
    let mut x = xmm_of(&e);
    mc::state_record(&mut rt, e.esp, e.eax, e.ebx, e.edi, kind, byte, out, &mut x).await;
    Ok(Ret::new(0, 12))
}

/// No arm runs a guest body: [`REPLACED`]'s lifted code is left out.
pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::BIPED_SEAT_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(seat_update(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_SEAT_EXIT, LABEL, |cx| -> EntryFuture { Box::pin(seat_exit(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_STATE3_TURN, LABEL, |cx| -> EntryFuture { Box::pin(state3_turn(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_POST_STATE, LABEL, |cx| -> EntryFuture { Box::pin(post_state(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_ROOT_SCALE, LABEL, |cx| -> EntryFuture { Box::pin(root_scale(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_ANIMATION_START, LABEL, |cx| -> EntryFuture { Box::pin(animation_start(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_STATE1_PERIODIC, LABEL, |cx| -> EntryFuture { Box::pin(state1_periodic(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_STATE1_TICK, LABEL, |cx| -> EntryFuture { Box::pin(state1_tick(cx)) }).replaces_guest();
    // Not in `REPLACED`, so `typed_entries::label` does not name it.
    b.raw().implement_async(&points::BIPED_STATE1_PLACE, LABEL, |cx| -> EntryFuture { Box::pin(state1_place(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_CROUCH_GATE, LABEL, |cx| -> EntryFuture { Box::pin(crouch_gate(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_MOVEMENT_VECTORS, LABEL, |cx| -> EntryFuture { Box::pin(movement_vectors(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_CROUCH_WALK, LABEL, |cx| -> EntryFuture { Box::pin(crouch_walk(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_STATE_RECORD, LABEL, |cx| -> EntryFuture { Box::pin(state_record(cx)) }).replaces_guest();
}
