//! The barrel fire `104150` and its callee tree as typed entries
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), over
//! `sim_objects::weapon_fire`. Each is also what the lifted callers reach
//! through the hook.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `101f20` | `eax` weapon | `eax` the holder, or none |
//! | `101fb0` | `eax` weapon | `eax` the owner |
//! | `101690` | stack: weapon | `al` in its unit's hands |
//! | `106400` | `eax` weapon; stack: strict | `eax` |
//! | `106320` | `edi` record | `al` |
//! | `1039a0` | `eax` effect, `ecx` weapon; stack: instance, scale, extra | `eax` |
//! | `103a60` | `eax` weapon, `esi` effect | `eax` |
//! | `1055b0` | `eax` vector, `ecx` axis, `edx` index; stack: mode, scale, flags | the vector |
//! | `1058b0` | stack: weapon, state, force | `al` |
//! | `15cca0` | stack: object, byte | `eax` |
//! | `fa100` | `ecx` projectile | none |
//! | `109e00` | stack: object, out, flag | `al` |
//! | `d1490` | `eax` unit, `esi` weapon | `xmm0` |
//! | `cafc0` | `eax` out vector, `ecx` object | the vector |
//! | `1fddd0` | `eax` player, `edi` out, `edx` reference; stack: aim, angle, id | `al` |
//! | `1cd070` | `eax` word 3, `ecx` manager; stack: words 0 to 2, flags, setup | `al` |
//! | `105a80` | `eax` selector; stack: object, slot | none |
//! | `c8290` | `eax` direction, `ecx` position; stack: object, velocity, spread, project, aim, clip | the vectors |
//! | `104150` | stack: weapon, barrel word | none |
//! | `1008f0` | `eax` index; stack: object, skip byte | `eax` the rounds |
//! | `100b80` | `eax` index; stack: object, amount | `al` taken |
//! | `103a90`, `103b10`, `103b70`, `103bd0`, `105740`, `105800`, `105840` | the state callees (`states_entries`) | |
//! | `102d60`, `102e10`, `102f10`, `103dd0`, `104030`, `103c40`, `1023d0` | the trigger and barrel callees (`trigger_entries`) | |
//! | `1027b0`, `102100`, `fdd50` | the input, gate and magazine tick callees (`callee_entries`) | |
//! | `102f70`, `106280`, `1061c0`, `105fa0`, `103ce0`, `103e60`, `103f60` | the holder, fire and counter callees (`callee_entries`) | |
//! | `102fb0`, `ba7f0` | the trigger step and the overheat effect (`callee_entries`) | |
//! | `fdc70`, `102c60`, `105be0`, `105dd0` | the magazine notice and finish, the graph reset and the animation event's sound (`callee_entries`) | |
//!
//! The guest callees they run are the typed lookup `badc0` and the unit's
//! `cd660` and `cbd50`.

use engine::animation_manager::{self as anim};
use guest_layout::Datum;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::weapon_fire::effects::{self, StartArgs};
use sim_objects::weapon_fire::{callee, aim_source, ammo, barrel as barrel_kernel, slot as slot_kernel, eye as eye_kernel, leaves, magazine, origin, overheat, owner as owner_kernel, ready, shots, spread, start, state, states, step, support, triggers};

use crate::sim_damage_appliers::callees::Rt;

/// A tick-admitted offhand aim, tied to local user 0's exact unit and left
/// weapon. It is host input and is cleared by the hand-aim tick when its
/// gates close.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OffhandAim {
    pub unit: u32,
    pub weapon: u32,
    pub direction: [f32; 3],
}

static OFFHAND_AIM: std::sync::Mutex<Option<OffhandAim>> = std::sync::Mutex::new(None);

/// Publishes the currently admitted local offhand aim, or clears it.
pub fn set_offhand_aim(aim: Option<OffhandAim>) {
    *OFFHAND_AIM.lock().unwrap_or_else(|e| e.into_inner()) = aim;
}

/// The aim applies only to the exact unit and weapon that were admitted.
pub fn offhand_aim_for(unit: u32, weapon: u32) -> Option<[f32; 3]> {
    let aim = *OFFHAND_AIM.lock().unwrap_or_else(|e| e.into_inner());
    aim.filter(|a| a.unit == unit && a.weapon == weapon).map(|a| a.direction)
}

