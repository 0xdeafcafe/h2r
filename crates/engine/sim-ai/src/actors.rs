//! Actors (lane 1): `1df5d0` to `1e5500`. The per-actor system `1e2f50` and
//! its passes, the active-actor iterator, the teardown and the unit control.
//!
//! An actor is a slot of `Ai::actors`; every function names it by the handle
//! it was given and resolves the handle again after a call that can change
//! the array (rule 7).

use sim_objects::{ObjectCore, ObjectRecord, UnitPart};
use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::foreign;
use crate::fp;
use crate::gap;
use crate::records::UnitControl;
use crate::tags::{CharBlock3c, CharWeapon};
use crate::x;

const NONE: u32 = u32::MAX;
/// `[0x470fa0]`: a `.data` word, all ones as loaded, that `1e22d0` writes into an actor's table.
pub(crate) const WORD_470FA0: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1df5d0, "actors::game_team_is_ally"),
    (0x1e13f0, "actors::actor_runtime_within_structure_bsp"),
    (0x1e1740, "actors::actor_handle_deleted_actor"),
    (0x1e1a00, "actors::actor_delete"),
    (0x1e2150, "actors::actor_flush_prop"),
    (0x1e1f20, "actors::held_weapon_of_actor"),
    (0x1e22d0, "actors::actor_flush_position_indices"),
    (0x1e2a90, "actors::actor_died"),
    (0x1e2f50, "actors::actors_update"),
    (0x1e31b0, "actors::actor_freeze_unit"),
    (0x1e3240, "actors::teardown"),
    (0x1e34e0, "actors::actor_update"),
    (0x1e35f0, "actors::actor_general_update"),
    (0x1e36d0, "actors::actor_memory_update"),
    (0x1e3790, "actors::actor_get_timeslices"),
    (0x1e3860, "actors::actor_clear_output"),
    (0x1e3b60, "actors::actor_input_update"),
    (0x1e4390, "actors::actor_unit_control"),
    (0x1e46c0, "actors::actor_iterator_next"),
    (0x1e4b50, "actors::character_definition_swarm_multi_properties_get"),
    (0x1e5280, "actors::character_weapon_properties_get"),
    (0x1e53e0, "actors::character_grenade_properties_get"),
    (0x1e2570, "actors::actor_handle_damage"),
    (0x1e4990, "actors::character_definition_general_properties_get"),
    (0x1e23c0, "actors::actor_flush_structure_indices"),
    (0x1e1500, "actors::actor_switch_bsp"),
    (0x1e4500, "actors::actor_force_combat_status"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[
    Entry::new(0x1e1500, Sig::new(&[], 1, RetKind::Al), thunk_actor_switch_bsp).replaces_guest(),
    Entry::new(0x1e23c0, Sig::new(&[], 1, RetKind::None), thunk_actor_flush_structure_indices).replaces_guest(),
    Entry::new(0x1e2570, Sig::new(&[], 5, RetKind::None), thunk_actor_handle_damage).replaces_guest(),
    Entry::new(0x1e4990, Sig::new(&[Reg::Ecx], 0, RetKind::Eax), thunk_character_definition_general_properties_get).replaces_guest(),
    Entry::new(0x1df5d0, Sig::new(&[Reg::Ecx, Reg::Esi], 0, RetKind::Al), thunk_game_team_is_ally).replaces_guest(),
];

type Fut<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// `1df5d0`.
fn thunk_game_team_is_ally<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move { Ret::al(game_team_is_ally(cx, args.ecx() as u16 as i16, args.reg(Reg::Esi) as u16 as i16).await) })
}

/// `1e1500`.
fn thunk_actor_switch_bsp<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move { Ret::al(actor_switch_bsp(cx, Handle::from_raw(args.stack(0))).await) })
}

/// `1e23c0`.
fn thunk_actor_flush_structure_indices<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        actor_flush_structure_indices(cx, Handle::from_raw(args.stack(0))).await;
        Ret::none()
    })
}

/// `1e2570`.
fn thunk_actor_handle_damage<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        actor_handle_damage(cx, Handle::from_raw(args.stack(0)), args.stack(1) as u16 as i16, args.stack(2), args.stack_f32(3), args.stack(4)).await;
        Ret::none()
    })
}

/// `1e4990`.
fn thunk_character_definition_general_properties_get<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    // Retail returns the guest pointer to the block's first element, which the lifted readers
    // (`267370`, `1e3b60`'s callers) dereference; the value `character_definition_general_properties_get` answers is for Rust callers.
    Box::pin(async move { Ret::eax(f1e4990_pointer(cx, args.ecx())) })
}

/// The iterator `1e2f50`, the teardown and others build on the stack: the
/// last index it returned, the handle, and whether it passes over inactive actors.
#[derive(Clone, Copy, Debug)]
pub struct ActorIter {
    index: i32,
    handle: u32,
    active_only: bool,
}

impl ActorIter {
    /// The iterator as `1e2f50` lays it: before the first slot, passing over inactive actors.
    pub fn new(active_only: bool) -> Self {
        Self { index: -1, handle: NONE, active_only }
    }

    /// The handle `1e46c0` last returned, none after the end (`[iterator+8]`).
    pub fn handle(&self) -> u32 {
        self.handle
    }
}

/// `1df5d0` (`cx` a team, `si` another): whether the teams stand in the game's relation. In mode 1
/// the relation is the bit `a * 16 + b` of the game's team matrix (both under 16); in mode 2 it is
/// not `15e020(a, b)`; in any other mode the teams are the same. Either team none is no relation.
pub async fn game_team_is_ally(cx: &mut AiCx<'_>, a: i16, b: i16) -> bool {
    if a == -1 || b == -1 {
        return false;
    }
    match cx.engine_mode() {
        1 => {
            if !(0..16).contains(&a) || !(0..16).contains(&b) {
                return false;
            }
            x::game::fbfe60(cx, i32::from(a) * 16 + i32::from(b))
        }
        2 => !x::game::game_engine_team_is_enemy(cx, a, b).await,
        _ => a == b,
    }
}

/// `1e46c0` (`esi` the iterator): the next live actor, passing over an inactive one
/// when the iterator says to. AI's enabled byte is read once a call. At the end the
/// index becomes the array's capacity and the handle none.
pub fn actor_iterator_next(cx: &mut AiCx, it: &mut ActorIter) -> Option<Handle> {
    if cx.ai.globals.enabled() == 0 {
        return None;
    }
    loop {
        let from = it.index + 1;
        let high_water = cx.ai.actors.high_water() as i32;
        let found = if from < 0 || from >= high_water {
            None
        } else {
            (from..high_water).find(|&i| cx.ai.actors.handle_at(i as u16).is_some())
        };
        let Some(i) = found else {
            it.index = cx.ai.actors.capacity() as i32;
            it.handle = NONE;
            return None;
        };
        let h = cx.ai.actors.handle_at(i as u16).expect("a slot just found is live");
        it.index = i;
        it.handle = h.raw();
        if it.active_only && cx.ai.actors.get(h).expect("live").active() == 0 {
            continue;
        }
        return Some(h);
    }
}

/// The weapon at the object's held slot, as `[body + 0x218 + (i8)[body + 0x212] * 4]`: none for slot -1.
fn held_weapon(body: &ObjectRecord) -> u32 {
    let slot = body.unit_field(UnitPart::WEAPON_INDEX);
    if slot == -1 {
        return NONE;
    }
    weapon_in_slot(body, slot).unwrap_or_else(|w| {
        crate::gap!((), "1e1f20: a held weapon slot outside the unit's four, read where the index points", 0x1e1f20u32);
        w
    })
}

