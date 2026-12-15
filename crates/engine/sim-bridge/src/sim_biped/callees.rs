//! Five functions the biped update reaches as typed entries
//! (docs/engine/sim-world/sim-world-design.md, slice K3): the seat update
//! `e3380`, the seat exit `e3700`, the state 3 turn `e3910`, the post state
//! `113e40` and the root scale `e1670`, over `sim_objects::biped::{seat,
//! turn, queries}`. The biped host ([`super::BipedCalls`]) runs the first
//! four kernels directly; the entries answer the guest calls the vehicle
//! (`113e40`), unit (`e3700`) and pose (`e1670`) ports still make. Each runs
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
//!
//! `eax` after the first three is whatever their last callee left in
//! retail, which no caller reads; so is `e1670`'s.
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
//! | `10ee20` | `eax` -1, `ecx` block, `edx` the block's `+68` | `al` |
//! | `1ec640` | `eax` `&record` | `xmm0` |

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::biped::{queries, seat, turn};

use crate::sim_damage_appliers::callees::Rt;

/// The label of the entries.
pub const LABEL: &str = "biped callees: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 5] = [
    &points::BIPED_SEAT_UPDATE,
    &points::BIPED_SEAT_EXIT,
    &points::BIPED_STATE3_TURN,
    &points::BIPED_POST_STATE,
    &points::BIPED_ROOT_SCALE,
];

/// The guest functions the kernels call, declared so the lift keeps them.
pub(crate) const CALLS: &[u32] = &[
    seat::addr::WORLD_POSITION,
    seat::addr::SWEEP,
    seat::addr::NORMALIZE,
    seat::addr::LENGTH,
    seat::addr::SEAT_EVENT,
    seat::addr::ROOT_VELOCITY,
    seat::addr::CROUCH_HEIGHT,
    seat::addr::SUPPORT_VELOCITY,
    seat::addr::PLAYER_DROP,
    seat::addr::DAMAGE_INIT,
    seat::addr::DAMAGE_OWNER,
    seat::addr::DAMAGE_SEND,
    seat::addr::KEEP,
    seat::addr::DELETE,
    turn::addr::NORMALIZE,
    queries::addr::BLOCK_BUSY,
    queries::addr::FADE,
];

/// `e3380 (object: stack 0)`; `ret 4`.
pub async fn seat_update(cx: Cx) -> EntryResult {
    let esp = cx.entry().esp;
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx, esp);
    seat::seat_update(&mut rt, esp, object).await;
    Ok(Ret::new(0, 4))
}

/// `e3700 (object: eax)`.
pub async fn seat_exit(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    seat::seat_exit(&mut rt, e.esp, e.eax).await;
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

/// No arm runs a guest body: [`REPLACED`]'s lifted code is left out.
pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::BIPED_SEAT_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(seat_update(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_SEAT_EXIT, LABEL, |cx| -> EntryFuture { Box::pin(seat_exit(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_STATE3_TURN, LABEL, |cx| -> EntryFuture { Box::pin(state3_turn(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_POST_STATE, LABEL, |cx| -> EntryFuture { Box::pin(post_state(cx)) }).replaces_guest();
    b.raw().implement_async(&points::BIPED_ROOT_SCALE, LABEL, |cx| -> EntryFuture { Box::pin(root_scale(cx)) }).replaces_guest();
}
