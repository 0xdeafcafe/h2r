//! Actors, lifecycle (lane 8): the functions of `1dfb90` to `1e0d50` that make an actor and put it on its
//! unit, swarm and squad: `1dfb90` the new actor, `1e0d50` the unit attach, `1e0160` and `1e02f0` the two
//! placements of a new actor (on a unit; on a unit or a swarm), `1e04a0` the arming of a unit, `1e06b0` the pick
//! of a unit variant and `1e0850` the spawn of a scenario placement as a whole. The repeating pair timers beside them
//! (`1df640` to `1df950`) are [`crate::pair_timers`].
//!
//! The tags are read as the actors' code reads them: the character blocks through [`AiTags`](crate::tags::AiTags)
//! (`1e4990`, `1e4a10`, `1e4a50`, `1e53e0`), and the tag data no view of it holds (the character's own words, the
//! scenario's squad and starting blocks, a placement) through guest memory (`AiCx::mem_*`), as `1e4990`'s pointer is.
//! A call that leaves the lane is `x::`; the actor array's allocation is the store's ([`sim_world::Pool::alloc`]).

use sim_world::Handle;

use crate::actors::{self, ActorIter};
use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::records::{Actor, SpawnInit};
use crate::{foreign, fp, x};

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1dfb90, "spawn::actor_new"),
    (0x1e0160, "spawn::actor_create"),
    (0x1e02f0, "spawn::actor_create_internal"),
    (0x1e04a0, "spawn::actor_customize_unit"),
    (0x1e06b0, "spawn::actor_select_character_variant"),
    (0x1e0850, "spawn::actor_place"),
    (0x1e0d50, "spawn::actor_attach_unit"),
];

/// Functions of this module called from outside the AI: none until the hooks lane marks them.
pub const ENTRIES: &[Entry] = &[];

/// `[0x4e3b44]`: the tag index, 16 bytes a tag with its definition at `+8`.
const TAG_INDEX: u32 = 0x004e_3b44;
/// `[0x4e0350]`: the scenario.
const SCENARIO: u32 = 0x004e_0350;
/// `[0x4e6948]`: the engine globals, whose word `+0x132` is the difficulty.
const ENGINE: u32 = 0x004e_6948;
/// `[0x4f55e8]`, the skull array's byte 12 (`AiCx::skull`).
const SKULL_12: u32 = 0xc;
/// `0x44aee8`: a team a character kind falls to when nothing else names one, by the actor's kind word (`+4`).
/// The table's twenty-one words; a kind past them (or below zero) reads the image's words at `TEAM_BY_KIND_ADDR + 2 * kind`.
const TEAM_BY_KIND_ADDR: u32 = 0x0044_aee8;
const TEAM_BY_KIND: [i16; 21] = [3, 7, 3, 3, 3, 3, 1, 2, 2, 4, 4, 4, 5, 5, -1, 3, 7, 7, 7, 4, 0];
/// Bytes of a scenario squad element (`[scenario+0x164]`).
const SCENARIO_SQUAD_STRIDE: u32 = 0x74;
/// Bytes of an element of the scenario's block at `+0x98` (its count) and `+0x9c` (its address).
const SCENARIO_START_STRIDE: u32 = 40;
/// Variant types a unit counts in `1e06b0` (the signed byte at its body's `+0xb1`).
const VARIANT_TYPES: usize = 0x40;

fn rd8(cx: &mut AiCx, at: u32) -> u8 {
    let mut b = [0u8; 1];
    cx.mem_read(at, &mut b);
    b[0]
}

fn rd16(cx: &mut AiCx, at: u32) -> u16 {
    let mut b = [0u8; 2];
    cx.mem_read(at, &mut b);
    u16::from_le_bytes(b)
}

fn rdf32(cx: &mut AiCx, at: u32) -> f32 {
    f32::from_bits(cx.mem_u32(at))
}

/// The definition of the tag `handle` names, as `[[0x4e3b44] + (handle & 0xffff) * 16 + 8]`.
fn definition(cx: &mut AiCx, handle: u32) -> u32 {
    let tags = cx.mem_u32(TAG_INDEX);
    cx.mem_u32(tags.wrapping_add((handle & 0xffff) << 4).wrapping_add(8))
}