/// The weapon in the unit's slot `slot` (`[unit + 0x218 + slot * 4]`, as `1e1f20` and `1e2a90` read it):
/// `Ok` for one of the four, `Err` with the word retail reads where a slot outside them points, in the
/// body or past it (guest memory, zero where it faults).
pub(crate) fn weapon_in_slot(body: &ObjectRecord, slot: i8) -> Result<u32, u32> {
    let weapons = body.unit_field(UnitPart::WEAPONS);
    if let Some(w) = usize::try_from(slot).ok().and_then(|s| weapons.get(s)) {
        return Ok(w.0);
    }
    let at = sim_objects::unit_part::BODY_OFFSET as i64 + i64::from(UnitPart::WEAPONS.offset) + i64::from(slot) * 4;
    if let Some(b) = usize::try_from(at).ok().and_then(|a| body.body.get(a..a + 4)) {
        return Err(u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    }
    let mut b = [0u8; 4];
    crate::guest::guest_bytes(body.body_addr.wrapping_add(at as u32), &mut b);
    Err(u32::from_le_bytes(b))
}

/// `1e13f0` (`eax` an actor): whether the actor's object is clear of the two body flags
/// (bits 18 and 7) that mark it dead or removed: its unit's, or, when it has none, a
/// swarm's, walked object by object. `false` when none qualifies.
pub async fn actor_runtime_within_structure_bsp(cx: &mut AiCx<'_>, actor: Handle) -> bool {
    let (unit, other) = {
        let a = cx.actor(actor);
        (a.unit(), a.other())
    };
    let flags_clear = |cx: &AiCx, object: u32| {
        let f = cx.obj(object).field(ObjectCore::BODY_FLAGS);
        f >> 18 & 1 == 0 && f >> 7 & 1 == 0
    };
    if unit != NONE {
        let top = x::obj::object_get_ultimate_parent(cx, Handle::from_raw(unit)).await;
        return flags_clear(cx, top);
    }
    if other == NONE {
        return false;
    }
    let swarm = crate::slot!(cx.ai, swarms, other);
    let mut current = swarm.object();
    while current != NONE {
        let next = {
            let body = cx.obj(current);
            if body.field(foreign::SWARM_OBJECT_134) != 0 {
                NONE
            } else {
                let at = i32::from(body.field(foreign::SWARM_OBJECT_13A)) + 0xc;
                body.field(guest_layout::Off::<u32>::new(at as u32))
            }
        };
        // The object's outermost parent, by the parent link.
        let mut top = current;
        loop {
            let parent = cx.obj(top).field(ObjectCore::PARENT).0;
            if parent == NONE {
                break;
            }
            top = parent;
        }
        if flags_clear(cx, top) {
            return true;
        }
        current = next;
    }
    false
}

/// `1e1740` (`ebx` an actor, `arg` on the stack): clears `+0x3cc` when it is `arg`, then
/// runs the behaviour hook at slot `+0x24` of every layer, top to bottom.
pub async fn actor_handle_deleted_actor(cx: &mut AiCx<'_>, actor: Handle, arg: u32) {
    if cx.actor(actor).o3cc() == arg {
        cx.actor_mut(actor).set_o3cc(NONE);
    }
    let mut layer: i16 = 0;
    while cx.actor(actor).stack_top() >= layer {
        let id = cx.actor(actor).layer_behaviour(layer);
        x::ai::behaviour_hook(cx, 0x24, id, actor, (layer < 4).then_some(layer), arg).await;
        layer += 1;
    }
}

/// `1e1f20` (`eax` an actor): the actor's current weapon: the one its `+0x274` object holds
/// when it has the flag at `+0x268`, else its unit's. None is all ones.
pub fn held_weapon_of_actor(cx: &mut AiCx, actor: Handle) -> u32 {
    let (flag, o274, unit) = {
        let a = cx.actor(actor);
        (a.o268(), a.o274(), a.unit())
    };
    if flag != 0 && o274 != NONE {
        let w = held_weapon(cx.obj(o274));
        if w != NONE {
            return w;
        }
    }
    if unit == NONE {
        return NONE;
    }
    held_weapon(cx.obj(unit))
}

/// `1e22d0` (`bl` a flag, `actor` on the stack): `2628f0`, then for an actor in state 4, 5 or 6 whose
/// `+0x4ba` has bit 15 or when the flag is clear `1f86a0`; resets the four six-byte entries at `+0x402` (all, or
/// those whose second word has bit 15); then the behaviour hook at slot `+0x34` of every layer.
pub async fn actor_flush_position_indices(cx: &mut AiCx<'_>, flag: bool, actor: Handle) {
    x::ai::actor_set_current_firing_position(cx, actor).await;
    let (state, bit15) = {
        let a = cx.actor(actor);
        (a.o4ac(), a.o4b8() & 0x8000_0000 != 0)
    };
    if matches!(state, 4..=6) && (!flag || bit15) {
        x::ai::actor_path_clear(cx, actor).await;
    }
    let a = cx.actor_mut(actor);
    a.reset_behaviour_entries(flag);
    let mut layer: i16 = 0;
    while cx.actor(actor).stack_top() >= layer {
        let id = cx.actor(actor).layer_behaviour(layer);
        x::ai::behaviour_hook(cx, 0x34, id, actor, (layer < 4).then_some(layer), u32::from(flag)).await;
        layer += 1;
    }
}

/// `1e5280` (`ecx` an actor, the weapon's definition on the stack): the element of the actor's character's weapon
/// block for that definition, none when the character has none.
pub fn character_weapon_properties_get(cx: &mut AiCx, actor: Handle, definition: u32) -> Option<CharWeapon> {
    let character = cx.actor(actor).character();
    if character == NONE {
        return None;
    }
    cx.tags.character_weapon(character, definition)
}

/// `1e53e0` (`ecx` a character, the key on the stack): the element of the character's block at tag
/// `+0xdc` whose `+4` is `key`, none when it has none.
pub fn character_grenade_properties_get(cx: &mut AiCx, character: u32, key: i16) -> Option<CharBlock3c> {
    if character == NONE {
        return None;
    }
    cx.tags.character_block_3c(character, key)
}

/// `1e3790` (`eax` an actor): counts the actor's two notice counters up; `26c120` decides
/// whether the first one can report, and each reports once a tick-length of half a second has
/// passed, one actor at a time (the globals' `+0xa` and `+0x10` hold the slot).
pub async fn actor_get_timeslices(cx: &mut AiCx<'_>, actor: Handle) {
    {
        let a = cx.actor_mut(actor);
        a.set_counter_a(a.counter_a().wrapping_add(1));
        a.set_counter_b(a.counter_b().wrapping_add(1));
    }
    let reports = x::ai::actor_pathfinding_available(cx, actor).await;
    let dt = cx.tick.dt;
    let mut notice_a = false;
    if reports {
        let (counter, previous) = (cx.actor(actor).counter_a(), cx.ai.globals.previous_count());
        let slot_free = cx.ai.globals.pending_a() == 0;
        if slot_free && counter > previous && f32::from(counter) * dt > 0.5 {
            cx.actor_mut(actor).set_counter_a(0);
            cx.ai.globals.set_pending_a(1);
            notice_a = true;
        } else if counter > cx.ai.globals.count() {
            cx.ai.globals.set_count(counter);
        }
    }
    cx.actor_mut(actor).set_notice_a(u8::from(notice_a));

    let counter = cx.actor(actor).counter_b();
    let slot_free = cx.ai.globals.pending_10() == 0;
    if slot_free && counter > cx.ai.globals.secondary_count() && f32::from(counter) * dt > 0.5 {
        cx.actor_mut(actor).set_counter_b(0);
        cx.ai.globals.set_pending_10(1);
        cx.actor_mut(actor).set_notice_b(1);
        return;
    }
    if counter > cx.ai.globals.secondary_next() {
        cx.ai.globals.set_secondary_next(counter);
    }
    cx.actor_mut(actor).set_notice_b(0);
}

/// `1e36d0` (`eax` an actor): counts the actor's timers down and its age up.
pub fn actor_memory_update(cx: &mut AiCx, actor: Handle) {
    let a = cx.actor_mut(actor);
    if a.o2e8() != NONE {
        let left = a.o2ee().wrapping_sub(1);
        a.set_o2ee(left);
        if left <= 0 {
            a.set_o2e8(NONE);
            a.set_o2ec(-1);
            a.set_o2ee(-1);
            a.set_o2f0(0);
        }
    }
    let t = a.o2f2() as i16;
    if t > 0 {
        a.set_o2f2((t - 1) as u16);
    }
    let t = a.o2f4() as i16;
    if t > 0 {
        a.set_o2f4((t - 1) as u16);
    }
    let t = a.o304() as i16;
    if t > 0 {
        let t = t - 1;
        a.set_o304(t as u16);
        if t == 0 {
            a.set_o300(NONE);
        }
    }
    let age = a.o306();
    if (0..0x7fff).contains(&age) {
        a.set_o306(age + 1);
    }
}

/// `1e3860` (`eax` an actor): resets the control block to the actor's three facings and the
/// idle animation mode `0x6000086`.
pub fn actor_clear_output(cx: &mut AiCx, actor: Handle) {
    let a = cx.actor_mut(actor);
    a.set_control_a(a.facing_a());
    a.set_control_b(a.facing_b());
    a.set_control_c(a.facing_c());
    a.set_o810(0);
    a.set_o820(0.0);
    a.set_o824(0.0);
    // `[0x4687a4]` points at the global zero vector.
    a.set_o814([0.0; 3]);
    a.set_o800(NONE);
    a.set_animation_mode(0x0600_0086);
}

/// `1e31b0` (`edi` a unit): hands the unit an idle control packet with its own aim and look.
pub async fn actor_freeze_unit(cx: &mut AiCx<'_>, unit: Handle) {
    let mut packet: UnitControl = x::unit::unit_control_clear(cx);
    packet.set_animation_mode(0x0600_0085);
    packet.set_word_4(1);
    let v = x::unit::f118e80(cx, unit).await;
    packet.set_vector_28(v);
    let (aim, look) = {
        let o = cx.obj(unit.raw());
        (o.unit_field(UnitPart::AIM), o.unit_field(UnitPart::LOOK))
    };
    packet.set_vector_34(aim);
    packet.set_vector_40(look);
    x::unit::unit_control(cx, unit, &packet).await;
    x::unit::unit_set_actively_controlled(cx, unit, 0).await;
}

/// `1e4390` (`eax` an actor): builds the unit control packet from the actor's control block and
/// hands it to the unit; sends it over the network when the unit has a controller slot and a
/// session is up.
pub async fn actor_unit_control(cx: &mut AiCx<'_>, actor: Handle) {
    let (unit_raw, flag_8, packet_fields) = {
        let a = cx.actor(actor);
        (a.unit(), a.o8(), a.clone())
    };
    let unit = Handle::from_raw(unit_raw);
    let (guarded, control_slot) = {
        let u = cx.obj(unit_raw);
        (u.field(guest_layout::Off::<u32>::new(0x13c)) != NONE, u.field(guest_layout::Off::<u32>::new(0x130)))
    };
    if guarded && cx.players.globals.record.bytes[foreign::PLAYERS_GLOBALS_BYTE_6] == 0 {
        return;
    }
    let mut p: UnitControl = x::unit::unit_control_clear(cx);
    p.set_animation_mode(packet_fields.animation_mode());
    p.set_flags(packet_fields.o810());
    p.set_float_20(packet_fields.o820());
    p.set_vector_14(packet_fields.o814());
    p.set_word_4(packet_fields.o80c());
    p.set_vector_28(packet_fields.control_a());
    p.set_vector_34(packet_fields.control_b());
    p.set_vector_40(packet_fields.control_c());
    p.set_vector_4c(packet_fields.control_d());
    p.set_float_24(packet_fields.o824());
    if flag_8 != 0 {
        x::unit::unit_set_actively_controlled(cx, unit, 1).await;
        cx.actor_mut(actor).set_o8(0);
    }
    let unit_now = cx.actor(actor).unit();
    x::unit::unit_control(cx, Handle::from_raw(unit_now), &p).await;
    if control_slot != NONE && x::game::net_unit_control_wanted(cx) {
        x::game::process_actor_control(cx, control_slot, &p);
    }
}

/// `1e2a90` (`actor` on the stack): the actor's weapon upkeep this tick: a unit in state 4 that
/// has stood still long enough and holds a weapon reloads on a chance and a drawn delay; every
/// held weapon's rate and rounds are redrawn from the character's weapon block; the clump counts
/// the actor; then `1e1a00`.
pub async fn actor_died(cx: &mut AiCx<'_>, actor: Handle) {
    let weapon = held_weapon_of_actor(cx, actor);
    let mut block: Option<CharWeapon> = None;
    if weapon != NONE {
        let definition = cx.obj(weapon).field(ObjectCore::DEFINITION).0;
        block = character_weapon_properties_get(cx, actor, definition);
    }
    let (state, level2, unit_raw) = {
        let a = cx.actor(actor);
        (a.update_level(), a.level2(), a.unit())
    };
    let fpu = fp::x87();
    let mut chance_drawn = false;
    'upkeep: {
        if state != 4 || level2 < 3 || unit_raw == NONE {
            break 'upkeep;
        }
        let (flags, timer) = {
            let u = cx.obj(unit_raw);
            (u.unit_field(UnitPart::FLAGS), u.unit_field(UnitPart::TIMER_A) as i8)
        };
        if flags & 1 == 0 || timer <= 0 {
            break 'upkeep;
        }
        let (index_a, index_b) = {
            let u = cx.obj(unit_raw);
            (u.unit_field(UnitPart::WEAPON_INDEX), u.unit_field(UnitPart::LEFT_WEAPON_INDEX))
        };
        let held = x::unit::unit_inventory_get_weapon(cx, Handle::from_raw(unit_raw), i16::from(index_a)).await;
        if held == NONE && x::unit::unit_inventory_get_weapon(cx, Handle::from_raw(unit_raw), i16::from(index_b)).await == NONE {
            break 'upkeep;
        }
        // The chance, `0.1` to `0.6`, from the weapon's `+0x58`.
        let mut chance = 0.1f32;
        if let Some(b) = block {
            chance = if 0.1 > b.f58 {
                0.1
            } else if b.f58 > 0.6 {
                0.6
            } else {
                b.f58
            };
        }
        let mut r = chance;
        let (flag_225, count_722, f764) = {
            let a = cx.actor(actor);
            (a.o225(), a.o722(), a.o764())
        };
        if flag_225 != 0 || (count_722 > 0 && 3.0 > f764) {
            let mut t = chance * 4.0;
            if t > 0.6 {
                t = 0.6;
            }
            if !(chance > t) {
                r = t;
            }
        }
        let draw = fp::rand_real(&fpu, cx.rng);
        let above = fp::above(&fpu, fp::ld(&fpu, r), draw);
        chance_drawn = true;
        if !above {
            break 'upkeep;
        }
        let scale = match block {
            Some(b) if b.f5c != 0.0 || b.f5c.is_nan() => {
                if 0.8 > b.f5c {
                    0.8
                } else if b.f5c > 1.3 {
                    1.3
                } else {
                    b.f5c
                }
            }
            _ => {
                let v = fp::rand_range(&fpu, cx.rng, 0.8, 1.3);
                f32::from_bits(fpu.store32(v))
            }
        };
        let ticks = x::game::game_seconds_to_ticks_round(cx, scale);
        let unit = Handle::from_raw(cx.actor(actor).unit());
        x::unit::unit_persistent_control(cx, unit, ticks, 0x21_0000).await;
        cx.obj_mut(unit_raw).set_unit_field(UnitPart::TIMER_A, ticks as u8);
    }
    let _ = chance_drawn;

    let unit_raw = cx.actor(actor).unit();
    if unit_raw != NONE {
        let (character, key) = {
            let a = cx.actor(actor);
            (a.character(), i16::from(cx.obj(unit_raw).field(foreign::UNIT_23C)))
        };
        let block_3c = character_grenade_properties_get(cx, character, key);
        let weapons = {
            let u = cx.obj(unit_raw);
            // `1e2d12`, `1e2d44`: `[unit + 0x218 + slot * 4]`, a slot outside the four read where it points.
            let pick = |slot: i8| {
                if slot == -1 {
                    return NONE;
                }
                weapon_in_slot(u, slot).unwrap_or_else(|w| {
                    crate::gap!((), "1e2a90: a weapon slot outside the unit's four, read where the index points", 0x1e2d12u32);
                    w
                })
            };
            [pick(u.unit_field(UnitPart::WEAPON_INDEX)), pick(u.unit_field(UnitPart::LEFT_WEAPON_INDEX))]
        };
        let mode = cx.engine_mode();
        let quiet = mode == 1 && cx.ai.byte_4f55e5 != 0;
        if !quiet {
            let draws = cx.ai.globals.o340() == 0 || match block_3c {
                None => false,
                Some(c) => {
                    let draw = fp::rand_real(&fpu, cx.rng);
                    fp::above(&fpu, fp::ld(&fpu, c.f38), draw)
                }
            };
            if draws {
                cx.obj_mut(unit_raw).set_field(foreign::UNIT_23E, 0);
            }
        }
        if let Some(b) = block {
            for w in weapons {
                if w == NONE {
                    continue;
                }
                if b.f8c > 0.0 || b.f90 > 0.0 {
                    let draw = fp::rand_real(&fpu, cx.rng);
                    let span = fpu.sub(fp::ld(&fpu, b.f90), fp::ld(&fpu, b.f8c));
                    let v = fpu.add(fpu.mul(draw, span), fp::ld(&fpu, b.f8c));
                    let mut v = f32::from_bits(fpu.store32(v));
                    if cx.engine_mode() == 1 && cx.ai.byte_4f55e0 != 0 {
                        v *= 0.5;
                    }
                    x::weap::weapon_set_current_amount(cx, w, v).await;
                }
                if b.s94 > 0 || b.s96 > 0 {
                    let r = cx.rng.next_u32();
                    let span = (i32::from(b.s96) + 1 - i32::from(b.s94)) as u32;
                    let mut n = (span.wrapping_mul(r >> 16) >> 16).wrapping_add(i32::from(b.s94) as u32) as u16;
                    if cx.engine_mode() == 1 && cx.ai.byte_4f55e0 != 0 {
                        let scaled = f32::from(n as i16) * 0.5;
                        n = scaled as i32 as u16;
                    }
                    let mut value = n;
                    x::weap::weapon_set_total_rounds(cx, w, &mut value).await;
                }
            }
        }
    }
    let clump = cx.actor(actor).clump();
    if clump != NONE {
        let c = crate::slot_mut!(cx.ai, clumps, clump);
        c.set_actors(c.actors().wrapping_add(1));
    }
    actor_delete(cx, actor, 1).await;
}

