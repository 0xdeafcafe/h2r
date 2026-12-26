//! Actors, update helpers (lane 9): the functions of `1e0dc0` to `1e4be0` (but `1e0dc0` and `1e0fe0`,
//! which are open) that the actor update
//! (`1e2f50`, `actors`) and the units' control call: activation, the unit link, the position and
//! speed answers, the target and flag setters, and the readers of the character tag's blocks.
//!
//! An actor is a slot of `Ai::actors`; every function names it by the handle it was given and
//! resolves the handle again after a call that can change the array (rule 7). A guest pointer the
//! retail function takes is a `u32` read through the host (`AiCx::mem_*`); the tag index is
//! `[0x4e3b44]`, 16 bytes a tag, the definition at `+8`.

use guest_layout::Off;
use guest_layout::memory::{GuestMemory, MemFault};
use sim_objects::ObjectCore;
use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::Port;
use crate::fp;
use crate::l2;
use crate::x;

const NONE: u32 = u32::MAX;

/// `[0x4e3b44]`: the tag index.
const TAG_INDEX: u32 = 0x004e_3b44;
/// `[0x4e8c24]`: the header of the array of `0x21c`-byte records `1e18f0` reads a word of.
const RECORDS_21C: u32 = 0x004e_8c24;
/// `[0x4e034c]`: the globals tag.
const GLOBALS_TAG: u32 = 0x004e_034c;
/// Bytes of one record of [`RECORDS_21C`].
const RECORD_21C_BYTES: u32 = 0x21c;
/// `1e1de0` holds an actor back for this many seconds of ticks after its word `+0x306` (`edx * 5 * 4`).
const HOLD_SECONDS: i32 = 20;
/// `[0x45de0c]`: the scale `1e20b0` multiplies twice the speed word by.
const SPEED_SCALE: u32 = 0x40cd_5ab5;
/// `[0x45de10]`: what `1e20b0` answers for the speed class 7, `100000.0`.
const SPEED_UNBOUNDED: f32 = 100_000.0;
/// `[0x45dc5c]`: `0.2`, the least distance of `1e3920`.
const LEAST_DISTANCE: f32 = f32::from_bits(0x3e4c_cccd);

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1e1150, "actor_helpers::actor_set_team"),
    (0x1e11b0, "actor_helpers::actor_set_active"),
    (0x1e1250, "actor_helpers::actor_detach_from_unit"),
    (0x1e12b0, "actor_helpers::actor_test_activation_cluster_bit_vector"),
    (0x1e17d0, "actor_helpers::actor_handle_deleted_object"),
    (0x1e18f0, "actor_helpers::actor_handle_weapon_trade"),
    (0x1e1de0, "actor_helpers::actor_in_combat"),
    (0x1e1e50, "actor_helpers::actor_attacking_target"),
    (0x1e1fd0, "actor_helpers::actor_get_secondary_weapon"),
    (0x1e2030, "actor_helpers::actor_has_ranged_weapon"),
    (0x1e20b0, "actor_helpers::actor_get_maximum_damage_velocity"),
    (0x1e28b0, "actor_helpers::actor_handle_stun"),
    (0x1e2930, "actor_helpers::actor_handle_projectile_attach"),
    (0x1e2990, "actor_helpers::actor_erase"),
    (0x1e2a00, "actor_helpers::actor_kill"),
    (0x1e32e0, "actor_helpers::actor_set_active_camo"),
    (0x1e3370, "actor_helpers::actor_get_running_blind_vector"),
    (0x1e3400, "actor_helpers::actor_change_squad"),
    (0x1e3480, "actor_helpers::actor_index_from_object"),
    (0x1e3920, "actor_helpers::actor_destination_tolerance"),
    (0x1e3a00, "actor_helpers::actor_input_sample_position"),
    (0x1e3b00, "actor_helpers::actor_estimate_position"),
    (0x1e4220, "actor_helpers::actor_unit_control_lower_weapon"),
    (0x1e4260, "actor_helpers::control_jump"),
    (0x1e4290, "actor_helpers::actor_unit_control_boost"),
    (0x1e4310, "actor_helpers::actor_unit_control_throw_grenade"),
    (0x1e4570, "actor_helpers::actor_handle_order_change"),
    (0x1e4650, "actor_helpers::actor_berserk"),
    (0x1e49d0, "actor_helpers::character_definition_placement_properties_get"),
    (0x1e4a10, "actor_helpers::character_definition_vitality_properties_get"),
    (0x1e4a50, "actor_helpers::character_definition_movement_properties_get"),
    (0x1e4a90, "actor_helpers::character_definition_vocalization_properties_get"),
    (0x1e4ad0, "actor_helpers::character_definition_boarding_properties_get"),
    (0x1e4b10, "actor_helpers::character_definition_boss_properties_get"),
    (0x1e4be0, "actor_helpers::character_definition_engage_multi_properties_get"),
];

/// Guest entries installed by this module.
pub const ENTRIES: &[crate::entry::Entry] = &[];

// ---------------------------------------------------------------------------------------------
// Guest reads
// ---------------------------------------------------------------------------------------------

fn mem_u16(cx: &mut AiCx, at: u32) -> u16 {
    let mut b = [0u8; 2];
    cx.mem_read(at, &mut b);
    u16::from_le_bytes(b)
}

fn mem_u8(cx: &mut AiCx, at: u32) -> u8 {
    let mut b = [0u8; 1];
    cx.mem_read(at, &mut b);
    b[0]
}

fn mem_f32(cx: &mut AiCx, at: u32) -> f32 {
    f32::from_bits(cx.mem_u32(at))
}

/// The definition of the tag `tag`: `[[0x4e3b44] + (tag & 0xffff) * 16 + 8]`.
fn tag_definition(cx: &mut AiCx, tag: u32) -> u32 {
    let index = cx.mem_u32(TAG_INDEX);
    cx.mem_u32(index.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
}

/// The definition tag of an object (the dword at its body's `+0`).
fn definition_tag(cx: &AiCx, object: u32) -> u32 {
    cx.obj(object).field(ObjectCore::DEFINITION).0
}

fn set_obj_u32(cx: &mut AiCx, object: u32, at: u32, v: u32) {
    cx.obj_mut(object).set_field(Off::<u32>::new(at), v);
}

fn set_obj_u8(cx: &mut AiCx, object: u32, at: u32, v: u8) {
    cx.obj_mut(object).set_field(Off::<u8>::new(at), v);
}

/// The root of an object's parent chain (`+0x14`): the last object before one with none.
fn root_object(cx: &AiCx, object: u32) -> u32 {
    let mut root = object;
    loop {
        let parent = l2::body_u32(cx, root, 0x14);
        if parent == NONE {
            return root;
        }
        root = parent;
    }
}

// ---------------------------------------------------------------------------------------------
// The character tag's blocks (`1e49d0` to `1e4b10`, `1e4be0`)
// ---------------------------------------------------------------------------------------------

/// The pointer at `pointer_at` of the nearest tag in `character`'s parent chain (`+8`) whose count at
/// `count_at` is above zero, as a guest pointer; zero when the chain has none or `character` is none.
fn character_block(cx: &mut AiCx, character: u32, count_at: u32, pointer_at: u32) -> u32 {
    let found = read_character_block(
        |at| Ok::<_, std::convert::Infallible>(cx.mem_u32(at)),
        character,
        count_at,
        pointer_at,
    ).unwrap();
    if let Some(block) = found {
        return block;
    }
    // Retail walks a looping chain for ever; the walk ends as one with no such block.
    logging::gap!(0, "sim-ai: character_block (0x1e49d0): a character's parent chain loops; the walk ends")
}

fn read_character_block<E>(
    mut read: impl FnMut(u32) -> Result<u32, E>,
    mut tag: u32,
    count_at: u32,
    pointer_at: u32,
) -> Result<Option<u32>, E> {
    for _ in 0..=0x1_0000 {
        if tag == NONE {
            return Ok(Some(0));
        }
        let tags = read(TAG_INDEX)?;
        let definition = read(tags.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))?;
        if (read(definition.wrapping_add(count_at))? as i32) > 0 {
            return read(definition.wrapping_add(pointer_at)).map(Some);
        }
        tag = read(definition.wrapping_add(8))?;
    }
    Ok(None)
}

/// `1e49d0` (`ecx` a character tag): the block at tag `+0x48` of the nearest tag whose count at `+0x44`
/// is above zero, as a guest pointer; zero when none has one.
pub fn character_definition_placement_properties_get(cx: &mut AiCx, character: u32) -> u32 {
    character_block(cx, character, 0x44, 0x48)
}

/// `1e4a10` (`ecx` a character tag): as `1e49d0` for the count at `+0x3c` and the block at `+0x40`.
pub fn character_definition_vitality_properties_get(cx: &mut AiCx, character: u32) -> u32 {
    character_block(cx, character, 0x3c, 0x40)
}

/// `1e4a50` (`ecx` a character tag): as `1e49d0` for the count at `+0x5c` and the block at `+0x60`.
pub fn character_definition_movement_properties_get(cx: &mut AiCx, character: u32) -> u32 {
    character_block(cx, character, 0x5c, 0x60)
}

/// `1e4a90` (`ecx` a character tag): as `1e49d0` for the count at `+0xb4` and the block at `+0xb8`.
pub fn character_definition_vocalization_properties_get(cx: &mut AiCx, character: u32) -> u32 {
    character_block(cx, character, 0xb4, 0xb8)
}

/// `1e4ad0` (`ecx` a character tag): as `1e49d0` for the count at `+0xbc` and the block at `+0xc0`.
pub fn character_definition_boarding_properties_get(cx: &mut AiCx, character: u32) -> u32 {
    character_block(cx, character, 0xbc, 0xc0)
}

/// `1e4b10` (`ecx` a character tag): as `1e49d0` for the count at `+0xc4` and the block at `+0xc8`.
pub fn character_definition_boss_properties_get(cx: &mut AiCx, character: u32) -> u32 {
    character_block(cx, character, 0xc4, 0xc8)
}

