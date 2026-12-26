//! Clumps, queries (lane 18): `26b630` to `26bfa0`, less `26b7a0` and `26b230` (`perception`) and `26be90`
//! (`perception`, private).
//!
//! The functions of `26b660` to `26b750` are the callbacks of the table at `0x470fb4`: each takes three stack
//! words, `ret 0xc`, and a guest block of the table's entry in the third (the first two of `26b660` are the
//! clump and the entry). The callbacks that return a word return `ax`: the rest of `eax` is whatever the body
//! held, so the Rust return is the word.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::immediate_pathfinding::{PathfindingObjects, has_immediate_place};
use crate::l2::{self, NONE};
use crate::path::gm::r32;
use crate::x;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x26b630, "clumps::queries::clump_state_idle_next_state"),
    (0x26b660, "clumps::queries::clump_state_postcombat_next_state"),
    (0x26b6b0, "clumps::queries::clump_state_searching_next_state"),
    (0x26b6e0, "clumps::queries::clump_state_searching_override"),
    (0x26b700, "clumps::queries::clump_state_attacking_next_state"),
    (0x26b750, "clumps::queries::clump_state_attacking_override"),
    (0x26b770, "clumps::queries::clump_notify_grenade_throw"),
    (0x26b8a0, "clumps::queries::clump_prop_immediate"),
    (0x26b900, "clumps::queries::clump_dialogue_team_prop_immediate"),
    (0x26ba40, "clumps::queries::clump_prop_found_allow_vocalization"),
    (0x26ba60, "clumps::queries::clump_prop_search_allow_vocalization"),
    (0x26bc60, "clumps::queries::clump_calculate_postombat_result"),
    (0x26bda0, "clumps::queries::clump_actor_iterator_new"),
    (0x26bdd0, "clumps::queries::clump_actor_iterator_next"),
    (0x26be00, "clumps::queries::actor_prop_ref_iterator_new"),
    (0x26be30, "clumps::queries::actor_prop_ref_iterator_next"),
    (0x26be60, "clumps::queries::biped_pathfinding_available"),
    (0x26bf10, "clumps::queries::object_pathfinding_immediate"),
    (0x26bfa0, "clumps::queries::object_get_pathfinding_location"),
];

/// Functions of this module called from outside the AI: the table's callbacks are reached through the table
/// (a data address the hooks do not name), and the rest only from the AI's own functions.
pub const ENTRIES: &[Entry] = &[];

/// The two words of the iterator block `26bda0` and `26be00` start and `26bdd0` and `26be30` advance: the element
/// last returned (`+0`) and the next to return (`+4`), none at the end.
pub type Chain = [u32; 2];

/// A float of the guest block at `at`.
fn rf(cx: &mut AiCx, at: u32) -> f32 {
    f32::from_bits(r32(cx, at))
}

/// The clumps in slot order, as `16bc00` walks the array's used slots.
fn clump_handles(cx: &AiCx) -> Vec<Handle> {
    cx.ai.clumps.iter().map(|(h, _)| h).collect()
}

/// `26b630` (stack 0 a clump, stack 1 and 2 the callback's other words; `ax`): the clump's count of actors (`+0x3e`) is
/// cleared; the answer is `0xffff`.
pub fn clump_state_idle_next_state(cx: &mut AiCx, clump: u32) -> u16 {
    l2::clump_mut(cx.ai, clump).set_actors(0);
    0xffff
}

/// `26b660` (stack 0 a clump, stack 1 and 2 the callback's other words; `ax`): a clump whose stamp (`+0x28`) is more
/// than thirty seconds old has its byte `+0x30` cleared and answers 0; any other answers `0xffff`.
pub fn clump_state_postcombat_next_state(cx: &mut AiCx, clump: u32) -> u16 {
    let stamp = l2::clump(cx.ai, clump).o28();
    let age = cx.tick.tick.wrapping_sub(stamp) as i32 as f32 * cx.tick.dt;
    // `[0x45dcfc]` is 30.0.
    if age > f32::from_bits(0x41f0_0000) {
        l2::clump_mut(cx.ai, clump).set_o30(0);
        0
    } else {
        0xffff
    }
}

/// `26b6b0` (stack 2 a pointer to the entry; `ax`): 1 when the float at `+8` is zero, else `0xffff`.
pub fn clump_state_searching_next_state(cx: &mut AiCx, block: u32) -> u16 {
    if rf(cx, block + 8) == 0.0 { 1 } else { 0xffff }
}

/// `26b6e0` (stack 2 a pointer to the entry; `eax`): whether the float at `+0xc` is above zero.
pub fn clump_state_searching_override(cx: &mut AiCx, block: u32) -> u32 {
    u32::from(rf(cx, block + 0xc) > 0.0)
}