/// The label of the entries.
pub const LABEL: &str = "weapon fire: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 53] = [
    &points::WEAPON_HELD_BY,
    &points::WEAPON_OWNER,
    &points::WEAPON_IN_HANDS,
    &points::WEAPON_ENTRY_SHAPE,
    &points::WEAPON_SEAT_TEST,
    &points::WEAPON_START_EFFECT,
    &points::WEAPON_HOLDER_EFFECT,
    &points::WEAPON_SPREAD_ROTATE,
    &points::WEAPON_SET_STATE,
    &points::WEAPON_SHOT_RECORD,
    &points::BARREL_PROJECTILE,
    &points::OBJECT_SUPPORT_VELOCITY,
    &points::WEAPON_CHARGE,
    &points::UNIT_EYE_POSITION,
    &points::WEAPON_SHOT_ORIGIN,
    &points::WEAPON_AIM_SOURCE,
    &points::WEAPON_SLOT_INSTALL,
    &points::WEAPON_FIRE,
    &points::WEAPON_AMMO_TOTAL,
    &points::WEAPON_AMMO_TAKE,
    &points::WEAPON_CAN_FIRE,
    &points::WEAPON_TRIGGER_MARK_3,
    &points::WEAPON_TRIGGER_MARK_7,
    &points::WEAPON_TRIGGER_MARK_6,
    &points::WEAPON_FLASH,
    &points::WEAPON_RESET_STATE,
    &points::WEAPON_IDLE_EFFECT,
    &points::WEAPON_TRIGGER_ARM,
    &points::WEAPON_TRIGGER_RELEASE,
    &points::WEAPON_TRIGGER_DISPATCH,
    &points::WEAPON_BARREL_CLEAR,
    &points::WEAPON_DESTROY,
    &points::WEAPON_TRIGGER_CHARGE,
    &points::WEAPON_BARREL_MAGAZINE,
    &points::WEAPON_STOP,
    &points::WEAPON_OWNER_TEST,
    &points::WEAPON_OWNER_LINK,
    &points::WEAPON_FEEDBACK,
    &points::WEAPON_TRIGGER_FIRE,
    &points::WEAPON_BARREL_RECOVER,
    &points::WEAPON_BARREL_DRAIN,
    &points::WEAPON_READY,
    &points::WEAPON_DETACHED,
    &points::WEAPON_START,
    &points::WEAPON_INPUTS,
    &points::WEAPON_BARREL_GATE,
    &points::WEAPON_MAGAZINE_TICK,
    &points::WEAPON_TRIGGER_STEP,
    &points::WEAPON_OVERHEAT_EFFECT,
    &points::WEAPON_MAGAZINE_NOTICE,
    &points::WEAPON_MAGAZINE_FINISH,
    &points::WEAPON_READY_RESET,
    &points::WEAPON_READY_SOUND,
];