/// `1e4be0` (`ebx` an actor): the element (16 bytes) of the actor's character's block at tag `+0x78` that its
/// stance picks (as `1e4b50` picks its element of the block at `+0x68`): `272a00` gives the stance record, whose
/// signed byte `+0x28` less one is the index, or its word `+0x24` when the byte is zero; no record is index 0.
/// The nearest tag in the parent chain whose count at `+0x74` is above zero answers: a guest pointer to the
/// element for an index below the count (a negative one reads before the block), the block's first element
/// otherwise; zero when no tag has the block or the actor has no character.
pub fn character_definition_engage_multi_properties_get(cx: &mut AiCx, actor: Handle) -> u32 {
    let character = cx.actor(actor).character();
    if character == NONE {
        return 0;
    }
    let mut tag = character;
    for _ in 0..=0x1_0000 {
        // `272a00` is asked again on every tag of the chain, as retail does.
        let index: i16 = match x::ai::actor_get_style(cx, actor) {
            None => 0,
            Some((byte, word)) => {
                if byte != 0 {
                    i16::from(byte as i8).wrapping_sub(1)
                } else {
                    word as i16
                }
            }
        };
        let def = tag_definition(cx, tag);
        let count = cx.mem_u32(def.wrapping_add(0x74)) as i32;
        if count > 0 {
            let base = cx.mem_u32(def.wrapping_add(0x78));
            if i32::from(index) < count {
                return base.wrapping_add((i32::from(index) as u32) << 4);
            }
            return base;
        }
        tag = cx.mem_u32(def.wrapping_add(8));
        if tag == NONE {
            return 0;
        }
    }
    // Retail walks a looping chain for ever; the walk ends as one with no such block.
    logging::gap!(0, "sim-ai: character_definition_engage_multi_properties_get (0x1e4be0): a character's parent chain loops; the walk ends")
}

// ---------------------------------------------------------------------------------------------
// Activation and the unit link
// ---------------------------------------------------------------------------------------------

/// `1e1150` (`eax` an actor, `cx` a team): the actor's team becomes `team`; an actor of a swarm tells the swarm
/// (`290bf0`), any other puts the team in its unit's body word `+0x138`.
pub async fn actor_set_team(cx: &mut AiCx<'_>, actor: Handle, team: i16) {
    let (o7, other, unit) = {
        let a = cx.actor_mut(actor);
        a.set_team(team);
        (a.o7(), a.other(), a.unit())
    };
    if o7 != 0 {
        x::ai::swarm_set_team(cx, other, team).await;
    } else if unit != NONE {
        cx.obj_mut(unit).set_field(Off::<i16>::new(0x138), team);
    }
}

/// `1e11b0` (`eax` an actor, `cl` a flag): the actor is made active (`flag` set) or inactive; whether it is.
/// Making an actor active needs a live unit or swarm object (`1e13f0`), and puts its clump in use (`268810`)
/// when it has one that is not; making it inactive stamps the tick on it. The count of active actors follows.
pub async fn actor_set_active(cx: &mut AiCx<'_>, actor: Handle, flag: u8) -> bool {
    if cx.actor(actor).active() == flag {
        return true;
    }
    if flag != 0 {
        if !crate::actors::actor_runtime_within_structure_bsp(cx, actor).await {
            return false;
        }
        let clump = cx.actor(actor).clump();
        if clump != NONE && l2::clump(cx.ai, clump).active() == 0 {
            x::ai::clump_activate(cx, clump).await;
        }
        cx.actor_mut(actor).set_active(1);
        let n = cx.ai.globals.active_actors();
        cx.ai.globals.set_active_actors(n.wrapping_add(1));
    } else {
        let now = cx.tick.tick;
        let a = cx.actor_mut(actor);
        a.set_active(0);
        a.set_inactive_since(now);
        let n = cx.ai.globals.active_actors();
        cx.ai.globals.set_active_actors(n.wrapping_sub(1));
    }
    true
}

/// `1e1250` (stack 0 an actor): the actor lets go of its unit: the unit's body word `+0x12c` and the actor's
/// unit become none, and the control hand-off is released (`cbf60` with 0). Nothing for an actor with no unit.
pub async fn actor_detach_from_unit(cx: &mut AiCx<'_>, actor: Handle) {
    let unit = cx.actor(actor).unit();
    if unit == NONE {
        return;
    }
    set_obj_u32(cx, unit, 0x12c, NONE);
    cx.actor_mut(actor).set_unit(NONE);
    x::unit::unit_set_actively_controlled(cx, Handle::from_raw(unit), 0).await;
}

/// The bit `index` of the bit array at the guest pointer `bits` (a dword a 32 bits, `sar 5` for the dword).
fn bit_of(cx: &mut AiCx, bits: u32, index: i32) -> bool {
    let word = cx.mem_u32(bits.wrapping_add(((index >> 5) as u32).wrapping_mul(4)));
    word & (1u32 << (index & 31)) != 0
}

/// `1e12b0` (`eax` an actor, stack 0 a pointer to a bit array): whether the array has the bit of the actor's
/// object's root body word `+0x2c` (a bit index; none is never set). A unit actor tests its unit's root (`baf80`);
/// a swarm actor tests the root of each of the swarm's objects in turn (the chain from the swarm's first object,
/// `+0x134` and `+0x13a`) and answers at the first that has its bit. An actor with no live object (`1e13f0`),
/// or a swarm actor with no swarm, answers false.
pub async fn actor_test_activation_cluster_bit_vector(cx: &mut AiCx<'_>, actor: Handle, bits: u32) -> bool {
    if !crate::actors::actor_runtime_within_structure_bsp(cx, actor).await {
        return false;
    }
    let (o7, unit, other) = {
        let a = cx.actor(actor);
        (a.o7(), a.unit(), a.other())
    };
    if o7 == 0 {
        let top = x::obj::object_get_ultimate_parent(cx, Handle::from_raw(unit)).await;
        let index = i32::from(l2::body_u16(cx, top, 0x2c) as i16);
        if index == -1 {
            return false;
        }
        return bit_of(cx, bits, index);
    }
    if other == NONE {
        return false;
    }
    let mut current = {
        crate::slot!(cx.ai, swarms, other).object()
    };
    while current != NONE {
        let object = current;
        current = {
            let body = cx.obj(object);
            if body.field(crate::foreign::SWARM_OBJECT_134) != 0 {
                NONE
            } else {
                let at = i32::from(body.field(crate::foreign::SWARM_OBJECT_13A)) + 0xc;
                body.field(Off::<u32>::new(at as u32))
            }
        };
        let root = root_object(cx, object);
        let index = i32::from(l2::body_u16(cx, root, 0x2c) as i16);
        if index == -1 {
            continue;
        }
        if bit_of(cx, bits, index) {
            return true;
        }
    }
    false
}

/// `1e17d0` (`ebx` an actor, stack 0 a prop reference): the actor lets go of the reference wherever it holds it
/// (the target, its flags, the second and third slots, the command script slot, the held-fire slot, the
/// firing-position holder), tells the firing-position holder (`26def0` with none when `+0x3f8` is the reference's),
/// and every behaviour layer's hook at slot `+0x2c`, then the command scripts (`25aa10`).
pub async fn actor_handle_deleted_object(cx: &mut AiCx<'_>, actor: Handle, reference: u32) {
    {
        let a = cx.actor_mut(actor);
        if a.o26c() == reference {
            a.set_o26c(NONE);
            a.set_o266(0);
            a.set_o267(0);
            a.set_o270(0);
        }
        if a.o274() == reference {
            a.set_o274(NONE);
            a.set_o268(0);
        }
        if a.o5ac() == reference {
            a.set_o5ac(NONE);
            a.set_o5b0(-1);
        }
        if a.o348() == reference {
            a.set_o348(NONE);
        }
        if a.o300() == reference {
            a.set_o300(NONE);
            a.set_o304(0);
        }
        if a.o2e8() == reference {
            a.set_o2e8(NONE);
        }
        if a.o7e4() == reference {
            a.set_o7e4(NONE);
        }
    }
    if cx.actor(actor).o3f8() == reference {
        crate::firing_positions::actor_dynamic_firing_set_support_object(cx, actor, NONE).await;
    }
    let mut layer: i16 = 0;
    while cx.actor(actor).stack_top() >= layer {
        let id = cx.actor(actor).layer_behaviour(layer);
        x::ai::behaviour_hook(cx, 0x2c, id, actor, (layer < 4).then_some(layer), reference).await;
        layer += 1;
    }
    crate::perception::cs_handle_deleted_object(cx, actor, reference);
}

// ---------------------------------------------------------------------------------------------
// Answers about the actor
// ---------------------------------------------------------------------------------------------

/// `1e18f0` (`ecx` an actor, `edx` an object, stack 0 a record index, stack 1 an object): the actor tells its
/// unit (`20ba60`) which of the two objects the definition's float `+0x238` ranks higher: a notice of kind `0xbc`
/// when the second ranks above the first, `0xbd` when the first ranks above the second, `0xbe` otherwise. The
/// notice names the word `+0x2c` of the record `index` of the array `[0x4e8c24]` (`0x21c` bytes each). An object
/// that is none ranks 0. Nothing for an actor with no unit.
pub async fn actor_handle_weapon_trade(cx: &mut AiCx<'_>, actor: Handle, first: u32, index: u32, second: u32) {
    fn rank(cx: &AiCx, object: u32) -> f32 {
        if object == NONE {
            0.0
        } else {
            cx.tags.unit_definition_f238(definition_tag(cx, object))
        }
    }
    let rank_first = rank(cx, first);
    let rank_second = rank(cx, second);
    let unit = cx.actor(actor).unit();
    let kind: u32 = if rank_second > rank_first {
        0xbc
    } else if rank_first > rank_second {
        0xbd
    } else {
        0xbe
    };
    if unit == NONE {
        return;
    }
    let header = cx.mem_u32(RECORDS_21C);
    let data = cx.mem_u32(header.wrapping_add(0x44));
    let at = data
        .wrapping_add((index & 0xffff).wrapping_mul(RECORD_21C_BYTES))
        .wrapping_add(0x2c);
    let word = cx.mem_u32(at);
    x::ai::ai_dialogue_event(cx, kind, unit, word, NONE, NONE, None).await;
}