/// `26b700` (stack 2 a pointer to the entry; `ax`): 1 when the float at `+8` is zero, else 2 when the float at `+0x14`
/// is zero, else `0xffff`.
pub fn clump_state_attacking_next_state(cx: &mut AiCx, block: u32) -> u16 {
    if rf(cx, block + 8) == 0.0 {
        1
    } else if rf(cx, block + 0x14) == 0.0 {
        2
    } else {
        0xffff
    }
}

/// `26b750` (stack 2 a pointer to the entry; `eax`): whether the float at `+0x14` is above zero.
pub fn clump_state_attacking_override(cx: &mut AiCx, block: u32) -> u32 {
    u32::from(rf(cx, block + 0x14) > 0.0)
}

/// `26b770` (`eax` a clump, none for nothing): the clump's `+0x40` takes the tick.
pub fn clump_notify_grenade_throw(cx: &mut AiCx, clump: u32) {
    if clump != NONE {
        let tick = cx.tick.tick;
        l2::clump_mut(cx.ai, clump).set_o40(tick);
    }
}

/// `26b8a0` (`ecx` a prop, `ebx` a holder word): whether one of the prop's references (the chain at its `+0x18`, each
/// next at `+0x34`) is in state 1 or 2 and is held by something other than the word (its `+4`).
pub fn clump_prop_immediate(cx: &AiCx, prop: u32, holder: u32) -> bool {
    let mut at = l2::prop(cx.ai, prop).first_ref();
    while at != NONE {
        let r = l2::prop_ref(cx.ai, at);
        let next = r.next_of_prop();
        if (1..=2).contains(&r.o24()) && r.actor() != holder {
            return true;
        }
        at = next;
    }
    false
}

/// `26b900` (`eax` a prop, `ecx` a holder word, stack 0 a clump; `eax` 0 or 1): whether the prop is already held by
/// someone (`26b8a0` with the holder), or by anyone at all in the prop's object's place in another clump that stands
/// as the clump does (`20f040` of each team): the other clump's prop of the object (`26b230`) is held (`26b8a0` with
/// none). The clump itself is skipped, as is every clump while the AI is off.
pub async fn clump_dialogue_team_prop_immediate(cx: &mut AiCx<'_>, prop: u32, holder: u32, clump: u32) -> bool {
    if clump_prop_immediate(cx, prop, holder) {
        return true;
    }
    let own = x::game::dialogue_team_get(cx, i32::from(l2::clump(cx.ai, clump).team()) as u32).await;
    if cx.ai.globals.enabled() == 0 {
        return false;
    }
    for h in clump_handles(cx) {
        if h.raw() == clump {
            continue;
        }
        let team = u32::from(l2::clump(cx.ai, h.raw()).team() as u16);
        if x::game::dialogue_team_get(cx, team).await != own {
            continue;
        }
        let object = l2::prop(cx.ai, prop).object();
        let found = crate::perception::clump_get_clump_prop(cx, h.raw(), object);
        if found != NONE && clump_prop_immediate(cx, found, NONE) {
            return true;
        }
    }
    false
}

/// `26ba40` (`ecx` a clump, stack 0 a holder word, stack 1 a prop; `al`): whether the clump takes the prop for the
/// holder: always when there is no clump, else when `26b900` does not find it held.
pub async fn clump_prop_found_allow_vocalization(cx: &mut AiCx<'_>, clump: u32, holder: u32, prop: u32) -> bool {
    if clump == NONE {
        return true;
    }
    !clump_dialogue_team_prop_immediate(cx, prop, holder, clump).await
}