/// The first element of `character`'s block at `+0x34` (`1e4990`) as (flags, word `+4`): the nearest tag of the parent
/// chain with such a block. A chain with none is the null pointer retail reads through, whose bytes the game never
/// writes: flags 0 and word 0 (`actors::character_definition_general_properties_get` answers the same).
fn block_34(cx: &AiCx, character: u32, at: u32) -> (u32, i16) {
    block_34_opt(cx, character, at).unwrap_or((0, 0))
}

/// As [`block_34`], none when the chain has no such block.
fn block_34_opt(cx: &AiCx, character: u32, at: u32) -> Option<(u32, i16)> {
    let tags = cx.tags;
    // A counted block the views hold no bytes of (a null address) reads zeros, as retail's read of it.
    let e = match tags.l2.chain_block(character, 0x34, at)?.element(0) {
        Some(e) => e.to_vec(),
        None => logging::gap!(vec![0; 0xc], "sim-ai: block_34: a counted block the views hold no bytes of; read as zero"),
    };
    Some((u32::from_le_bytes([e[0], e[1], e[2], e[3]]), i16::from_le_bytes([e[4], e[5]])))
}

/// The scenario squad `squad` names (`[scenario+0x164] + (squad & 0xffff) * 0x74`), none for a squad of none or when
/// the block has no address.
fn scenario_squad(cx: &mut AiCx, squad: u32) -> Option<u32> {
    if squad == NONE {
        return None;
    }
    let scenario = cx.mem_u32(SCENARIO);
    let base = cx.mem_u32(scenario.wrapping_add(0x164));
    let at = base.wrapping_add((squad & 0xffff).wrapping_mul(SCENARIO_SQUAD_STRIDE));
    (at != 0).then_some(at)
}

/// `1dfb90` (stack 0 a character tag, `ret 4`): a new actor of the character: the array's next slot, its fields set to
/// the values of a fresh actor (`SpawnInit`), the bottom behaviour started (`1a80e0`: 1, or `0x72` for a character
/// whose block flags have bit 0), and, when that block's flags have bit 3, the command-script globals' count raised.
/// The handle, none for a character of none or a full array.
pub async fn actor_new(cx: &mut AiCx<'_>, character: u32) -> u32 {
    if crate::lifecycle::walkthrough() || character == NONE {
        return NONE;
    }
    let Some(actor) = cx.ai.actors.alloc(Actor::default()) else { return NONE };
    let (flags, word4) = block_34(cx, character, 0x1dfb90);
    let init = SpawnInit {
        character,
        flags,
        word4,
        time: cx.tick.tick,
        word_4686c4: cx.ai.word_4686c4,
        word_470fa0: actors::WORD_470FA0,
    };
    cx.actor_mut(actor).spawn_init_before_behaviour(init);
    let behaviour = if flags & 1 == 0 { 1 } else { 0x72 };
    crate::behaviour::table::behavior_change(cx, actor, 0, behaviour, None).await;
    let rate = cx.tick.rate_hz as i16;
    cx.actor_mut(actor).spawn_init_after_behaviour(rate, fp::FORWARD, fp::ZERO);
    if flags >> 3 & 1 != 0 {
        let g = &mut cx.ai.script_globals;
        g.set_o6(g.o6().wrapping_add(1));
    }
    actor.raw()
}

/// `1e0d50` (`edi` an actor, stack 0 a unit, `ret 4`): the unit becomes the actor's. A unit the actor already drives is
/// left alone. The actor the unit had is deleted (`1e1a00`), the unit the actor had is let go of (`1e1250`), the actor takes
/// the unit and the unit the actor (its body's `+0x12c`) and `cbf60` takes the unit up.
pub async fn actor_attach_unit(cx: &mut AiCx<'_>, actor: Handle, unit: u32) {
    let held = cx.obj(unit).field(foreign::BODY_12C_WORD);
    if held == actor.raw() {
        return;
    }
    if held != NONE {
        actors::actor_delete(cx, Handle::from_raw(held), 0).await;
    }
    if cx.actor(actor).unit() != NONE {
        x::ai::actor_detach_from_unit(cx, actor).await;
    }
    cx.actor_mut(actor).set_unit(unit);
    cx.obj_mut(unit).set_field(foreign::BODY_12C_WORD, actor.raw());
    x::unit::unit_set_actively_controlled(cx, Handle::from_raw(unit), 1).await;
}