/// The guest callees the entries run, declared so the lift keeps them. The
/// holder `101ec0` (`sim_weapon_leaves`) and the unit action `e68c0`
/// (`sim_biped`) are typed entries, reached through their hooks, so they
/// are not listed; nor are the module's own entries (the magazine notice
/// `fdc70` and finish `102c60`, the graph reset `105be0` and the event
/// callback `105dd0` among them).
pub const GUEST_CALLS: &[u32] = &[
    callee::GET_TYPED,
    callee::UNIT_CAN_ACT,
    callee::UNIT_SLOT_WEAPON,
    callee::EFFECT_PROBE,
    callee::EFFECT_SPAWN,
    callee::HOLDER_SPAWN,
    callee::SOUND_START,
    callee::MARK_CHANGED,
    callee::ANIMATION_START,
    callee::HOLDER_NOTICE,
    callee::SHOT_CODE,
    callee::SHOT_TELL,
    states::callee::TRIGGER_NOTICE,
    triggers::callee::DELETE,
    eye_kernel::callee::CROSS,
    eye_kernel::callee::EYE_SHIFT,
    eye_kernel::callee::NORMALIZE,
    eye_kernel::callee::CHILD_POSITION,
    eye_kernel::callee::QUERY,
    eye_kernel::callee::MARKER,
    aim_source::callee::PLAYER_AIM,
    slot_kernel::callee::CODE_SELECTOR,
    slot_kernel::callee::SELECTOR_TIME,
    anim::SELECT_ACTION,
    anim::FIND_TRANSITION,
    anim::FIND_OVERLAY,
    anim::REARM_OVERLAY,
    anim::STATE_PREDICT,
    anim::RESOLVE_ELEMENT,
    anim::PRELOAD,
    anim::REMAP_CLIP,
    origin::callee::CARRIER,
    origin::callee::SEGMENT_CLIP,
    origin::callee::ROOT_VELOCITY,
    ammo::callee::SOURCE_TEST,
    barrel_kernel::call::PLACEMENT_INIT,
    barrel_kernel::call::OBJECT_CREATE,
    barrel_kernel::call::OBJECT_ENROLL,
    barrel_kernel::call::NODE_TABLE,
    barrel_kernel::call::NODE_POINT,
    barrel_kernel::call::LOCATION_INIT,
    barrel_kernel::call::DAMAGE_PREPARE,
    barrel_kernel::call::SHOT_NOTICE,
    barrel_kernel::call::SEAT_SHOT_AIM,
    owner_kernel::callee::OWNER_LOOKUP,
    owner_kernel::callee::NOTIFY_SEAT_OF,
    owner_kernel::callee::NOTIFY_FEEDBACK,
    ready::callee::INIT_A,
    ready::callee::FIND_GRAPH,
    ready::callee::INIT_B,
    ready::callee::FIND_ACTION,
    ready::callee::SET_RATE,
    ready::callee::RUN,
    ready::callee::RELEASE_A,
    start::callee::MODE_GATE,
    start::callee::IMPORT_FRACTION,
    start::callee::LOCATION_TEST,
    start::callee::FEEDBACK,
    start::callee::SLOT,
    magazine::callee::MARK,
    step::callee::OWNER_NOTICE,
    step::callee::HOLDER_NOTICE,
    step::callee::HEAT_CUE,
    step::callee::HOLDER_CUE,
    step::callee::HOLDER_UNIT,
    step::callee::UNIT_EFFECT,
    step::callee::FADE_CURVE,
    step::callee::PLAYER_LOOK,
    step::callee::MARKER_EFFECT,
    overheat::callee::EFFECT_START,
    overheat::callee::EFFECT_FLAG,
    overheat::callee::EFFECT_SEND,
];

/// How far below the entry's `ESP` the small kernels keep their frame.
const SMALL_FRAME: u32 = 0x40;

/// `101f20 (eax: weapon) -> eax`.
pub async fn held_by(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let rt = Rt::new(&cx, e.esp);
    Ok(Ret::new(leaves::held_by(&rt, Datum(e.eax)), 0))
}

/// `101fb0 (eax: weapon) -> eax`.
pub async fn owner(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = leaves::owner(&mut rt, Datum(e.eax)).await;
    Ok(Ret::new(eax, 0))
}

/// `101690 (stack: weapon) -> al`; `ret 4`.
pub async fn in_hands(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let weapon = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let ok = leaves::in_hands(&mut rt, Datum(weapon)).await;
    Ok(Ret::new(u32::from(ok), 4))
}

/// `106400 (eax: weapon; stack: strict byte) -> eax`; `ret 4`.
pub async fn entry_shape(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let strict = cx.arg(0)? as u8;
    let rt = Rt::new(&cx, e.esp);
    Ok(Ret::new(leaves::entry_shape(&rt, Datum(e.eax), strict), 4))
}

/// `106320 (edi: record) -> al`.
pub async fn seat_test(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let ok = leaves::seat_test(&mut rt, e.edi).await;
    Ok(Ret::new(u32::from(ok), 0))
}

/// `1039a0 (eax: effect, ecx: weapon; stack: instance, scale, extra) -> eax`;
/// `ret 0c`.
pub async fn start_effect(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let args = StartArgs { instance: cx.arg(0)?, scale: cx.arg(1)?, extra: cx.arg(2)? };
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = effects::start_effect(&mut rt, e.eax, e.ecx, args).await;
    Ok(Ret::new(eax, 12))
}

/// `103a60 (eax: weapon, esi: effect) -> eax`.
pub async fn holder_effect(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = effects::holder_effect(&mut rt, e.eax, e.esi).await;
    Ok(Ret::new(eax, 0))
}

/// `1055b0 (vector: eax, axis: ecx, index: edx; stack: mode, scale, flags)`;
/// `ret 0c`. `eax` is unchanged.
pub async fn spread_rotate(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (mode, scale, flags) = (cx.arg(0)? as u16, f32::from_bits(cx.arg(1)?), cx.arg(2)? as u8);
    let mut rt = Rt::new(&cx, e.esp);
    spread::rotate(&mut rt, e.eax, e.ecx, e.edx, mode, scale, flags);
    Ok(Ret::new(e.eax, 12))
}