/// `1e1de0` (`ecx` an actor): whether the actor can take a new target: it is active, its counter `+0x328` is
/// above 2, its word `+0x306` is within twenty seconds of ticks, and no layer runs the behaviour `0x38`.
pub async fn actor_in_combat(cx: &mut AiCx<'_>, actor: Handle) -> bool {
    let (active, counter, since) = {
        let a = cx.actor(actor);
        (a.active(), a.o328(), a.o306())
    };
    if active == 0 || counter <= 2 {
        return false;
    }
    let window = i32::from(cx.tick.rate_hz as i16).wrapping_mul(HOLD_SECONDS);
    if i32::from(since) > window {
        return false;
    }
    crate::behaviour::table::actor_executing_layer(cx, actor, 0x38) == 0xffff
}

/// `1e1e50` (stack 0 an actor, stack 1 a pointer to three floats, written): whether the actor holds a target
/// reference (`+0x338`) whose track block has a word `+0` above 6, runs the behaviour `0xe`, has a word `+0x722`
/// above zero, and its vector `+0x758` has a length (squared) above zero. The vector is copied to the
/// pointer from the moment those hold, whatever the answer.
pub async fn actor_attacking_target(cx: &mut AiCx<'_>, actor: Handle) -> (bool, Option<[f32; 3]>) {
    let reference = cx.actor(actor).o338();
    if reference == NONE {
        return (false, None);
    }
    let Some(track) = crate::perception::prop_view_get(cx, reference) else {
        return (false, None);
    };
    let word = l2::rd16(l2::track_block(l2::track(cx.ai, track)), 0) as i16;
    if word <= 6 {
        return (false, None);
    }
    if crate::behaviour::table::actor_executing_layer(cx, actor, 0xe) == 0xffff {
        return (false, None);
    }
    let (o722, v) = {
        let a = cx.actor(actor);
        (a.o722(), a.o758())
    };
    if o722 <= 0 {
        return (false, None);
    }
    let squared = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    (squared > 0.0, Some(v))
}

/// `1e1fd0` (`eax` an actor): the weapon in the slot of the unit's byte `+0x213` (an array of handles from `+0x218`),
/// none when the actor has no unit or the byte is -1.
pub fn actor_get_secondary_weapon(cx: &mut AiCx, actor: Handle) -> u32 {
    let unit = cx.actor(actor).unit();
    if unit == NONE {
        return NONE;
    }
    let slot = i16::from(l2::body_u8(cx, unit, 0x213) as i8);
    if slot == -1 {
        return NONE;
    }
    l2::body_u32(
        cx,
        unit,
        0x218u32.wrapping_add((i32::from(slot) as u32).wrapping_mul(4)),
    )
}

/// `1e2030` (`eax` an actor): whether the actor can act with its weapon: it holds one (`1e1f20`), the weapon
/// definition's flag byte `+0x12f` bit 0 is clear, and its unit's byte `+0x19` has bit 1 clear (or it has no unit).
pub fn actor_has_ranged_weapon(cx: &mut AiCx, actor: Handle) -> bool {
    let weapon = crate::actors::held_weapon_of_actor(cx, actor);
    if weapon == NONE {
        return false;
    }
    let definition = definition_tag(cx, weapon);
    let definition = tag_definition(cx, definition);
    if (!mem_u8(cx, definition.wrapping_add(0x12f)) & 1) == 0 {
        return false;
    }
    let unit = cx.actor(actor).unit();
    if unit == NONE {
        return true;
    }
    l2::body_u8(cx, unit, 0x19) & 2 == 0
}

/// `1e20b0` (`eax` an actor): the actor's speed. Its character's block at `+0x5c` (`1e4a50`) gives a class in
/// the word `+0x1a`: 7 is `100000.0`, every other is clamped to 6, one is taken from it, and a class from 1 to 5
/// picks the float `+0x98` of the globals tag's block at `+0xcc` (count `+0xc8`), twice that times `[0x45de0c]`
/// under a square root (on the x87), zero for a class that picks none.
pub fn actor_get_maximum_damage_velocity(cx: &mut AiCx, actor: Handle) -> f32 {
    let character = cx.actor(actor).character();
    let block = character_definition_movement_properties_get(cx, character);
    let class = mem_u16(cx, block.wrapping_add(0x1a)) as i16;
    maximum_damage_velocity(class, |at| Ok::<_, std::convert::Infallible>(cx.mem_u32(at))).unwrap()
}

/// Read an actor's maximum damage velocity from the published actor and tag
/// tables. Only the actor slot's character tag and its movement block are read.
pub fn maximum_damage_velocity_at(mem: &dyn GuestMemory, actor: Handle) -> Result<f32, MemFault> {
    let actors = mem.u32(guest_layout::points::ACTORS.base)?;
    let records = mem.u32(actors.wrapping_add(guest_layout::datum::layout::DATA))?;
    let character_at = records.wrapping_add(u32::from(actor.index()) * crate::records::Actor::SIZE as u32 + 0x54);
    let character = mem.u32(character_at)?;
    let block = read_character_block(|at| mem.u32(at), character, 0x5c, 0x60)?
        .ok_or(MemFault { addr: character_at, len: 4, write: false })?;
    let class = mem.u16(block.wrapping_add(0x1a))? as i16;
    maximum_damage_velocity(class, |at| mem.u32(at))
}

fn maximum_damage_velocity<E>(class: i16, mut read: impl FnMut(u32) -> Result<u32, E>) -> Result<f32, E> {
    if class == 7 {
        return Ok(SPEED_UNBOUNDED);
    }
    let picked = class.min(6).wrapping_sub(1);
    let mut base = 0;
    let globals = read(GLOBALS_TAG)?;
    if (0..6).contains(&picked)
        && globals != 0
        && (read(globals.wrapping_add(0xc8))? as i32) > 0
    {
        let table = read(globals.wrapping_add(0xcc))?;
        base = read(table.wrapping_add((picked as u32) << 2).wrapping_add(0x98))?;
    }
    let x = fp::x87();
    let v = x.load32(base);
    let doubled = x.add(v, v);
    let scaled = x.mul(doubled, x.load32(SPEED_SCALE));
    Ok(f32::from_bits(x.store32(x.sqrt(scaled))))
}

/// `1e28b0` (`eax` an actor, `edi` a pointer to a direction, `xmm0` an amount): when the amount is above the
/// float `+0x50` of the character's block at `+0x3c` (`1e4a10`) the actor keeps it: its flag `+0x3b8` set, the amount
/// at `+0x3bc` and the direction, normalised, at `+0x3c0` (the forward vector when it has no length).
pub fn actor_handle_stun(cx: &mut AiCx, actor: Handle, direction: [f32; 3], amount: f32) {
    actor_stun(cx, actor, amount, |_| direction);
}

/// [`actor_handle_stun`] with the direction where retail holds it, at the guest address `direction_at` (`edi`). The three
/// floats are read only when the amount is above the limit: a stun that returns early leaves `edi` unread, so it
/// may hold anything.
pub fn actor_handle_stun_at(cx: &mut AiCx, actor: Handle, direction_at: u32, amount: f32) {
    actor_stun(cx, actor, amount, |cx| std::array::from_fn(|i| mem_f32(cx, direction_at.wrapping_add(4 * i as u32))));
}

/// `1e28b0`'s body: `direction` is asked for once the amount has passed the limit.
fn actor_stun(cx: &mut AiCx, actor: Handle, amount: f32, direction: impl FnOnce(&mut AiCx) -> [f32; 3]) {
    let character = cx.actor(actor).character();
    let block = character_definition_vitality_properties_get(cx, character);
    if block == 0 {
        return;
    }
    let limit = mem_f32(cx, block.wrapping_add(0x50));
    if amount.partial_cmp(&limit) != Some(std::cmp::Ordering::Greater) {
        return;
    }
    let mut v = direction(cx);
    let length = fp::normalise3(&mut v);
    let a = cx.actor_mut(actor);
    a.set_o3b8(1);
    a.set_o3bc(amount);
    a.set_o3c0(if length == 0.0 { fp::FORWARD } else { v });
}

/// `1e2930` (`ecx` an object, stack 0 an actor): when the object's definition float `+0xd0` is above zero
/// the actor takes notice of the object at mode 4 (`25d020`, no reference, no other).
pub async fn actor_handle_projectile_attach(cx: &mut AiCx<'_>, object: u32, actor: Handle) {
    let definition = definition_tag(cx, object);
    if cx.tags.object_definition_fd0(definition) > 0.0 {
        crate::perception::prop_perceive(cx, actor, object, 4, NONE, NONE).await;
    }
}

/// `1e3480` (`ecx` an object): the actor of a unit (kind 0 or 1: the body's `+0x12c`), or of a swarm's object
/// (kind 12 with `+0x134` zero: the dword at `+4` of the element the word `+0x13a` points at); none otherwise.
pub fn actor_index_from_object(cx: &mut AiCx, object: u32) -> u32 {
    use crate::object_actor::{self, ActorLinkSource, ObjectKind};
    use std::convert::Infallible;

    struct ObjectBody<'a, 'world> {
        cx: &'a AiCx<'world>,
        handle: u32,
    }

    impl ActorLinkSource for ObjectBody<'_, '_> {
        type Error = Infallible;
        type EmbeddedSwarm = i16;

        fn kind(&mut self) -> Result<ObjectKind, Infallible> {
            Ok(ObjectKind(l2::body_u8(self.cx, self.handle, 0xaa)))
        }

        fn unit_actor(&mut self) -> Result<u32, Infallible> {
            Ok(l2::body_u32(self.cx, self.handle, 0x12c))
        }

        fn has_external_swarm(&mut self) -> Result<bool, Infallible> {
            Ok(l2::body_u32(self.cx, self.handle, 0x134) != 0)
        }

        fn embedded_swarm(&mut self) -> Result<Option<i16>, Infallible> {
            Ok(Some(l2::body_u16(self.cx, self.handle, 0x13a) as i16))
        }

        fn swarm_actor(&mut self, offset: i16) -> Result<u32, Infallible> {
            let at = (i32::from(offset) as u32).wrapping_add(4);
            Ok(l2::body_u32(self.cx, self.handle, at))
        }
    }

    match object_actor::actor_index_from_object(&mut ObjectBody { cx, handle: object }) {
        Ok(index) => index,
        Err(never) => match never {},
    }
}

