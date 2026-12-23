//! The pure leaves of the players phases that work on the stores: `162c50`
//! ([`spectate`]), the co-op trio `138820` ([`coop_game`]), `1388a0`
//! ([`coop_respawns`]) and `14cd80` ([`coop_start`]), the respawn timer and
//! the pick, and `fistp`. Each is read from `h2 disasm`.

use sim_objects::{ObjectCore, UnitPart};
use sim_world::{Handle, Rng};

use super::{Env, NONE, Stores, put, u32_at};

/// `fld dword; fistp dword` under the tick's x87 control word (`_controlfp`
/// at the tick's start masks every exception and rounds to nearest): the
/// `f32` widens exactly, rounds half to even, and a NaN or a result out of
/// `i32` range stores the integer indefinite `0x80000000`.
pub fn fistp(v: f32) -> i32 {
    let r = v.round_ties_even();
    if (-2147483648.0..2147483648.0).contains(&r) {
        r as i32
    } else {
        i32::MIN
    }
}

/// `b7360`: marks the unit's object header (flags `+2` bit 1) and every
/// parent above it (the body's `+0x14`, to -1). A unit that is none, is not
/// an object or is already marked is left; the walk does not re-test its
/// parents, as the guest's does not. A cycle ends the walk after the
/// table's size.
pub fn flag_unit(st: &mut Stores<'_>, unit: u32) {
    if unit == NONE || st.object(unit).is_none_or(|o| o.flags & 2 != 0) {
        return;
    }
    let (mut at, mut steps, cap) = (unit, 0u32, st.objects.capacity());
    while let Some(o) = st.object_mut(at) {
        o.flags |= 2;
        let up = u32_at(&o.body, 0x14).unwrap_or(NONE);
        steps += 1;
        if up == NONE || steps > cap {
            break;
        }
        at = up;
    }
}

/// The respawn timer: `[E+0x1bc]` and the tick rate `(i16) [[0x510c54]+2]`
/// as the guest's `cvtsi2ss`/`mulss`/`fistp`.
pub fn respawn_timer(delay: i32, rate: i16) -> i32 {
    fistp(delay as f32 * f32::from(rate))
}

/// The pick among `n` candidates: one draw of the World's stream, `(s >> 16)
/// % n`, for more than one; for one or none no draw is made.
pub fn pick(rng: &mut Rng, n: u32) -> u32 {
    if n > 1 { (rng.next_u32() >> 16) % n } else { 0 }
}

/// `138820`: a campaign game (`[E+8]` 1) with `[E+0x134]` set.
pub fn coop_game(env: &Env) -> bool {
    env.mode == 1 && env.coop
}

/// `1388a0`: true outside a campaign game; in one, false with `[0x4f55e7]`
/// set or the difficulty word at 3.
pub fn coop_respawns(env: &Env) -> bool {
    if env.mode != 1 {
        return true;
    }
    if env.no_coop_respawn {
        return false;
    }
    env.difficulty != 3
}

/// `14cd80`: the co-op respawn starts once. With `[G+0x9e]` clear it sets
/// it, clears `[G+0x9f]` and puts `fistp((i16) rate * [0x45dbd4])` at
/// `[G+0xa0]`.
pub fn coop_start(globals: &mut [u8], env: &Env) {
    if globals.get(0x9e).copied().unwrap_or(1) != 0 {
        return;
    }
    let ticks = fistp(f32::from(env.rate) * env.coop_delay);
    put(globals, 0x9e, &[1]);
    put(globals, 0x9f, &[0]);
    put(globals, 0xa0, &ticks.to_le_bytes());
}