/// `26ba60` (`eax` a prop, stack 0 a holder word, stack 1 a clump; `al`): whether the clump takes the prop for a report.
/// Not when the prop's byte `+0x34` is set, or its object's byte `+0x10a` has bit 2 set, or the clump is none. When the
/// clump's team is none, or is not the side that the engine's mode names (mode 1: outside 0 to 15 or the pair of the
/// team with 1 clear in the game's second pair table; mode 2: `15e020(team, 1)`; any other: not team 1), it is
/// `26b900` not finding the prop held. Else no player's slot has been noticed within the last second (its `+0xc`
/// against the tick rate) and none of the clump's actors holds a prop reference in state 1 or 2 (its `+0x338`).
pub async fn clump_prop_search_allow_vocalization(cx: &mut AiCx<'_>, prop: u32, holder: u32, clump: u32) -> bool {
    let p = l2::prop(cx.ai, prop);
    if p.o34() != 0 {
        return false;
    }
    let object = p.object();
    if l2::body_u8(cx, object, 0x10a) >> 2 & 1 != 0 {
        return false;
    }
    if clump == NONE {
        return false;
    }
    let team = l2::clump(cx.ai, clump).team();
    let apart = if team == -1 {
        true
    } else {
        match cx.engine_mode() {
            1 => {
                if !(0..16).contains(&team) {
                    true
                } else {
                    // `bfe60` over `[0x4f55ec] + 0xc4`.
                    !x::game::fbfe60(cx, i32::from(team) * 16 + 1)
                }
            }
            2 => x::game::game_engine_team_is_enemy(cx, u32::from(team as u16), 1u32).await,
            _ => team != 1,
        }
    };
    if apart {
        return !clump_dialogue_team_prop_immediate(cx, prop, holder, clump).await;
    }
    let tick = cx.tick.tick;
    let rate = i32::from(cx.tick.rate_hz as i16);
    let players: Vec<Handle> = cx.players.players.iter().map(|(h, _)| h).collect();
    let mut quiet = true;
    for player in players {
        if let Some(i) = crate::notices::ai_player_state_get(cx, player.raw()) {
            let stamp = cx.ai.player_slot(i).o0c();
            if (tick.wrapping_sub(stamp) as i32) < rate {
                quiet = false;
            }
        }
    }
    if !quiet {
        return false;
    }
    let mut at = l2::clump(cx.ai, clump).first_actor();
    while at != NONE {
        let a = cx.actor(Handle::from_raw(at));
        let next = a.next_in_clump();
        let held = a.o338();
        if held != NONE && (1..=2).contains(&l2::prop_ref(cx.ai, held).o24()) {
            return false;
        }
        at = next;
    }
    true
}

/// `26bc60` (`eax` a clump; `eax` 0, 1 or 2): over every clump that `20f040` tells as it tells this one's team, the
/// sums of the words at `+0x10` and at `+0x3e` (this clump's own among them); 1 when a fifth of the first is above the
/// second, else 0 when four fifths of it is, else 2. While the AI is off nothing is summed.
pub async fn clump_calculate_postombat_result(cx: &mut AiCx<'_>, clump: u32) -> u32 {
    let own = x::game::dialogue_team_get(cx, i32::from(l2::clump(cx.ai, clump).team()) as u32).await;
    let (mut a, mut b) = (0.0f32, 0.0f32);
    if cx.ai.globals.enabled() != 0 {
        for h in clump_handles(cx) {
            let c = l2::clump(cx.ai, h.raw());
            let (team, o10, actors) = (u32::from(c.team() as u16), c.count(), c.actors());
            if x::game::dialogue_team_get(cx, team).await != own {
                continue;
            }
            a += f32::from(o10);
            b += f32::from(actors);
        }
    }
    // `[0x45dc5c]` is 0.2 and `[0x44ae88]` is 0.8.
    if a * f32::from_bits(0x3e4c_cccd) > b {
        1
    } else if a * f32::from_bits(0x3f4c_cccd) > b {
        0
    } else {
        2
    }
}

/// `26bda0` (`eax` a clump, stack 0 a pointer to the iterator block): the block's `+4` takes the clump's first actor
/// (`+0x18`).
pub fn clump_actor_iterator_new(cx: &AiCx, clump: u32, chain: &mut Chain) {
    chain[1] = l2::clump(cx.ai, clump).first_actor();
}

/// `26bdd0` (`edx` the iterator block; the actor's record or 0): the next actor of the chain, none at the end: the block's
/// `+0` takes it and `+4` its next in the clump (`+0x80`). The actor returned is the handle (retail returns its record).
pub fn clump_actor_iterator_next(cx: &AiCx, chain: &mut Chain) -> Option<u32> {
    let at = chain[1];
    if at == NONE {
        return None;
    }
    chain[0] = at;
    chain[1] = cx.actor(Handle::from_raw(at)).next_in_clump();
    Some(at)
}

/// `26be00` (`eax` an actor, stack 0 a pointer to the iterator block): the block's `+4` takes the actor's first prop
/// reference (`+0x58`).
pub fn actor_prop_ref_iterator_new(cx: &AiCx, actor: u32, chain: &mut Chain) {
    chain[1] = cx.actor(Handle::from_raw(actor)).prop_refs();
}

/// `26be30` (`edx` the iterator block; the reference's record or 0): the next prop reference of the chain, none at the
/// end: the block's `+0` takes it and `+4` its next of the actor (`+0x2c`). The reference returned is the handle.
pub fn actor_prop_ref_iterator_next(cx: &AiCx, chain: &mut Chain) -> Option<u32> {
    let at = chain[1];
    if at == NONE {
        return None;
    }
    chain[0] = at;
    chain[1] = l2::prop_ref(cx.ai, at).next();
    Some(at)
}