/// `1e3920` (`ecx` an actor): the least distance the actor keeps from its target. A nonzero `+0x4cc` wins.
/// Otherwise the target's definition selects the character's vehicle element (`1e5450`, float `+0x18`).
/// With no target, try the unit's definition when `+0x229` is set, using movement `+8` (`1e4a50`) only
/// when no vehicle element was selected. Nonpositive values default to `0.5` for the target or `0.3`
/// otherwise. The answer is at least `0.2`.
pub async fn actor_destination_tolerance(cx: &mut AiCx<'_>, actor: Handle) -> f32 {
    let (o4cc, target, o229, unit, character) = {
        let a = cx.actor(actor);
        (a.o4cc(), a.o26c(), a.o229(), a.unit(), a.character())
    };
    let mut distance = o4cc;
    if o4cc == 0.0 {
        let mut default = 0.3f32;
        if target != NONE {
            default = 0.5;
            let definition = definition_tag(cx, target);
            if let Some(block) = x::ai::character_vehicle_properties_get(cx, actor, definition) {
                distance = l2::rdf(&block, 0x18);
            }
        } else {
            let vehicle = if o229 != 0 {
                let definition = definition_tag(cx, unit);
                x::ai::character_vehicle_properties_get(cx, actor, definition)
            } else {
                None
            };
            if let Some(block) = vehicle {
                distance = l2::rdf(&block, 0x18);
            } else {
                let block = character_definition_movement_properties_get(cx, character);
                if block != 0 {
                    distance = mem_f32(cx, block.wrapping_add(8));
                }
            }
        }
        // `comiss 0, distance; jb`: above zero, or unordered, goes on to the least.
        if 0.0 >= distance {
            return default;
        }
    }
    if distance > LEAST_DISTANCE {
        distance
    } else {
        LEAST_DISTANCE
    }
}

/// `1e2990` (`ecx` an actor, stack 0 a flag): the actor's update (`1e2a90`), then the unit goes (`flag` set: its
/// two release steps `b83b0` and `b8460` with 1; else released, `b8540`); an actor with no unit takes its swarm
/// out (`28e200`).
pub async fn actor_erase(cx: &mut AiCx<'_>, actor: Handle, flag: u8) {
    let (unit, other) = {
        let a = cx.actor(actor);
        (a.unit(), a.other())
    };
    crate::actors::actor_died(cx, actor).await;
    if unit != NONE {
        if flag != 0 {
            x::obj::object_pre_delete_recursive(cx, unit, 1).await;
            x::obj::object_delete_recursive(cx, unit, 1).await;
        } else {
            x::obj::object_delete(cx, Handle::from_raw(unit)).await;
        }
    } else if other != NONE {
        let swarm = l2::handle(&cx.ai.swarms, other, "swarm");
        crate::swarms::swarm_delete(cx, swarm).await;
    }
}

/// `1e2a00` (`al` `mark`, `edi` an actor, stack 0 `keep`): the actor's object is let go: a swarm actor tells its
/// swarm (`28e2b0`), a unit actor has the flag `0x40` (`mark`) or `0x20` at its body byte `+0x10a` and `b7360`. Unless
/// `keep` the actor is deleted (`1e1a00` with 1) and its squad, when it had one, told (`203360`).
pub async fn actor_kill(cx: &mut AiCx<'_>, actor: Handle, mark: bool, keep: u8) {
    let (o7, other, unit, squad) = {
        let a = cx.actor(actor);
        (a.o7(), a.other(), a.unit(), a.squad())
    };
    if o7 != 0 {
        if other != NONE {
            x::ai::swarm_kill(cx, other).await;
        }
    } else {
        let flags = l2::body_u8(cx, unit, 0x10a);
        set_obj_u8(cx, unit, 0x10a, flags | if mark { 0x40 } else { 0x20 });
        x::obj::object_wake(cx, unit).await;
    }
    if keep == 0 {
        crate::actors::actor_delete(cx, actor, 1).await;
        if squad != NONE {
            x::ai::squad_update_status(cx, squad).await;
        }
    }
}

/// `1e32e0` (`eax` an actor, stack 0 a flag): whether the actor has a unit. With the flag the unit's body word
/// `+0x134` has bit 3 set, its float `+0x2b8` is `0.25`, and the effect word `+0xd4` (when it has one) is queued
/// with the mask `0x800000` (`b58c0`); without it `d0e00` clears the flags and sets `+0x2b8` from `1.0`.
pub async fn actor_set_active_camo(cx: &mut AiCx<'_>, actor: Handle, flag: u8) -> bool {
    let unit = cx.actor(actor).unit();
    if unit == NONE {
        return false;
    }
    if flag != 0 {
        let flags = l2::body_u32(cx, unit, 0x134);
        set_obj_u32(cx, unit, 0x134, flags | 8);
        cx.obj_mut(unit).set_field(Off::<f32>::new(0x2b8), 0.25);
        let word = l2::body_u32(cx, unit, 0xd4);
        if word != NONE {
            x::obj::simulation_entity_update(cx, word, 0x80_0000).await;
        }
    } else {
        x::ai::unit_active_camouflage_disable(cx, unit, 1.0).await;
    }
    true
}

/// `1e3370` (`eax` an actor, `ecx` a pointer to three floats, written): the direction to the actor's goal: a
/// swarm actor has none; with the flag `+0x5d0` it is the position `+0x5ec`, with `+0x50c` the vector from the
/// actor's position `+0x238` to the record `+0x4ec` (`210c90`); otherwise there is none. The direction is
/// normalised; whether it has a length. The pointer is written when there is a direction.
pub async fn actor_get_running_blind_vector(cx: &mut AiCx<'_>, actor: Handle) -> (bool, Option<[f32; 3]>) {
    let (o7, o5d0, o50c) = {
        let a = cx.actor(actor);
        (a.o7(), a.o5d0(), a.o50c())
    };
    if o7 != 0 {
        return (false, None);
    }
    let mut v = if o5d0 != 0 {
        cx.actor(actor).o5ec()
    } else if o50c != 0 {
        let (record, from) = {
            let a = cx.actor(actor);
            (a.o4ec(), a.o238())
        };
        x::ai::f210c90(cx, record.map(f32::to_bits), from).await
    } else {
        return (false, None);
    };
    let length = fp::normalise3(&mut v);
    (length != 0.0, Some(v))
}

/// `1e3400` (`eax` an actor, stack 0 a squad word): the actor leaves its old place and takes `squad`. It lets go
/// of what it holds (`1e22d0` clear), leaves its squad (`203fb0` for a flagged actor, else `203ed0` with 0 when it has
/// one). An actor with a live object (`1e13f0`) joins the squad (`203d70` with 1) unless the word is none; one with
/// none keeps the word in `+0x34`. Then `203f60`.
pub async fn actor_change_squad(cx: &mut AiCx<'_>, actor: Handle, squad: u32) {
    crate::actors::actor_flush_position_indices(cx, false, actor).await;
    let (flag, held) = {
        let a = cx.actor(actor);
        (a.oa(), a.squad())
    };
    if flag != 0 {
        x::ai::squadless_detach_actor(cx, actor).await;
    } else if held != NONE {
        x::ai::squad_detach_actor(cx, actor, 0).await;
    }
    if crate::actors::actor_runtime_within_structure_bsp(cx, actor).await {
        if squad as u16 != 0xffff {
            x::ai::squad_attach_actor(cx, actor, squad, 1).await;
            return;
        }
    } else {
        cx.actor_mut(actor)
            .set_squad_kept(i32::from(squad as i16) as u32);
    }
    x::ai::squadless_attach_actor(cx, actor).await;
}

/// `1e3a00` (`edi` a unit, stack 0 a pointer to the actor's block `+0x22c`, 14 words, read and written): the
/// actor's view of its unit. Words 3 to 5 are the unit's position (`b9dd0`); 6 to 8 its body's `+0x70`; 0 to 2 the
/// marker position (`b8d30`, flags `0x4000095`) of a biped or vehicle, else the position again; 11 to 13 its forward
/// vector (`ba1d0`); 9 and 10 the root object's words `+0x28` and `+0x2c`.
pub async fn actor_input_sample_position(cx: &mut AiCx<'_>, unit: u32, block: &mut [u32; 14]) {
    let position = x::obj::object_get_origin(cx, unit).await;
    for (i, p) in position.iter().enumerate() {
        block[3 + i] = p.to_bits();
    }
    for i in 0..3 {
        block[6 + i] = l2::body_u32(cx, unit, 0x70 + 4 * i as u32);
    }
    let kind = l2::body_u8(cx, unit, 0xaa);
    if (1u32 << (kind & 31)) & 3 != 0 {
        let (words, _) = x::obj::internal_object_get_markers_by_string_id(cx, unit, 0x0400_0095).await;
        block[0..3].copy_from_slice(&words[24..27]);
    } else {
        let at: [u32; 3] = [block[3], block[4], block[5]];
        block[0..3].copy_from_slice(&at);
    }
    let forward = x::obj::object_get_velocities(cx, unit).await;
    for (i, f) in forward.iter().enumerate() {
        block[11 + i] = f.to_bits();
    }
    let root = root_object(cx, unit);
    block[9] = l2::body_u32(cx, root, 0x28);
    block[10] = l2::body_u32(cx, root, 0x2c);
}

/// `1e3b00` (`esi` a unit, stack 0 to 3 four words, `edi` a pointer to three floats, written): a biped's or vehicle's
/// position for the four words (`cb500`), else the body's `+0x30` vector.
pub async fn actor_estimate_position(cx: &mut AiCx<'_>, unit: u32, words: [u32; 4]) -> [f32; 3] {
    f1e3b00_local(cx, unit, words, None).await
}

/// `1e3b00` as [`actor_estimate_position`], for a caller whose third word is a pointer to a vector it holds (`local`, passed by
/// address in place of the word).
pub async fn f1e3b00_local(cx: &mut AiCx<'_>, unit: u32, words: [u32; 4], local: Option<[f32; 3]>) -> [f32; 3] {
    let kind = l2::body_u8(cx, unit, 0xaa);
    if (1u32 << (kind & 31)) & 3 != 0 {
        return x::obj::fcb500_local(cx, unit, words, local).await;
    }
    [
        l2::body_f32(cx, unit, 0x30),
        l2::body_f32(cx, unit, 0x34),
        l2::body_f32(cx, unit, 0x38),
    ]
}