/// `162c50` (the player; the out slot is the answer): a player with no unit
/// whose spectated player `+0x1b0` is live, flagged `+0xc4`, with no local
/// user and `+2` bit 1 clear. The first such tick sets `+2` bit 12 and
/// stamps `+0x190` with the tick; while fewer than `10 * rate` ticks have
/// passed it answers the spectated handle. Any other shape clears bit 12
/// (`+3` bit 4) and the stamp and answers none; the wait run out answers
/// none and keeps both.
pub fn spectate(st: &mut Stores, env: &Env, player: Handle) -> Option<u32> {
    let (unit, target) = {
        let p = st.player(player)?;
        (p.u32_at(0x2c), p.u32_at(0x1b0))
    };
    let found = unit == NONE
        && target != NONE
        && st
            .player(Handle::from_raw(target))
            .is_some_and(|t| t.u8_at(0xc4) != 0 && t.u16_at(0x28) == 0xffff && t.u8_at(2) & 2 == 0);
    let p = st.player_mut(player)?;
    if !found {
        p.set_u8(3, p.u8_at(3) & 0xef);
        p.set_u32(0x190, 0);
        return None;
    }
    let wait = i32::from(env.rate).wrapping_mul(10);
    let word = p.u16_at(2);
    if word & 0x1000 == 0 {
        p.set_u16(2, word | 0x1000);
        p.set_u32(0x190, env.tick);
    }
    let since = env.tick.wrapping_sub(p.u32_at(0x190)) as i32;
    if since >= wait {
        return None;
    }
    Some(target)
}

/// Advance the signed camouflage timer. Report the controlled unit when camouflage
/// expires. The caller applies that expiry before advancing the second timer.
pub fn advance_camo_timer(st: &mut Stores<'_>, player: Handle) -> Option<u32> {
    let player = st.player_mut(player).expect("player timers require a live player");
    let remaining = player.camo_timer();
    if remaining <= 0 {
        return None;
    }
    player.set_camo_timer(remaining - 1);
    (remaining == 1).then(|| player.unit())
}

/// Apply the camouflage expiry and return the replication entity to mark.
pub fn expire_camouflage(st: &mut Stores<'_>, unit: u32, fade_rate: f32) -> Option<u32> {
    let unit = st.object_mut(unit).expect("camouflage expiry requires a live unit");
    let flags = unit.unit_field(UnitPart::FLAGS);
    unit.set_unit_field(UnitPart::FLAGS, flags & !((1 << 3) | (1 << 4)));
    unit.set_unit_field(UnitPart::CAMO_RATE, fade_rate);
    let entity = unit.field(ObjectCore::ENTITY);
    (entity != NONE).then_some(entity)
}

/// Advance the second signed timer. Its expiry has no side effects.
pub fn advance_secondary_timer(st: &mut Stores<'_>, player: Handle) {
    let player = st.player_mut(player).expect("player timers require a live player");
    let remaining = player.secondary_timer();
    if remaining > 0 {
        player.set_secondary_timer(remaining - 1);
    }
}

/// Release a player's unit with a neutral control packet. Its three desired
/// directions are carried unchanged through the packet and grant no new aim.
pub fn neutral_unit(st: &mut Stores<'_>, handle: u32) {
    let unit = st.object_mut(handle).expect("neutral control requires a live unit");
    unit.set_unit_field(UnitPart::THROTTLE, [0.0; 3]);
    unit.set_unit_field(UnitPart::WEAPON_VALUE, [0.0; 2]);
    unit.set_unit_field(UnitPart::CONTROL_ANIMATION, 0);
    if unit.unit_field(UnitPart::WEAPON_REQUEST) == [-1, -1] {
        unit.set_unit_field(UnitPart::HELD_LAST, [-1, -1]);
    }
    unit.set_unit_field(UnitPart::ZOOM_LEVEL_WANT, -1);
    unit.set_unit_field(UnitPart::CONTROL_FLAGS, 0);
    unit.set_unit_field(UnitPart::CONTROL_HEADER, 0x0600_0086);
    unit.set_unit_field(UnitPart::CONTROL_GAZE, [0.0; 3]);
    unit.set_unit_field(UnitPart::SHOT_ASSIST_TARGET, guest_layout::Datum(NONE));
    unit.set_unit_field(UnitPart::CONTROL_AIM_ASSIST, [NONE, NONE, 0, 0, 0, 0]);
    unit.set_unit_field(UnitPart::SHOT_ASSIST_SCORE, 0.0);
    unit.set_unit_field(UnitPart::CONTROL_AIM_ASSIST_TAIL, 0);
}
