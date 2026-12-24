//! The update (lane 1): the tick row `1c83c0` and the first system `1c81c0`.
//! The order of the systems is the guest's (`engine/src/ai_update.rs`).

use sim_objects::ObjectCore;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::fp;
use crate::foreign;
use crate::x;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1c81c0, "update::player_slots"),
    (0x1c83c0, "update::ai_update"),
];

/// Functions of this module called from outside the AI: the tick row. Not marked
/// `replaces_guest`, and not installed as a hook: the AI row owns `1c83c0`
/// (`engine/src/ai_update/row.rs`); lanes 2 to 6's functions that are not ported are guest
/// callouts (docs/engine/sim-ai/ai-port-plan.md, "How `x::` is bound").
pub const ENTRIES: &[Entry] = &[Entry::new(
    0x1c83c0,
    crate::entry::Sig::new(&[], 0, crate::entry::RetKind::None),
    thunk_1c83c0,
)];

fn thunk_1c83c0<'a>(
    cx: &'a mut AiCx<'_>,
    _: &'a crate::entry::Args,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = crate::entry::Ret> + Send + 'a>> {
    Box::pin(async move {
        ai_update(cx).await;
        crate::entry::Ret::none()
    })
}

/// `1c83c0` (`AI_UPDATE`), tick row 3: nothing when AI is disabled or this
/// machine is a client; the teardown once when AI goes off; otherwise the six
/// systems in retail order and the "ran" byte.
pub async fn ai_update(cx: &mut AiCx<'_>) {
    if crate::lifecycle::walkthrough() || cx.ai.globals.enabled() == 0 {
        return;
    }
    if cx.is_client() {
        return;
    }
    if cx.ai.globals.on() == 0 {
        if cx.ai.globals.ran() != 0 {
            crate::actors::teardown(cx).await;
            cx.ai.globals.set_ran(0);
        }
        return;
    }
    player_slots(cx).await;
    // `ax = countdown; test ax,ax; jle; dec`: spent one a tick when positive.
    let left = cx.ai.globals.countdown();
    if left > 0 {
        cx.ai.globals.set_countdown(left - 1);
    }
    x::ai::squads_update(cx).await;
    x::ai::clumps_update(cx).await;
    crate::actors::actors_update(cx).await;
    x::ai::ai_dialogue_queue_update(cx).await;
    crate::flocks::flocks_update(cx).await;
    cx.ai.globals.set_ran(1);
}

/// `1c81c0`, the first system: for each player slot (retail counts its block's two, `1c81cd`: `mov [esp+0x14], 2`; here every
/// slot of the store, after the slots of the store's own forget a player who has left), drop
/// the object the player was near once it is 3 world units away for the timer's
/// length, and tell a player in a vehicle when it flips (`20ba60` with `0x55`)
/// or lands upright again (`0x57`).
pub async fn player_slots(cx: &mut AiCx<'_>) {
    crate::notices::forget_departed_players(cx);
    for i in 0..cx.ai.player_slot_count() {
        let mut s = cx.ai.player_slot(i);
        if s.player() == NONE {
            continue;
        }
        let player_unit = cx.player(s.player()).unit();
        if player_unit == NONE {
            continue;
        }
        let unit = cx.obj(player_unit).clone();
        let timer = s.near_timer();
        if timer > 0 && s.near_object() != NONE {
            let other = cx.obj(s.near_object()).field(ObjectCore::BOUND_CENTER);
            let radius = cx.obj(s.near_object()).field(ObjectCore::BOUND_RADIUS);
            let mine = unit.field(ObjectCore::BOUND_CENTER);
            let fpu = fp::x87();
            let d = |a: f32, b: f32| fpu.sub(fp::ld(&fpu, a), fp::ld(&fpu, b));
            let dist = fp::length3(&fpu, d(other[0], mine[0]), d(other[1], mine[1]), d(other[2], mine[2]));
            let gap = fpu.sub(dist, fp::ld(&fpu, radius));
            // `fld [45dbd4]` (3.0); `fcomip`; `ja` keeps the timer.
            if !fp::above(&fpu, fp::ld(&fpu, 3.0), gap) {
                let left = timer.wrapping_sub(1);
                s.set_near_timer(left);
                if left <= 0 {
                    s.set_near_object(NONE);
                    s.set_near_word(-1);
                    s.set_near_timer(0);
                }
            }
        } else {
            s.set_near_timer(0);
        }

        let seat = unit.field(foreign::UNIT_SEAT);
        let parent = unit.field(ObjectCore::PARENT).0;
        if seat == -1 || cx.obj(parent).kind != 1 {
            s.set_seat_state(0);
            s.set_flipped_notice(0);
            cx.ai.set_player_slot(i, &s);
            continue;
        }
        let vehicle = cx.obj(parent).clone();
        let mut up = [0f32; 3];
        let mut forward = [0f32; 3];
        x::obj::object_get_orientation(cx, parent, Some(&mut forward), Some(&mut up)).await;
        let up_z = up[2];
        if vehicle.field(foreign::VEHICLE_CARRIER) == player_unit {
            let live = vehicle.field(foreign::VEHICLE_SECOND) != 0;
            if live && i16::from(s.seat_state()) > cx.tick.rate_hz as i16 && up_z > f32::from_bits(0x3f3504f3) {
                cx.ai.set_player_slot(i, &s);
                x::ai::ai_dialogue_event(cx, 0x55, player_unit, NONE, NONE, NONE, None).await;
                s = cx.ai.player_slot(i);
                s.set_seat_state(vehicle.field(foreign::VEHICLE_FIRST) as i8);
                cx.ai.set_player_slot(i, &s);
                continue;
            }
            if 0.0 > up_z && s.flipped_notice() == 0 {
                cx.ai.set_player_slot(i, &s);
                let r = x::ai::ai_dialogue_event(cx, 0x57, player_unit, NONE, NONE, NONE, None).await;
                s = cx.ai.player_slot(i);
                s.set_flipped_notice(r);
            }
        }
        s.set_seat_state(vehicle.field(foreign::VEHICLE_FIRST) as i8);
        cx.ai.set_player_slot(i, &s);
    }
}