/// The squad's part of `1e0160` and `1e02f0` after the unit or swarm is on the actor: the actor joins the squad (`203d70`, a
/// squad handle with no salt given the salt of the squad's slot) or, for a squad of none, `203f60`; the team is set
/// (`1e1150`) from the scenario squad's word `+0x24` when it has one, else the unit's team unless that is none or 0,
/// else the table of the actor's kind (`TEAM_BY_KIND`); the squad takes the actor's team byte into its `+0x76` when it has
/// none; the actor's update level is 0 for a lead and 3 for the rest; `1e3b60` runs; and an actor still without its
/// `+0x254` is deleted again (`28e160` first when it has an other object). Whether the actor stays.
async fn place(cx: &mut AiCx<'_>, actor: Handle, squad: u32, unit: Option<u32>, lead: bool) -> bool {
    let mut full = squad;
    if squad == NONE {
        x::ai::squadless_attach_actor(cx, actor).await;
    } else {
        if squad & 0xffff_0000 == 0 {
            let salt = cx.ai.squads.handle_at(squad as u16).map_or(0, |h| u32::from(h.salt()));
            full = salt << 16 | squad & 0xffff;
        }
        x::ai::squad_attach_actor(cx, actor, full, 0).await;
    }
    let from_squad = match scenario_squad(cx, full) {
        Some(at) => rd16(cx, at + 0x24),
        None => 0,
    };
    let team = if from_squad != 0 {
        from_squad
    } else {
        // A unit slot that is free has no body: the table answers, as for a unit of none.
        let from_unit = unit.and_then(|u| cx.objects.at_slot_of(u)).map(|(_, body)| body.field(foreign::UNIT_TEAM_138) as u16);
        match from_unit {
            Some(t) if t != 0xffff && t != 0 => t,
            _ => {
                let kind = cx.actor(actor).o4();
                match usize::try_from(kind).ok().and_then(|k| TEAM_BY_KIND.get(k)) {
                    Some(&t) => t as u16,
                    None => cx.mem_i16(TEAM_BY_KIND_ADDR.wrapping_add((i32::from(kind) * 2) as u32)) as u16,
                }
            }
        }
    };
    x::ai::actor_set_team(cx, actor, team).await;
    if squad != NONE {
        let team_byte = cx.actor(actor).team();
        let record = crate::slot_mut!(cx.ai, squads, squad);
        if record.o76() == 0 && team_byte != 0 {
            record.set_o76(team_byte as u8);
        }
    }
    cx.actor_mut(actor).set_update_level(if lead { 0 } else { 3 });
    actors::actor_input_update(cx, actor).await;
    if cx.actor(actor).o254() != -1 {
        return true;
    }
    if cx.actor(actor).other() != NONE {
        crate::swarms::actor_detach_swarm(cx, actor);
    }
    actors::actor_delete(cx, actor, 0).await;
    false
}

/// `1e0160` (`eax` a squad, `edx` a character, stack 0 a unit, stack 1 a lead byte, `ret 8`): a new actor of the character
/// on the unit, in the squad. The actor's handle, none when the unit or character is none, the array is full, or the
/// actor does not stay (`place`).
pub async fn actor_create(cx: &mut AiCx<'_>, squad: u32, character: u32, unit: u32, lead: u8) -> u32 {
    if unit == NONE || character == NONE {
        return NONE;
    }
    let actor = actor_new(cx, character).await;
    if actor == NONE {
        return NONE;
    }
    let actor = Handle::from_raw(actor);
    actor_attach_unit(cx, actor, unit).await;
    if place(cx, actor, squad, Some(unit), lead != 0).await { actor.raw() } else { NONE }
}