/// `1e4b50` (`ebx` an actor): the element of the actor's character block at tag `+0x68` that its stance
/// picks: `272a00` gives the stance record; its signed byte `+0x32` less one when set, else its word `+0x24`.
pub fn character_definition_swarm_multi_properties_get(cx: &mut AiCx, actor: Handle) -> Option<crate::tags::CharBlock68> {
    let character = cx.actor(actor).character();
    if character == NONE {
        return None;
    }
    let index: i16 = match x::ai::actor_get_style(cx, actor) {
        None => 0,
        Some((byte_32, word_24)) => {
            if byte_32 != 0 {
                i16::from(byte_32 as i8) - 1
            } else {
                word_24 as i16
            }
        }
    };
    cx.tags.character_block_68(character, index)
}

/// `1e2150` (`eax` a prop reference, `ebx` an actor): the actor lets go of the prop reference
/// wherever it holds it, in its swarm and in every behaviour layer's hook at slot `+0x28`.
pub async fn actor_flush_prop(cx: &mut AiCx<'_>, prop_ref: u32, actor: Handle) {
    let a = cx.actor_mut(actor);
    if a.o338() == prop_ref {
        a.set_o338(NONE);
    }
    if a.o32c() == prop_ref {
        a.set_o32c(NONE);
    }
    if a.o344() == prop_ref {
        a.set_o344(NONE);
    }
    if a.o368() == prop_ref {
        a.set_o368(NONE);
        a.set_o358(0);
    }
    if a.o722() == 1 && a.o724() == prop_ref {
        a.set_o724(NONE);
        a.set_o722(0);
    }
    if a.o7e0() == prop_ref {
        a.set_o7e0(NONE);
    }
    if a.o3b4() == prop_ref {
        a.set_o3b4(NONE);
    }
    if a.o4ac() == 7 && a.o4b8() == prop_ref {
        a.set_o4ac(0);
        a.set_o4e4(NONE);
    }
    if a.o688() == 1 && a.o68c() == prop_ref {
        a.set_o68c(NONE);
    }
    if a.o6a0() == 1 && a.o6a4() == prop_ref {
        a.set_o6a4(NONE);
    }
    if a.o6b0() == 1 && a.o6b4() == prop_ref {
        a.set_o6b4(NONE);
    }
    let (o7, other) = (a.o7(), a.other());
    if o7 != 0 && other != NONE {
        crate::swarms::swarm_flush_prop(cx, other, prop_ref);
    }
    let mut layer: i16 = 0;
    while cx.actor(actor).stack_top() >= layer {
        let id = cx.actor(actor).layer_behaviour(layer);
        x::ai::behaviour_hook(cx, 0x28, id, actor, (layer < 4).then_some(layer), prop_ref).await;
        layer += 1;
    }
}