/// `1058b0 (stack: weapon, state, force byte) -> al`; `ret 0c`.
pub async fn set_state(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (weapon, new, force) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)? as u8);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let ok = state::set_state(&mut rt, weapon, new, force).await;
    Ok(Ret::new(u32::from(ok), 12))
}

/// `fa100 (ecx: projectile)`. `eax` is the step's, or the body.
pub async fn barrel_projectile(cx: Cx) -> EntryResult {
    let e = cx.entry();
    // The vector copy lies below the entry's `esp`; guest calls go below it.
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(0xc));
    let eax = shots::barrel_projectile(&mut rt, e.ecx, e.esp).await;
    Ok(Ret::new(eax, 0))
}

/// `15cca0 (stack: object, byte) -> eax`; `ret 8`.
pub async fn shot_record(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, byte) = (cx.arg(0)?, cx.arg(1)? as u8);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let eax = shots::shot_record(&mut rt, object, byte).await;
    Ok(Ret::new(eax, 8))
}

/// `109e00 (stack: object, out, flag byte) -> al`; `ret 0c`.
pub async fn support_velocity(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, out, flag) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)? as u8);
    // The position's out vector lies in the entry's frame; the frame is 0x24 bytes.
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(0x24));
    let ok = support::support_velocity(&mut rt, e.esp, object, out, flag).await;
    Ok(Ret::new(u32::from(ok), 12))
}

/// `d1490 (eax: unit, esi: weapon) -> xmm0`. `eax` is whatever the last
/// instruction left, which no caller reads.
pub async fn charge(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let rt = Rt::new(&cx, e.esp);
    let fraction = leaves::charge(&rt, e.eax, e.esi);
    Ok(Ret::new(e.eax, 0).with_xmm0(fraction))
}

/// `cafc0 (eax: out vector, ecx: object)`. `eax` is the vector's address.
pub async fn eye(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(eye_kernel::FRAME));
    eye_kernel::eye(&mut rt, e.esp, e.eax, e.ecx).await;
    Ok(Ret::new(e.eax, 0))
}

/// `c8290 (eax: direction, ecx: position; stack: object, velocity, spread,
/// project, aim, clip) -> eax`; `ret 18`. `eax` is the last callee's.
pub async fn shot_origin(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let a = origin::Args {
        object: cx.arg(0)?,
        velocity: cx.arg(1)?,
        spread: cx.arg(2)?,
        project: cx.arg(3)? as u8,
        aim: cx.arg(4)? as u8,
        clip: cx.arg(5)? as u8,
    };
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(origin::FRAME));
    origin::shot_origin(&mut rt, e.esp, e.eax, e.ecx, a).await;
    Ok(Ret::new(e.eax, 24))
}

/// `1fddd0 (eax: player, edi: out, edx: reference; stack: aim, angle, id) -> al`;
/// `ret 0c`.
pub async fn aim_source(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let a = aim_source::Args { aim: cx.arg(0)?, angle: cx.arg(1)?, id: cx.arg(2)? };
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(aim_source::FRAME));
    let al = aim_source::aim_source(&mut rt, e.esp, e.eax, e.edi, e.edx, a).await;
    Ok(Ret::new(u32::from(al), 12))
}

/// `105a80 (eax: selector; stack: object, slot)`; `ret 8`. `eax` is the last
/// callee's, which no caller reads.
pub async fn slot_install(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, slot) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(slot_kernel::FRAME));
    slot_kernel::install_slot(&mut rt, e.esp, e.eax, object, slot).await;
    Ok(Ret::new(e.eax, 8))
}

/// `104150 (stack: weapon, barrel word)`; `ret 8`. `eax` is the last
/// callee's, which no caller reads.
pub async fn barrel_fire(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (weapon, barrel) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(barrel_kernel::FRAME));
    barrel_kernel::barrel_fire(&mut rt, e.esp, weapon, barrel).await;
    Ok(Ret::new(e.eax, 8))
}

/// `1008f0 (eax: index; stack: object, skip byte) -> eax`; `ret 8`.
pub async fn ammo_total(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, skip) = (cx.arg(0)?, cx.arg(1)? as u8);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let rounds = ammo::total(&mut rt, e.eax, object, skip).await;
    Ok(Ret::new(rounds, 8))
}