/// `1e02f0` (`eax` a squad, `edx` a character, stack 0 a unit, stack 1 a swarm, stack 2 a lead byte, `ret 0xc`): as `1e0160`
/// on a unit or, for a unit of none, on a swarm (`28e090`). A unit and a swarm both none is none.
pub async fn actor_create_internal(cx: &mut AiCx<'_>, squad: u32, character: u32, unit: u32, swarm: u32, lead: u8) -> u32 {
    if (unit == NONE && swarm == NONE) || character == NONE {
        return NONE;
    }
    let actor = actor_new(cx, character).await;
    if actor == NONE {
        return NONE;
    }
    let actor = Handle::from_raw(actor);
    if unit != NONE {
        actor_attach_unit(cx, actor, unit).await;
    } else if swarm != NONE {
        x::ai::actor_attach_swarm(cx, actor, swarm).await;
    }
    let on = (unit != NONE).then_some(unit);
    if place(cx, actor, squad, on, lead != 0).await { actor.raw() } else { NONE }
}

/// The two ranges `1e04a0` hands the unit, from the first element of the character's block at `+0x3c` (`1e4a10`): by the
/// difficulty (the engine word `+0x132` in the campaign, else 1), 3 takes the words `+0xc`, `+0x10` when either is above 0
/// and else `+4`, `+8`; 2 takes their means with `+4`, `+8` the same way; any other takes `+4`, `+8`. In the campaign with the
/// skull on they are doubled.
fn ranges(e: &[u8], difficulty: i16, doubled: bool) -> (f32, f32) {
    let f = |at: usize| f32::from_bits(u32::from_le_bytes([e[at], e[at + 1], e[at + 2], e[at + 3]]));
    // `comiss 0, x` then `jb`: taken when 0 is below x, or unordered.
    let positive = |v: f32| !(0.0 >= v);
    let (mut a, mut b) = match difficulty {
        3 if positive(f(0xc)) || positive(f(0x10)) => (f(0xc), f(0x10)),
        2 if positive(f(0xc)) || positive(f(0x10)) => ((f(4) + f(0xc)) * 0.5, (f(0x10) + f(8)) * 0.5),
        _ => (f(4), f(8)),
    };
    if doubled {
        a *= 2.0;
        b *= 2.0;
    }
    (a, b)
}

/// `1e04a0` (`eax` a primary weapon definition, stack 0 a character, stack 1 a unit, stack 2 a secondary weapon definition, stack
/// 3 a grenade key, `ret 0x10`): arms the unit as the character says. The unit's two ranges are set (`d5c90`) when the
/// character's block at `+0x3c` has them above 0 (`ranges`). A primary weapon that is not none is made on the unit
/// (`ccff0` first) and taken (`cd0c0`, mode 1), or released. The secondary is made and, when the character's flags (`+0x34`
/// block, bit 2) say so, taken first in mode 5, then in mode 1, else released. A grenade key that is not none gives the unit
/// a count drawn between the key's low and high words (`cccd0`), one draw.
pub async fn actor_customize_unit(cx: &mut AiCx<'_>, primary: u32, character: u32, unit: u32, secondary: u32, key: i16) {
    let tags = cx.tags;
    if let Some(e) = tags.l2.chain_block(character, 0x3c, 0x1e4a10).and_then(|b| b.element(0)) {
        let mode = cx.engine_mode();
        let difficulty = if mode == 1 {
            let engine = cx.mem_u32(ENGINE);
            rd16(cx, engine.wrapping_add(0x132)) as i16
        } else {
            1
        };
        let doubled = mode == 1 && cx.skull(SKULL_12);
        let (a, b) = ranges(e, difficulty, doubled);
        if a > 0.0 || b > 0.0 {
            x::unit::object_initialize_vitality(cx, unit, a, b).await;
        }
    }
    if primary != NONE {
        x::unit::unit_delete_all_weapons(cx, unit).await;
        let mut placement = x::obj::object_placement_data_new(cx, primary, unit, 0).await;
        let weapon = x::obj::object_new(cx, &mut placement).await;
        if weapon != NONE && !x::unit::unit_add_weapon_to_inventory(cx, unit, weapon, 1).await {
            x::obj::object_delete(cx, Handle::from_raw(weapon)).await;
        }
    }
    if secondary != NONE {
        let mut placement = x::obj::object_placement_data_new(cx, secondary, unit, 0).await;
        let weapon = x::obj::object_new(cx, &mut placement).await;
        if weapon != NONE {
            let (flags, _) = block_34(cx, character, 0x1e04a0);
            let taken = (flags & 4 != 0 && x::unit::unit_add_weapon_to_inventory(cx, unit, weapon, 5).await) || x::unit::unit_add_weapon_to_inventory(cx, unit, weapon, 1).await;
            if !taken {
                x::obj::object_delete(cx, Handle::from_raw(weapon)).await;
            }
        }
    }
    if key != -1 {
        if let Some(g) = actors::character_grenade_properties_get(cx, character, key) {
            let r = cx.rng.next_u32() >> 16;
            let span = i32::from(g.s36.wrapping_add(1)) - i32::from(g.s34);
            let count = (span.wrapping_mul(r as i32) as u32 >> 16) as i32 + i32::from(g.s34 as u16);
            x::unit::unit_add_grenade_type_to_inventory(cx, unit, key, count).await;
        }
    }
}