/// `1e1a00` (stdcall: `actor`, `flag`): deletes the actor. Each behaviour layer is told (slot `+0x1c`) and
/// the stack emptied; its joint references are released, its unit let go of, its prop references
/// and their tracks freed, the other actors told it has gone, and the datum freed.
pub async fn actor_delete(cx: &mut AiCx<'_>, actor: Handle, flag: u32) {
    let flag = flag as u8 != 0;
    let mut layer: i16 = 0;
    while cx.actor(actor).stack_top() >= layer {
        let id = cx.actor(actor).layer_behaviour(layer);
        x::ai::behaviour_hook(cx, 0x1c, id, actor, (layer < 4).then_some(layer), 0).await;
        layer += 1;
    }
    cx.actor_mut(actor).set_stack_top(-1);
    x::ai::cs_remove_all(cx, actor).await;

    // The four joint references: the joint's entry is cleared and the reference dropped.
    for k in 0..4usize {
        let at = 12 * k;
        let refs = cx.actor(actor).joint_refs();
        let word = |o: usize| i16::from_le_bytes([refs[o], refs[o + 1]]);
        if word(at) == -1 {
            continue;
        }
        let slot = word(at + 2) as isize as usize;
        let joint = u32::from_le_bytes([refs[at + 4], refs[at + 5], refs[at + 6], refs[at + 7]]);
        let j = crate::slot_mut!(cx.ai, joints, joint);
        j.bytes[slot * 12 + 4..slot * 12 + 8].copy_from_slice(&NONE.to_le_bytes());
        j.bytes[slot * 12 + 8..slot * 12 + 10].copy_from_slice(&1u16.to_le_bytes());
        let mut refs = cx.actor(actor).joint_refs();
        refs[at..at + 2].copy_from_slice(&(-1i16).to_le_bytes());
        cx.actor_mut(actor).set_joint_refs(refs);
    }
    if cx.actor(actor).oa() != 0 {
        x::ai::squadless_detach_actor(cx, actor).await;
    } else {
        x::ai::squad_detach_actor(cx, actor, u32::from(flag)).await;
    }
    let clump = cx.actor(actor).clump();
    if clump != NONE {
        x::ai::clump_remove_actor(cx, clump, actor).await;
    }

    // The prop references: let go of each, free its track and itself.
    let mut pr = cx.actor(actor).prop_refs();
    while pr != NONE {
        let next = crate::slot!(cx.ai, prop_refs, pr).next();
        actor_flush_prop(cx, pr, actor).await;
        let track = crate::slot!(cx.ai, prop_refs, pr).track();
        if track != NONE {
            crate::slots::delete(&mut cx.ai.tracks, "track", track);
        }
        crate::slots::delete(&mut cx.ai.prop_refs, "prop reference", pr);
        pr = next;
    }
    cx.actor_mut(actor).set_prop_refs(NONE);
    for i in 0..cx.ai.props.high_water() {
        if let Some(h) = cx.ai.props.handle_at(i as u16) {
            let p = cx.ai.props.get_mut(h).expect("live");
            if p.actor() == actor.raw() {
                p.set_actor(NONE);
            }
        }
    }
    let mut it = ActorIter::new(true);
    while let Some(other) = actor_iterator_next(cx, &mut it) {
        if other.index() != actor.index() {
            actor_handle_deleted_actor(cx, other, actor.raw()).await;
        }
    }
    x::ai::actor_set_current_firing_position(cx, actor).await;
    if cx.actor(actor).o3f4() != NONE {
        crate::firing_positions::sets::dynamic_firing_set_discard(cx, actor).await;
    }
    if cx.actor(actor).o7() != 0 {
        if cx.actor(actor).other() != NONE {
            crate::swarms::actor_detach_swarm(cx, actor);
        }
    } else {
        let (unit, character) = {
            let a = cx.actor(actor);
            (a.unit(), a.character())
        };
        if unit != NONE && cx.obj(unit).field(foreign::OBJECT_AA) == 0 {
            cx.obj_mut(unit).set_field(foreign::UNIT_3D8, character);
        }
        let unit = cx.actor(actor).unit();
        if unit != NONE {
            cx.obj_mut(unit).set_field(foreign::BODY_12C_WORD, NONE);
            cx.actor_mut(actor).set_unit(NONE);
            x::unit::unit_set_actively_controlled(cx, Handle::from_raw(unit), 0).await;
        }
    }
    let character = cx.actor(actor).character();
    if character != NONE {
        if let Some(flags) = cx.tags.character_block_34_flags(character) {
            if flags >> 3 & 1 != 0 {
                let now = cx.tick.tick;
                let g = &mut cx.ai.script_globals;
                g.set_o6(g.o6().wrapping_sub(1));
                if flag {
                    g.set_waited(g.waited().wrapping_add(1));
                    g.set_picked_at(now);
                }
                let mut picked = g.picked();
                let mut countdown = g.countdown();
                for i in 0..3 {
                    if picked[i] == actor.raw() {
                        picked[i] = NONE;
                        countdown[i] = 0;
                    }
                }
                g.set_picked(picked);
                g.set_countdown(countdown);
            }
        }
    }
    if cx.actor(actor).active() != 0 {
        let now = cx.tick.tick;
        let a = cx.actor_mut(actor);
        a.set_active(0);
        a.set_inactive_since(now);
        let n = cx.ai.globals.active_actors();
        cx.ai.globals.set_active_actors(n.wrapping_sub(1));
    }
    crate::slots::delete(&mut cx.ai.actors, "actor", actor.raw());
}

/// `1e3b60` (`actor` on the stack): the actor's behaviour update for the tick it is selected.
pub async fn actor_input_update(cx: &mut AiCx<'_>, actor: Handle) {
    let (o7, other) = {
        let a = cx.actor(actor);
        (a.o7(), a.other())
    };
    if o7 != 0 {
        x::ai::swarm_input_update(cx, other).await;
    } else {
        behave(cx, actor).await;
    }
    let unit = cx.actor(actor).unit();
    let number = x::ai::actor_get_inherent_scariness(cx, unit).await;
    put32(cx, actor, 0x2cc, number.to_bits());
    put8(cx, actor, 0x2e0, 0);
}