/// `26be60` (`eax` an object; `al`): not an unit in the state its body byte `+0x3dc` names as 1 with bit 0 of `+0x348`
/// set.
pub fn biped_pathfinding_available(cx: &AiCx, object: u32) -> bool {
    if l2::body_u8(cx, object, 0x3dc) == 1 { l2::body_u8(cx, object, 0x348) & 1 == 0 } else { true }
}

/// The object store as `immediate_pathfinding` asks it. A none object stops by name.
struct StoredObjects<'a, 'b>(&'a AiCx<'b>);

impl PathfindingObjects for StoredObjects<'_, '_> {
    type Error = std::convert::Infallible;

    fn carrier(&mut self, object: u32) -> Result<u32, Self::Error> {
        Ok(l2::body_u32(self.0, object, 0x14))
    }

    fn kind(&mut self, root: u32) -> Result<i8, Self::Error> {
        Ok(l2::body_u8(self.0, root, 0xaa) as i8)
    }

    fn biped_location(&mut self, root: u32) -> Result<u32, Self::Error> {
        Ok(l2::body_u32(self.0, root, 0x354))
    }

    fn biped_stamp(&mut self, root: u32) -> Result<u32, Self::Error> {
        Ok(l2::body_u32(self.0, root, 0x350))
    }

    fn tick(&mut self) -> Result<u32, Self::Error> {
        Ok(self.0.tick.tick)
    }

    fn vehicle_state(&mut self, root: u32) -> Result<u8, Self::Error> {
        Ok(l2::body_u8(self.0, root, 0x17c))
    }

    fn vehicle_flags(&mut self, root: u32) -> Result<u8, Self::Error> {
        Ok(l2::body_u8(self.0, root, 0x12c))
    }
}

/// `26bf10` (`ecx` an object; `al`): whether the object, taken at the root of its carrier chain (`+0x14` until none),
/// takes part in the firing positions: a biped (kind 0) does when `+0x354` is set or its `+0x350` is the tick, a vehicle
/// (kind 0xc) when `+0x17c` is not 1 or the high bit of `+0x12c` is clear; any other kind does not. A none object stops by
/// name (retail indexes slot `0xffff`).
pub fn object_pathfinding_immediate(cx: &AiCx, object: u32) -> bool {
    has_immediate_place(&mut StoredObjects(cx), object).unwrap()
}

/// `26bfa0` (`ecx` an object, stack 0 a pointer to the word out, stack 1 a pointer to the point out of four words; the
/// word and the point): the place of the object's root (`+0x14` until none) for a firing position. A biped (kind 0,
/// `dfdb0`) and a vehicle (kind 1, `f1070`) give a cluster word, a point and the two words `210420` takes: with the
/// cluster none the point is the out point and its word `+0xc` is none, else `210420` puts the point in the place those
/// words name. Any other kind, with a pathfinding element (`[[0x4e0348]+0xc4]` above zero, `+0xc8` set), casts the
/// object's position (`+0x30`) from `[0x4687b0]` (`26d100`), the sector it answers the word; without one the word is
/// none and the point stays. A none object stops by name.
pub async fn object_get_pathfinding_location(cx: &mut AiCx<'_>, object: u32, point: [u32; 4]) -> (u32, [u32; 4]) {
    let mut root = NONE;
    let mut at = object;
    while at != NONE {
        root = at;
        at = l2::body_u32(cx, at, 0x14);
    }
    let kind = l2::body_u8(cx, root, 0xaa) as i8;
    if kind == 0 || kind == 1 {
        let (words, p) = if kind == 0 { x::ai::biped_find_pathfinding_location(cx, root).await } else { x::ai::vehicle_find_pathfinding_location(cx, root).await };
        let [cluster, b, c, _] = words;
        if cluster == NONE {
            let mut out = point;
            out[..3].copy_from_slice(&p);
            out[3] = out[3] & 0xffff_0000 | 0xffff;
            return (cluster, out);
        }
        let out = x::ai::ai_point3d_new(cx, point, b, p, c).await;
        return (cluster, out);
    }
    let world = r32(cx, 0x004e_0348);
    if (r32(cx, world + 0xc4) as i32) <= 0 || r32(cx, world + 0xc8) == 0 {
        return (NONE, point);
    }
    let origin = [l2::body_u32(cx, root, 0x30), l2::body_u32(cx, root, 0x34), l2::body_u32(cx, root, 0x38)];
    let up = r32(cx, 0x0046_87b0);
    let (sector, out) = x::path::f26d100_into(cx, up, point, origin).await;
    (sector, out)
}

#[cfg(test)]
mod tests;