/// `1e06b0` (`eax` a character tag): the variant a new unit of the character takes: the first dword of one element of the tag's
/// own block at `+0x2c`. A block of one has that one; of none, 0. Of more, the elements whose dword is not 0 and whose
/// type word (`+4`, under 0x40) is the one the fewest of the character's live actors' units have (the signed byte at
/// their body's `+0xb1`) are the candidates, and one is drawn from them (one draw).
pub fn actor_select_character_variant(cx: &mut AiCx, character: u32) -> u32 {
    let tags = cx.tags;
    // A tag the views do not hold as a character reads as retail reads it (`Lane2Tags::char_count`).
    let count = tags.l2.char_count(character, 0x2c);
    let element = |i: usize| tags.l2.char_element(character, 0x2c, i as i32);
    let dword = |e: &[u8]| u32::from_le_bytes([e[0], e[1], e[2], e[3]]);
    if count < 1 {
        return 0;
    }
    if count == 1 {
        return dword(&element(0));
    }
    let mut seen = [0u8; VARIANT_TYPES];
    let mut it = ActorIter::new(false);
    while let Some(h) = actors::actor_iterator_next(cx, &mut it) {
        let a = cx.actor(h);
        if a.character() != character || a.unit() == NONE {
            continue;
        }
        let unit = a.unit();
        let ty = cx.obj(unit).field(foreign::OBJECT_B1);
        if (0..VARIANT_TYPES as i8).contains(&ty) {
            let n = &mut seen[ty as usize];
            *n = n.wrapping_add(1);
        }
    }
    let mut best: i16 = 0x7fff;
    let mut picks: Vec<u8> = Vec::new();
    for i in 0..count as usize {
        let e = element(i);
        if dword(&e) == 0 {
            continue;
        }
        let ty = i16::from_le_bytes([e[4], e[5]]);
        if !(0..VARIANT_TYPES as i16).contains(&ty) {
            continue;
        }
        let n = i16::from(seen[ty as usize] as i8);
        if n < best {
            picks.clear();
            picks.push(i as u8);
            best = n;
        } else if n == best {
            picks.push(i as u8);
        }
    }
    if picks.is_empty() {
        return 0;
    }
    let r = cx.rng.next_u32() >> 16;
    let drawn = ((r * picks.len() as u32) >> 16) as i16;
    dword(&element(usize::from(picks[drawn as usize])))
}

/// The element of the scenario's block at `+0x98` (count) and `+0x9c` (address) a word names, its dword `+4`: the word as
/// the placement gives it, else the scenario squad's. None for a word of none, below 0 or past the count.
fn scenario_start(cx: &mut AiCx, placement: u16, squad: Option<u16>) -> u32 {
    let word = if placement != 0xffff {
        placement
    } else {
        match squad {
            Some(w) if w != 0xffff => w,
            _ => return NONE,
        }
    };
    let index = i32::from(word as i16);
    let scenario = cx.mem_u32(SCENARIO);
    let count = cx.mem_u32(scenario.wrapping_add(0x98)) as i32;
    if index < 0 || index >= count {
        return NONE;
    }
    let base = cx.mem_u32(scenario.wrapping_add(0x9c));
    cx.mem_u32(base.wrapping_add(index as u32 * SCENARIO_START_STRIDE).wrapping_add(4))
}