// ---------------------------------------------------------------------------------------------
// Flag setters
// ---------------------------------------------------------------------------------------------

/// The unit control flags an actor asks its unit for: the word `+0x810`, which the unit-control packet carries at
/// its `+0x10` (`UnitControl::flags`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlFlag {
    /// Bit 1: jump.
    Jump,
    /// Bit 11: boost.
    Boost,
    /// Bit 27: lower the weapon.
    LowerWeapon,
}

impl ControlFlag {
    /// The flag's bit in the word.
    pub const fn bit(self) -> u32 {
        match self {
            Self::Jump => 1 << 1,
            Self::Boost => 1 << 11,
            Self::LowerWeapon => 1 << 27,
        }
    }
}

/// Sets or clears one of the actor's unit control flags.
fn set_control(cx: &mut AiCx, actor: Handle, flag: ControlFlag, on: bool) {
    let a = cx.actor_mut(actor);
    let flags = a.o810();
    a.set_o810(if on { flags | flag.bit() } else { flags & !flag.bit() });
}

/// `1e4220` (`actor_unit_control_lower_weapon`; `eax` an actor, `cl` a flag): the flag byte `+0x6d0`, and the
/// lower-weapon control flag follows it.
pub fn actor_unit_control_lower_weapon(cx: &mut AiCx, actor: Handle, flag: u8) {
    cx.actor_mut(actor).set_o6d0(flag);
    set_control(cx, actor, ControlFlag::LowerWeapon, flag != 0);
}

/// `1e4260` (`actor_unit_control_jump`): sets the jump control flag, which asks the actor's unit to jump.
pub fn control_jump(cx: &mut AiCx, actor: Handle) {
    set_control(cx, actor, ControlFlag::Jump, true);
}

/// `1e4290` (`actor_unit_control_boost`; `eax` an actor, stack 0 a flag): the boost control flag follows the flag,
/// but a set flag only sets it when the actor's byte `+0x229` is set, it has no target object (`+0x26c`), or the
/// target's body byte `+0x34c` is zero.
pub fn actor_unit_control_boost(cx: &mut AiCx, actor: Handle, flag: u8) {
    let (o229, target) = {
        let a = cx.actor(actor);
        (a.o229(), a.o26c())
    };
    if flag != 0 && o229 == 0 && target != NONE && l2::body_u8(cx, target, 0x34c) != 0 {
        return;
    }
    set_control(cx, actor, ControlFlag::Boost, flag != 0);
}

/// `1e4310` (`eax` an actor): the unit command `0x16` (`e6900` with no operands) is run for the actor's unit;
/// whether it was taken, in which case the tick is kept at `+0x7c8`.
pub async fn actor_unit_control_throw_grenade(cx: &mut AiCx<'_>, actor: Handle) -> bool {
    let unit = cx.actor(actor).unit();
    let mut block = [0u32; 8];
    block[0] = 0x16;
    if x::unit::fe6900(cx, unit, &mut block).await {
        let now = cx.tick.tick;
        cx.actor_mut(actor).set_o7c8(now);
        true
    } else {
        false
    }
}

/// `1e4570` (`eax` a pointer to a notice record or zero, stack 0 an actor): the actor lets go of its target
/// reference (`2628f0`) and takes the notice's flags: the record's dword `+0x24` has bit 6 (the unit's flag of
/// `1e32e0`), bit 7 (`+0x223`) and bit 8 (`+0x224`), and its word `+0x28` above zero is a level one more than the
/// actor's perception level (`1e4500`). `+0x227` is cleared. An actor that then has the flag `+0x224`, a target
/// object, a unit and no command script runs the unit command `0x1d`; one with a firing-position holder (`+0x3f4`)
/// lets it go (`26def0`).
pub async fn actor_handle_order_change(cx: &mut AiCx<'_>, notice: u32, actor: Handle) {
    x::ai::actor_set_current_firing_position(cx, actor).await;
    cx.actor_mut(actor).set_o227(0);
    let (mut bit6, mut bit7, mut bit8) = (0u8, 0u8, 0u8);
    if notice != 0 {
        let flags = cx.mem_u32(notice.wrapping_add(0x24));
        let level = i32::from(mem_u16(cx, notice.wrapping_add(0x28)) as i16);
        bit6 = (flags >> 6 & 1) as u8;
        bit7 = (flags >> 7 & 1) as u8;
        bit8 = (flags >> 8 & 1) as u8;
        if level > 0 {
            crate::actors::actor_force_combat_status(cx, actor, (level - 1) as i16);
        }
    }
    {
        let a = cx.actor_mut(actor);
        a.set_o224(bit8);
        a.set_o223(bit7);
    }
    actor_set_active_camo(cx, actor, bit6).await;
    let (o224, target, unit, script, holder) = {
        let a = cx.actor(actor);
        (a.o224(), a.o26c(), a.unit(), a.command_script(), a.o3f4())
    };
    if o224 != 0 && target != NONE && unit != NONE && script == NONE {
        x::unit::unit_action_submit(cx, 0x1d, unit).await;
    }
    if holder != NONE {
        crate::firing_positions::actor_dynamic_firing_set_support_object(cx, actor, NONE).await;
    }
}