fn get32(cx: &AiCx, actor: Handle, at: usize) -> u32 {
    let b = &cx.actor(actor).bytes;
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn put8(cx: &mut AiCx, actor: Handle, at: usize, v: u8) {
    cx.actor_mut(actor).bytes[at] = v;
}

fn put16(cx: &mut AiCx, actor: Handle, at: usize, v: u16) {
    cx.actor_mut(actor).bytes[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put32(cx: &mut AiCx, actor: Handle, at: usize, v: u32) {
    cx.actor_mut(actor).bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_vec(cx: &mut AiCx, actor: Handle, at: usize, v: [f32; 3]) {
    for (i, f) in v.iter().enumerate() {
        put32(cx, actor, at + 4 * i, f.to_bits());
    }
}

/// The part of `1e3b60` for an actor with no `o7`: what the actor knows of its unit, the vehicle it rides
/// and the frame it aims in.
async fn behave(cx: &mut AiCx<'_>, actor: Handle) {
    let (character, unit) = {
        let a = cx.actor(actor);
        (a.character(), a.unit())
    };
    // `1e4990` hands back a pointer to the first element, 0 for a character that is -1 or has no
    // block at `+0x34` anywhere in its parent chain. Retail goes on with that pointer and its only
    // read through it is `test byte [eax], 2` (`1e3cc5`): the first byte of guest address 0. The
    // low page is never written by the game, so the byte is 0 and the flags are 0; `character_definition_general_properties_get`
    // answers that.
    let character_flags = character_definition_general_properties_get(cx, character);
    let parent = cx.obj(unit).field(foreign::OBJECT_14);
    let unit_kind = cx.obj(unit).field(foreign::OBJECT_AA) as i8;

    // `1e3a00` fills the block `+0x22c` to `+0x264` from the unit.
    let mut block: [u32; 14] = std::array::from_fn(|i| get32(cx, actor, 0x22c + 4 * i));
    x::ai::actor_input_sample_position(cx, unit, &mut block).await;
    for (i, w) in block.iter().enumerate() {
        put32(cx, actor, 0x22c + 4 * i, *w);
    }

    // The marker's position and which side of its plane it is on.
    let (marker, _) = x::obj::internal_object_get_markers_by_string_id(cx, unit, 0x0400_00bd).await;
    let (mx, my, mz) = (f32::from_bits(marker[24]), f32::from_bits(marker[25]), f32::from_bits(marker[26]));
    let mut beyond = false;
    let region = cx.actor(actor).o254();
    if region != -1 {
        let byte = cx.tags.scenario_region_plane(region);
        if byte != 0xff {
            if let Some(p) = cx.tags.scenario_plane(byte & 0x7f) {
                beyond = if byte & 0x80 == 0 {
                    true
                } else {
                    let along = p[1] * my + p[2] * mz + mx * p[0] - p[3];
                    0.0 > along
                };
            }
        }
    }
    put8(cx, actor, 0x265, beyond as u8);
    let drives = character_flags & 2 != 0 || (unit_kind == 0 && cx.obj(unit).field(foreign::UNIT_3DC) == 2);
    put8(cx, actor, 0x229, drives as u8);

    for at in 0x266..0x26a {
        put8(cx, actor, at, 0);
    }
    put32(cx, actor, 0x26c, NONE);
    put16(cx, actor, 0x270, 0);
    put32(cx, actor, 0x274, NONE);

    // The vehicle: the parent if it is one, else the unit itself if it is.
    let parent_kind = if parent != NONE { Some(cx.obj(parent).field(foreign::OBJECT_AA)) } else { None };
    let candidate = if parent_kind == Some(1) {
        parent
    } else if unit_kind == 1 {
        unit
    } else {
        NONE
    };
    if candidate != NONE {
        let vehicle = crate::top_tail::ai_get_root_vehicle(cx, candidate);
        put32(cx, actor, 0x26c, vehicle);
        if cx.obj(vehicle).field(foreign::VEHICLE_CARRIER) == unit {
            let definition = cx.obj(vehicle).field(foreign::OBJECT_DEFINITION);
            let d = cx.tags.vehicle_definition(definition);
            if d.kind != 6 {
                put8(cx, actor, 0x266, 1);
                put16(cx, actor, 0x270, 1);
                if d.flags >> 11 & 1 != 0 {
                    if d.flags >> 12 & 1 != 0 {
                        put8(cx, actor, 0x229, 1);
                        put16(cx, actor, 0x270, if d.flags >> 13 & 1 != 0 { 2 } else { 4 });
                    } else if d.flags >> 13 & 1 != 0 {
                        put16(cx, actor, 0x270, 3);
                    } else if matches!(d.kind, 0..=2) {
                        put16(cx, actor, 0x270, 5);
                    }
                }
            }
        }
    }

    // The unit's own parent: a seat it holds, or the occupant it carries.
    if parent != NONE && matches!(cx.obj(parent).kind, 0 | 1) {
        let parent_definition = cx.obj(parent).field(foreign::OBJECT_DEFINITION);
        if cx.obj(parent).field(foreign::VEHICLE_24C) == unit {
            let mut out = NONE;
            let seated = x::obj::unit_get_active_primary_weapon(cx, parent, &mut out).await;
            if seated != NONE {
                let definition = cx.obj(seated).field(foreign::OBJECT_DEFINITION);
                if character_weapon_properties_get(cx, actor, definition).is_some() {
                    put8(cx, actor, 0x268, 1);
                    put32(cx, actor, 0x274, out);
                }
            }
        }
        if cx.actor(actor).bytes[0x268] == 0 && cx.actor(actor).bytes[0x266] == 0 {
            let seat = cx.obj(unit).field(foreign::OBJECT_1FC);
            if seat != -1 {
                let flags = cx.tags.vehicle_seat_flags(parent_definition, seat);
                put8(cx, actor, 0x269, (flags >> 11 & 1) as u8);
            }
        }
    }
    if parent != NONE {
        let riding = cx.actor(actor).bytes[0x266] == 0;
        put8(cx, actor, 0x267, riding as u8);
    }

    if x::ai::actor_pathfinding_available(cx, actor).await {
        put32(cx, actor, 0x28c, NONE);
        put8(cx, actor, 0x278, 0);
    }
    put8(cx, actor, 0x264, 0);
    if unit_kind == 0 && get32(cx, actor, 0x26c) == NONE {
        let scaled = f32::from(cx.obj(unit).field(foreign::UNIT_399)) * cx.tick.dt;
        let block = i32::from(cx.obj(unit).field(foreign::UNIT_346)) as u32;
        if scaled >= f32::from_bits(0x3e4c_cccd)
            && cx.obj(unit).field(guest_layout::Off::<u16>::new(block.wrapping_add(0x36))) == 0
        {
            put8(cx, actor, 0x264, 1);
        }
    }

    // The aim: where the actor looks from, as a frame.
    let from = if cx.actor(actor).bytes[0x266] != 0 { get32(cx, actor, 0x26c) } else { unit };
    let mut aim = x::unit::f118e80(cx, Handle::from_raw(from)).await;
    if cx.actor(actor).bytes[0x229] == 0 {
        let length = x::math::f2b400(cx, &mut aim);
        if length > 0.0 {
            aim[2] = 0.0;
        } else {
            aim = fp::FORWARD;
        }
    }
    put_vec(cx, actor, 0x290, aim);

    let held = cx.actor(actor).bytes[0x268] != 0;
    if held {
        let occupant = get32(cx, actor, 0x274);
        let uses_vehicle_point = cx.obj(occupant).kind == 1 && {
            let definition = cx.obj(occupant).field(foreign::OBJECT_DEFINITION);
            cx.tags.vehicle_definition(definition).flags >> 8 & 1 != 0
        };
        let point = if uses_vehicle_point {
            x::unit::f118e80(cx, Handle::from_raw(occupant)).await.map(f32::to_bits)
        } else {
            cx.obj(occupant).field(foreign::OBJECT_168)
        };
        for (i, w) in point.iter().enumerate() {
            put32(cx, actor, 0x29c + 4 * i, *w);
        }
    } else {
        let point = cx.obj(unit).field(foreign::OBJECT_168);
        for (i, w) in point.iter().enumerate() {
            put32(cx, actor, 0x29c + 4 * i, *w);
        }
    }

    let s = {
        let w = cx.obj(unit).field(foreign::OBJECT_18C);
        w.map(f32::from_bits)
    };
    put_vec(cx, actor, 0x2a8, s);
    // `up x s`, then normalised, then `s x that`, all single-precision in retail's order of terms.
    let u = fp::UP;
    let mut v = [s[2] * u[1] - u[2] * s[1], u[2] * s[0] - u[0] * s[2], u[0] * s[1] - s[0] * u[1]];
    x::math::f30bf0(cx, &mut v);
    put_vec(cx, actor, 0x2b4, v);
    let w = [s[1] * v[2] - v[1] * s[2], v[0] * s[2] - s[0] * v[2], v[1] * s[0] - s[1] * v[0]];
    put_vec(cx, actor, 0x2c0, w);

    let (ec, f0, h100, fc) = {
        let o = cx.obj(unit);
        (o.field(foreign::OBJECT_EC), o.field(foreign::OBJECT_F0), o.field(foreign::OBJECT_100), o.field(foreign::OBJECT_FC))
    };
    put32(cx, actor, 0x2d0, ec);
    put32(cx, actor, 0x2d4, f0);
    put32(cx, actor, 0x2d8, h100);
    put32(cx, actor, 0x2dc, fc);
}

/// `1e35f0` (`eax` an actor): the actor's per-tick prelude: an actor with `o7` and no swarm runs its upkeep and its unit's
/// `b8540`; otherwise the actor that has left its character's squad is taken off the active set. Returns whether the
/// actor takes the update.
pub async fn actor_general_update(cx: &mut AiCx<'_>, actor: Handle) -> bool {
    let mut take = true;
    let (o7, other) = {
        let a = cx.actor(actor);
        (a.o7(), a.other())
    };
    if o7 != 0 && other == NONE {
        let unit = cx.actor(actor).unit();
        actor_died(cx, actor).await;
        if unit != NONE {
            x::obj::object_delete(cx, Handle::from_raw(unit)).await;
        }
        take = false;
    } else {
        cx.actor_mut(actor).set_o506(0);
    }
    let o3e = cx.actor(actor).o3e();
    if o3e != cx.ai.word_4686c4 && !actor_switch_bsp(cx, actor).await {
        let squad = cx.actor(actor).squad();
        cx.actor_mut(actor).set_squad_kept(squad);
        x::ai::squad_detach_actor(cx, actor, 0).await;
        x::ai::squadless_attach_actor(cx, actor).await;
        let (active, now) = (cx.actor(actor).active(), cx.tick.tick);
        if active != 0 {
            let a = cx.actor_mut(actor);
            a.set_active(0);
            a.set_inactive_since(now);
            let n = cx.ai.globals.active_actors();
            cx.ai.globals.set_active_actors(n.wrapping_sub(1));
        }
        cx.actor_mut(actor).set_updating(0);
        return false;
    }
    cx.actor_mut(actor).set_updating(u8::from(take));
    take
}

/// `1e34e0` (`eax` an actor): the tick's full update of an actor that has one: the passes `1a6f70`, `1e3790`, `262ba0`,
/// `204ca0`, `26dde0`, `266640`, `267c50`, `1e36d0`, a clear of the look block, `258660`, `1a7cc0`, `1a82d0`, `1e3860`
/// and `1a8320`; then a swarm's actor runs `28f700`, and a unit's the targeting passes and `1e4390`.
pub async fn actor_update(cx: &mut AiCx<'_>, actor: Handle) {
    cx.ai.current_actor = actor.raw();
    if cx.actor(actor).updating() == 0 {
        cx.ai.current_actor = NONE;
        return;
    }
    crate::behaviour::table::mark_executing_behaviors(cx, actor);
    actor_get_timeslices(cx, actor).await;
    x::ai::actor_perception_update(cx, actor).await;
    x::ai::actor_update_squad_status(cx, actor).await;
    crate::firing_positions::sets::actor_dynamic_firing_positions_update(cx, actor).await;
    x::ai::actor_situation_update(cx, actor).await;
    x::ai::actor_emotion_update(cx, actor).await;
    actor_memory_update(cx, actor);
    {
        // The look block `0x41c..0x4ac` is cleared, and its handle words set to none.
        let a = cx.actor_mut(actor);
        a.set_o41c([0; 0x34]);
        a.set_o450(NONE);
        a.set_o454(0xffff);
        a.set_o456([0; 0x56]);
    }
    x::ai::cs_actor_update(cx, actor).await;
    crate::behaviour::table::action_selection(cx, actor).await;
    crate::behaviour::table::behavior_update(cx, actor).await;
    actor_clear_output(cx, actor);
    crate::behaviour::table::behavior_control(cx, actor).await;
    let (o7, other) = {
        let a = cx.actor(actor);
        (a.o7(), a.other())
    };
    if o7 != 0 {
        if other != 0 {
            crate::swarms::swarm_update(cx, actor).await;
        }
    } else {
        x::ai::cs_apply_persistent_state(cx, actor).await;
        x::ai::actor_destination_update(cx, actor).await;
        x::ai::actor_move_update(cx, actor).await;
        x::ai::actor_look_update(cx, actor).await;
        x::ai::actor_combat_update(cx, actor).await;
        actor_unit_control(cx, actor).await;
    }
    cx.ai.current_actor = NONE;
}

/// `1e3240`: the teardown after the last tick the systems ran: each active actor's swarm or unit is let go and the
/// actor marked, so that the unit control sends the next tick.
pub async fn teardown(cx: &mut AiCx<'_>) {
    let mut it = ActorIter::new(true);
    let mut at = actor_iterator_next(cx, &mut it);
    while let Some(h) = at {
        let (o7, other) = {
            let a = cx.actor(h);
            (a.o7(), a.other())
        };
        if o7 != 0 && other != NONE {
            crate::swarms::swarm_freeze(cx, Handle::from_raw(other)).await;
        } else {
            let unit = Handle::from_raw(cx.actor(h).unit());
            actor_freeze_unit(cx, unit).await;
        }
        cx.actor_mut(h).set_o8(1);
        at = actor_iterator_next(cx, &mut it);
    }
}

/// `1e2f50`: the AI's actor update for the tick: [`crate::Limits::perception_per_tick`] actors (retail five) are picked from the rotating cursor, the flocks
/// run, then each active actor takes its upkeep (a unit-less one its swarm's or its unit's) or its prelude and update.
pub async fn actors_update(cx: &mut AiCx<'_>) {
    {
        let g = &mut cx.ai.globals;
        let (count, next) = (g.count(), g.secondary_next());
        g.set_previous_count(count);
        g.set_pending_3(0);
        g.set_pending_4(0);
        g.set_pending_a(0);
        g.set_pending_10(0);
        g.set_count(0);
        g.set_secondary_count(next);
        g.set_secondary_next(0);
    }
    let mut it = ActorIter::new(true);
    while let Some(h) = actor_iterator_next(cx, &mut it) {
        cx.actor_mut(h).set_selected(0);
    }
    // The slice of actors after the cursor, then the actors up to it. A slice that holds every live
    // actor ends with the cursor at none (`-1`), which a retail reader takes as "start from the first".
    let cursor = cx.ai.globals.cursor();
    let mut left = cx.ai.limits.perception_per_tick.min(i16::MAX as u32) as i16;
    let mut last: u32 = 0;
    let mut it = ActorIter::new(true);
    let mut wrapped = true;
    while let Some(h) = actor_iterator_next(cx, &mut it) {
        if left <= 0 {
            wrapped = false;
            break;
        }
        if (h.index() as i16) > cursor {
            cx.actor_mut(h).set_selected(1);
            left -= 1;
            last = h.raw();
        }
    }
    let mut cursor_next = last;
    if wrapped && left > 0 {
        let mut it = ActorIter::new(true);
        let mut done = false;
        while let Some(h) = actor_iterator_next(cx, &mut it) {
            if left <= 0 {
                done = true;
                break;
            }
            if (h.index() as i16) > cursor {
                done = true;
                break;
            }
            last = h.raw();
            cx.actor_mut(h).set_selected(1);
            left -= 1;
        }
        let _ = done;
        cursor_next = if left > 0 { NONE } else { last };
    }
    cx.ai.globals.set_cursor(cursor_next as i16);
    crate::flocks::gravemind_update(cx).await;

    let mut it = ActorIter::new(true);
    while let Some(h) = actor_iterator_next(cx, &mut it) {
        let (flag_d, level) = {
            let a = cx.actor(h);
            (a.flag_d(), a.update_level())
        };
        if flag_d != 0 {
            let (unit, other) = {
                let a = cx.actor(h);
                (a.unit(), a.other())
            };
            actor_died(cx, h).await;
            if unit != NONE {
                x::obj::object_delete(cx, Handle::from_raw(unit)).await;
            } else if other != NONE {
                crate::swarms::swarm_delete(cx, Handle::from_raw(other)).await;
            }
        } else if level > 0 {
            cx.ai.current_actor = h.raw();
            if actor_general_update(cx, h).await {
                actor_input_update(cx, h).await;
            }
        }
    }
    let mut it = ActorIter::new(true);
    while let Some(h) = actor_iterator_next(cx, &mut it) {
        if cx.actor(h).update_level() > 0 {
            actor_update(cx, h).await;
        }
    }
}

/// `[0x470f18 + 16 * kind]`, a word of the static perception-kind table: 2 for kind 1, else not 2.
/// The table (`0x470f08`) has nine rows of sixteen bytes, `1e2570` reads the first word of the rows
/// after the first.
const PERCEPTION_KIND_WORD: [i16; 9] = [-1, 2, 0, 0, 0, 0, 0, 0, 0];

/// `1e2570` (stdcall: `actor`, `kind` a word, `carrier`, `amount`, `a` a pointer to a vector the callee
/// `25b9f0` reads): the actor is told that its object was hurt by `carrier`: the carrier's prop
/// reference is found or made (`25d810`), its track and prop add the amount up, a player the carrier
/// answers to is noted, and `25b9f0` is told; then the actor's own damage totals, its unit's
/// damage pulse (`10e9f0`) and, for kind 0xb, the item limit (`1a8220`).
pub async fn actor_handle_damage(cx: &mut AiCx<'_>, actor: Handle, kind: i16, carrier: u32, amount: f32, a: u32) {
    if carrier != NONE {
        let mut reference = x::ai::prop_ref_get_by_object_index(cx, carrier, actor, 1).await;
        'noted: {
            if reference == NONE {
                break 'noted;
            }
            let (track, perception) = {
                let r = crate::slot!(cx.ai, prop_refs, reference);
                (r.track(), r.o18())
            };
            if track == NONE {
                let row = match usize::try_from(perception).ok().and_then(|k| PERCEPTION_KIND_WORD.get(k)) {
                    Some(w) => *w,
                    // A kind past the nine rows: the word retail reads there.
                    None => cx.mem_i16(0x0047_0f18u32.wrapping_add((i32::from(perception) * 16) as u32)),
                };
                if row == 2 {
                    x::ai::track_prop_ref(cx, actor, reference, 3).await;
                }
            }
            x::ai::force_prop_position_refresh(cx, reference, actor).await;
            let (track, prop_raw, level) = {
                let r = crate::slot!(cx.ai, prop_refs, reference);
                (r.track(), r.prop(), r.o24())
            };
            let seen = crate::notices::prop_at(cx, prop_raw).o25() != 0;
            if track != NONE {
                let mut v = amount;
                if seen {
                    v *= f32::from_bits(0x3e4c_cccd);
                }
                let t = crate::notices::track_at_mut(cx, track);
                t.set_oc8(v + t.oc8());
                t.set_o98(0);
                t.set_o9a(1);
            }
            let add = if amount > 1.0 { 1.0 } else { amount };
            let p = crate::notices::prop_at_mut(cx, prop_raw);
            p.set_o2c(p.o2c() + add);
            if level < 1 {
                reference = NONE;
            }
            let (o25, o23) = {
                let p = crate::notices::prop_at(cx, prop_raw);
                (p.o25(), p.o23())
            };
            if o25 == 0 || o23 != 0 {
                break 'noted;
            }
            let (target, o31c) = {
                let a = cx.actor(actor);
                (a.o26c(), a.o31c())
            };
            if target == NONE {
                break 'noted;
            }
            let link = cx.obj(carrier).field(foreign::UNIT_ACTOR_13C);
            if link == NONE {
                break 'noted;
            }
            let slot = crate::notices::ai_player_index_get(cx, link);
            if slot == o31c || slot == -1 {
                let product = f32::from(cx.tick.rate_hz as i16) * f32::from_bits(0x3f19_999a);
                let fpu = fp::x87();
                let ticks = fpu.fist32(fp::ld(&fpu, product)) as i16;
                let a = cx.actor_mut(actor);
                a.set_o31c(slot);
                a.set_o31e(a.o31e().wrapping_add(ticks));
            }
        }
        x::ai::actor_stimulus_damage(cx, reference, actor, a).await;
    }

    if amount > 0.0 {
        let now = cx.tick.tick;
        let rate = i32::from(cx.tick.rate_hz as i16);
        let last = cx.actor(actor).o308();
        if last == NONE || (now.wrapping_sub(last) as i32) > rate {
            let unit = cx.actor(actor).unit();
            if unit != NONE {
                x::ai::ai_dialogue_event(cx, 3, unit, carrier, NONE, kind, None).await;
            }
            cx.actor_mut(actor).set_o308(now);
        }
        {
            let a = cx.actor_mut(actor);
            a.set_o318(a.o318() + amount);
        }
        let unit = cx.actor(actor).unit();
        if unit != NONE {
            let pulse = (cx.tick.rate_hz as i16 as u16) << 1;
            x::unit::unit_set_emotional_state(cx, unit, 1.0, 0.5, 12).await;
            cx.actor_mut(actor).set_o6ce(pulse);
        }
    }
    if kind != 0xb {
        return;
    }
    let unit = cx.actor(actor).unit();
    if unit == NONE {
        return;
    }
    let mut child = cx.obj(unit).field(ObjectCore::FIRST_CHILD).0;
    if child == NONE {
        return;
    }
    let (mut count, mut limit, mut first) = (0i32, 0x32i16, false);
    while child != NONE {
        let (body_kind, definition, next) = {
            let o = cx.obj(child);
            (o.field(ObjectCore::BODY_KIND), o.field(ObjectCore::DEFINITION).0, o.field(ObjectCore::NEXT_SIBLING).0)
        };
        if body_kind == 5 && cx.tags.unit_definition_flags(definition) >> 3 & 1 != 0 {
            if !first {
                limit = cx.tags.item_definition_limit(definition);
                first = true;
            }
            count += 1;
        }
        child = next;
    }
    if (count as i16) < limit {
        return;
    }
    crate::behaviour::table::behavior_stimulus_register(cx, actor, [0xc, 1, 3, 1, NONE, 0]);
}

/// `1e4990` (`ecx` a character tag): the first dword of the first element of the nearest tag in the
/// character's parent chain that has a block at `+0x34`, zero when none has (the tag read is
/// `AiTags::character_block_34_flags`).
pub fn character_definition_general_properties_get(cx: &mut AiCx, character: u32) -> u32 {
    if character == NONE {
        return 0;
    }
    cx.tags.character_block_34_flags(character).unwrap_or(0)
}

/// `1e4990` as the guest sees it (`ecx` a character tag): retail's `eax`, the address of the first element
/// of the block at tag `+0x38` of the nearest tag in the parent chain whose count at `+0x34` is above
/// zero, or 0 when none has one. The tag index is `[0x4e3b44]`, 16 bytes a tag, the definition at `+8`.
pub fn f1e4990_pointer(cx: &mut AiCx, character: u32) -> u32 {
    let tags = cx.mem_u32(0x004e_3b44);
    block_34_pointer(character, &mut |at| cx.mem_u32(at), tags)
}

fn block_34_pointer(character: u32, read: &mut dyn FnMut(u32) -> u32, tags: u32) -> u32 {
    let mut tag = character;
    for _ in 0..=0x1_0000 {
        if tag == NONE {
            return 0;
        }
        let def = read(tags.wrapping_add((tag & 0xffff) << 4).wrapping_add(8));
        if (read(def.wrapping_add(0x34)) as i32) > 0 {
            return read(def.wrapping_add(0x38));
        }
        tag = read(def.wrapping_add(8));
    }
    // Retail walks a looping chain for ever; the walk ends as one with no such block.
    logging::gap!(0, "sim-ai: character_definition_general_properties_get (0x1e4990): a character's parent chain loops; the walk ends")
}

#[cfg(test)]
mod pointer_tests {
    use super::*;
    use std::collections::HashMap;

    const TAGS: u32 = 0x1000;

    fn mem(rows: &[(u32, u32)]) -> HashMap<u32, u32> {
        rows.iter().copied().collect()
    }

    fn run(m: &HashMap<u32, u32>, tag: u32) -> u32 {
        block_34_pointer(tag, &mut |at| m.get(&at).copied().unwrap_or(0), TAGS)
    }

    #[test]
    fn the_guest_gets_the_block_address_not_its_first_dword() {
        // tag 2: definition at 0x2000, one element at 0x3000 whose first dword (the flags) is 0.
        let m = mem(&[(TAGS + 2 * 16 + 8, 0x2000), (0x2000 + 0x34, 1), (0x2000 + 0x38, 0x3000), (0x3000, 0)]);
        assert_eq!(run(&m, 0xe000_0002), 0x3000);
    }

    #[test]
    fn an_empty_block_walks_to_the_parent() {
        let m = mem(&[
            (TAGS + 3 * 16 + 8, 0x2000),
            (0x2000 + 0x34, 0),
            (0x2000 + 8, 0xe000_0002),
            (TAGS + 2 * 16 + 8, 0x2100),
            (0x2100 + 0x34, 2),
            (0x2100 + 0x38, 0x3100),
        ]);
        assert_eq!(run(&m, 3), 0x3100);
    }

    #[test]
    fn none_and_a_chain_without_a_block_give_zero() {
        let m = mem(&[(TAGS + 16 + 8, 0x2000), (0x2000 + 8, u32::MAX)]);
        assert_eq!(run(&m, NONE), 0);
        assert_eq!(run(&m, 1), 0);
    }
}

/// `[0x470f16 + 16 * kind]`: a word of the perception-kind table `25d690` reads (1 puts a reference's
/// position record in its prop, else in its track when it has one). The kinds are the nine rows at
/// `0x470f08`.
const PERCEPTION_KIND_RECORD_WORD: [i16; 9] = [-1, 2, 1, 1, 0, 0, 0, 0, 0];

/// Where `25d690` finds a prop reference's position record: the prop's `+0x58`, or the track's
/// `+4` for a reference whose kind is not 1 and that has a track. The record's vector is at `+4`,
/// its location at `+0x28` (leaf), `+0x2c` (cluster) and `+0x2e` (bsp), and a dword at `+0x44`.
#[derive(Clone, Copy)]
pub(crate) enum PositionRecord {
    Prop(u32),
    Track(u32),
}

#[track_caller]
pub(crate) fn position_record(cx: &AiCx, reference: u32) -> PositionRecord {
    let r = crate::slot!(cx.ai, prop_refs, reference);
    let kind = r.o18();
    let word = match PERCEPTION_KIND_RECORD_WORD.get(kind as usize) {
        Some(w) => *w,
        // Word 0: the position is the prop's, as for every kind but row 1.
        None => gap!(0, "the perception kind table beyond its nine rows (0x470f08)", 0x470f16u32),
    };
    if word != 1 && r.track() != NONE {
        PositionRecord::Track(r.track())
    } else {
        PositionRecord::Prop(r.prop())
    }
}

/// The record's bytes and where the position record starts in them.
pub(crate) fn record_bytes<'a>(cx: &'a mut AiCx<'_>, at: PositionRecord) -> (&'a mut [u8], usize) {
    match at {
        PositionRecord::Prop(p) => (&mut crate::notices::prop_at_mut(cx, p).bytes[..], 0x58),
        PositionRecord::Track(t) => (&mut crate::notices::track_at_mut(cx, t).bytes[..], 4),
    }
}

/// The track block's reset when its word at `+0x70` is 1 (`1e1500`, `1e23c0`): the block (a track's
/// `+0x70`) clears its bytes `+0x68`, `+0x69`, `+0x4c`, its word `+0x70` and its words `+0x88`
/// (byte), `+0x90` and `+0x8a`, and sets its bytes `+0x6c` and `+0x6d`.
fn reset_track_block(t: &mut crate::records::Track) {
    const BLOCK: usize = 0x70;
    let b = &mut t.bytes;
    if u16::from_le_bytes([b[BLOCK + 0x70], b[BLOCK + 0x71]]) != 1 {
        return;
    }
    b[BLOCK + 0x68] = 0;
    b[BLOCK + 0x69] = 0;
    b[BLOCK + 0x4c] = 0;
    b[BLOCK + 0x70..BLOCK + 0x72].copy_from_slice(&0u16.to_le_bytes());
    b[BLOCK + 0x6c] = 1;
    b[BLOCK + 0x6d] = 1;
    b[BLOCK + 0x88] = 0;
    b[BLOCK + 0x90..BLOCK + 0x92].copy_from_slice(&0u16.to_le_bytes());
    b[BLOCK + 0x8a..BLOCK + 0x8c].copy_from_slice(&0u16.to_le_bytes());
}

/// `1e23c0` (stdcall: `actor`): clears the actor's perception for a reset: its location, its
/// notice words and its state, the behaviour layers' hook at slot `+0x30`, and each prop
/// reference's position record (location none, no bsp, the dword at `+0x44` none) and track block.
pub async fn actor_flush_structure_indices(cx: &mut AiCx<'_>, actor: Handle) {
    let bsp = cx.ai.word_4686c4;
    {
        let a = cx.actor_mut(actor);
        a.set_o256(bsp);
        a.set_o250(NONE);
        a.set_o254(-1);
        a.set_o278(0);
        a.set_o28c(NONE);
        a.clear_behaviour_target();
        // Retail tests the word it has just cleared against 2 and skips a write to `+0x4c8`.
        a.set_o4fc(NONE);
    }
    let (o7, other) = {
        let a = cx.actor(actor);
        (a.o7(), a.other())
    };
    if o7 != 0 && other != NONE {
        crate::swarms::swarm_flush_structure_indices(cx, other);
    }
    let mut layer: i16 = 0;
    while cx.actor(actor).stack_top() >= layer {
        let id = cx.actor(actor).layer_behaviour(layer);
        x::ai::behaviour_hook(cx, 0x30, id, actor, (layer < 4).then_some(layer), 0u32).await;
        layer += 1;
    }
    let mut pr = cx.actor(actor).prop_refs();
    while pr != NONE {
        let (next, track) = {
            let r = crate::slot!(cx.ai, prop_refs, pr);
            (r.next(), r.track())
        };
        let at = position_record(cx, pr);
        {
            let (bytes, base) = record_bytes(cx, at);
            bytes[base + 0x28..base + 0x2c].copy_from_slice(&NONE.to_le_bytes());
            bytes[base + 0x2c..base + 0x2e].copy_from_slice(&(-1i16).to_le_bytes());
            bytes[base + 0x2e..base + 0x30].copy_from_slice(&bsp.to_le_bytes());
            bytes[base + 0x44..base + 0x48].copy_from_slice(&NONE.to_le_bytes());
        }
        if track != NONE {
            reset_track_block(crate::notices::track_at_mut(cx, track));
        }
        pr = next;
    }
}

/// `1e1500` (stdcall: `actor`): the actor is reset for a new place: its perception is cleared
/// (`1e23c0`), its behaviours told (`1e22d0`), its target let go, and its location and each prop
/// reference's are set again from where they are, a tenth of a unit above. True when the
/// actor's object is still there (`1e13f0`).
pub async fn actor_switch_bsp(cx: &mut AiCx<'_>, actor: Handle) -> bool {
    actor_flush_structure_indices(cx, actor).await;
    actor_flush_position_indices(cx, false, actor).await;
    {
        let (o3f8, o3f4) = {
            let a = cx.actor(actor);
            (a.o3f8(), a.o3f4())
        };
        if o3f8 != NONE {
            if o3f4 != NONE {
                crate::firing_positions::sets::dynamic_firing_set_discard(cx, actor).await;
            }
            let a = cx.actor_mut(actor);
            a.set_o3f8(NONE);
            a.set_o3fc(0);
        }
    }
    if !actor_runtime_within_structure_bsp(cx, actor).await {
        return false;
    }
    let bsp = cx.ai.word_4686c4;
    cx.actor_mut(actor).set_o3e(bsp);
    // The point a tenth of a unit along the up vector `[0x4687b0]` from `from`: `up * 0.1 + from`.
    let lift = |from: [f32; 3]| {
        let c = f32::from_bits(0x3dcc_cccd);
        [fp::UP[0] * c + from[0], fp::UP[1] * c + from[1], fp::UP[2] * c + from[2]]
    };
    let point = lift(cx.actor(actor).o238());
    let here = x::coll::scenario_location_from_point(cx, point).await;
    {
        let a = cx.actor_mut(actor);
        a.set_o250(here.leaf);
        a.set_o254(here.cluster);
        a.set_o256(here.bsp);
    }
    let mut pr = cx.actor(actor).prop_refs();
    while pr != NONE {
        let (next, track) = {
            let r = crate::slot!(cx.ai, prop_refs, pr);
            (r.next(), r.track())
        };
        let at = position_record(cx, pr);
        let from = {
            let (bytes, base) = record_bytes(cx, at);
            let f = |o: usize| f32::from_le_bytes([bytes[base + o], bytes[base + o + 1], bytes[base + o + 2], bytes[base + o + 3]]);
            [f(4), f(8), f(0xc)]
        };
        let here = x::coll::scenario_location_from_point(cx, lift(from)).await;
        {
            let (bytes, base) = record_bytes(cx, at);
            bytes[base + 0x28..base + 0x2c].copy_from_slice(&here.leaf.to_le_bytes());
            bytes[base + 0x2c..base + 0x2e].copy_from_slice(&here.cluster.to_le_bytes());
            bytes[base + 0x2e..base + 0x30].copy_from_slice(&here.bsp.to_le_bytes());
            bytes[base + 0x44..base + 0x48].copy_from_slice(&NONE.to_le_bytes());
        }
        if track != NONE {
            reset_track_block(crate::notices::track_at_mut(cx, track));
        }
        pr = next;
    }
    true
}

/// `1e4500` (`eax` an actor, `di` a level): a level above 3 is left alone. Level 0 or 1 lets go of
/// every reference of the actor at state 3 or above (`25d580`), level 2 marks those with a track
/// (`25d510`); every level of 3 or less, negative ones too, is then stored in the actor's word
/// `+0x86`, with the dword `+0x88` cleared.
pub fn actor_force_combat_status(cx: &mut AiCx, actor: Handle, level: i16) {
    if level > 3 {
        return;
    }
    match level {
        0 | 1 => crate::perception::actor_unacknowledge_orphans(cx, actor),
        2 => crate::perception::actor_disregard_orphans(cx, actor),
        _ => {}
    }
    let a = cx.actor_mut(actor);
    a.set_level2(level);
    a.set_o88(0);
}

#[cfg(test)]
mod perception_rate_tests {
    use super::*;
    use crate::Ai;
    use crate::entry::Ret;
    use crate::limits::Limits;
    use crate::nav::Nav;
    use crate::records::Actor;
    use crate::tags::AiTags;
    use crate::x::{Host, HostFuture, Stores};
    use sim_world::{Rng, Tick};
    use std::future::Future;
    use std::task::{Context, Waker};

    #[derive(Default)]
    struct Quiet;

    impl Host for Quiet {
        fn callout<'a>(&'a mut self, _: u32, _: &'a mut Args, _: Stores<'a>) -> HostFuture<'a> {
            Box::pin(async { Ret::none() })
        }
        fn read_mem(&mut self, _: u32, out: &mut [u8]) {
            out.fill(0);
        }
        fn write_mem(&mut self, _: u32, _: &[u8]) {}
    }

    /// `n` active actors with nothing to update, in an AI that is on, under `limits`.
    fn store(n: usize, limits: Limits) -> Ai {
        let mut ai = Ai::with_limits(limits);
        ai.globals.set_on(1);
        ai.globals.set_enabled(1);
        for _ in 0..n {
            let h = ai.actors.alloc(Actor::default()).expect("room");
            let a = ai.actors.get_mut(h).expect("live");
            a.set_active(1);
            a.set_update_level(0);
        }
        ai
    }

    /// One `actors_update`; the tags hold no scenario, so the flocks' pass returns at once.
    fn tick(ai: &mut Ai) {
        let mut objects = crate::cx::Objects::default();
        let players = crate::cx::Players::default();
        let game = crate::cx::Game::default();
        let tags = AiTags::default().with_scenario_ai(None);
        let (mut rng, nav, mut host) = (Rng::new(1), Nav::default(), Quiet);
        let mut cx = AiCx {
            ai,
            objects: &mut objects,
            players: &players,
            game: &game,
            rng: &mut rng,
            tick: Tick::new(100, 30),
            tags: &tags,
            nav: &nav,
            host: &mut host,
        };
        let mut f = std::pin::pin!(actors_update(&mut cx));
        let mut c = Context::from_waker(Waker::noop());
        while f.as_mut().poll(&mut c).is_pending() {}
    }

    fn selected(ai: &Ai) -> Vec<usize> {
        (0..ai.actors.high_water() as u16)
            .filter(|&i| ai.actors.handle_at(i).is_some_and(|h| ai.actors.get(h).expect("live").selected() != 0))
            .map(usize::from)
            .collect()
    }

    #[test]
    fn retail_picks_five_a_tick_and_rotates_the_cursor() {
        let mut ai = store(12, Limits::RETAIL);
        ai.globals.set_cursor(-1);
        tick(&mut ai);
        assert_eq!((selected(&ai), ai.globals.cursor()), (vec![0, 1, 2, 3, 4], 4));
        tick(&mut ai);
        assert_eq!((selected(&ai), ai.globals.cursor()), (vec![5, 6, 7, 8, 9], 9));
        tick(&mut ai);
        assert_eq!((selected(&ai), ai.globals.cursor()), (vec![0, 1, 2, 10, 11], 2), "the slice wraps past the last actor");
    }

    #[test]
    fn game_refreshes_every_actor_in_one_tick_and_leaves_the_cursor_at_none() {
        let mut ai = store(60, Limits::GAME);
        ai.globals.set_cursor(17);
        tick(&mut ai);
        assert_eq!(selected(&ai), (0..60).collect::<Vec<_>>());
        assert_eq!(ai.globals.cursor(), -1);
        tick(&mut ai);
        assert_eq!(selected(&ai).len(), 60);
        assert_eq!(ai.globals.cursor(), -1);
    }

    #[test]
    fn retail_leaves_most_of_sixty_actors_unrefreshed() {
        let mut ai = store(60, Limits::RETAIL);
        ai.globals.set_cursor(-1);
        tick(&mut ai);
        assert_eq!((selected(&ai).len(), ai.globals.cursor()), (5, 4));
    }
}