/// `1e0850` (stack 0 a character, stack 1 a scenario squad, stack 2 a placement, stack 3 an update byte, `ret 0x10`): spawns an actor
/// for a placement of the scenario. While the byte is set and the squad has one, the character steps up its parent
/// chain as long as the squad's value for it (`2036c0`, `203900`) says so. A character whose `+0x34` flags have bit 0 is a swarm's: a
/// swarm is made (`28dab0`) and the actor placed on it (`1e02f0`); any other is a unit, placed (`b7930`, `b7b40`, with the
/// placement's variant or `1e06b0`'s pick), armed (`1e04a0`) and given its actor (`1e0160`). A placement that fails is
/// undone and the answer is none. The actor then takes its direction and push from the placement (`1f34b0`), its unit
/// a command by the placement's kind (`e6900`), its weapon flag (`+0x22a`) and its hold (`b9c60`).
pub async fn actor_place(cx: &mut AiCx<'_>, character: u32, squad: u32, placement: u32, update: u8) -> u32 {
    if crate::lifecycle::walkthrough() {
        return NONE;
    }
    let mut character = character;
    let mut def = definition(cx, character);
    let mut flags = block_34_opt(cx, character, 0x1e0850).map(|b| b.0);
    let sq = scenario_squad(cx, squad);
    if update != 0 {
        if let Some(sq) = sq {
            while cx.mem_u32(def.wrapping_add(0x28)) != NONE {
                let key = rd16(cx, sq + 0x30);
                let v = x::ai::major_upgrade_chance(cx, character, key).await;
                let go = if v.has { x::ai::squad_consider_major_upgrade(cx, squad, v.value).await } else { v.other };
                if !go {
                    break;
                }
                character = cx.mem_u32(def.wrapping_add(0x28));
                def = definition(cx, character);
                flags = block_34_opt(cx, character, 0x1e0850).map(|b| b.0);
            }
        }
    }
    let Some(flags) = flags else { return NONE };
    let lead = match sq {
        Some(sq) => (cx.mem_u32(sq + 0x20) >> 10 & 1) as u8,
        None => 0,
    };
    let p_flags = rd8(cx, placement + 0x1c);
    let mut swarm = NONE;
    let mut made = NONE;
    
    let actor = if flags & 1 != 0 {
        swarm = x::ai::swarm_place(cx, character, placement).await;
        if swarm == NONE {
            return NONE;
        }
        actor_create_internal(cx, squad, character, NONE, swarm, lead).await
    } else {
        let unit_tag = cx.mem_u32(def.wrapping_add(0x10));
        let mut pl = x::obj::object_placement_data_new(cx, unit_tag, NONE, 0).await;
        let point = [0x4, 0x8, 0xc, 0x10].map(|o| cx.mem_u32(placement + o));
        let position = x::game::ai_point_get_position(cx, point).await;
        let variant = match cx.mem_u32(placement + 0x30) {
            0 => actor_select_character_variant(cx, character),
            v => v,
        };
        pl[3] = variant;
        for (i, v) in position.iter().enumerate() {
            pl[7 + i] = v.to_bits();
        }
        let angles = [0x14, 0x18, 0x1c].map(|o| rdf32(cx, placement + o));
        let (forward, up) = x::obj::vectors3d_from_euler_angles2d(cx, angles).await;
        for i in 0..3 {
            pl[10 + i] = forward[i].to_bits();
            pl[13 + i] = up[i].to_bits();
        }
        made = x::obj::object_new(cx, &mut pl).await;
        if made == NONE {
            return NONE;
        }
        let (own_primary, own_secondary) = (rd16(cx, placement + 0x22), rd16(cx, placement + 0x24));
        let (squad_primary, squad_secondary) = match sq {
            Some(at) => (Some(rd16(cx, at + 0x3c)), Some(rd16(cx, at + 0x3e))),
            None => (None, None),
        };
        let primary = scenario_start(cx, own_primary, squad_primary);
        let secondary = scenario_start(cx, own_secondary, squad_secondary);
        let own = rd16(cx, placement + 0x2c) as i16;
        let third: i32 = if i32::from(own) - 1 != -1 {
            i32::from(own) - 1
        } else if let Some(at) = sq {
            let w = rd16(cx, at + 0x40);
            if i32::from(w as i16) - 1 != -1 { i32::from(w) - 1 } else { -1 }
        } else {
            -1
        };
        actor_customize_unit(cx, primary, character, made, secondary, third as i16).await;
        actor_create(cx, squad, character, made, lead).await
    };
    if actor == NONE {
        if made != NONE {
            x::obj::object_delete(cx, Handle::from_raw(made)).await;
        } else if swarm != NONE {
            crate::swarms::swarm_delete(cx, Handle::from_raw(swarm)).await;
        }
        return NONE;
    }
    let actor = Handle::from_raw(actor);
    if p_flags & 1 != 0 {
        cx.actor_mut(actor).set_level2(0);
    }
    let speed = rdf32(cx, placement + 0x38);
    if speed > 0.0 {
        let point = [0x4, 0x8, 0xc, 0x10].map(|o| cx.mem_u32(placement + o));
        let position = x::game::ai_point_get_position(cx, point).await;
        let x87 = fp::x87();
        let (a, b) = (rdf32(cx, placement + 0x14), rdf32(cx, placement + 0x18));
        let c18 = x87.cos(fp::ld(&x87, b));
        let c14 = x87.cos(fp::ld(&x87, a));
        let dx = x87.store32(x87.mul(c14, c18));
        let s14 = x87.sin(fp::ld(&x87, a));
        let dy = x87.store32(x87.mul(s14, c18));
        let dz = x87.store32(x87.sin(fp::ld(&x87, b)));
        let direction = [f32::from_bits(dx), f32::from_bits(dy), f32::from_bits(dz)];
        x::ai::actor_set_persistent_movement_override(cx, actor, direction, position, speed, NONE).await;
    }
    let unit = cx.actor(actor).unit();
    if unit != NONE {
        match rd16(cx, placement + 0x3e) as i16 {
            1 => {
                let mut forward = [0.0f32; 3];
                x::obj::object_get_orientation(cx, unit, Some(&mut forward), None).await;
                forward[2] = 0.0;
                let length = crate::x::math::f30bf0(cx, &mut forward);
                if length > 0.0 {
                    let unit = cx.actor(actor).unit();
                    let at = x::obj::object_get_origin(cx, unit).await;
                    let mut block = [0u32; 8];
                    block[0] = 0x22;
                    for (i, v) in at.iter().enumerate() {
                        block[1 + i] = v.to_bits();
                    }
                    block[4] = (-forward[0]).to_bits();
                    block[5] = (-forward[1]).to_bits();
                    block[6] = 1;
                    x::unit::fe6900(cx, unit, &mut block).await;
                }
            }
            2 => {
                let kind = cx.actor(actor).character();
                let tags = cx.tags;
                let flagged = tags.l2.chain_block(kind, 0x5c, 0x1e4a50).and_then(|b| b.element(0)).is_some_and(|e| e[0] & 0x20 != 0);
                if flagged {
                    let mut block = [0x2c, 1, 0, 0, 0, 0, 0, 0];
                    x::unit::fe6900(cx, unit, &mut block).await;
                }
            }
            _ => {}
        }
    }
    let unit = cx.actor(actor).unit();
    if unit != NONE {
        let slot = cx.obj(unit).unit_field(sim_objects::UnitPart::WEAPON_INDEX);
        let weapon = x::unit::unit_inventory_get_weapon(cx, Handle::from_raw(unit), i16::from(slot)).await;
        if weapon != NONE {
            let definition_tag = cx.obj(weapon).field(foreign::OBJECT_DEFINITION);
            let def = definition(cx, definition_tag);
            if cx.mem_u32(def.wrapping_add(0x2f4)) != NONE {
                cx.actor_mut(actor).set_o22a(1);
            }
        }
        if p_flags & 0x10 != 0 {
            x::obj::object_set_hidden(cx, unit, 1).await;
        }
    }
    x::obj::simulation_action_actor_create(cx, made).await;
    actor.raw()
}

#[cfg(test)]
mod tests;