/// `100b80 (eax: index; stack: object, amount) -> al`; `ret 8`. The rest of
/// `eax` is the callee's, which no caller reads.
pub async fn ammo_take(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, amount) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp.wrapping_sub(SMALL_FRAME));
    let taken = ammo::take(&mut rt, e.eax, object, amount).await;
    Ok(Ret::new(u32::from(taken), 8))
}

mod states_entries;
pub use states_entries::*;
mod trigger_entries;
pub use trigger_entries::*;
mod callee_entries;
pub use callee_entries::*;

macro_rules! boxed {
    ($f:path) => {
        |cx: Cx| -> EntryFuture { Box::pin($f(cx)) }
    };
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::WEAPON_HELD_BY, LABEL, boxed!(held_by)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_OWNER, LABEL, boxed!(owner)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_IN_HANDS, LABEL, boxed!(in_hands)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_ENTRY_SHAPE, LABEL, boxed!(entry_shape)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_SEAT_TEST, LABEL, boxed!(seat_test)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_START_EFFECT, LABEL, boxed!(start_effect)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_HOLDER_EFFECT, LABEL, boxed!(holder_effect)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_SPREAD_ROTATE, LABEL, boxed!(spread_rotate)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_SET_STATE, LABEL, boxed!(set_state)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_SHOT_RECORD, LABEL, boxed!(shot_record)).replaces_guest();
    b.raw().implement_async(&points::BARREL_PROJECTILE, LABEL, boxed!(barrel_projectile)).replaces_guest();
    b.raw().implement_async(&points::OBJECT_SUPPORT_VELOCITY, LABEL, boxed!(support_velocity)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_CHARGE, LABEL, boxed!(charge)).replaces_guest();
    b.raw().implement_async(&points::UNIT_EYE_POSITION, LABEL, boxed!(eye)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_SHOT_ORIGIN, LABEL, boxed!(shot_origin)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_AIM_SOURCE, LABEL, boxed!(aim_source)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_SLOT_INSTALL, LABEL, boxed!(slot_install)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_FIRE, LABEL, boxed!(barrel_fire)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_AMMO_TOTAL, LABEL, boxed!(ammo_total)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_AMMO_TAKE, LABEL, boxed!(ammo_take)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_CAN_FIRE, LABEL, boxed!(can_fire)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_TRIGGER_MARK_3, LABEL, boxed!(mark_3)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_TRIGGER_MARK_7, LABEL, boxed!(mark_7)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_TRIGGER_MARK_6, LABEL, boxed!(mark_6)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_FLASH, LABEL, boxed!(flash)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_RESET_STATE, LABEL, boxed!(reset_state)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_IDLE_EFFECT, LABEL, boxed!(idle_effect)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_TRIGGER_ARM, LABEL, boxed!(trigger_arm)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_TRIGGER_RELEASE, LABEL, boxed!(trigger_release)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_TRIGGER_DISPATCH, LABEL, boxed!(trigger_dispatch)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_BARREL_CLEAR, LABEL, boxed!(barrel_clear)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_DESTROY, LABEL, boxed!(destroy)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_TRIGGER_CHARGE, LABEL, boxed!(trigger_charge)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_BARREL_MAGAZINE, LABEL, boxed!(barrel_magazine)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_STOP, LABEL, boxed!(weapon_stop)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_OWNER_TEST, LABEL, boxed!(owner_test)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_OWNER_LINK, LABEL, boxed!(owner_link)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_FEEDBACK, LABEL, boxed!(feedback)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_TRIGGER_FIRE, LABEL, boxed!(trigger_fire)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_BARREL_RECOVER, LABEL, boxed!(barrel_recover)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_BARREL_DRAIN, LABEL, boxed!(barrel_drain)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_READY, LABEL, boxed!(weapon_ready)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_DETACHED, LABEL, boxed!(weapon_detached)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_START, LABEL, boxed!(weapon_start)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_INPUTS, LABEL, boxed!(weapon_inputs)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_BARREL_GATE, LABEL, boxed!(barrel_gate)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_MAGAZINE_TICK, LABEL, boxed!(magazine_tick)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_TRIGGER_STEP, LABEL, boxed!(trigger_step)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_OVERHEAT_EFFECT, LABEL, boxed!(overheat_effect)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_MAGAZINE_NOTICE, LABEL, boxed!(magazine_notice)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_MAGAZINE_FINISH, LABEL, boxed!(magazine_finish)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_READY_RESET, LABEL, boxed!(ready_reset)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_READY_SOUND, LABEL, boxed!(ready_sound)).replaces_guest();
}

#[cfg(test)]
mod tests;