/// `1e4650` (`eax` an actor, `dl` a flag): the flag `+0x225` is stored; for a unit actor (not a swarm) bit 5 of its
/// unit's body word `+0x134` follows it and `+0x226` is cleared.
pub fn actor_berserk(cx: &mut AiCx, actor: Handle, flag: u8) {
    let (old, o7, unit) = {
        let a = cx.actor(actor);
        (a.o225(), a.o7(), a.unit())
    };
    if old == flag {
        return;
    }
    cx.actor_mut(actor).set_o225(flag);
    if o7 != 0 {
        return;
    }
    let flags = l2::body_u32(cx, unit, 0x134);
    set_obj_u32(
        cx,
        unit,
        0x134,
        if flag != 0 {
            flags | 0x20
        } else {
            flags & !0x20
        },
    );
    cx.actor_mut(actor).set_o226(0);
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    use sim_objects::ObjectRecord;
    use sim_world::{Rng, Tick};

    use super::*;
    use crate::cx::{Game, Objects, Players};
    use crate::entry::{Args, Ret};
    use crate::nav::Nav;
    use crate::records::{Actor, PropRef, Track};
    use crate::store::Ai;
    use crate::tags::AiTags;
    use crate::x::{Host, HostFuture, Stores};

    /// The guest: its memory, the calls that left the AI and the answer every call gets.
    #[derive(Default)]
    struct Guest {
        mem: HashMap<u32, u8>,
        /// The addresses `read_mem` was asked for, in order.
        reads: Vec<u32>,
        /// Address, `eax`, `ecx`, stack 0 and 1, the first word of the first block and `esi`.
        calls: Vec<(u32, u32, u32, [u32; 2], u32, u32)>,
        ret: Ret,
    }

    impl Guest {
        fn put(&mut self, at: u32, v: u32) {
            for (i, b) in v.to_le_bytes().iter().enumerate() {
                self.mem.insert(at + i as u32, *b);
            }
        }

        fn put_f32(&mut self, at: u32, v: f32) {
            self.put(at, v.to_bits());
        }

        fn addresses(&self) -> Vec<u32> {
            self.calls.iter().map(|c| c.0).collect()
        }
    }

    impl Host for Guest {
        fn callout<'a>(
            &'a mut self,
            addr: u32,
            args: &'a mut Args,
            _st: Stores<'a>,
        ) -> HostFuture<'a> {
            let first = args.mem[0].as_ref().map(|m| m.words[0]).unwrap_or(0);
            self.calls.push((
                addr,
                args.eax(),
                args.ecx(),
                [args.stack(0), args.stack(1)],
                first,
                args.esi(),
            ));
            let ret = self.ret;
            Box::pin(async move { ret })
        }

        fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
            self.reads.push(addr);
            for (i, b) in out.iter_mut().enumerate() {
                *b = self
                    .mem
                    .get(&addr.wrapping_add(i as u32))
                    .copied()
                    .unwrap_or(0);
            }
        }

        fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
            for (i, b) in bytes.iter().enumerate() {
                self.mem.insert(addr.wrapping_add(i as u32), *b);
            }
        }
    }

    struct World {
        ai: Ai,
        objects: Objects,
        rng: Rng,
        tags: AiTags,
        nav: Nav,
        players: Players,
        game: Game,
        guest: Guest,
        tick: u32,
    }

    /// An `AiCx` over a `World`, at 30 Hz.
    macro_rules! cx {
        ($w:expr) => {
            AiCx {
                ai: &mut $w.ai,
                objects: &mut $w.objects,
                players: &$w.players,
                game: &$w.game,
                rng: &mut $w.rng,
                tick: Tick::new($w.tick, 30),
                tags: &$w.tags,
                nav: &$w.nav,
                host: &mut $w.guest,
            }
        };
    }

    fn run<T>(f: impl Future<Output = T>) -> T {
        let mut f = std::pin::pin!(f);
        let mut c = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(v) = f.as_mut().poll(&mut c) {
                return v;
            }
        }
    }

    impl World {
        fn new() -> Self {
            Self {
                ai: Ai::new(),
                objects: Objects::default(),
                rng: Rng::new(1),
                tags: AiTags::default(),
                nav: Nav::default(),
                players: Players::default(),
                game: Game::default(),
                guest: Guest::default(),
                tick: 0,
            }
        }

        /// A live actor with every handle none and no behaviour layers.
        fn actor(&mut self) -> Handle {
            let h = self.ai.actors.alloc(Actor::default()).expect("room");
            let a = self.ai.actors.get_mut(h).expect("live");
            a.set_unit(NONE);
            a.set_other(NONE);
            a.set_clump(NONE);
            a.set_character(NONE);
            a.set_prop_refs(NONE);
            a.set_o26c(NONE);
            a.set_command_script(NONE);
            a.set_o3f4(NONE);
            a.set_o3f8(NONE);
            a.set_stack_top(-1);
            h
        }

        /// A live object of `kind` with no parent.
        fn object(&mut self, kind: u8) -> Handle {
            let mut body = vec![0u8; 0x400];
            body[0x14..0x18].copy_from_slice(&NONE.to_le_bytes());
            body[0xaa] = kind;
            let record = ObjectRecord {
                kind,
                body_size: 0x400,
                body,
                ..ObjectRecord::default()
            };
            self.objects.alloc(record).expect("room")
        }

        fn set_u32(&mut self, object: Handle, at: u32, v: u32) {
            self.objects
                .get_mut(object)
                .expect("live")
                .set_field(Off::<u32>::new(at), v);
        }

        fn set_u8(&mut self, object: Handle, at: u32, v: u8) {
            self.objects
                .get_mut(object)
                .expect("live")
                .set_field(Off::<u8>::new(at), v);
        }

        fn get_u32(&mut self, object: Handle, at: u32) -> u32 {
            let cx = cx!(self);
            l2::body_u32(&cx, object.raw(), at)
        }

        fn set_actor(&mut self, actor: Handle, f: impl FnOnce(&mut Actor)) {
            f(self.ai.actors.get_mut(actor).expect("live"));
        }

        /// The tag index at `0x1000`: the tag `n` has its definition at `0x2000 + 0x1000 * n`.
        fn tag_index(&mut self) {
            self.guest.put(TAG_INDEX, 0x1000);
            for n in 0..4u32 {
                self.guest.put(0x1000 + n * 16 + 8, 0x2000 + 0x1000 * n);
                self.guest.put(0x2000 + 0x1000 * n + 8, NONE);
            }
        }
    }

    fn tag(n: u32) -> u32 {
        0xe000_0000 | n
    }

    #[test]
    fn a_character_block_comes_from_the_nearest_tag_that_has_one() {
        let mut w = World::new();
        w.tag_index();
        // Tag 2 has no block and names tag 1 as its parent; tag 1 has them.
        w.guest.put(0x4000 + 8, tag(1));
        w.guest.put(0x3000 + 0x44, 2);
        w.guest.put(0x3000 + 0x48, 0x5000);
        w.guest.put(0x3000 + 0x3c, 1);
        w.guest.put(0x3000 + 0x40, 0x6000);
        let mut cx = cx!(w);
        assert_eq!(character_definition_placement_properties_get(&mut cx, tag(2)), 0x5000);
        assert_eq!(character_definition_vitality_properties_get(&mut cx, tag(2)), 0x6000);
        // No tag in the chain has the `+0x5c` block, and none is none.
        assert_eq!(character_definition_movement_properties_get(&mut cx, tag(2)), 0);
        assert_eq!(character_definition_movement_properties_get(&mut cx, NONE), 0);
    }

    #[test]
    fn a_team_goes_to_the_unit_or_tells_the_swarm() {
        let mut w = World::new();
        let unit = w.object(0);
        let a = w.actor();
        w.set_actor(a, |a| a.set_unit(unit.raw()));
        run(actor_set_team(&mut cx!(w), a, 5));
        assert_eq!(w.ai.actors.get(a).expect("live").team(), 5);
        let cx = cx!(w);
        assert_eq!(l2::body_u16(&cx, unit.raw(), 0x138), 5);
        assert!(w.guest.calls.is_empty());

        let swarm = w.actor();
        w.set_actor(swarm, |a| {
            a.set_o7(1);
            a.set_other(3);
        });
        run(actor_set_team(&mut cx!(w), swarm, -2));
        assert_eq!(w.guest.addresses(), vec![0x290bf0]);
        assert_eq!(w.guest.calls[0].1, 3);
        assert_eq!(w.guest.calls[0].5 as i16, -2);
    }

    #[test]
    fn going_inactive_stamps_the_tick_and_counts_down() {
        let mut w = World::new();
        w.tick = 77;
        w.ai.globals.set_active_actors(3);
        let a = w.actor();
        w.set_actor(a, |a| a.set_active(1));
        assert!(run(actor_set_active(&mut cx!(w), a, 0)));
        let rec = w.ai.actors.get(a).expect("live");
        assert_eq!((rec.active(), rec.inactive_since()), (0, 77));
        assert_eq!(w.ai.globals.active_actors(), 2);
        // The same state again changes nothing.
        assert!(run(actor_set_active(&mut cx!(w), a, 0)));
        assert_eq!(w.ai.globals.active_actors(), 2);
        assert!(w.guest.calls.is_empty());
    }

    #[test]
    fn going_active_needs_a_live_object_and_counts_up() {
        let mut w = World::new();
        let unit = w.object(0);
        w.guest.ret = Ret::eax(unit.raw());
        let a = w.actor();
        w.set_actor(a, |a| a.set_unit(unit.raw()));
        assert!(run(actor_set_active(&mut cx!(w), a, 1)));
        assert_eq!(w.ai.actors.get(a).expect("live").active(), 1);
        assert_eq!(w.ai.globals.active_actors(), 1);
        // A dead unit (body flag 18) keeps it inactive.
        let dead = w.object(0);
        w.objects
            .get_mut(dead)
            .expect("live")
            .set_field(ObjectCore::BODY_FLAGS, 1 << 18);
        w.guest.ret = Ret::eax(dead.raw());
        let b = w.actor();
        w.set_actor(b, |a| a.set_unit(dead.raw()));
        assert!(!run(actor_set_active(&mut cx!(w), b, 1)));
        assert_eq!(w.ai.actors.get(b).expect("live").active(), 0);
        assert_eq!(w.ai.globals.active_actors(), 1);
    }

    #[test]
    fn letting_go_of_the_unit_clears_both_ends_and_releases_it() {
        let mut w = World::new();
        let unit = w.object(0);
        let a = w.actor();
        w.set_actor(a, |a| a.set_unit(unit.raw()));
        run(actor_detach_from_unit(&mut cx!(w), a));
        assert_eq!(w.ai.actors.get(a).expect("live").unit(), NONE);
        assert_eq!(w.get_u32(unit, 0x12c), NONE);
        assert_eq!(w.guest.calls.len(), 1);
        assert_eq!(
            (w.guest.calls[0].0, w.guest.calls[0].3),
            (0xcbf60, [unit.raw(), 0])
        );
        // An actor with no unit does nothing.
        run(actor_detach_from_unit(&mut cx!(w), a));
        assert_eq!(w.guest.calls.len(), 1);
    }

    #[test]
    fn a_unit_actor_tests_its_roots_bit() {
        let mut w = World::new();
        let unit = w.object(0);
        w.objects
            .get_mut(unit)
            .expect("live")
            .set_field(Off::<u16>::new(0x2c), 5);
        w.guest.ret = Ret::eax(unit.raw());
        let a = w.actor();
        w.set_actor(a, |a| a.set_unit(unit.raw()));
        w.guest.put(0x7000, 0x20);
        assert!(run(actor_test_activation_cluster_bit_vector(&mut cx!(w), a, 0x7000)));
        w.guest.put(0x7000, 0x10);
        assert!(!run(actor_test_activation_cluster_bit_vector(&mut cx!(w), a, 0x7000)));
        // A word of none is never set.
        w.objects
            .get_mut(unit)
            .expect("live")
            .set_field(Off::<u16>::new(0x2c), 0xffff);
        w.guest.put(0x7000, u32::MAX);
        assert!(!run(actor_test_activation_cluster_bit_vector(&mut cx!(w), a, 0x7000)));
    }

    #[test]
    fn letting_go_of_a_reference_clears_only_the_slots_that_hold_it() {
        let mut w = World::new();
        let a = w.actor();
        w.set_actor(a, |a| {
            a.set_o26c(9);
            a.set_o266(1);
            a.set_o274(8);
            a.set_o268(1);
            a.set_o5ac(9);
            a.set_o300(9);
            a.set_o304(4);
            a.set_o2e8(7);
        });
        run(actor_handle_deleted_object(&mut cx!(w), a, 9));
        let r = w.ai.actors.get(a).expect("live");
        assert_eq!((r.o26c(), r.o266(), r.o270()), (NONE, 0, 0));
        assert_eq!((r.o274(), r.o268()), (8, 1));
        assert_eq!((r.o5ac(), r.o5b0()), (NONE, -1));
        assert_eq!((r.o300(), r.o304()), (NONE, 0));
        assert_eq!(r.o2e8(), 7);
    }

    #[test]
    fn an_actor_can_take_a_target_when_nothing_holds_it_back() {
        let mut w = World::new();
        let a = w.actor();
        w.set_actor(a, |a| {
            a.set_active(1);
            a.set_o328(3);
            a.set_o306(600);
        });
        assert!(run(actor_in_combat(&mut cx!(w), a)));
        assert!(w.guest.calls.is_empty());
        w.set_actor(a, |a| {
            a.set_stack_top(2);
            a.layer_mut(2)[0] = 0x38;
        });
        assert!(!run(actor_in_combat(&mut cx!(w), a)));
        // Too soon after the word, too few, or inactive: no call is made.
        let calls = w.guest.calls.len();
        w.set_actor(a, |a| a.set_o306(601));
        assert!(!run(actor_in_combat(&mut cx!(w), a)));
        w.set_actor(a, |a| {
            a.set_o306(0);
            a.set_o328(2);
        });
        assert!(!run(actor_in_combat(&mut cx!(w), a)));
        w.set_actor(a, |a| {
            a.set_o328(9);
            a.set_active(0);
        });
        assert!(!run(actor_in_combat(&mut cx!(w), a)));
        assert_eq!(w.guest.calls.len(), calls);
    }

    #[test]
    fn the_vector_is_handed_out_once_the_conditions_hold() {
        let mut w = World::new();
        let track = w.ai.tracks.alloc(Track::default()).expect("room");
        w.ai.tracks.get_mut(track).expect("live").bytes[0x70] = 7;
        let reference = w.ai.prop_refs.alloc(PropRef::default()).expect("room");
        w.ai.prop_refs
            .get_mut(reference)
            .expect("live")
            .set_track(0);
        let a = w.actor();
        w.set_actor(a, |a| {
            a.set_o338(reference.raw());
            a.set_stack_top(0);
            a.layer_mut(0)[0] = 0xe;
            a.set_o722(1);
            a.set_o758([3.0, 0.0, 4.0]);
        });
        assert_eq!(run(actor_attacking_target(&mut cx!(w), a)), (true, Some([3.0, 0.0, 4.0])));
        // A zero vector is handed out too, but is not an answer.
        w.set_actor(a, |a| a.set_o758([0.0; 3]));
        assert_eq!(run(actor_attacking_target(&mut cx!(w), a)), (false, Some([0.0; 3])));
        // The behaviour not running (`0xffff`) stops it before the copy.
        w.set_actor(a, |a| a.set_stack_top(-1));
        assert_eq!(run(actor_attacking_target(&mut cx!(w), a)), (false, None));
    }

    #[test]
    fn the_held_slot_of_the_unit_is_a_weapon_or_none() {
        let mut w = World::new();
        let unit = w.object(0);
        let a = w.actor();
        assert_eq!(actor_get_secondary_weapon(&mut cx!(w), a), NONE);
        w.set_actor(a, |a| a.set_unit(unit.raw()));
        w.set_u8(unit, 0x213, 0xff);
        assert_eq!(actor_get_secondary_weapon(&mut cx!(w), a), NONE);
        w.set_u8(unit, 0x213, 2);
        w.set_u32(unit, 0x218 + 8, 0xabcd);
        assert_eq!(actor_get_secondary_weapon(&mut cx!(w), a), 0xabcd);
    }

    #[test]
    fn the_speed_is_a_class_of_the_character_scaled_under_a_root() {
        let mut w = World::new();
        w.tag_index();
        // Tag 1: the block at `+0x60` is at 0x8000, its word `+0x1a` the class.
        w.guest.put(0x3000 + 0x5c, 1);
        w.guest.put(0x3000 + 0x60, 0x8000);
        w.guest.put(0x8000 + 0x1a, 7);
        let a = w.actor();
        w.set_actor(a, |a| a.set_character(tag(1)));
        assert_eq!(actor_get_maximum_damage_velocity(&mut cx!(w), a), 100_000.0);
        // Class 2 picks the second float of the globals tag's table.
        w.guest.put(0x8000 + 0x1a, 2);
        w.guest.put(GLOBALS_TAG, 0x9000);
        w.guest.put(0x9000 + 0xc8, 6);
        w.guest.put(0x9000 + 0xcc, 0xa000);
        w.guest.put_f32(0xa000 + 4 + 0x98, 2.0);
        let expect = ((4.0f64 * f64::from(f32::from_bits(SPEED_SCALE))).sqrt()) as f32;
        assert_eq!(actor_get_maximum_damage_velocity(&mut cx!(w), a), expect);
        // Class 0 picks none: the root of zero.
        w.guest.put(0x8000 + 0x1a, 0);
        assert_eq!(actor_get_maximum_damage_velocity(&mut cx!(w), a), 0.0);
    }

    #[test]
    fn a_stronger_amount_is_kept_with_its_direction_normalised() {
        let mut w = World::new();
        w.tag_index();
        w.guest.put(0x3000 + 0x3c, 1);
        w.guest.put(0x3000 + 0x40, 0x8000);
        w.guest.put_f32(0x8000 + 0x50, 1.0);
        let a = w.actor();
        w.set_actor(a, |a| a.set_character(tag(1)));
        actor_handle_stun(&mut cx!(w), a, [0.0, 3.0, 4.0], 1.0);
        assert_eq!(
            w.ai.actors.get(a).expect("live").o3b8(),
            0,
            "an amount equal to the limit is not above it"
        );
        actor_handle_stun(&mut cx!(w), a, [0.0, 3.0, 4.0], 2.0);
        let r = w.ai.actors.get(a).expect("live");
        let inverse = 1.0f32 / 5.0;
        assert_eq!(
            (r.o3b8(), r.o3bc(), r.o3c0()),
            (1, 2.0, [0.0, 3.0 * inverse, 4.0 * inverse])
        );
        actor_handle_stun(&mut cx!(w), a, [0.0; 3], 3.0);
        assert_eq!(w.ai.actors.get(a).expect("live").o3c0(), fp::FORWARD);
    }

    /// Where the stun tests keep the direction a stun's `edi` points at.
    const DIRECTION: u32 = 0x7000;

    /// An enabled AI, an actor whose character's limit is 1.0, its biped object and a direction `(0, 3, 4)` at
    /// [`DIRECTION`].
    fn stunnable(w: &mut World) -> (Handle, Handle) {
        w.ai.globals.set_on(1);
        w.ai.globals.set_enabled(1);
        w.tag_index();
        w.guest.put(0x3000 + 0x3c, 1);
        w.guest.put(0x3000 + 0x40, 0x8000);
        w.guest.put_f32(0x8000 + 0x50, 1.0);
        for (i, v) in [0.0f32, 3.0, 4.0].into_iter().enumerate() {
            w.guest.put_f32(DIRECTION + 4 * i as u32, v);
        }
        let a = w.actor();
        w.set_actor(a, |a| a.set_character(tag(1)));
        let o = w.object(0);
        w.set_u32(o, 0x12c, a.raw());
        (a, o)
    }

    /// Whether the guest was asked for any of the direction's three words.
    fn direction_read(w: &World) -> bool {
        w.guest.reads.iter().any(|at| (DIRECTION..DIRECTION + 12).contains(at))
    }

    /// `1c9e10` with the AI on: the object's actor keeps an amount above its limit, with the direction read from
    /// `edi` and normalised, and no call leaves the AI.
    #[test]
    fn an_objects_stun_reaches_its_actor_with_the_direction_at_edi() {
        let mut w = World::new();
        let (a, o) = stunnable(&mut w);
        crate::top::ai_handle_stun(&mut cx!(w), o.raw(), DIRECTION, 2.0);
        let inverse = 1.0f32 / 5.0;
        let r = w.ai.actors.get(a).expect("live");
        assert_eq!((r.o3b8(), r.o3bc(), r.o3c0()), (1, 2.0, [0.0, 3.0 * inverse, 4.0 * inverse]));
        assert!(direction_read(&w));
        assert!(w.guest.addresses().is_empty());
    }

    /// An amount that is not above the limit returns before `edi` is used: the direction is not read.
    #[test]
    fn a_stun_not_above_the_limit_leaves_edi_unread() {
        let mut w = World::new();
        let (a, o) = stunnable(&mut w);
        for amount in [1.0, 0.5, f32::NAN] {
            crate::top::ai_handle_stun(&mut cx!(w), o.raw(), DIRECTION, amount);
        }
        assert_eq!(w.ai.actors.get(a).expect("live").o3b8(), 0);
        assert!(!direction_read(&w));
    }

    /// A direction with no length keeps the forward vector, as `1e28b0` copies it.
    #[test]
    fn a_stun_with_no_direction_keeps_the_forward_vector() {
        let mut w = World::new();
        let (a, o) = stunnable(&mut w);
        for i in 0..3 {
            w.guest.put_f32(DIRECTION + 4 * i, 0.0);
        }
        crate::top::ai_handle_stun(&mut cx!(w), o.raw(), DIRECTION, 3.0);
        let r = w.ai.actors.get(a).expect("live");
        assert_eq!((r.o3b8(), r.o3bc(), r.o3c0()), (1, 3.0, fp::FORWARD));
    }

    /// With the AI off, or an object with no actor, `1c9e10` does nothing and reads nothing, whatever `edi` holds.
    #[test]
    fn a_stun_with_the_ai_off_or_no_actor_reads_nothing() {
        let mut w = World::new();
        let (a, o) = stunnable(&mut w);
        w.ai.globals.set_enabled(0);
        crate::top::ai_handle_stun(&mut cx!(w), o.raw(), DIRECTION, 2.0);
        w.ai.globals.set_enabled(1);
        w.set_u32(o, 0x12c, NONE);
        crate::top::ai_handle_stun(&mut cx!(w), o.raw(), DIRECTION, 2.0);
        assert_eq!(w.ai.actors.get(a).expect("live").o3b8(), 0);
        assert!(w.guest.reads.is_empty(), "{:x?}", w.guest.reads);
        assert!(w.guest.addresses().is_empty());
    }

    #[test]
    fn the_control_flags_follow_the_setters() {
        let mut w = World::new();
        let a = w.actor();
        w.set_actor(a, |a| a.set_o810(0x10));
        actor_unit_control_lower_weapon(&mut cx!(w), a, 1);
        let r = w.ai.actors.get(a).expect("live");
        assert_eq!((r.o6d0(), r.o810()), (1, 0x0800_0010));
        actor_unit_control_lower_weapon(&mut cx!(w), a, 0);
        let r = w.ai.actors.get(a).expect("live");
        assert_eq!((r.o6d0(), r.o810()), (0, 0x10));
        control_jump(&mut cx!(w), a);
        assert_eq!(w.ai.actors.get(a).expect("live").o810(), 0x12);
    }

    #[test]
    fn a_jump_only_sets_its_own_flag_and_stays_set() {
        let mut w = World::new();
        let a = w.actor();
        w.set_actor(a, |a| a.set_o810(ControlFlag::Boost.bit() | ControlFlag::LowerWeapon.bit()));
        control_jump(&mut cx!(w), a);
        control_jump(&mut cx!(w), a);
        assert_eq!(w.ai.actors.get(a).expect("live").o810(), 0x0800_0802);
        assert_eq!(
            (ControlFlag::Jump.bit(), ControlFlag::Boost.bit(), ControlFlag::LowerWeapon.bit()),
            (0x2, 0x800, 0x0800_0000)
        );
    }

    #[test]
    fn bit_11_needs_the_flag_and_a_target_that_allows_it() {
        let mut w = World::new();
        let target = w.object(0);
        let a = w.actor();
        // No target object: set.
        actor_unit_control_boost(&mut cx!(w), a, 1);
        assert_eq!(w.ai.actors.get(a).expect("live").o810(), 0x800);
        actor_unit_control_boost(&mut cx!(w), a, 0);
        assert_eq!(w.ai.actors.get(a).expect("live").o810(), 0);
        // A target whose byte `+0x34c` is set stops it unless `+0x229` is.
        w.set_u8(target, 0x34c, 1);
        w.set_actor(a, |a| a.set_o26c(target.raw()));
        actor_unit_control_boost(&mut cx!(w), a, 1);
        assert_eq!(w.ai.actors.get(a).expect("live").o810(), 0);
        w.set_actor(a, |a| a.set_o229(1));
        actor_unit_control_boost(&mut cx!(w), a, 1);
        assert_eq!(w.ai.actors.get(a).expect("live").o810(), 0x800);
        w.set_actor(a, |a| {
            a.set_o229(0);
            a.set_o810(0);
        });
        w.set_u8(target, 0x34c, 0);
        actor_unit_control_boost(&mut cx!(w), a, 1);
        assert_eq!(w.ai.actors.get(a).expect("live").o810(), 0x800);
    }

    #[test]
    fn the_unit_follows_the_flag_only_when_it_changes() {
        let mut w = World::new();
        let unit = w.object(0);
        w.set_u32(unit, 0x134, 0x41);
        let a = w.actor();
        w.set_actor(a, |a| {
            a.set_unit(unit.raw());
            a.set_o226(9);
        });
        actor_berserk(&mut cx!(w), a, 1);
        assert_eq!(w.get_u32(unit, 0x134), 0x61);
        let r = w.ai.actors.get(a).expect("live");
        assert_eq!((r.o225(), r.o226()), (1, 0));
        // The same flag changes nothing, not even the byte it would clear.
        w.set_actor(a, |a| a.set_o226(9));
        actor_berserk(&mut cx!(w), a, 1);
        assert_eq!(w.ai.actors.get(a).expect("live").o226(), 9);
        actor_berserk(&mut cx!(w), a, 0);
        assert_eq!(w.get_u32(unit, 0x134), 0x41);
        // A swarm actor only stores it.
        let swarm = w.actor();
        w.set_actor(swarm, |a| a.set_o7(1));
        actor_berserk(&mut cx!(w), swarm, 1);
        assert_eq!(w.ai.actors.get(swarm).expect("live").o225(), 1);
    }

    #[test]
    fn the_actor_of_an_object_depends_on_its_kind() {
        let mut w = World::new();
        let biped = w.object(0);
        w.set_u32(biped, 0x12c, 0x1234);
        assert_eq!(actor_index_from_object(&mut cx!(w), biped.raw()), 0x1234);
        let vehicle = w.object(1);
        w.set_u32(vehicle, 0x12c, 0x55);
        assert_eq!(actor_index_from_object(&mut cx!(w), vehicle.raw()), 0x55);
        let scenery = w.object(5);
        assert_eq!(actor_index_from_object(&mut cx!(w), scenery.raw()), NONE);
        // A kind 12 object with `+0x134` zero names the element its word `+0x13a` points at.
        let swarm = w.object(12);
        w.objects
            .get_mut(swarm)
            .expect("live")
            .set_field(Off::<u16>::new(0x13a), 0x100);
        w.set_u32(swarm, 0x104, 0x77);
        assert_eq!(actor_index_from_object(&mut cx!(w), swarm.raw()), 0x77);
        w.set_u32(swarm, 0x134, 1);
        assert_eq!(actor_index_from_object(&mut cx!(w), swarm.raw()), NONE);
    }

    #[test]
    fn the_least_distance_is_the_larger_of_the_choice_and_a_fifth() {
        let mut w = World::new();
        w.tag_index();
        let a = w.actor();
        w.set_actor(a, |a| a.set_o4cc(0.7));
        assert_eq!(run(actor_destination_tolerance(&mut cx!(w), a)), 0.7);
        w.set_actor(a, |a| a.set_o4cc(0.1));
        assert_eq!(run(actor_destination_tolerance(&mut cx!(w), a)), 0.2f32);
        // No float of its own, no target: the character's `+8`, else the default 0.3.
        w.set_actor(a, |a| {
            a.set_o4cc(0.0);
            a.set_character(tag(1));
        });
        w.guest.put(0x3000 + 0x5c, 1);
        w.guest.put(0x3000 + 0x60, 0x8000);
        w.guest.put_f32(0x8000 + 8, 0.9);
        assert_eq!(run(actor_destination_tolerance(&mut cx!(w), a)), 0.9);
        w.guest.put_f32(0x8000 + 8, -1.0);
        assert_eq!(run(actor_destination_tolerance(&mut cx!(w), a)), 0.3f32);
    }

    #[test]
    fn vehicle_tolerance_uses_the_target_before_the_unit_and_only_falls_back_on_a_miss() {
        use crate::tags_l2::{CharImage, RawBlock};
        let mut w = World::new();
        w.tag_index();
        w.guest.put(0x3000 + 0x5c, 1);
        w.guest.put(0x3000 + 0x60, 0x8000);
        w.guest.put_f32(0x8000 + 8, 0.9);
        let a = w.actor();
        let target = w.object(1);
        let unit = w.object(1);
        w.set_u32(target, 0, tag(3));
        w.set_u32(unit, 0, tag(2));
        w.set_actor(a, |a| {
            a.set_character(tag(1));
            a.set_o26c(target.raw());
            a.set_unit(unit.raw());
            a.set_o229(1);
        });
        let mut data = vec![0; 3 * 0xb4];
        l2::wr32(&mut data, 4, tag(2));
        l2::wrf(&mut data, 0x18, 0.75);
        l2::wr32(&mut data, 0xb4 + 4, tag(1));
        l2::wrf(&mut data, 0xb4 + 0x18, 1.25);
        l2::wr32(&mut data, 2 * 0xb4 + 4, tag(4)); // Present with a zero tolerance.
        let vehicles = RawBlock { count: 3, stride: 0xb4, data };
        w.tags.l2 = std::mem::take(&mut w.tags.l2).with_char(tag(1), CharImage {
            parent: NONE,
            blocks: [(0xe4, vehicles)].into(),
        });
        assert_eq!(run(actor_destination_tolerance(&mut cx!(w), a)), 0.5);
        w.set_u32(target, 0, tag(1));
        assert_eq!(run(actor_destination_tolerance(&mut cx!(w), a)), 1.25);
        w.set_actor(a, |a| a.set_o26c(NONE));
        assert_eq!(run(actor_destination_tolerance(&mut cx!(w), a)), 0.75);
        w.set_u32(unit, 0, tag(4));
        assert_eq!(run(actor_destination_tolerance(&mut cx!(w), a)), 0.3);
        assert!(w.guest.reads.is_empty());
        w.set_u32(unit, 0, tag(3));
        assert_eq!(run(actor_destination_tolerance(&mut cx!(w), a)), 0.9);
        assert!(w.guest.calls.is_empty());
    }

    #[test]
    fn the_goal_direction_is_normalised_and_a_swarm_has_none() {
        let mut w = World::new();
        let a = w.actor();
        w.set_actor(a, |a| {
            a.set_o5d0(1);
            a.set_o5ec([0.0, 0.0, 2.0]);
        });
        assert_eq!(run(actor_get_running_blind_vector(&mut cx!(w), a)), (true, Some([0.0, 0.0, 1.0])));
        w.set_actor(a, |a| a.set_o5ec([0.0; 3]));
        assert_eq!(run(actor_get_running_blind_vector(&mut cx!(w), a)), (false, Some([0.0; 3])));
        // Neither flag: no direction, nothing written.
        w.set_actor(a, |a| a.set_o5d0(0));
        assert_eq!(run(actor_get_running_blind_vector(&mut cx!(w), a)), (false, None));
        w.set_actor(a, |a| a.set_o7(1));
        assert_eq!(run(actor_get_running_blind_vector(&mut cx!(w), a)), (false, None));
    }

    #[test]
    fn the_unit_command_is_stamped_only_when_it_is_taken() {
        let mut w = World::new();
        w.tick = 90;
        let a = w.actor();
        w.guest.ret = Ret::al(true);
        assert!(run(actor_unit_control_throw_grenade(&mut cx!(w), a)));
        assert_eq!(w.ai.actors.get(a).expect("live").o7c8(), 90);
        assert_eq!(w.guest.calls[0].0, 0xe6900);
        assert_eq!(
            w.guest.calls[0].4, 0x16,
            "the command word is the block's first"
        );
        w.tick = 91;
        w.guest.ret = Ret::al(false);
        assert!(!run(actor_unit_control_throw_grenade(&mut cx!(w), a)));
        assert_eq!(w.ai.actors.get(a).expect("live").o7c8(), 90);
    }

    #[test]
    fn the_unit_is_marked_or_cleared_by_the_flag() {
        let mut w = World::new();
        let a = w.actor();
        assert!(!run(actor_set_active_camo(&mut cx!(w), a, 1)), "no unit: no answer");
        let unit = w.object(0);
        w.set_actor(a, |a| a.set_unit(unit.raw()));
        w.set_u32(unit, 0x134, 0x100);
        w.set_u32(unit, 0xd4, NONE);
        assert!(run(actor_set_active_camo(&mut cx!(w), a, 1)));
        assert_eq!(w.get_u32(unit, 0x134), 0x108);
        let cx = cx!(w);
        assert_eq!(l2::body_f32(&cx, unit.raw(), 0x2b8), 0.25);
        assert!(
            w.guest.calls.is_empty(),
            "an effect word of none queues nothing"
        );
        w.set_u32(unit, 0xd4, 6);
        assert!(run(actor_set_active_camo(&mut cx!(w), a, 1)));
        assert_eq!(
            (w.guest.calls[0].0, w.guest.calls[0].3),
            (0xb58c0, [6, 0x80_0000])
        );
        assert!(run(actor_set_active_camo(&mut cx!(w), a, 0)));
        assert_eq!(w.guest.calls[1].0, 0xd0e00);
    }

    #[test]
    fn a_non_unit_object_has_its_own_position() {
        let mut w = World::new();
        let o = w.object(5);
        w.objects
            .get_mut(o)
            .expect("live")
            .set_field(Off::<f32>::new(0x30), 1.5);
        w.objects
            .get_mut(o)
            .expect("live")
            .set_field(Off::<f32>::new(0x38), -2.0);
        assert_eq!(run(actor_estimate_position(&mut cx!(w), o.raw(), [0; 4])), [1.5, 0.0, -2.0]);
        assert!(w.guest.calls.is_empty());
    }
}