#[cfg(test)]
mod weapon_slot_tests {
    use super::*;

    /// A unit body whose four weapon slots (`+0x218`) hold 1 to 4 and whose words past them hold 5 and 6, and the word before them (`+0x214`) 0x80000000.
    fn unit(held: i8) -> ObjectRecord {
        let mut body = vec![0u8; 0x400];
        for (i, w) in [0x8000_0001u32, 0x8000_0002, 0x8000_0003, 0x8000_0004, 0x8000_0005, 0x8000_0006].into_iter().enumerate() {
            body[0x218 + 4 * i..0x21c + 4 * i].copy_from_slice(&w.to_le_bytes());
        }
        body[0x214..0x218].copy_from_slice(&0x8000_0000u32.to_le_bytes());
        let mut r = ObjectRecord { body_size: 0x400, body, ..Default::default() };
        r.set_unit_field(UnitPart::WEAPON_INDEX, held);
        r
    }

    /// `1e1f20`: a held slot outside the four reads `[unit + 0x218 + slot * 4]`, past them or before them.
    #[test]
    fn a_held_slot_outside_the_four_reads_where_the_index_points() {
        assert_eq!(held_weapon(&unit(1)), 0x8000_0002);
        assert_eq!(held_weapon(&unit(-1)), NONE);
        let (past, before) = logging::gap::carry_on(|| (held_weapon(&unit(5)), held_weapon(&unit(-2))));
        assert_eq!(past, 0x8000_0006);
        // Slot -2 is `+0x210`: two zero bytes, the held index itself (0xfe) and the left index (0).
        assert_eq!(before, 0x00fe_0000);
    }

    /// `1e2d12`, `1e2d44`: `1e2a90` reads both slots the same way.
    #[test]
    fn a_weapon_slot_outside_the_four_is_the_word_it_names() {
        let u = unit(0);
        assert_eq!(weapon_in_slot(&u, 3), Ok(0x8000_0004));
        assert_eq!(weapon_in_slot(&u, 4), Err(0x8000_0005));
        assert_eq!(weapon_in_slot(&u, -1), Err(0x8000_0000));
    }
}
