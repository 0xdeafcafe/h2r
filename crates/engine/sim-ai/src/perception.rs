//! Perception (lane 2): `25a000` to `25e000`.

use sim_world::Handle;

use crate::actors::{ActorIter, actor_iterator_next};
use crate::cx::AiCx;
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::fp;
use crate::l2::{self, NONE, Obs, rd8, rd16, rd32, rdf, wr8, wr16, wr32, wrf};
use crate::prop_search_reset::{self, PropByte, SearchRecords, TrackByte, TrackWord};
use crate::store::Ai;
use crate::x;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x249c20, "perception::structure_get_cluster_ai_deafening"),
    (0x249d60, "perception::structure_get_cluster_distance"),
    (0x249ed0, "perception::structure_bsp_get_cluster_encoded_sound_distance"),
    (0x25a130, "perception::cs_directmovement_update_facing"),
    (0x267550, "perception::actor_is_majorly_scary"),
    (0x2675b0, "perception::actor_prop_is_majorly_scary"),
    (0x2675f0, "perception::unit_has_scary_weapon"),
    (0x267680, "perception::actor_prop_has_scary_weapon"),
    (0x26b7a0, "perception::clump_notify_sighted_new_prop"),
    (0x25ac00, "perception::stimuli_refresh"),
    (0x25af70, "perception::vocalize_found_prop"),
    (0x25ccd0, "perception::prop_state_refresh"),
    (0x263ed0, "perception::actor_audibility_at_point"),
    (0x2640c0, "perception::actor_perception_find_target_data"),
    (0x2641c0, "perception::actor_perception_find_sense_position"),
    (0x26b230, "perception::clump_get_clump_prop"),
    (0x25aa10, "perception::cs_handle_deleted_object"),
    (0x25aad0, "perception::cs_get_crouch_modifier"),
    (0x25ab50, "perception::valid_point_ref"),
    (0x25aba0, "perception::actor_stimulus_clear"),
    (0x25ace0, "perception::actor_stimulus_surprise"),
    (0x25b620, "perception::actor_stimulus_prop_sound"),
    (0x25b910, "perception::actor_stimulus_switched_danger_zone"),
    (0x25bba0, "perception::actor_stimulus_bumped"),
    (0x25bc20, "perception::actor_stimulus_environmental_noise"),
    (0x25bf10, "perception::actor_stimulus_prop_just_killed"),
    (0x25c050, "perception::actor_stimulus_vehicle_eviction"),
    (0x25c170, "perception::props_initialize"),
    (0x25c3e0, "perception::prop_initialize_state"),
    (0x25c440, "perception::prop_initialize_view"),
    (0x25c4e0, "perception::prop_reset_search"),
    (0x25c570, "perception::prop_new_tracking_datum"),
    (0x25c780, "perception::prop_remove_tracking"),
    (0x25db60, "perception::tracking_data_cleanup"),
    (0x25c820, "perception::prop_unacknowledge"),
    (0x25c860, "perception::prop_orphan"),
    (0x25cca0, "perception::prop_get_ineffability"),
    (0x25d510, "perception::actor_disregard_orphans"),
    (0x25d580, "perception::actor_unacknowledge_orphans"),
    (0x25d610, "perception::prop_should_refresh_status"),
    (0x25d670, "perception::prop_state_get"),
    (0x25d690, "perception::f25d690"),
    (0x25d700, "perception::prop_view_get"),
    (0x25d740, "perception::f25d740"),
    (0x25d770, "perception::prop_ref_get_acknowledged_by_object_index"),
    (0x25d810, "perception::prop_ref_get_by_object_index"),
    (0x25d020, "perception::prop_perceive"),
    (0x25c230, "perception::prop_acknowledge"),
    (0x25c3a0, "perception::track_prop_ref"),
    (0x25ae40, "perception::actor_stimulus_prop_acknowledged"),
    (0x25d420, "perception::actor_prop_abandon_search"),
    (0x25bcb0, "perception::actor_stimulus_weapon_detonation"),
    (0x25bcf0, "perception::actor_stimulus_heard_shooting"),
    (0x25d970, "perception::uninspected_orphan"),
    (0x25d9b0, "perception::pref_unreachable"),
    (0x25da00, "perception::pref_inspected_orphan"),
    (0x25da40, "perception::allow_orphanhood"),
    (0x25dac0, "perception::actor_flush_prop_tracks"),
    (0x25dd20, "perception::firing_position_ref_hash_function"),
    (0x25dd30, "perception::firing_position_ref_hash_compare"),
    (0x25dd50, "perception::pre_evaluator_global"),
    (0x25b120, "perception::actor_stimulus_prop_sighted"),
    (0x25b440, "perception::actor_stimulus_friend_body_sighted"),
    (0x25a380, "perception::cs_apply_persistent_state"),
    (0x25b6b0, "perception::actor_stimulus_acknowledged_danger_zone"),
    (0x25b9f0, "perception::actor_stimulus_damage"),
    (0x25c9d0, "perception::prop_get_visibility"),
    (0x25cb60, "perception::prop_get_audibility"),
    (0x26c180, "perception::actor_find_pathfinding_location"),
];

/// Functions of this module called from outside the AI: the biped's `25aad0`, the player link's
/// `25c050`, the array setup `25c170`, the actor's `25d770` and the clump's `26b230`.
pub const ENTRIES: &[Entry] = &[
    Entry::new(0x25aad0, Sig::new(&[Reg::Eax], 1, RetKind::Al), thunk_cs_get_crouch_modifier).replaces_guest(),
    Entry::new(0x25c050, Sig::new(&[Reg::Eax, Reg::Ecx], 0, RetKind::None), thunk_actor_stimulus_vehicle_eviction).replaces_guest(),
    Entry::new(0x25c170, Sig::new(&[], 0, RetKind::None), thunk_props_initialize).replaces_guest(),
    Entry::new(0x25c570, Sig::new(&[Reg::Eax], 2, RetKind::Eax), thunk_prop_new_tracking_datum).replaces_guest(),
    Entry::new(0x25d770, Sig::new(&[Reg::Eax], 1, RetKind::Eax), thunk_prop_ref_get_acknowledged_by_object_index).replaces_guest(),
    Entry::new(0x25db60, Sig::new(&[], 0, RetKind::Al), thunk_tracking_data_cleanup).replaces_guest(),
    Entry::new(0x26b230, Sig::new(&[Reg::Ecx, Reg::Edi], 0, RetKind::Eax), thunk_clump_get_clump_prop).replaces_guest(),
    // The written senses (docs/engine/sim-ai/ai-boundary.md, lane 3); the thunks are in `sense` at the end of the file.
    // `25bcb0` and `25bcf0` run through `25d020`. Their guest entries stay available.
    // `25d670` is not hooked: it answers a guest pointer into the prop or track array, which the Rust
    // copy cannot give; it is a two-copy reader (the lifted copy runs, `prop_state_get` serves the ports).
    // `249c20` and `249d60` read the bsp's sound tables and their two clusters only: a hook calls
    // them with no store imported (`sim_bridge::sim_ai_entries`), 200 calls a frame in a fight.
    Entry::new(0x249c20, Sig::new(&[Reg::Eax, Reg::Ecx], 0, RetKind::Al), sense::thunk_structure_get_cluster_ai_deafening)
        .replaces_guest()
        .reads_tags_only(|t, a| Ret::al(sound_deafened(t, a.eax() as i32, a.ecx() as i32))),
    Entry::new(0x249d60, Sig::new(&[Reg::Eax, Reg::Ecx], 0, RetKind::Float), sense::thunk_structure_get_cluster_distance)
        .replaces_guest()
        .reads_tags_only(|t, a| Ret::float(sound_distance(t, a.eax() as i32, a.ecx() as i32))),
    Entry::new(0x25a130, Sig::new(&[Reg::Eax, Reg::Ecx, Reg::Edx], 0, RetKind::None), sense::thunk_cs_directmovement_update_facing).replaces_guest(),
    Entry::new(0x25aa10, Sig::new(&[Reg::Eax], 1, RetKind::None), sense::thunk_cs_handle_deleted_object).replaces_guest(),
    Entry::new(0x25aba0, Sig::new(&[Reg::Eax], 0, RetKind::None), sense::thunk_actor_stimulus_clear).replaces_guest(),
    Entry::new(0x25ac00, Sig::new(&[Reg::Eax, Reg::Ebx], 0, RetKind::None), sense::thunk_stimuli_refresh).replaces_guest(),
    Entry::new(0x25bba0, Sig::new(&[Reg::Eax], 1, RetKind::None), sense::thunk_actor_stimulus_bumped).replaces_guest(),
    Entry::new(0x25bc20, Sig::new(&[Reg::Eax], 1, RetKind::None), sense::thunk_actor_stimulus_environmental_noise).replaces_guest(),
    Entry::new(0x25bcb0, Sig::new(&[Reg::Eax, Reg::Ecx], 0, RetKind::None), sense::thunk_actor_stimulus_weapon_detonation),
    Entry::new(0x25bcf0, Sig::new(&[Reg::Ecx, Reg::Edx], 1, RetKind::None), sense::thunk_actor_stimulus_heard_shooting),
    Entry::new(0x25bf10, Sig::new(&[Reg::Eax, Reg::Edx], 1, RetKind::None), sense::thunk_actor_stimulus_prop_just_killed).replaces_guest(),
    Entry::new(0x25c3e0, Sig::new(&[Reg::Eax], 0, RetKind::None), sense::thunk_prop_initialize_state).replaces_guest(),
    Entry::new(0x25c440, Sig::new(&[Reg::Eax], 0, RetKind::None), sense::thunk_prop_initialize_view).replaces_guest(),
    Entry::new(0x25c9d0, Sig::new(&[Reg::Eax, Reg::Ebx], 5, RetKind::Eax), sense::thunk_prop_get_visibility).replaces_guest(),
    Entry::new(0x25cb60, Sig::new(&[Reg::Eax, Reg::Edx], 5, RetKind::Eax), sense::thunk_prop_get_audibility).replaces_guest(),
    Entry::new(0x25cca0, Sig::new(&[Reg::Ecx], 0, RetKind::Eax), sense::thunk_prop_get_ineffability).replaces_guest(),
    Entry::new(0x25d420, Sig::new(&[Reg::Ecx, Reg::Ebx], 1, RetKind::None), sense::thunk_actor_prop_abandon_search).replaces_guest(),
    Entry::new(0x25d610, Sig::new(&[Reg::Ecx], 0, RetKind::Al), sense::thunk_prop_should_refresh_status).replaces_guest(),
    Entry::new(0x25d970, Sig::new(&[Reg::Eax], 0, RetKind::Al), sense::thunk_uninspected_orphan).replaces_guest(),
    Entry::new(0x25da00, Sig::new(&[Reg::Eax], 0, RetKind::Al), sense::thunk_pref_inspected_orphan).replaces_guest(),
    Entry::new(0x263ed0, Sig::new(&[Reg::Eax, Reg::Ecx, Reg::Edx], 3, RetKind::Eax), sense::thunk_actor_audibility_at_point).replaces_guest(),
];

type Fut<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// `25c050`.
fn thunk_actor_stimulus_vehicle_eviction<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        actor_stimulus_vehicle_eviction(cx, args.eax(), Handle::from_raw(args.ecx())).await;
        Ret::none()
    })
}

/// `25c170`.
fn thunk_props_initialize<'a>(cx: &'a mut AiCx<'_>, _args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        props_initialize(cx);
        Ret::none()
    })
}

/// `25c570`.
fn thunk_prop_new_tracking_datum<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move { Ret::eax(prop_new_tracking_datum(cx, Handle::from_raw(args.eax()), args.stack(0), args.stack(1) as u16 as i16)) })
}

/// `25db60`.
fn thunk_tracking_data_cleanup<'a>(cx: &'a mut AiCx<'_>, _args: &'a Args) -> Fut<'a> {
    Box::pin(async move { Ret::al(tracking_data_cleanup(cx)) })
}

/// `25d770`.
fn thunk_prop_ref_get_acknowledged_by_object_index<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move { Ret::eax(prop_ref_get_acknowledged_by_object_index(cx, Handle::from_raw(args.eax()), args.stack(0)).await) })
}

/// `26b230`.
fn thunk_clump_get_clump_prop<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move { Ret::eax(clump_get_clump_prop(cx, args.ecx(), args.edi())) })
}

/// `25aad0`.
fn thunk_cs_get_crouch_modifier<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move { Ret::al(cs_get_crouch_modifier(cx, Handle::from_raw(args.eax()), args.stack(0))) })
}

/// `25a130` (`eax` an actor, `ecx` a record, `edx` an object): the direction the record's kind (its
/// word `+8`) names, from the object's facing: the actor's own `+0x290` when the object is its unit,
/// else the unit's vector (`118e80`). Kind 0 is the vector, 1 its negation, 2 and 3 the unit vector
/// along the up vector crossed with it (the object's `+0x7c` crossed with it when that is
/// degenerate, the forward vector when both are), and its negation for 3. The three floats go to the
/// record's `+0xc`; any other kind leaves it. `record` is the guest pointer to the record, read and written through the host.
pub async fn cs_directmovement_update_facing(cx: &mut AiCx<'_>, actor: Handle, record: u32, object: u32) {
    let (unit, facing) = {
        let a = cx.actor(actor);
        (a.unit(), a.facing_a())
    };
    let v = if object == unit { facing } else { x::unit::f118e80(cx, Handle::from_raw(object)).await };
    let kind = cx.mem_u32(record.wrapping_add(8)) as u16 as i16;
    if (i32::from(kind) as u32) > 3 {
        return;
    }
    let neg = |v: [f32; 3]| [0.0f32 - v[0], 0.0f32 - v[1], 0.0f32 - v[2]];
    let out = match kind {
        0 => v,
        1 => neg(v),
        _ => {
            let up = fp::UP;
            let mut t = [up[1] * v[2] - v[1] * up[2], v[0] * up[2] - up[0] * v[2], up[0] * v[1] - up[1] * v[0]];
            let len = x::math::f30bf0(cx, &mut t);
            if len == 0.0 {
                let b = {
                    let o = cx.obj(object);
                    [rdf(&o.body, 0x7c), rdf(&o.body, 0x80), rdf(&o.body, 0x84)]
                };
                t = [b[1] * v[2] - b[2] * v[1], b[2] * v[0] - v[2] * b[0], v[1] * b[0] - b[1] * v[0]];
                let len = x::math::f30bf0(cx, &mut t);
                if len == 0.0 {
                    t = fp::FORWARD;
                }
            }
            if kind == 2 { t } else { neg(t) }
        }
    };
    for (i, v) in out.iter().enumerate() {
        cx.set_mem_u32(record.wrapping_add(0xc + 4 * i as u32), v.to_bits());
    }
}

/// `25aa10` (`eax` an actor, stack 0 an object): every command script in the actor's chain lets go of
/// the object: each of its two timed slots (`+0x46` and `+0x52`) naming it is cleared, and its
/// object slot (`+0xb0`) is cleared with the flags beside it.
pub fn cs_handle_deleted_object(cx: &mut AiCx, actor: Handle, object: u32) {
    let mut script = cx.actor(actor).command_script();
    if script == NONE {
        return;
    }
    loop {
        let cs = l2::command_script_mut(cx.ai, script);
        if cs.o46() != 0 && cs.o48() == 1 && cs.o4c() == object {
            cs.set_o46(0);
            cs.set_o4c(NONE);
        }
        if cs.o52() != 0 && cs.o54() == 1 && cs.o58() == object {
            cs.set_o52(0);
            cs.set_o58(NONE);
        }
        if cs.ob0() == object && !(cs.oac() == 0 && cs.ob0() == NONE) {
            cs.set_oac(0);
            cs.set_ob0(NONE);
            cs.set_od1(0);
            cs.set_o52(0);
            cs.set_o46(0);
        }
        script = cs.next();
        if script == NONE {
            return;
        }
    }
}

/// `25aad0` (`eax` an actor, stack 0 a guest pointer to a word, written through the host): whether the actor's command
/// script has a positive float at `+0x60` while it is in state 0 or 1 and the actor's byte `+7` is
/// clear; the float goes to `out`.
pub fn cs_get_crouch_modifier(cx: &mut AiCx, actor: Handle, out: u32) -> bool {
    let a = cx.actor(actor);
    let script = a.command_script();
    if script == NONE || a.o7() != 0 {
        return false;
    }
    let cs = l2::command_script(cx.ai, script);
    let state = cs.o30();
    if state != 0 && state != 1 {
        return false;
    }
    // `[0x45dbd8]` is 0.0.
    if !(cs.o60() > 0.0) {
        return false;
    }
    let bits = cs.o60().to_bits();
    cx.set_mem_u32(out, bits);
    true
}

/// `25ab50` (`edx` a handle: the area in the high word, the point in the low): whether the first
/// zone of the scenario has that point.
pub fn valid_point_ref(cx: &mut AiCx, handle: u32) -> bool {
    if handle == NONE {
        return false;
    }
    cx.tags.l2.zone0_has_point(handle)
}

/// `25aba0` (`eax` an actor): the actor's three impulse records (`+0x1c4`, `0xc` each) age: a record
/// that holds a kind counts its word `+8` down and is emptied when it reaches 0; the byte `+0x3b8`
/// is cleared.
pub fn actor_stimulus_clear(cx: &mut AiCx, actor: Handle) {
    let a = cx.actor_mut(actor);
    wr8(&mut a.bytes, 0x3b8, 0);
    for i in 0..3 {
        let at = 0x1c4 + 12 * i;
        if rd16(&a.bytes, at) as i16 == -1 {
            continue;
        }
        let timer = rd16(&a.bytes, at + 8).wrapping_sub(1);
        wr16(&mut a.bytes, at + 8, timer);
        if timer as i16 <= 0 {
            wr16(&mut a.bytes, at, 0xffff);
            wr16(&mut a.bytes, at + 4, 0xffff);
            wr16(&mut a.bytes, at + 6, 0xffff);
            wr16(&mut a.bytes, at + 0xa, 0);
        }
    }
}

/// `25ace0` (`ax` a level, `ecx` a prop reference or none, stack 0 an actor, stack 1 a guest pointer to two
/// floats, none when 0): a damage direction of at least the level the actor holds raises it (`+0x3b0`, with the
/// reference in `+0x3b4`); from level 3 the actor's top behaviour is told (`1a8220`) and its unit
/// notified (`20ba60`, 0x27), and a direction within the cone ahead or behind of the actor's facing
/// (`+0x290`) is passed to `1f57f0`.
pub async fn actor_stimulus_surprise(cx: &mut AiCx<'_>, level: i16, reference: u32, actor: Handle, direction: u32) {
    let direction = (direction != 0).then_some(Direction::Guest(direction));
    f25ace0_in(cx, level, reference, actor, direction).await;
}

/// Where `25ace0` finds the damage direction: at a guest pointer an entry received, or in a vector
/// the caller holds (its two floats are the `x` and `y`).
#[derive(Clone, Copy, Debug)]
pub enum Direction {
    Guest(u32),
    Local([f32; 2]),
}

/// `25ace0` with the direction given as a [`Direction`], none when the caller passed no pointer.
pub async fn f25ace0_in(cx: &mut AiCx<'_>, level: i16, reference: u32, actor: Handle, direction: Option<Direction>) {
    if level <= cx.actor(actor).o3b0() {
        return;
    }
    {
        let a = cx.actor_mut(actor);
        a.set_o3b0(level);
        a.set_o3b4(reference);
    }
    if level < 3 {
        return;
    }
    crate::behaviour::table::behavior_stimulus_register(cx, actor, [0x43, 1, 3, 1, 0x38, 3]);
    let object = if reference == NONE { NONE } else { l2::prop_ref(cx.ai, reference).object() };
    let unit = cx.actor(actor).unit();
    if unit != NONE {
        x::ai::ai_dialogue_event(cx, 0x27u32, unit, object, NONE, NONE, None).await;
    }
    let Some(direction) = direction else {
        return;
    };
    let unit = cx.actor(actor).unit();
    if unit == NONE {
        return;
    }
    if x::unit::unit_animation_prevents_impulse(cx, unit).await {
        return;
    }
    let mut v = match direction {
        Direction::Guest(at) => [f32::from_bits(cx.mem_u32(at)), f32::from_bits(cx.mem_u32(at.wrapping_add(4)))],
        Direction::Local(v) => v,
    };
    let mut v3 = [v[0], v[1], 0.0];
    let len = x::math::f2b400(cx, &mut v3);
    v = [v3[0], v3[1]];
    // `[0x45dbd8]` is 0.0: a zero length leaves nothing to compare.
    if len == 0.0 {
        return;
    }
    let (f290, f294) = {
        let a = cx.actor(actor);
        (rdf(&a.bytes, 0x290), rdf(&a.bytes, 0x294))
    };
    let dot = f294 * v[1] + f290 * v[0];
    let code = if dot > f32::from_bits(0x3f35_04f3) {
        0x0e00_002a
    } else if f32::from_bits(0xbf35_04f3) > dot {
        v = [-v[0], -v[1]];
        0xd00_002b
    } else {
        return;
    };
    x::ai::actor_impulse_submit(cx, actor, code, v).await;
}

/// `25b620` (`eax` a prop reference, `ecx` an actor, stack 0 a flag): the actor tells its unit of the
/// reference's object (`1fb7e0`, kind `0xd` with the flag, else `0xf`) unless it has no clump or its
/// clump's byte `+0x30` is set.
pub async fn actor_stimulus_prop_sound(cx: &mut AiCx<'_>, reference: u32, actor: Handle, flag: bool) {
    let object = l2::prop_ref(cx.ai, reference).object();
    let clump = cx.actor(actor).clump();
    if clump == NONE {
        return;
    }
    if l2::clump(cx.ai, clump).o30() != 0 {
        return;
    }
    let kind = if flag { 0xd } else { 0xf };
    x::ai::actor_say(cx, kind, actor, None, object, NONE).await;
}

/// `25b910` (`eax` an actor, `ecx` a prop reference): when the reference is the actor's target
/// (`+0x368`): with the byte `+0x35e` set, the unit is told (`20ba60`, 0xae) and `+0x35c` cleared;
/// without it, `+0x35c` is set unless the state word `+0x35a` is 0 and the kind `+0x358` is not 1 or
/// 4 and the character's first movement element's float `+0xc` is above a draw of the seed.
pub async fn actor_stimulus_switched_danger_zone(cx: &mut AiCx<'_>, actor: Handle, reference: u32) {
    let object = l2::prop_ref(cx.ai, reference).object();
    let a = cx.actor(actor);
    if reference != a.o368() {
        return;
    }
    if a.o35e() != 0 {
        let unit = a.unit();
        cx.actor_mut(actor).set_o35c(0);
        if unit != NONE {
            x::ai::ai_dialogue_event(cx, 0xaeu32, unit, object, NONE, NONE, None).await;
        }
        return;
    }
    if a.o35a() != 0 || a.o358() == 1 || a.o358() == 4 {
        cx.actor_mut(actor).set_o35c(1);
        return;
    }
    let character = a.character();
    // `1e4a50`: the character's movement block; a missing one is the low page, which reads 0.
    let threshold = match cx.tags.l2.chain_block(character, 0x5c, 0x25b910) {
        Some(b) => rdf(b.element(0).expect("a counted block has its first element"), 0xc),
        None => 0.0,
    };
    let x = fp::x87();
    let r = fp::rand_real(&x, cx.rng);
    let t = fp::ld(&x, threshold);
    let on = fp::above(&x, t, r);
    cx.actor_mut(actor).set_o35c(u8::from(on));
}

/// `25bba0` (`eax` an actor, stack 0 a word): when the actor's state word `+0x684` is not positive it
/// takes state 1 for a second and a half (`+0x686` the ticks, `+0x688` the state, `+0x68c` the word)
/// and `+0x684` is cleared.
pub fn actor_stimulus_bumped(cx: &mut AiCx, actor: Handle, word: u32) {
    if cx.actor(actor).o684() > 0 {
        return;
    }
    let ticks = l2::ticks(cx, 1.5);
    let a = cx.actor_mut(actor);
    a.set_o686(ticks as i16);
    a.set_o688(1);
    a.set_o68c(word);
    a.set_o684(0);
}

/// `25bc20` (`eax` an actor, stack 0 a word): as `25bba0` for state 6 and four seconds.
pub fn actor_stimulus_environmental_noise(cx: &mut AiCx, actor: Handle, word: u32) {
    if cx.actor(actor).o684() > 0 {
        return;
    }
    let ticks = l2::ticks(cx, 4.0);
    let a = cx.actor_mut(actor);
    a.set_o686(ticks as i16);
    a.set_o688(6);
    a.set_o68c(word);
    a.set_o684(0);
}

/// The team rows of the table at `0x471088`: an actor's `+4` indexes it, and each entry is one of the
/// twelve eight-byte rows at `0x471010`. This is each entry's row index.
const TEAM_ROW: [u8; 12] = [2, 8, 5, 6, 3, 2, 9, 9, 1, 4, 7, 0];
/// The word at `+6` of each of the twelve rows at `0x471010`.
const ROW_W6: [i16; 12] = [-1, -1, -1, -1, -1, 0, -1, -1, -1, -1, -1, -1];

/// The word `+6` of the row the table at `0x471088` names for the kind `kind`. Retail indexes the table
/// without a bound (`movsx edx,ax; mov edx,[edx*4+471088h]`): a kind past the twelve entries reads the
/// guest memory that follows them, so it is read from there.
fn team_row_w6(cx: &mut AiCx<'_>, kind: i16) -> i16 {
    if let Some(&r) = usize::try_from(kind).ok().and_then(|i| TEAM_ROW.get(i)) {
        return ROW_W6[usize::from(r)];
    }
    let row = cx.mem_u32(0x471088u32.wrapping_add((i32::from(kind) as u32).wrapping_mul(4)));
    let mut w = [0u8; 2];
    cx.mem_read(row.wrapping_add(6), &mut w);
    i16::from_le_bytes(w)
}

/// `25bf10` (`eax` an actor, `edx` a prop reference or none, stack 0 another actor): when the pair is
/// not hostile (the prop's flag `+0x23`, or the allegiance of the two teams `1df560` for none), the
/// other actor is told (`1a8220`, 0x3e or 0x3f) when the first stands within eight units of it and
/// their kind words relate through the team rows; and when the two have the same kind word, the
/// other is told 0x18.
pub async fn actor_stimulus_prop_just_killed(cx: &mut AiCx<'_>, actor: Handle, reference: u32, other: Handle) {
    let apart = if reference != NONE {
        let prop = l2::prop_ref(cx.ai, reference).prop();
        l2::prop(cx.ai, prop).o23() != 0
    } else {
        let (ta, tb) = (cx.actor(actor).team(), cx.actor(other).team());
        x::game::game_team_is_enemy(cx, tb, ta).await
    };
    if apart {
        return;
    }
    let (a, b) = (cx.actor(actor), cx.actor(other));
    let dz = rdf(&b.bytes, 0x240) - rdf(&a.bytes, 0x240);
    let dx = rdf(&b.bytes, 0x238) - rdf(&a.bytes, 0x238);
    let dy = rdf(&b.bytes, 0x23c) - rdf(&a.bytes, 0x23c);
    let sum = dz * dz + dx * dx + dy * dy;
    let (ka, kb) = (a.o4(), b.o4());
    // `[0x45dc90]` is 64.0.
    if 64.0f32 > sum {
        let w6 = team_row_w6(cx, kb);
        if ka == w6 {
            crate::behaviour::table::behavior_stimulus_register(cx, other, [0x3e, 1, 3, 1, 0x2f, 3]);
        } else if ka == kb {
            crate::behaviour::table::behavior_stimulus_register(cx, other, [0x3f, 1, 3, 1, 0x2f, 3]);
        }
    }
    if ka == kb {
        crate::behaviour::table::behavior_stimulus_register(cx, other, [0x18, 1, 3, 1, NONE, 0]);
    }
}

/// `25c050` (`eax` a player handle or none, `ecx` an actor): the actor's target reference (`+0x26c`)
/// is reported: the unit is told 0x6a (`20ba60`) when the byte `+0x266` is set, else `1fb7e0` kind
/// 0x6b or 0x6c by `+0x268`; the unit's command 0x1d (`e6900`), if taken, sets the actor's `+0x2f2` to
/// fifteen seconds of ticks, and the player's slot, when it has one, notes the unit's parent, seat
/// and five seconds.
pub async fn actor_stimulus_vehicle_eviction(cx: &mut AiCx<'_>, player: u32, actor: Handle) {
    let (target, unit, flag, other) = {
        let a = cx.actor(actor);
        (a.o26c(), a.unit(), a.o266(), a.o268())
    };
    if target == NONE {
        return;
    }
    let (parent, seat) = {
        let o = cx.obj(unit);
        (rd32(&o.body, 0x14), rd16(&o.body, 0x1fc) as i16)
    };
    if flag != 0 {
        if unit != NONE {
            x::ai::ai_dialogue_event(cx, 0x6au32, unit, target, NONE, NONE, None).await;
        }
    } else {
        let kind = if other != 0 { 0x6b } else { 0x6c };
        x::ai::actor_say(cx, kind, actor, None, target, NONE).await;
    }
    let mut block = [0u32; 8];
    block[0] = 0x1d;
    if !x::unit::fe6900(cx, cx.actor(actor).unit(), &mut block).await {
        return;
    }
    let rate = cx.tick.rate_hz as i16;
    cx.actor_mut(actor).set_o2f2(rate.wrapping_mul(15) as u16);
    if player == NONE {
        return;
    }
    let Some(i) = crate::notices::ai_player_state_get(cx, player) else { return };
    let mut s = cx.ai.player_slot(i);
    s.set_near_object(parent);
    s.set_near_word(seat);
    s.set_near_timer(rate.wrapping_mul(5));
    cx.ai.set_player_slot(i, &s);
}

/// `25c170`: the prop, prop reference and track arrays are made (`0xc4`, `0x3c` and `0x124` bytes;
/// `limits.props`, `limits.prop_refs` and `limits.tracks` slots, retail 256, 1024 and 100).
pub fn props_initialize(cx: &mut AiCx) {
    use crate::store::name;
    let limits = cx.ai.limits;
    cx.ai.props = sim_world::Pool::new(limits.props, name::PROP);
    cx.ai.prop_refs = sim_world::Pool::new(limits.prop_refs, name::PROP);
    cx.ai.tracks = sim_world::Pool::new(limits.tracks, name::TRACK);
}

/// `25c3e0` (`eax` a guest pointer to a block of `0x6a` bytes): the empty observation: its handles
/// none, its flags clear but `+0x60`, its vector the zero vector. The block is read and written
/// through the host; the bytes retail does not write stay as they were.
pub fn prop_initialize_state(cx: &mut AiCx, at: u32) {
    let mut image = [0u8; 0x6a];
    cx.mem_read(at, &mut image);
    empty_observation(&mut image);
    cx.mem_write(at, &image);
}

pub(crate) fn empty_observation(block: &mut [u8]) {
    wr32(block, 0x40, NONE);
    for at in [0x66, 0x62, 0x5e, 0x64, 0x61, 0x5f] {
        wr8(block, at, 0);
    }
    wr32(block, 0, NONE);
    wr8(block, 0x60, 1);
    for at in [0x63, 0x69, 0x65] {
        wr8(block, at, 0);
    }
    wr32(block, 0x3c, NONE);
    wr8(block, 0x67, 0);
    l2::wr_vec(block, 0x48, fp::ZERO);
    wr16(block, 0x54, 0xffff);
    wr32(block, 0x44, NONE);
    wr8(block, 0x58, 0);
}

/// `25c440` (`eax` a guest pointer to a track block, the track's `+0x70`, `0xb4` bytes): the empty
/// track block, read and written through the host.
pub fn prop_initialize_view(cx: &mut AiCx, at: u32) {
    let mut image = [0u8; 0xb4];
    cx.mem_read(at, &mut image);
    empty_track_block(&mut image);
    cx.mem_write(at, &image);
}

fn empty_track_block(block: &mut [u8]) {
    wr16(block, 6, 4);
    wr16(block, 0x8c, 4);
    wr32(block, 0x10, NONE);
    wr32(block, 0x14, NONE);
    wr32(block, 0x50, NONE);
    wr16(block, 0x8a, 0);
    for at in [0x54, 0x58, 0x5c, 0x60] {
        wrf(block, at, 0.0);
    }
    wr8(block, 0xa2, 0);
    l2::wr_vec(block, 0x94, fp::ZERO);
    wr32(block, 0xb0, NONE);
    wr8(block, 0x64, 0);
    wr16(block, 0x66, 0);
    wr8(block, 0x68, 0);
    wr8(block, 0x69, 0);
    wr8(block, 0x4c, 0);
    wr16(block, 0x70, 0);
    wr8(block, 0x6c, 1);
    wr8(block, 0x6d, 1);
    wr8(block, 0x88, 0);
    wr16(block, 0x90, 0);
    wr16(block, 0x8a, 0);
}

/// A prop reference in the AI store, with the track and the prop opened from it.
struct StoredSearch<'a> {
    ai: &'a mut Ai,
    reference: u32,
    track: u32,
    prop: u32,
}

impl SearchRecords for StoredSearch<'_> {
    type Error = std::convert::Infallible;

    fn track(&mut self) -> Result<u32, Self::Error> {
        Ok(l2::prop_ref(self.ai, self.reference).track())
    }

    fn open_track(&mut self, track: u32) -> Result<bool, Self::Error> {
        self.track = track;
        Ok(true)
    }

    fn open_track_block(&mut self) -> bool {
        true
    }

    fn store_track_byte(&mut self, field: TrackByte, value: u8) -> Result<(), Self::Error> {
        wr8(l2::track_block_mut(l2::track_mut(self.ai, self.track)), field as usize, value);
        Ok(())
    }

    fn clear_track_word(&mut self, field: TrackWord) -> Result<(), Self::Error> {
        wr16(l2::track_block_mut(l2::track_mut(self.ai, self.track)), field as usize, 0);
        Ok(())
    }

    fn prop(&mut self) -> Result<u32, Self::Error> {
        Ok(l2::prop_ref(self.ai, self.reference).prop())
    }

    fn open_prop(&mut self, prop: u32) -> Result<(), Self::Error> {
        self.prop = prop;
        Ok(())
    }

    fn clear_prop_byte(&mut self, field: PropByte) -> Result<(), Self::Error> {
        wr8(&mut l2::prop_mut(self.ai, self.prop).bytes, field as usize, 0);
        Ok(())
    }
}

/// `25c4e0` (`eax` a prop reference): the reference's track (if any) has its block's flags and timers
/// cleared (`+0x68`, `+0x69`, `+0x4c`, `+0x70`, `+0x88`, `+0x8a`, `+0x90`, with `+0x6c` and `+0x6d` set),
/// and its prop's bytes `+0x32` to `+0x34` are cleared.
pub fn prop_reset_search(cx: &mut AiCx, reference: u32) {
    let mut records = StoredSearch { ai: &mut *cx.ai, reference, track: NONE, prop: NONE };
    let Ok(()) = prop_search_reset::reset_prop_search(&mut records);
}

/// `25c780` (`eax` an actor, `ebx` a prop reference): the reference's track is deleted and let go of; the
/// actor's eight slots forget the reference; the reference's kind row decides how the reference
/// carries on: kind rows with `+8` of 2 clear its word `+0x24`, otherwise 3 and above, and 2, become 1.
pub fn prop_remove_tracking(cx: &mut AiCx, actor: Handle, reference: u32) {
    let track = l2::prop_ref(cx.ai, reference).track();
    // `16ba40` (`datum_delete`) of the track.
    let th = l2::handle(&cx.ai.tracks, track, "track");
    let _ = cx.ai.tracks.free(th);
    l2::prop_ref_mut(cx.ai, reference).set_track(NONE);
    let mut slots = cx.actor(actor).slots_5c();
    for s in slots.iter_mut() {
        if *s == reference {
            *s = NONE;
            break;
        }
    }
    cx.actor_mut(actor).set_slots_5c(slots);
    let r = l2::prop_ref_mut(cx.ai, reference);
    if l2::kind_row(r.o18(), 0x25c780).1 == 2 {
        r.set_o24(0);
        return;
    }
    let o24 = r.o24();
    if o24 >= 3 || o24 == 2 {
        r.set_o24(1);
    }
}

/// `25c820` (`eax` a prop reference, stack 0 an actor): a reference that has a track lets it go
/// (`25c780`); its word `+0x24` and float `+0x10` are cleared.
pub fn prop_unacknowledge(cx: &mut AiCx, reference: u32, actor: Handle) {
    if l2::prop_ref(cx.ai, reference).track() != NONE {
        prop_remove_tracking(cx, actor, reference);
    }
    let r = l2::prop_ref_mut(cx.ai, reference);
    r.set_o24(0);
    r.set_o10(0.0);
}

/// `25c860` (`eax` a prop reference): a reference with a track that has not yet reached 3 becomes 3:
/// the track's block takes the observation's position (`+4` of its block) as the last seen point, a
/// timer of thirty seconds, the tick it was seen, and the direction from that point to the
/// reference's object (the zero vector when the block has no object), normalised.
pub async fn prop_orphan(cx: &mut AiCx<'_>, reference: u32) {
    let obs = f25d690(cx, reference);
    let (track, object, o27, o24) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.track(), r.object(), rd8(&r.bytes, 0x27) as i8, r.o24())
    };
    l2::prop_ref_mut(cx.ai, reference).set_o24(3);
    if track == NONE || o24 >= 3 {
        return;
    }
    let seen = {
        let b = obs.bytes(cx.ai);
        [rd32(b, 4), rd32(b, 8), rd32(b, 12)]
    };
    let ticks = l2::ticks(cx, 30.0);
    let now = cx.tick.tick;
    {
        let t = l2::track_mut(cx.ai, track);
        let b = l2::track_block_mut(t);
        wr16(b, 0x90, 0);
        wr8(b, 0xa2, 1);
        for (i, w) in seen.iter().enumerate() {
            wr32(b, 0xa4 + 4 * i, *w);
        }
        let w6 = rd16(b, 6);
        wr16(b, 0x8c, w6);
        wr16(b, 0x8a, i16::from(o27) as u16);
    }
    prop_reset_search(cx, reference);
    let object_handle = {
        let t = l2::track_mut(cx.ai, track);
        let b = l2::track_block_mut(t);
        wr16(b, 0x8e, ticks as u16);
        wr32(b, 0xb0, now);
        let h = rd32(b, 0x10);
        wr8(b, 0x64, 0);
        wr16(b, 0x66, 0);
        h
    };
    if (object_handle as i32) < 0 {
        let t = l2::track_mut(cx.ai, track);
        l2::wr_vec(l2::track_block_mut(t), 0x94, fp::ZERO);
        return;
    }
    let p = x::obj::object_get_origin(cx, object).await;
    let mut v = [p[0] - f32::from_bits(seen[0]), p[1] - f32::from_bits(seen[1]), p[2] - f32::from_bits(seen[2])];
    l2::wr_vec(l2::track_block_mut(l2::track_mut(cx.ai, track)), 0x94, v);
    x::math::f30bf0(cx, &mut v);
    l2::wr_vec(l2::track_block_mut(l2::track_mut(cx.ai, track)), 0x94, v);
}

/// `25cca0` (`ecx` a prop reference): 3 when its word `+0x1c` is 3, else 0.
pub fn prop_get_ineffability(cx: &AiCx, reference: u32) -> u32 {
    if l2::prop_ref(cx.ai, reference).o1c() == 3 { 3 } else { 0 }
}

/// `25d510` (`eax` an actor): every reference of the actor at 3 or above that has a track sets the
/// byte `+0x69` of the track's block.
pub fn actor_disregard_orphans(cx: &mut AiCx, actor: Handle) {
    let mut r = cx.actor(actor).prop_refs();
    while r != NONE {
        let (o24, next, track) = {
            let rr = l2::prop_ref(cx.ai, r);
            (rr.o24(), rr.next(), rr.track())
        };
        r = next;
        if o24 < 3 || track == NONE {
            continue;
        }
        wr8(l2::track_block_mut(l2::track_mut(cx.ai, track)), 0x69, 1);
    }
}

/// `25d580` (stack 0 an actor): every reference of the actor at 3 or above is let go (`25c820`'s
/// body).
pub fn actor_unacknowledge_orphans(cx: &mut AiCx, actor: Handle) {
    let mut r = cx.actor(actor).prop_refs();
    while r != NONE {
        let (o24, next) = {
            let rr = l2::prop_ref(cx.ai, r);
            (rr.o24(), rr.next())
        };
        let cur = r;
        r = next;
        if o24 < 3 {
            continue;
        }
        prop_unacknowledge(cx, cur, actor);
    }
}

/// `25d610` (`ecx` a prop reference's record, here its slot): whether the reference's prop counts: any prop that is not at
/// state 1; at state 1 the kind row's word `+6` must be set, and the row's word `+8` of 2 or more,
/// or the prop's byte `+0x25`, decides.
pub fn prop_should_refresh_status(cx: &AiCx, reference: u32) -> bool {
    let (kind, prop) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.o18(), r.prop())
    };
    let row = l2::kind_row(kind, 0x25d610);
    let p = l2::prop(cx.ai, prop);
    if p.o4() != 1 {
        return true;
    }
    if row.0 == 0 {
        return false;
    }
    if row.1 >= 2 {
        return true;
    }
    p.o25() != 0
}

/// `25d670` (`ecx` a prop reference): the reference's observation block (`25d690`).
pub fn prop_state_get(cx: &AiCx, reference: u32) -> Obs {
    f25d690(cx, reference)
}

/// `25d690` (`ecx` a prop reference's record): where its observation block is: in the prop (`+0x58`)
/// when the kind row's word `+6` is 1 or the reference has no track, else in the track (`+4`).
pub fn f25d690(cx: &AiCx, reference: u32) -> Obs {
    let (kind, prop, track) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.o18(), r.prop(), r.track())
    };
    if l2::kind_row(kind, 0x25d690).0 == 1 || track == NONE {
        return Obs::Prop(prop);
    }
    Obs::Track(track)
}

/// The `0x6c` bytes `25d020` copies of an observation block (the block and the two bytes after it).
fn obs_block(ai: &crate::store::Ai, obs: Obs) -> Vec<u8> {
    match obs {
        Obs::Prop(p) => l2::prop(ai, p).bytes[0x58..0x58 + 0x6c].to_vec(),
        Obs::Track(t) => l2::track(ai, t).bytes[4..4 + 0x6c].to_vec(),
    }
}

fn set_obs_block(ai: &mut crate::store::Ai, obs: Obs, block: &[u8]) {
    match obs {
        Obs::Prop(p) => l2::prop_mut(ai, p).bytes[0x58..0x58 + 0x6c].copy_from_slice(block),
        Obs::Track(t) => l2::track_mut(ai, t).bytes[4..4 + 0x6c].copy_from_slice(block),
    }
}

/// `25d700` (`ecx` a prop reference): the slot of the reference's track, whose block at `+0x70` is
/// the result; none for a reference with no track.
pub fn prop_view_get(cx: &AiCx, reference: u32) -> Option<u32> {
    let track = l2::prop_ref(cx.ai, reference).track();
    (track != NONE).then_some(track)
}

/// `25d740` (`ecx` a prop reference's record): as `25d700`, for the record.
pub fn f25d740(cx: &AiCx, reference: u32) -> Option<u32> {
    prop_view_get(cx, reference)
}

/// `25d770` (`eax` an actor, stack 0 an object): the actor's prop reference to the object: one at
/// state 1 or above whose object it is, or whose prop's flag `+0x22` is set and whose prop's actor is
/// the actor of the object (`1e3480`); none (all ones) when there is none.
pub async fn prop_ref_get_acknowledged_by_object_index(cx: &mut AiCx<'_>, actor: Handle, object: u32) -> u32 {
    let mut r = cx.actor(actor).prop_refs();
    // An empty list needs no owner lookup. The object can be NONE in this case.
    if r == NONE {
        return NONE;
    }
    let owner = crate::actor_helpers::actor_index_from_object(cx, object);
    while r != NONE {
        let (prop, o24, next, robject) = {
            let rr = l2::prop_ref(cx.ai, r);
            (rr.prop(), rr.o24(), rr.next(), rr.object())
        };
        let cur = r;
        r = next;
        if o24 < 1 {
            continue;
        }
        if robject == object {
            return cur;
        }
        let p = l2::prop(cx.ai, prop);
        if p.o22() == 0 {
            continue;
        }
        let pa = p.actor();
        if pa != NONE && pa == owner {
            return cur;
        }
    }
    NONE
}

/// `25d970` (`eax` a prop reference's record, here its slot): a reference at 3 or above with a track whose block's byte
/// `+0x88` is clear.
pub fn uninspected_orphan(cx: &AiCx, reference: u32) -> bool {
    let r = l2::prop_ref(cx.ai, reference);
    if r.o24() < 3 || r.track() == NONE {
        return false;
    }
    rd8(l2::track_block(l2::track(cx.ai, r.track())), 0x88) == 0
}

/// `25d9b0` (`ecx` a prop reference): whether the reference's track block has an object (`+0x50`).
pub fn pref_unreachable(cx: &AiCx, reference: u32) -> bool {
    let track = l2::prop_ref(cx.ai, reference).track();
    if track == NONE {
        return false;
    }
    rd32(l2::track_block(l2::track(cx.ai, track)), 0x50) != NONE
}

/// `25da00` (`eax` a prop reference's record, here its slot): the byte `+0x88` of the track's block of a reference at 3 or
/// above that has one, else 0.
pub fn pref_inspected_orphan(cx: &AiCx, reference: u32) -> u8 {
    let r = l2::prop_ref(cx.ai, reference);
    if r.o24() < 3 || r.track() == NONE {
        return 0;
    }
    rd8(l2::track_block(l2::track(cx.ai, r.track())), 0x88)
}

/// `25da40` (`eax` a prop reference): with no track, the prop's flag `+0x25` set and `+0x23` clear;
/// with one, true unless the prop's actor is at kind 0xf, or has `+0x267` set and `+0x268` clear.
pub fn allow_orphanhood(cx: &AiCx, reference: u32) -> bool {
    let (prop, track) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.prop(), r.track())
    };
    let p = l2::prop(cx.ai, prop);
    if track == NONE {
        return p.o25() != 0 && p.o23() == 0;
    }
    let owner = p.actor();
    if owner == NONE {
        return true;
    }
    let a = cx.actor(Handle::from_raw(owner));
    if a.o4() == 0xf {
        return false;
    }
    a.o267() == 0 || a.o268() != 0
}

/// `25dac0` (stack 0 an actor): every reference of the actor that has a track lets it go; the number
/// of those is the result.
pub fn actor_flush_prop_tracks(cx: &mut AiCx, actor: Handle) -> u16 {
    let mut count = 0u16;
    let mut r = cx.actor(actor).prop_refs();
    while r != NONE {
        let (track, next) = {
            let rr = l2::prop_ref(cx.ai, r);
            (rr.track(), rr.next())
        };
        let cur = r;
        r = next;
        if track == NONE {
            continue;
        }
        prop_remove_tracking(cx, actor, cur);
        count = count.wrapping_add(1);
        let rr = l2::prop_ref_mut(cx.ai, cur);
        rr.set_o24(0);
        rr.set_o10(0.0);
    }
    count
}

/// `25dd20` (stack 0 a key): the hash of the firing-position owners' cache: the key's low byte times 4.
pub fn firing_position_ref_hash_function(key: u32) -> u32 {
    (key & 0xff) << 2
}

/// `25dd30` (stack 0 and 1 two keys): whether they are the same.
pub fn firing_position_ref_hash_compare(a: u32, b: u32) -> bool {
    a == b
}

/// `25c570` (`eax` an actor, stack 0 a prop reference, stack 1 a level): the actor's eight slots of
/// references make room for the reference and give it a new track. A slot that is free or holds a
/// dead reference is taken at once; else the live reference of the lowest level below the given one
/// (ties by the first word of its observation, lower first) is let go. A new track is made (when
/// none is free, the stale ones are released, `25db60`); the reference holds it and the slot
/// holds the reference. The result is the track, none when there is no room or no slot.
pub fn prop_new_tracking_datum(cx: &mut AiCx, actor: Handle, reference: u32, level: i16) -> u32 {
    let mut chosen: Option<usize> = None;
    let mut best: Option<(usize, i16, i32)> = None;
    for i in 0..8 {
        let slot = cx.actor(actor).slots_5c()[i];
        if slot == NONE {
            chosen = Some(i);
            break;
        }
        let live = match cx.ai.prop_refs.handle_at(slot as u16) {
            Some(h) => (h.raw() >> 16) as u16 == (slot >> 16) as u16,
            None => false,
        };
        if !live {
            let mut s = cx.actor(actor).slots_5c();
            s[i] = NONE;
            cx.actor_mut(actor).set_slots_5c(s);
            chosen = Some(i);
            break;
        }
        let di = l2::prop_ref(cx.ai, slot).o1a();
        if di >= level {
            continue;
        }
        let take = match best {
            None => true,
            Some((_, b, _)) if di < b => true,
            Some((_, b, _)) if di > b => false,
            Some((_, _, key)) => (rd32(f25d690(cx, slot).bytes(cx.ai), 0) as i32) < key,
        };
        if take {
            let key = rd32(f25d690(cx, slot).bytes(cx.ai), 0) as i32;
            best = Some((i, di, key));
        }
    }
    let Some(index) = chosen.or(best.map(|b| b.0)) else { return NONE };
    let old = cx.actor(actor).slots_5c()[index];
    if old != NONE {
        let (track, owner) = {
            let r = l2::prop_ref(cx.ai, old);
            (r.track(), r.actor())
        };
        if track != NONE {
            prop_remove_tracking(cx, Handle::from_raw(owner), old);
        }
        let r = l2::prop_ref_mut(cx.ai, old);
        r.set_o24(0);
        r.set_o10(0.0);
    }
    let mut made = cx.ai.tracks.alloc(crate::records::Track::default()).map_or(NONE, |h| h.raw());
    if made == NONE && tracking_data_cleanup(cx) {
        made = cx.ai.tracks.alloc(crate::records::Track::default()).map_or(NONE, |h| h.raw());
    }
    let mut slots = cx.actor(actor).slots_5c();
    if made == NONE {
        slots[index] = NONE;
        cx.actor_mut(actor).set_slots_5c(slots);
        return NONE;
    }
    l2::prop_ref_mut(cx.ai, reference).set_track(made);
    slots[index] = reference;
    cx.actor_mut(actor).set_slots_5c(slots);
    init_new_track(l2::track_mut(cx.ai, made));
    made
}

/// A track `25c570` and `263210` have just made, as retail fills it: no object (`+0x40`, `+0x44`, `+0x48`), the
/// observation's first word none (`+4`), the flags and counters cleared with `+0x64` set, the zero vector at
/// `+0x4c`, the word `+0x58` none, and the block at `+0x70` empty (`25c440`).
pub fn init_new_track(t: &mut crate::records::Track) {
    let b = &mut t.bytes;
    wr32(b, 0x44, NONE);
    wr8(b, 0x6a, 0);
    wr8(b, 0x66, 0);
    wr8(b, 0x62, 0);
    wr8(b, 0x68, 0);
    wr8(b, 0x65, 0);
    wr8(b, 0x63, 0);
    wr32(b, 4, NONE);
    wr8(b, 0x64, 1);
    wr8(b, 0x67, 0);
    wr8(b, 0x6d, 0);
    wr8(b, 0x69, 0);
    wr32(b, 0x40, NONE);
    wr8(b, 0x6b, 0);
    l2::wr_vec(b, 0x4c, fp::ZERO);
    wr16(b, 0x58, 0xffff);
    wr32(b, 0x48, NONE);
    wr8(b, 0x5c, 0);
    empty_track_block(&mut b[0x70..0x70 + 0xb4]);
}

/// `25db60` (no arguments): the AI makes room in the tracks. Unless it ran within the last tick
/// `[globals+0x370]` says, three passes over the actors let go of the references with tracks of
/// the inactive ones: first those on another bsp that have been inactive over fifteen seconds, then
/// those on another bsp or over fifteen seconds, then every inactive one; a pass is skipped when
/// five or more were let go already. Whether any was.
pub fn tracking_data_cleanup(cx: &mut AiCx) -> bool {
    let limit = rd32(&cx.ai.globals.bytes, 0x370) as i32;
    let now = cx.tick.tick;
    if limit >= now as i32 {
        return false;
    }
    let bsp = cx.ai.word_4686c4;
    let mut count = 0u16;
    for pass in 0..3 {
        let mut it = ActorIter::new(false);
        while let Some(h) = actor_iterator_next(cx, &mut it) {
            let (active, o3e, since) = {
                let a = cx.actor(h);
                (a.active(), a.o3e(), a.inactive_since())
            };
            if active != 0 {
                continue;
            }
            let release = match pass {
                0 => o3e != bsp && stale(cx, now, since),
                1 => o3e != bsp || stale(cx, now, since),
                _ => true,
            };
            if release {
                count = count.wrapping_add(actor_flush_prop_tracks(cx, Handle::from_raw(it.handle())));
            }
        }
        if pass < 2 && (count as i16) >= 5 {
            break;
        }
    }
    (count as i16) > 0
}

/// Whether `since` is more than fifteen seconds before `now`, as `25db60` tests it.
fn stale(cx: &AiCx, now: u32, since: u32) -> bool {
    (now.wrapping_sub(since) as i32) > l2::ticks(cx, 15.0)
}

/// `249ed0` (`eax` and `ecx` two clusters, `edi` the structure bsp): the coarse sound byte of the
/// pair (the bsp's table at `+0xe8`, one byte a pair), 0 for the same cluster. A bsp without the
/// table is where retail reads page 0: a named crash.
pub fn structure_bsp_get_cluster_encoded_sound_distance(cx: &AiCx, a: i16, b: i16) -> u8 {
    sound_coarse(cx.tags, a, b)
}

/// [`structure_bsp_get_cluster_encoded_sound_distance`] over the tags alone.
pub fn sound_coarse(tags: &crate::tags::AiTags, a: i16, b: i16) -> u8 {
    if a == b {
        return 0;
    }
    let s = tags.l2.bsp_sound(0x249ed0);
    let i = crate::tags_l2::pair_index(i32::from(a), i32::from(b), s.clusters);
    match s.coarse.as_ref().and_then(|t| usize::try_from(i).ok().and_then(|i| t.get(i))) {
        Some(&v) => v,
        None => {
            // A null table (page 0) or a pair past it: the byte at `[bsp+0xe8] + i`, as retail reads it.
            crate::gap!((), "249ed0: a coarse sound pair outside the bsp's table, read from guest memory", 0x249ed0u32);
            let mut b = [0u8];
            crate::guest::guest_bytes(s.coarse_at.wrapping_add(i as u32), &mut b);
            b[0]
        }
    }
}

/// `249c20` (`eax` and `ecx` two clusters, `edx` the structure bsp): whether the pair is deafened:
/// the bit of the pair in the bsp's audibility element (`+0x224`); with none, the top bit of the
/// coarse byte (`249ed0`). A cluster with itself is not.
pub fn structure_get_cluster_ai_deafening(cx: &AiCx, a: i32, b: i32) -> bool {
    sound_deafened(cx.tags, a, b)
}

/// [`structure_get_cluster_ai_deafening`] over the tags alone.
pub fn sound_deafened(tags: &crate::tags::AiTags, a: i32, b: i32) -> bool {
    if a == b {
        return false;
    }
    let s = tags.l2.bsp_sound(0x249c20);
    let Some(fine) = &s.fine else {
        return sound_coarse(tags, a as i16, b as i16) >> 7 != 0;
    };
    let i = crate::tags_l2::pair_index(a, b, s.clusters);
    let word = match fine.bits.get((i >> 5) as usize) {
        Some(&w) if i >= 0 => w,
        _ => {
            // `249c71`: `sar eax, 5; mov ecx, [ebx+eax*4]` reads whatever word the pair names.
            crate::gap!((), "249c20: an audibility pair outside the bsp's bits, read from guest memory", 0x249c74u32);
            let mut b = [0u8; 4];
            crate::guest::guest_bytes(fine.bits_at.wrapping_add(((i >> 5) as u32).wrapping_mul(4)), &mut b);
            u32::from_le_bytes(b)
        }
    };
    word & (1u32 << (i & 31)) != 0
}

/// `249d60` (`eax` and `ecx` two clusters, `edx` the structure bsp; `xmm0`): the sound distance of
/// the pair. The audibility element's byte of the pair maps between its range (`+4`, `+8`): 0 is 0,
/// 0xff is 256; else `(byte - 1) / 253` of the way (`0x3b81848e`). With no element, the coarse byte's
/// low seven bits times `0x40010204`. A cluster with itself is 0.
pub fn structure_get_cluster_distance(cx: &AiCx, a: i32, b: i32) -> f32 {
    sound_distance(cx.tags, a, b)
}

/// [`structure_get_cluster_distance`] over the tags alone.
pub fn sound_distance(tags: &crate::tags::AiTags, a: i32, b: i32) -> f32 {
    if a == b {
        return 0.0;
    }
    let s = tags.l2.bsp_sound(0x249d60);
    let Some(fine) = &s.fine else {
        let v = i32::from(sound_coarse(tags, a as i16, b as i16) & 0x7f);
        return v as f32 * f32::from_bits(0x4001_0204);
    };
    let i = crate::tags_l2::pair_index(a, b, s.clusters);
    let byte = match usize::try_from(i).ok().and_then(|i| fine.distance.get(i)) {
        Some(&v) => v,
        None => {
            // The byte at `[element+0x28] + i`, as retail reads it.
            crate::gap!((), "249d60: an audibility pair outside the bsp's distances, read from guest memory", 0x249d60u32);
            let mut b = [0u8];
            crate::guest::guest_bytes(fine.dist_at.wrapping_add(i as u32), &mut b);
            b[0]
        }
    };
    match byte {
        0 => 0.0,
        0xff => f32::from_bits(0x4380_0000),
        _ => {
            let v = (i32::from(byte) - 1) as f32 * f32::from_bits(0x3b81_848e);
            let span = fine.far - fine.near;
            v * span + fine.near
        }
    }
}

/// An observer's view (`0x38` bytes, 14 words), the block `2640c0` builds and `2641c0` fills from the
/// actor's own (`+0x22c` of the actor): the eye position (`+0`), the object's position (`+0xc`), the
/// direction it faces (`+0x18`), the location of the root object (`+0x24` leaf, `+0x28` cluster and
/// bsp) and its vector (`+0x2c`).
pub type Eye = [u32; 14];

/// `2640c0` (`edi` the view, written; stack 0 an object): the view of an object. The eye is the unit's
/// marker (`b8d30`, words 24 to 26), a swarm's (`118e10`), else the object's own position; the object
/// position is `b9dd0`; the location and the vector are the root of the object's parent chain's.
pub async fn actor_perception_find_target_data(cx: &mut AiCx<'_>, object: u32, out: &mut Eye) {
    let mut root = NONE;
    let mut at = object;
    if object != NONE {
        loop {
            root = at;
            at = cx.obj(root).field(guest_layout::Off::<u32>::new(0x14));
            if at == NONE {
                break;
            }
        }
    }
    let position = x::obj::object_get_origin(cx, object).await;
    for i in 0..3 {
        out[3 + i] = position[i].to_bits();
    }
    {
        let r = cx.obj(root);
        for i in 0..3 {
            out[11 + i] = r.field(guest_layout::Off::<u32>::new(0x88 + 4 * i as u32));
        }
        out[9] = r.field(guest_layout::Off::<u32>::new(0x28));
        out[10] = r.field(guest_layout::Off::<u32>::new(0x2c));
    }
    let kind = cx.obj(object).field(crate::foreign::OBJECT_AA);
    if 1u32.wrapping_shl(u32::from(kind)) & 3 != 0 {
        let (block, _) = x::obj::internal_object_get_markers_by_string_id(cx, object, 0x400_0095).await;
        out[..3].copy_from_slice(&block[24..27]);
    } else if kind == 0xc {
        let p = x::unit::creature_get_head_position(cx, object).await;
        for i in 0..3 {
            out[i] = p[i].to_bits();
        }
    } else {
        let p = [out[3], out[4], out[5]];
        out[..3].copy_from_slice(&p);
    }
}

/// `2641c0` (`eax` an actor, `ecx` the view, written; stack 0 a point of three floats): the actor's
/// view of the point. An actor with its byte `+7` set and an other object (`+0x1c`) asks the swarm
/// object nearest the point (`28fa60`); else the actor's own block (`+0x22c`, 14 words) is copied and
/// the answer is true.
pub async fn actor_perception_find_sense_position(cx: &mut AiCx<'_>, actor: Handle, point: [f32; 3], out: &mut Eye) -> bool {
    let (flag, other) = {
        let a = cx.actor(actor);
        (a.o7(), a.other())
    };
    if flag != 0 && other != NONE {
        return x::ai::swarm_perception_find_sense_position(cx, other, point, out).await;
    }
    let a = cx.actor(actor);
    for (i, w) in out.iter_mut().enumerate() {
        *w = rd32(&a.bytes, 0x22c + 4 * i);
    }
    true
}

/// `263ed0` (`eax` an actor, `ecx` a point, `edx` the view of the observed, stack 0 a location, stack 1
/// and 2 words; `ax`): whether the actor takes notice of the point: 0 not, 2 within reach, 3 within
/// reach and the first word 3 or more. The actor's character gives a range (`1e51a0`, `+0x18`) that
/// the point being behind, the actor's update level (3: 0.7, 1: 0.4), the first word (4, 1, 3), a
/// location with the collision's flag (`11bf30`, quarter) and the second word not 0 or 1 shorten; the
/// squared range must exceed the squared distance, the pair of clusters must not be deafened
/// (`249c20`), and the range must exceed both the distance and the cluster sound distance's
/// (`249d60`) times 4/3.
pub async fn actor_audibility_at_point(
    cx: &mut AiCx<'_>,
    actor: Handle,
    point: [f32; 3],
    eye: &Eye,
    target: x::coll::Location,
    kind: i16,
    mode: i16,
) -> u16 {
    let Some(range) = x::ai::actor_perception_properties_get(cx, actor).await else { return 0 };
    if kind == 0 {
        return 0;
    }
    let eye_cluster = (eye[10] & 0xffff) as u16;
    if eye_cluster == 0xffff {
        return 0;
    }
    let target_cluster = target.cluster as u16;
    if target_cluster == 0xffff {
        return 0;
    }
    let e = |i: usize| f32::from_bits(eye[i]);
    let dx = point[0] - e(0);
    let dz = point[2] - e(2);
    let dy = point[1] - e(1);
    let mut r = range;
    let d2 = (dz * dz + dx * dx) + dy * dy;
    let dot = (e(8) * dz + e(7) * dy) + e(6) * dx;
    if 0.0f32 > dot {
        r *= f32::from_bits(0x3f4c_cccd);
    }
    let level = cx.actor(actor).update_level();
    let seven = f32::from_bits(0x3f33_3333);
    if level == 3 {
        r *= seven;
    } else if level == 1 {
        r *= f32::from_bits(0x3ecc_cccd);
    }
    match kind {
        4 => r *= f32::from_bits(0x3e4c_cccd),
        1 => r *= f32::from_bits(0x3ee6_6666),
        3 => r *= seven,
        _ => {}
    }
    let eye_location = x::coll::Location { leaf: eye[9], cluster: eye[10] as u16 as i16, bsp: (eye[10] >> 16) as u16 as i16 };
    if x::coll::scenario_location_deafening(cx, eye_location).await || x::coll::scenario_location_deafening(cx, target).await {
        r *= f32::from_bits(0x3e80_0000);
    }
    if mode != 0 && mode != 1 {
        r *= seven;
    }
    if !(r * r > d2) {
        return 0;
    }
    let (qc, rc) = (i32::from(eye_cluster as i16), i32::from(target_cluster as i16));
    if structure_get_cluster_ai_deafening(cx, rc, qc) {
        return 0;
    }
    let sound = structure_get_cluster_distance(cx, rc, qc);
    let x = fp::x87();
    let sqrt = f32::from_bits(x.store32(x.sqrt(fp::ld(&x, d2))));
    let scaled = sound * f32::from_bits(0x3faa_aaab);
    let reach = if scaled > sqrt { scaled } else { sqrt };
    if r > reach { 2 + u16::from(kind >= 3) } else { 0 }
}

/// `26b230` (`ecx` a clump, `edi` an object): the clump's prop of the object (the first of its chain,
/// `+0x14` of the clump and of each prop, whose object is it); none (all ones) when it has none.
pub fn clump_get_clump_prop(cx: &AiCx, clump: u32, object: u32) -> u32 {
    let mut at = l2::clump(cx.ai, clump).first_prop();
    while at != NONE {
        let p = l2::prop(cx.ai, at);
        if p.object() == object {
            return at;
        }
        at = p.next();
    }
    NONE
}

/// `25ccd0` (`edx` a view or none, stack 0 an observation block of `0x6a` bytes, stack 1 an object, stack
/// 2 a word): the observation of the object. Not done twice in a tick: a block already stamped with the
/// tick is left and the result is false. The block takes the stamp, the object's position and the
/// view's (position, location, vector), the unit's marker (`b8d30`), the flags of its place (`11c120`,
/// its parent vehicle, its root and firing positions), the actor's state (`1e1de0`, `1a6fe0` for
/// behaviour 14) and the update level below 4.
pub async fn prop_state_refresh(cx: &mut AiCx<'_>, eye: Option<&Eye>, b: &mut [u8], object: u32, mode: i16) -> bool {
    let now = cx.tick.tick;
    if rd32(b, 0) == now {
        return false;
    }
    let kind = l2::body_u8(cx, object, 0xaa);
    let unit = 1u32.wrapping_shl(u32::from(kind)) & 3 != 0;
    let actor = if unit { l2::body_u32(cx, object, 0x12c) } else { NONE };
    let built;
    let eye: &Eye = match eye {
        Some(e) => e,
        None => {
            let mut e = [0u32; 14];
            actor_perception_find_target_data(cx, object, &mut e).await;
            built = e;
            &built
        }
    };
    for i in 0..3 {
        wr32(b, 0x30 + 4 * i, eye[i]);
        wr32(b, 4 + 4 * i, eye[3 + i]);
        wr32(b, 0x1c + 4 * i, eye[11 + i]);
    }
    wr32(b, 0x28, eye[9]);
    wr32(b, 0x2c, eye[10]);
    if unit {
        let (marker, _) = x::obj::internal_object_get_markers_by_string_id(cx, object, 0x40_00bd).await;
        for i in 0..3 {
            wr32(b, 0x10 + 4 * i, marker[24 + i]);
        }
        let flags = l2::body_u32(cx, object, 0x134);
        wr8(b, 0x67, (flags >> 8 & 1) as u8);
    } else {
        for i in 0..3 {
            let w = rd32(b, 4 + 4 * i);
            wr32(b, 0x10 + 4 * i, w);
        }
    }
    let place = x::coll::Location { leaf: rd32(b, 0x28), cluster: rd16(b, 0x2c) as i16, bsp: rd16(b, 0x2e) as i16 };
    let hit = x::coll::scenario_location_underwater(cx, place, [rdf(b, 0x10), rdf(b, 0x14), rdf(b, 0x18)], 0).await;
    wr8(b, 0x69, u8::from(hit));
    wr32(b, 0x3c, NONE);
    wr8(b, 0x65, 0);
    wr8(b, 0x66, 0);
    wr32(b, 0x40, NONE);
    wr8(b, 0x63, u8::from(mode == 1));
    let parent = l2::body_u32(cx, object, 0x14);
    if parent != NONE {
        let parent_kind = l2::body_u8(cx, parent, 0xaa);
        if unit && parent_kind == 1 {
            let container = crate::top_tail::ai_get_root_vehicle(cx, parent);
            wr32(b, 0x3c, container);
            let seated = l2::body_u32(cx, parent, 0x24c) == object || kind == 0xf;
            wr8(b, 0x65, u8::from(seated));
            let driver = l2::body_u32(cx, parent, 0x248) == object && x::veh::vehicle_causes_collision_damage(cx, container).await;
            wr8(b, 0x66, u8::from(driver));
        } else if 1u32.wrapping_shl(u32::from(parent_kind)) & 3 != 0 {
            wr32(b, 0x40, parent);
        }
    }
    if x::ai::object_pathfinding_immediate(cx, object).await {
        x::ai::prop_find_pathfinding_location_internal(cx, b, object).await;
    } else {
        wr8(b, 0x58, 0);
    }
    let root = x::obj::object_get_ultimate_parent(cx, Handle::from_raw(object)).await;
    let flag = match l2::body_u8(cx, root, 0xaa) as i8 {
        0 => l2::body_u8(cx, root, 0x3dc) == 2,
        1 => {
            let definition = l2::body_u32(cx, root, 0);
            cx.tags.vehicle_definition(definition).flags >> 12 & 1 != 0
        }
        12 => l2::body_u8(cx, root, 0x17c) == 2,
        _ => false,
    };
    wr8(b, 0x64, u8::from(flag));
    let bit = l2::body_u8(cx, object, 0x10a) >> 2 & 1;
    let fresh = bit != 0 && rd8(b, 0x5e) == 0;
    wr8(b, 0x5f, u8::from(fresh));
    wr8(b, 0x5e, bit);
    // `+0x60` the level is below 4, `+0x62` the behaviour runs (no actor: the bit is clear), `+0x61`
    // `1e1de0`'s answer (no actor: false).
    let (below, running, ready) = if actor == NONE {
        (false, bit == 0, false)
    } else {
        let below = cx.actor(Handle::from_raw(actor)).update_level() < 4;
        let ready = x::ai::actor_in_combat(cx, Handle::from_raw(actor)).await;
        let running = crate::behaviour::table::actor_executing_layer(cx, Handle::from_raw(actor), 0xe) != 0xffff;
        (below, running, ready)
    };
    wr8(b, 0x60, u8::from(below));
    wr8(b, 0x62, u8::from(running));
    wr8(b, 0x61, u8::from(ready));
    wr32(b, 0, now);
    true
}

/// `25ac00` (`eax` a prop reference, `ebx` an actor): the actor with a unit takes notice of a prop
/// that is not yet watched (the observation's byte `+0x5e` clear) and whose prop is set (`+0x24`
/// and `+0x3c`): when the prop's byte `+0x23` is set, within fifteen units' time of the reference's
/// float `+0x28` or its track's byte `+0x2a`; else within ten when the track's byte `+0x39` is up to 2,
/// else three: the unit is told (`1fb7e0`, 0xc2) and the prop's byte `+0x3c` is cleared.
pub async fn stimuli_refresh(cx: &mut AiCx<'_>, reference: u32, actor: Handle) {
    if cx.actor(actor).unit() == NONE {
        return;
    }
    let (prop, object, o28) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.prop(), r.object(), r.o28())
    };
    let obs = f25d690(cx, reference);
    if rd8(obs.bytes(cx.ai), 0x5e) != 0 {
        return;
    }
    let (o24, o3c, o23) = {
        let p = l2::prop(cx.ai, prop);
        (p.o24(), p.o3c(), p.o23())
    };
    if o24 == 0 || o3c == 0 {
        return;
    }
    let (has, b39, b2a) = match f25d740(cx, reference) {
        Some(t) => {
            let b = l2::track_block(l2::track(cx.ai, t));
            (true, rd8(b, 0x39) as i8, rd8(b, 0x2a))
        }
        None => (false, 0, 0),
    };
    let limit = if o23 != 0 {
        f32::from_bits(0x4170_0000)
    } else if has && b39 <= 2 {
        f32::from_bits(0x4120_0000)
    } else {
        f32::from_bits(0x4040_0000)
    };
    let within = limit > o28;
    if (o23 != 0 && has && b2a != 0) || within {
        x::ai::actor_say(cx, 0xc2, actor, None, object, NONE).await;
        l2::prop_mut(cx.ai, prop).set_o3c(0);
    }
}

/// `25af70` (`ecx` a prop reference, stack 0 an actor): an actor whose target reference this is
/// (`+0x338`), when the track was seen more than two seconds ago (the tick difference times `dt`,
/// `[0x510c54]+4`), tells its unit what the reference means by the behaviour it runs (`1fb7e0`): behaviour
/// 0x2b is 0x1a, behaviour 0x38 is 0x1b (both only while the track's byte `+0x39` is 2 or less); else
/// when the clump takes the prop (`26ba40`): 0x19 with the track's byte `+0x69` set, else 0x18
/// under behaviour 0x1b, else 0x17 or 0x19 by the track's word `+0x70`.
pub async fn vocalize_found_prop(cx: &mut AiCx<'_>, reference: u32, actor: Handle) {
    let (track, prop, object) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.track(), r.prop(), r.object())
    };
    if track == NONE {
        // `25afcd`: no track leaves the block pointer null, and every read through it is zero.
        crate::gap!((), "25af70: a reference with no track reads its block through a null", 0x25afe2u32);
    }
    let seen = rd32(l2::track_block_or_null(cx.ai, track), 0xb0);
    let diff = cx.tick.tick.wrapping_sub(seen) as i32;
    if !(diff as f32 * cx.tick.dt > f32::from_bits(0x4000_0000)) {
        return;
    }
    let (target, clump) = {
        let a = cx.actor(actor);
        (a.o338(), a.clump())
    };
    if reference != target {
        return;
    }
    let b39 = rd8(l2::track_block_or_null(cx.ai, track), 0x39) as i8;
    if crate::behaviour::table::actor_executing_layer(cx, actor, 0x2b) != 0xffff {
        if b39 > 2 {
            return;
        }
        x::ai::actor_say(cx, 0x1a, actor, None, object, NONE).await;
        return;
    }
    if crate::behaviour::table::actor_executing_layer(cx, actor, 0x38) != 0xffff {
        if b39 > 2 {
            return;
        }
        x::ai::actor_say(cx, 0x1b, actor, None, object, NONE).await;
        return;
    }
    if !x::ai::clump_prop_found_allow_vocalization(cx, clump, actor, prop).await {
        return;
    }
    let (b69, w70) = {
        let b = l2::track_block_or_null(cx.ai, track);
        (rd8(b, 0x69), rd16(b, 0x70))
    };
    if b69 != 0 {
        x::ai::actor_say(cx, 0x19, actor, None, object, NONE).await;
        return;
    }
    let kind = if crate::behaviour::table::actor_executing_layer(cx, actor, 0x1b) != 0xffff {
        0x18
    } else if w70 == 0 {
        0x17
    } else {
        0x19
    };
    x::ai::actor_say(cx, kind, actor, None, object, NONE).await;
}


/// `267550` (`eax` an actor): whether the actor's character's first element (`1e4990`, the block at tag
/// `+0x38`) has its float at `+8` at or above the globals tag's float at `+0x158`; false with no element
/// or an empty globals block.
pub fn actor_is_majorly_scary(cx: &AiCx, actor: u32) -> bool {
    let character = cx.actor(Handle::from_raw(actor)).character();
    let Some(f8) = (character != NONE).then(|| cx.tags.character_block_34_f8(character)).flatten() else {
        return false;
    };
    match cx.tags.hold() {
        Some((a, _)) => f8 >= a,
        None => false,
    }
}

/// `2675f0` (`eax` an object): the unit's seat `+0x212` (a signed byte, -1 for none) names the object
/// at `+0x218 + 4 * seat`; true when there is one, the globals block is not empty and the object
/// definition's float at `+0x238` is at or above the globals tag's float at `+0x15c`.
pub fn unit_has_scary_weapon(cx: &AiCx, object: u32) -> bool {
    let seat = l2::body_u8(cx, object, 0x212) as i8;
    let occupant = if seat == -1 { NONE } else { l2::body_u32(cx, object, (0x218 + 4 * i32::from(seat)) as u32) };
    if occupant == NONE {
        return false;
    }
    let Some((_, b)) = cx.tags.hold() else {
        return false;
    };
    let definition = l2::body_u32(cx, occupant, 0);
    cx.tags.unit_definition_f238(definition) >= b
}

/// `2675b0` (`eax` a prop reference): the reference's prop's actor, when it has one, passes `267550`.
pub fn actor_prop_is_majorly_scary(cx: &AiCx, reference: u32) -> bool {
    let prop = l2::prop_ref(cx.ai, reference).prop();
    let actor = l2::prop(cx.ai, prop).actor();
    actor != NONE && actor_is_majorly_scary(cx, actor)
}

/// `267680` (`eax` a prop reference): the reference's object (`+0x20`), when its type is a biped or a vehicle
/// (mask 3), passes `2675f0`.
pub fn actor_prop_has_scary_weapon(cx: &AiCx, reference: u32) -> bool {
    let object = l2::prop_ref(cx.ai, reference).object();
    let unit = 1u32.wrapping_shl(u32::from(l2::body_u8(cx, object, 0xaa))) & 3 != 0;
    unit && unit_has_scary_weapon(cx, object)
}

/// `26b7a0` (`eax` a prop, `ecx` a clump, stack 0 a byte, stack 1 to 3 pointers to bytes; `ret 0x10`): the
/// prop's byte `+0x23` is the first out. A prop without it, or with its byte `+0x30` set, gives zero in
/// the other two. Else the second is "the clump's byte `+0x30` is clear", and the clump and the prop
/// take their byte `+0x30` and the clump its stamp `+0x34` (the tick); the third is 1 for a prop with its byte
/// `+0x25` or the byte of the call, 0 within five seconds of the clump's stamp, else whether the clump's
/// word `+0x26` is below 3. Returns the three outs.
pub fn clump_notify_sighted_new_prop(cx: &mut AiCx, prop: u32, clump: u32, mode: u8) -> (u8, u8, u8) {
    let (o23, o30, o25) = {
        let p = l2::prop(cx.ai, prop);
        (p.o23(), p.o30(), p.o25())
    };
    if o23 == 0 || o30 != 0 {
        return (o23, 0, 0);
    }
    let (c30, stamp, c26) = {
        let c = l2::clump(cx.ai, clump);
        (c.o30(), c.o34(), c.o26())
    };
    let now = cx.tick.tick;
    let third = if o25 != 0 || mode != 0 {
        1
    } else if stamp != NONE && !(now.wrapping_sub(stamp) as i32 as f32 * cx.tick.dt > f32::from_bits(0x40a0_0000)) {
        0
    } else {
        u8::from(c26 < 3)
    };
    let c = l2::clump_mut(cx.ai, clump);
    c.set_o34(now);
    c.set_o30(1);
    l2::prop_mut(cx.ai, prop).set_o30(1);
    (o23, u8::from(c30 == 0), third)
}

/// `25d810` (`eax` an object, stack 0 an actor, stack 1 a flag byte): the actor's prop reference to the
/// object, none (all ones) when it has none; with the flag, an active actor in a clump gets one made
/// (`26ace0`, mode 3) when it has none, and the new reference's prop's float `+0x10` is the tick plus a
/// minute's worth (the tick rate times 60). An object that is the actor's own (`1e3480` is the actor) or
/// none has no reference. A reference is the object's when it is of it, or when its prop's byte `+0x22`
/// is set and the prop's actor (`+0x1c`, not none) is the actor that owns the object.
pub async fn prop_ref_get_by_object_index(cx: &mut AiCx<'_>, object: u32, actor: Handle, flag: bool) -> u32 {
    if object == NONE {
        return NONE;
    }
    let owner = crate::actor_helpers::actor_index_from_object(cx, object);
    if owner == actor.raw() {
        return NONE;
    }
    let mut at = cx.actor(actor).prop_refs();
    while at != NONE {
        let (prop, robject, next) = {
            let r = l2::prop_ref(cx.ai, at);
            (r.prop(), r.object(), r.next())
        };
        let (o22, pactor) = {
            let p = l2::prop(cx.ai, prop);
            (p.o22(), p.actor())
        };
        if robject == object || (o22 != 0 && pactor != NONE && pactor == owner) {
            return at;
        }
        at = next;
    }
    if !flag {
        return NONE;
    }
    let (active, clump) = {
        let a = cx.actor(actor);
        (a.active(), a.clump())
    };
    if active == 0 || clump == NONE {
        return NONE;
    }
    let made = x::ai::clump_create_new_prop_ref(cx, object, actor, 3).await;
    if made != NONE {
        let prop = l2::prop_ref(cx.ai, made).prop();
        let rate = i32::from(cx.tick.rate_hz as i16);
        let until = rate.wrapping_mul(0x3c).wrapping_add(cx.tick.tick as i32);
        l2::prop_mut(cx.ai, prop).set_o10(until as u32);
    }
    made
}

/// `25c230` (stack 0 an actor, stack 1 a prop reference, stack 2 a level word): the actor first notices
/// the reference. It takes the prop's kind (`+2` into `+0x18`) and the level `+0x1a` becomes the largest of
/// its own, the prop's word `+0xc` and the given level. The reference goes to state 1. A kind whose row
/// word `+8` is 2 and a reference with no track make one (`25c570`). A reference that was at state 1 or 2
/// is done. Otherwise the observation's byte `+0x68` is set; a prop not above 0 in `+4` whose kind row word
/// `+4` is 1 is observed (`25ccd0`, no view, mode -1) and set to 1; the object's view and the actor's of it
/// (`2640c0`, `2641c0`) look at the reference (`264330`, no flag), and the actor reacts (`25ae40`, with whether
/// the reference was at state 0). Always true.
pub async fn prop_acknowledge(cx: &mut AiCx<'_>, actor: Handle, reference: u32, level: i16) -> bool {
    let (prop, o1a, state) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.prop(), r.o1a(), r.o24())
    };
    let (kind, oc) = {
        let p = l2::prop(cx.ai, prop);
        (p.o2(), p.oc())
    };
    l2::prop_ref_mut(cx.ai, reference).set_o18(kind);
    let top = if oc <= o1a { o1a } else { oc };
    let new = if level > top {
        level
    } else if oc > o1a {
        oc
    } else {
        o1a
    };
    let was_zero = state == 0;
    {
        let r = l2::prop_ref_mut(cx.ai, reference);
        r.set_o1a(new);
        r.set_o24(1);
    }
    if l2::kind_row(kind, 0x25c230).1 == 2 && l2::prop_ref(cx.ai, reference).track() == NONE {
        prop_new_tracking_datum(cx, actor, reference, new);
    }
    if (1..=2).contains(&state) {
        return true;
    }
    let obs = f25d690(cx, reference);
    obs.bytes_mut(cx.ai)[0x68] = 1;
    if !(l2::prop(cx.ai, prop).o4() > 0) && l2::kind_row4(kind, 0x25c230) == 1 {
        let object = {
            let p = l2::prop_mut(cx.ai, prop);
            p.set_o4(1);
            p.object()
        };
        let site = Obs::Prop(prop);
        let mut block = site.bytes(cx.ai).to_vec();
        prop_state_refresh(cx, None, &mut block, object, -1).await;
        site.bytes_mut(cx.ai).copy_from_slice(&block);
    }
    let held = l2::prop_ref(cx.ai, reference).object();
    let mut view = [0u32; 14];
    actor_perception_find_target_data(cx, held, &mut view).await;
    let point = [view[3], view[4], view[5]].map(f32::from_bits);
    let mut eye = [0u32; 14];
    if actor_perception_find_sense_position(cx, actor, point, &mut eye).await {
        crate::targeting::actor_prop_state_refresh(cx, actor, reference, &eye, Some(&view), false).await;
    }
    x::ai::actor_stimulus_prop_acknowledged(cx, actor, reference, was_zero).await;
    true
}

/// `25d420` (`ecx` a prop reference or none, `bx` a kind 1 to 3, stack 0 an actor): the reference with a
/// track has the track's byte `+0x69` set (and `+0x4c` for kind 3). When the actor's clump takes the reference's
/// prop (`26ba60`) the actor's unit is told (`1fb7e0`): kind 1 `0x33`, kind 2 `0x32`, kind 3 `0x35` or else
/// `0x3b`; once told the prop's byte `+0x34` is set. Any other kind tells nothing.
pub async fn actor_prop_abandon_search(cx: &mut AiCx<'_>, reference: u32, kind: i16, actor: Handle) {
    if reference == NONE {
        return;
    }
    let Some(track) = prop_view_get(cx, reference) else { return };
    {
        let b = l2::tb(cx, track);
        wr8(b, 0x69, 1);
        if kind == 3 {
            wr8(b, 0x4c, 1);
        }
    }
    let (prop, object) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.prop(), r.object())
    };
    let clump = cx.actor(actor).clump();
    if !x::ai::clump_prop_search_allow_vocalization(cx, prop, actor, clump).await {
        return;
    }
    let told = match kind {
        1 => x::ai::actor_say(cx, 0x33, actor, None, object, NONE).await != 0,
        2 => x::ai::actor_say(cx, 0x32, actor, None, object, NONE).await != 0,
        3 => {
            x::ai::actor_say(cx, 0x35, actor, None, object, NONE).await != 0
                || x::ai::actor_say(cx, 0x3b, actor, None, object, NONE).await != 0
        }
        _ => return,
    };
    if told {
        wr8(&mut l2::prop_mut(cx.ai, prop).bytes, 0x34, 1);
    }
}

/// `25ae40` (`ebx` an actor, stack 0 a prop reference, stack 1 a flag byte, set when the reference was
/// at state 0): the actor's reaction to a reference it has just noticed. With the flag and a reference
/// of kind 3 it is `25b6b0`; a reference whose byte `+0x27` is above zero is `25b120`; otherwise an
/// actor whose state word `+0x684` is not above zero takes state 1 for a tick rate's worth
/// (`+0x686`, `+0x688`, the reference in `+0x68c`) and the word is cleared. Then with the flag and
/// kind 1 the actor's character's perception block (`1e51a0`, its float `+0x30`) above the reference's
/// range (`+0x28`) has the actor told the observation's direction (`25ace0`, level 3).
pub async fn actor_stimulus_prop_acknowledged(cx: &mut AiCx<'_>, actor: Handle, reference: u32, flag: bool) {
    if flag && l2::prop_ref(cx.ai, reference).o18() == 3 {
        x::ai::actor_stimulus_acknowledged_danger_zone(cx, reference, actor).await;
    } else if (l2::prop_ref(cx.ai, reference).o27() as i8) > 0 {
        x::ai::actor_stimulus_prop_sighted(cx, actor, reference, flag).await;
    } else if !(cx.actor(actor).o684() > 0) {
        let ticks = l2::ticks(cx, 1.0);
        let a = cx.actor_mut(actor);
        a.set_o686(ticks as i16);
        a.set_o688(1);
        a.set_o68c(reference);
        a.set_o684(0);
    }
    if cx.game.inputs.cheats.medusa && medusa_strikes(cx, actor, reference) {
        // Boxed: 1e2a00 reaches 1e1a00, whose behaviour and clump calls may come back here.
        Box::pin(crate::actor_helpers::actor_kill(cx, actor, false, 1)).await;
    }
    if l2::prop_ref(cx.ai, reference).o18() != 1 || !flag {
        return;
    }
    let Some(reach) = x::ai::f1e51a0_at(cx, actor, 0x30).await else { return };
    if !(reach > l2::prop_ref(cx.ai, reference).o28()) {
        return;
    }
    let seen = {
        let b = f25d690(cx, reference).bytes(cx.ai);
        [rdf(b, 4), rdf(b, 8), rdf(b, 12)]
    };
    let at = cx.actor(actor).o238();
    let v = [seen[0] - at[0], seen[1] - at[1], seen[2] - at[2]];
    f25ace0_in(cx, 3, reference, actor, Some(Direction::Local([v[0], v[1]]))).await;
}

/// The actor type the medusa cheat spares.
const MEDUSA_SPARED_TYPE: i16 = 0xf;

/// The medusa cheat's test, where the original's `25ae40` made it with the cheat on: the reference's
/// prop is a hostile (`+0x23`) player's unit (`+0x25`, set by `1c9a00` for a unit with a player), its
/// observation is not yet watched (`+0x5e`), and the actor is not of the type the cheat spares. Such an actor is killed (`1e2a00` unmarked and
/// kept) and the function goes on as retail's does.
fn medusa_strikes(cx: &AiCx, actor: Handle, reference: u32) -> bool {
    let prop = l2::prop(cx.ai, l2::prop_ref(cx.ai, reference).prop());
    prop.o25() != 0
        && prop.o23() != 0
        && rd8(prop_state_get(cx, reference).bytes(cx.ai), 0x5e) == 0
        && cx.actor(actor).o4() != MEDUSA_SPARED_TYPE
}

#[cfg(test)]
mod medusa_tests;

#[cfg(test)]
mod native_actor_tests {
    use super::*;
    use crate::path::block_on;
    use crate::path::test_guest::{cx, world};
    use crate::records::{Actor, CommandScript};
    use sim_objects::ObjectRecord;

    #[test]
    fn combat_reads_the_tick_window_and_behaviour_stack_without_callouts() {
        let mut w = world();
        let actor = w.ai.actors.alloc(Actor::default()).unwrap();
        let a = w.ai.actors.get_mut(actor).unwrap();
        a.set_active(1);
        a.set_o328(3);
        a.set_o306(600); // Exactly 20 seconds at 30 Hz.
        a.set_stack_top(1);
        assert!(block_on(x::ai::actor_in_combat(&mut cx!(w), actor)));
        w.ai.actors.get_mut(actor).unwrap().set_o306(601);
        assert!(!block_on(x::ai::actor_in_combat(&mut cx!(w), actor)));
        let a = w.ai.actors.get_mut(actor).unwrap();
        a.set_o306(0);
        wr16(a.layer_mut(1), 0, 0x38);
        assert!(!block_on(x::ai::actor_in_combat(&mut cx!(w), actor)));
        assert!(w.guest.calls.is_empty());
    }

    #[test]
    fn ranged_weapon_reads_the_held_slot_tag_and_unit_flags_without_callouts() {
        let mut w = world();
        let mut weapon = ObjectRecord { kind: 2, body_size: 0x200, body: vec![0; 0x200], ..Default::default() };
        wr32(&mut weapon.body, 0, 0xabcd_0003);
        let weapon = w.objects.alloc(weapon).unwrap();
        let mut unit = ObjectRecord { body_size: 0x400, body: vec![0; 0x400], ..Default::default() };
        unit.body[0x212] = 2;
        wr32(&mut unit.body, 0x218 + 4 * 2, weapon.raw());
        let unit = w.objects.alloc(unit).unwrap();
        let actor = w.ai.actors.alloc(Actor::default()).unwrap();
        w.ai.actors.get_mut(actor).unwrap().set_unit(unit.raw());
        w.guest.put(0x4e3b44, 0x1000);
        w.guest.put(0x1000 + 16 * 3 + 8, 0x2000);
        for (weapon_flags, unit_flags, expected) in [(2, 1, true), (3, 1, false), (2, 3, false)] {
            w.guest.put(0x2000 + 0x12f, weapon_flags);
            w.objects.get_mut(unit).unwrap().body[0x19] = unit_flags;
            assert_eq!(block_on(x::ai::actor_has_ranged_weapon(&mut cx!(w), actor)), expected);
        }
        w.objects.get_mut(unit).unwrap().body[0x19] = 0;
        w.objects.get_mut(unit).unwrap().body[0x212] = 0xff;
        assert!(!block_on(x::ai::actor_has_ranged_weapon(&mut cx!(w), actor)));
        assert!(w.guest.calls.is_empty());
    }

    #[test]
    fn a_script_sets_boost_and_the_control_clears_only_its_bit_without_callouts() {
        let mut w = world();
        let mut script = CommandScript::default();
        script.bytes[0x74] = 1;
        wr32(&mut script.bytes, 0xb0, NONE);
        let script = w.ai.command_scripts.alloc(script).unwrap();
        let actor = w.ai.actors.alloc(Actor::default()).unwrap();
        let a = w.ai.actors.get_mut(actor).unwrap();
        a.set_command_script(script.raw());
        a.set_o26c(NONE);
        a.set_o810(0x8000_0002);
        block_on(cs_apply_persistent_state(&mut cx!(w), actor));
        assert_eq!(w.ai.actors.get(actor).unwrap().o810(), 0x8000_0802);
        block_on(x::ai::actor_unit_control_boost(&mut cx!(w), actor, false));
        assert_eq!(w.ai.actors.get(actor).unwrap().o810(), 0x8000_0002);
        assert!(w.guest.calls.is_empty());
    }

    #[test]
    fn recent_positions_retire_only_matching_candidates_without_callouts() {
        let mut w = world();
        let actor = w.ai.actors.alloc(Actor::default()).unwrap();
        let a = w.ai.actors.get_mut(actor).unwrap();
        for (i, key) in [0x10001, NONE, 0x20001, 0x30001].into_iter().enumerate() {
            wr32(&mut a.bytes, 0x402 + 6 * i, key);
        }
        let entries = 0x2000;
        for (i, key) in [0x30001, NONE, 0x40001].into_iter().enumerate() {
            let at = entries + 0x78 * i as u32;
            w.guest.put(at + 4, key);
            w.guest.put(at + 0x4c, 0xabcd_0001);
        }
        block_on(pre_evaluator_global(&mut cx!(w), actor, 0x1000, 3, entries));
        assert_eq!(w.guest.word(entries + 0x4c), 0xabcd_0100);
        assert_eq!(w.guest.word(entries + 0x78 + 0x4c), 0xabcd_0001);
        assert_eq!(w.guest.word(entries + 2 * 0x78 + 0x4c), 0xabcd_0001);
        assert!(w.guest.calls.is_empty());
    }
}

/// `25c3a0` (`eax` an actor, `ecx` a prop reference, `dx` a level): a reference below state 1 is first
/// noticed (`25c230`) and the result is its track, none when it has none; any other is given a track
/// (`25c570`), whose result it is.
pub async fn track_prop_ref(cx: &mut AiCx<'_>, actor: Handle, reference: u32, level: i16) -> u32 {
    if l2::prop_ref(cx.ai, reference).o24() < 1 {
        prop_acknowledge(cx, actor, reference, level).await;
        return l2::prop_ref(cx.ai, reference).track();
    }
    prop_new_tracking_datum(cx, actor, reference, level)
}

/// `25bcb0` (`eax` an object, `ecx` an actor): the actor takes notice of the object at mode 2 with none for the
/// references (`25d020`), and its byte `+0x223` is cleared.
pub async fn actor_stimulus_weapon_detonation(cx: &mut AiCx<'_>, object: u32, actor: Handle) {
    prop_perceive(cx, actor, object, 2, NONE, NONE).await;
    cx.actor_mut(actor).set_o223(0);
}

/// `25bcf0` (`ecx` a prop reference or none, `edx` an actor or none, stack 0 an actor): the actor's byte
/// `+0x223` is cleared, and it takes notice of one object at mode 2 (`25d020`). A reference whose prop is
/// hostile (`+0x23`) is noticed through the reference and its object. Otherwise the object is the
/// reference's, else the other actor's unit; its body's `+0x13c` is the driving player: a player
/// whose word `+0x174` names an object (a biped or vehicle of a team the actor stands apart from, `1df560`)
/// that was held within three seconds (`+0x178`) has that object noticed. With no driver the object's own
/// actor (`+0x12c`) is the one asked (the given one first): at update level 6 or more and holding a target
/// reference (`+0x338`), the object of the target is noticed with the target as the second reference.
pub async fn actor_stimulus_heard_shooting(cx: &mut AiCx<'_>, reference: u32, other: u32, actor: Handle) {
    cx.actor_mut(actor).set_o223(0);
    if reference != NONE {
        let (prop, object) = {
            let r = l2::prop_ref(cx.ai, reference);
            (r.prop(), r.object())
        };
        if l2::prop(cx.ai, prop).o23() != 0 {
            prop_perceive(cx, actor, object, 2, reference, NONE).await;
            return;
        }
    }
    let object = if reference != NONE {
        l2::prop_ref(cx.ai, reference).object()
    } else if other != NONE {
        cx.actor(Handle::from_raw(other)).unit()
    } else {
        return;
    };
    if cx.objects.at_slot_of(object).is_none() {
        return;
    }
    let driver = l2::body_u32(cx, object, 0x13c);
    if driver != NONE {
        let (held, stamp) = {
            let p = cx.player(driver);
            (rd32(&p.bytes, 0x174), rd32(&p.bytes, 0x178))
        };
        if held == NONE {
            return;
        }
        let ticks = l2::ticks(cx, 3.0);
        if (stamp as i32).wrapping_add(ticks) < cx.tick.tick as i32 {
            return;
        }
        if 1u32.wrapping_shl(u32::from(cx.obj(held).kind)) & 3 == 0 {
            return;
        }
        let theirs = l2::body_u16(cx, held, 0x138) as i16;
        let team = cx.actor(actor).team();
        if !x::game::game_team_is_enemy(cx, team, theirs).await {
            return;
        }
        prop_perceive(cx, actor, held, 2, NONE, NONE).await;
        return;
    }
    let owner = l2::body_u32(cx, object, 0x12c);
    if owner == NONE {
        return;
    }
    let asked = if other != NONE { other } else { owner };
    if cx.actor(Handle::from_raw(asked)).level2() < 6 {
        return;
    }
    let target = cx.actor(Handle::from_raw(asked)).o338();
    if target == NONE {
        return;
    }
    let held = l2::prop_ref(cx.ai, target).object();
    prop_perceive(cx, actor, held, 2, NONE, target).await;
}

/// `25d020` (stack 0 an actor, stack 1 an object, stack 2 a word `mode`, stack 3 a prop reference or none,
/// stack 4 unread, stack 5 a second reference or none): the actor takes notice of a reference to an
/// object. With none for the reference the actor's own (`25d810`, made if it has none; none: false). A
/// reference below state 1 is first noticed (`25c230`, at the source's `+0x1a` level, 2 without a source) and
/// is `fresh`; one at state 1 or 2 goes straight to the end. A reference whose actor may notice
/// (`25da40`) goes to state 3 when fresh (`25c860`); then, with no second reference, one whose
/// observation is older than this tick has its view and the actor's (`2640c0`, `2641c0`) look at it
/// (`264330`). A track gets thirty seconds' worth in its word `+0x8e`; when it is not fresh and has
/// not been seen (`+0xa2`) or the observation is farther from the last seen point (`+0xa4`) than the
/// reach (1.5; a range of 10 or more makes it half of the excess over 10, plus 1.5), its block is reset
/// (`25c4e0`), its direction (`+0x94`) turned to the new point (the zero vector when none was seen) and
/// the point kept. With `mode` 2 the unit is told (`25b620`, the fresh flag). A track ends with the
/// reference's score at `+0x3c` (`265d30`). True, but for the none case.
///
/// With `other` set, the source's observation (`25d690`) is compared with this
/// reference's: a newer one is copied over it (`0x6c` bytes), the track takes its direction (`+0x94`)
/// and the reference's range (`+0x28`) is the eye's distance to the point.
pub async fn prop_perceive(
    cx: &mut AiCx<'_>,
    actor: Handle,
    object: u32,
    mode: i16,
    reference: u32,
    other: u32,
) -> bool {
    // [esp+94h] is slot 5 before saving ebx and edi, slot 3 after those pushes.
    let level = if other != NONE { u32::from(l2::prop_ref(cx.ai, other).o1a() as u16) } else { 2 };
    let mut reference = reference;
    if reference == NONE {
        reference = prop_ref_get_by_object_index(cx, object, actor, true).await;
        if reference == NONE {
            return false;
        }
    }
    let mut obs = f25d690(cx, reference);
    let mut track = l2::prop_ref(cx.ai, reference).track();
    let state = l2::prop_ref(cx.ai, reference).o24();
    let mut fresh = false;
    if !(1..=2).contains(&state) {
        if state < 1 {
            x::ai::prop_acknowledge(cx, actor, reference, level).await;
            track = l2::prop_ref(cx.ai, reference).track();
            obs = f25d690(cx, reference);
            fresh = true;
        }
        if allow_orphanhood(cx, reference) {
            if fresh {
                prop_orphan(cx, reference).await;
            }
            if other != NONE {
                let again = f25d690(cx, other);
                if again != obs && (rd32(again.bytes(cx.ai), 0) as i32) > (rd32(obs.bytes(cx.ai), 0) as i32) {
                    let block = obs_block(cx.ai, again);
                    set_obs_block(cx.ai, obs, &block);
                    if track != NONE {
                        if let Some(from) = f25d740(cx, other) {
                            let dir = l2::rd_vec(l2::track_block(l2::track(cx.ai, from)), 0x94);
                            l2::wr_vec(l2::tb(cx, track), 0x94, dir);
                        }
                    }
                    let at = {
                        let b = obs.bytes(cx.ai);
                        [rdf(b, 4), rdf(b, 8), rdf(b, 12)]
                    };
                    let mut eye = [0u32; 14];
                    if actor_perception_find_sense_position(cx, actor, at, &mut eye).await {
                        let x87 = fp::x87();
                        let d = |i: usize| x87.sub(fp::ld(&x87, at[i]), fp::ld(&x87, f32::from_bits(eye[i])));
                        let dist = fp::length3(&x87, d(0), d(1), d(2));
                        l2::prop_ref_mut(cx.ai, reference).set_o28(f32::from_bits(x87.store32(dist)));
                    }
                }
            } else if (rd32(obs.bytes(cx.ai), 0) as i32) < cx.tick.tick as i32 {
                let held = l2::prop_ref(cx.ai, reference).object();
                let mut view = [0u32; 14];
                actor_perception_find_target_data(cx, held, &mut view).await;
                let at = {
                    let b = f25d690(cx, reference).bytes(cx.ai);
                    [rdf(b, 4), rdf(b, 8), rdf(b, 12)]
                };
                let mut eye = [0u32; 14];
                if actor_perception_find_sense_position(cx, actor, at, &mut eye).await {
                    crate::targeting::actor_prop_state_refresh(cx, actor, reference, &eye, Some(&view), true).await;
                }
            }
            if track != NONE {
                let ticks = l2::ticks(cx, 30.0);
                wr16(l2::tb(cx, track), 0x8e, ticks as u16);
                let o28 = l2::prop_ref(cx.ai, reference).o28();
                let ten = f32::from_bits(0x4120_0000);
                let reach = if ten > o28 {
                    f32::from_bits(0x3fc0_0000)
                } else {
                    let x87 = fp::x87();
                    let t = x87.sub(fp::ld(&x87, o28), fp::ld(&x87, ten));
                    let t = x87.add(x87.mul(t, fp::ld(&x87, 0.5)), fp::ld(&x87, 1.5));
                    f32::from_bits(x87.store32(t))
                };
                if !fresh {
                    let here = {
                        let b = obs.bytes(cx.ai);
                        [rdf(b, 4), rdf(b, 8), rdf(b, 12)]
                    };
                    let (seen, last) = {
                        let b = l2::track_block(l2::track(cx.ai, track));
                        (rd8(b, 0xa2) != 0, l2::rd_vec(b, 0xa4))
                    };
                    let (dz, dy, dx) = (last[2] - here[2], last[1] - here[1], last[0] - here[0]);
                    let moved = (dz * dz + dy * dy) + dx * dx;
                    if !seen || moved > reach * reach {
                        prop_reset_search(cx, reference);
                        if rd8(l2::track_block(l2::track(cx.ai, track)), 0xa2) != 0 {
                            let last = l2::rd_vec(l2::track_block(l2::track(cx.ai, track)), 0xa4);
                            let mut v = [here[0] - last[0], here[1] - last[1], here[2] - last[2]];
                            l2::wr_vec(l2::tb(cx, track), 0x94, v);
                            x::math::f30bf0(cx, &mut v);
                            l2::wr_vec(l2::tb(cx, track), 0x94, v);
                        } else {
                            l2::wr_vec(l2::tb(cx, track), 0x94, fp::ZERO);
                        }
                        let b = l2::tb(cx, track);
                        l2::wr_vec(b, 0xa4, here);
                        wr8(b, 0xa2, 1);
                    }
                }
            }
        }
        if mode == 2 {
            actor_stimulus_prop_sound(cx, reference, actor, fresh).await;
        }
    }
    if track != NONE {
        let score = crate::targeting::f265d30_scored(cx, actor, reference).await;
        wrf(l2::tb(cx, track), 0x3c, score);
    }
    true
}

/// `25b120` (stack 0 an actor, stack 1 a prop reference, stack 2 a flag byte): the actor's reaction
/// to a reference whose byte `+0x27` is above zero. A track block that has not been told when it
/// was first seen (`+0x14` none) takes the tick, and that sets the flag. A prop asking for it (`+0x25`) marks
/// the actor's squad (byte `+2`, bit 3). With no flag and a track, a state word that is not positive
/// takes state 1 for two seconds' worth with the reference in `+0x68c`, and `25af70` runs. With the
/// flag: kind 7 is `25b440`; else the prop is offered to the clump (`26b7a0`, its mode 1 when a unit's
/// prop-holding actor stands ahead (`2675b0`) or the observation has no source (`267680`), 0 for a
/// unit with its word `+0x1fc` set, a prop with `+0x25` or an actor under level 6) and the unit is told of the
/// object (`1fb7e0`): kind 0xb when the observation was the second case and the call takes it, then 6 for the
/// unit case, 0xa when the clump had not been told, 7 for the first case, else 6.
pub async fn actor_stimulus_prop_sighted(cx: &mut AiCx<'_>, actor: Handle, reference: u32, flag: bool) {
    let obs = f25d690(cx, reference);
    let (track, prop, kind, object) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.track(), r.prop(), r.o18(), r.object())
    };
    let mut flag = flag;
    let has_track = track != NONE;
    if has_track {
        let now = cx.tick.tick;
        let b = l2::tb(cx, track);
        if rd32(b, 0x14) == NONE {
            wr32(b, 0x14, now);
            flag = true;
        }
    }
    if l2::prop(cx.ai, prop).o25() != 0 {
        let squad = cx.actor(actor).squad();
        if squad != NONE {
            let s = l2::squad_mut(cx.ai, squad);
            s.set_o2(s.o2() | 8);
        }
    }
    if !flag {
        if !has_track {
            return;
        }
        if cx.actor(actor).o684() <= 0 {
            let ticks = l2::ticks(cx, 2.0);
            let a = cx.actor_mut(actor);
            a.set_o686(ticks as i16);
            a.set_o688(1);
            a.set_o68c(reference);
            a.set_o684(0);
        }
        vocalize_found_prop(cx, reference, actor).await;
        return;
    }
    if kind == 7 {
        actor_stimulus_friend_body_sighted(cx, actor, reference).await;
        return;
    }
    let (mut p, mut q, mut r) = (false, false, false);
    let mode = 'mode: {
        if kind == 1 {
            let unit_kind = cx.obj(object).kind;
            if 1u32.wrapping_shl(u32::from(unit_kind)) & 3 != 0 && l2::body_u16(cx, object, 0x1fc) != 0xffff {
                p = true;
                break 'mode 0u8;
            }
        }
        if l2::prop(cx.ai, prop).o25() != 0 {
            break 'mode 0;
        }
        if kind == 1 && actor_prop_is_majorly_scary(cx, reference) {
            r = true;
            break 'mode 1;
        }
        if kind == 1 && rd32(obs.bytes(cx.ai), 0x3c) == NONE && actor_prop_has_scary_weapon(cx, reference) {
            q = true;
            break 'mode 1;
        }
        if cx.actor(actor).level2() >= 6 {
            return;
        }
        0
    };
    let clump = cx.actor(actor).clump();
    let (told, fresh, third) = clump_notify_sighted_new_prop(cx, prop, clump, mode);
    if told == 0 {
        return;
    }
    let obs = f25d690(cx, reference);
    if rd8(obs.bytes(cx.ai), 0x5e) != 0 {
        return;
    }
    if third == 0 {
        return;
    }
    if q && x::ai::actor_say(cx, 0xb, actor, None, object, NONE).await != 0 {
        return;
    }
    let what = if p {
        6
    } else if fresh != 0 {
        0xa
    } else if r {
        7
    } else {
        6
    };
    x::ai::actor_say(cx, what, actor, None, object, NONE).await;
}

/// `25b440` (stack 0 an actor, stack 1 a prop reference): an actor under level 3 looks over its own
/// references of kind 1 for one to take notice of: the first whose prop's byte `+0x25` is set, or else the
/// last whose float `+0x28` is below the largest float. With one, the actor takes notice of its object
/// (`25d020`, mode 0); when that is taken, the given reference's observation is copied to the found
/// one's (`+0x4` and `+0x30` three dwords, `+0x28`, `+0x2c`, `+0x44`, `+0x48` four dwords, after `26c2d0`
/// has seen to the given reference) and the actor's top behaviour is told (`1a8220`: 0x64, two seconds' worth, 3,
/// 0xe, 0x51, 3). With none found, or not taken, the actor goes to level 3 (`1e4500`) and is told the
/// same with 0x68, none, 0.
pub async fn actor_stimulus_friend_body_sighted(cx: &mut AiCx<'_>, actor: Handle, reference: u32) {
    if cx.actor(actor).level2() >= 3 {
        return;
    }
    let mut found = NONE;
    let mut r = cx.actor(actor).prop_refs();
    while r != NONE {
        let cur = r;
        let (kind, next, prop, f28) = {
            let rr = l2::prop_ref(cx.ai, r);
            (rr.o18(), rr.next(), rr.prop(), rr.o28())
        };
        r = next;
        if kind != 1 {
            continue;
        }
        if l2::prop(cx.ai, prop).o25() != 0 {
            found = cur;
            break;
        }
        // `[0x44aed4]` is the largest finite float; NaN is unordered and fails.
        if f32::MAX > f28 {
            found = cur;
        }
    }
    if found != NONE {
        let object = l2::prop_ref(cx.ai, found).object();
        if prop_perceive(cx, actor, object, 0, found, NONE).await {
            let given = f25d690(cx, reference);
            let target = f25d690(cx, found);
            x::ai::prop_find_pathfinding_location(cx, reference).await;
            let mut copy = [0u8; l2::OBS_LEN];
            copy.copy_from_slice(given.bytes(cx.ai));
            let dst = target.bytes_mut(cx.ai);
            for (from, to) in [(0x4, 0x10), (0x28, 0x30), (0x30, 0x3c), (0x44, 0x48), (0x48, 0x58)] {
                dst[from..to].copy_from_slice(&copy[from..to]);
            }
            let ticks = l2::ticks(cx, 2.0);
            crate::behaviour::table::behavior_stimulus_register(cx, actor, [0x64, ticks as u32, 3, 0x0e, 0x51, 3]);
            return;
        }
    }
    crate::actors::actor_force_combat_status(cx, actor, 3);
    let ticks = l2::ticks(cx, 2.0);
    crate::behaviour::table::behavior_stimulus_register(cx, actor, [0x64, ticks as u32, 3, 0x68, NONE, 0]);
}

fn cs8(cx: &AiCx, cs: u32, off: usize) -> u8 {
    rd8(&l2::command_script(cx.ai, cs).bytes, off)
}

fn cs16(cx: &AiCx, cs: u32, off: usize) -> u16 {
    rd16(&l2::command_script(cx.ai, cs).bytes, off)
}

fn cs32(cx: &AiCx, cs: u32, off: usize) -> u32 {
    rd32(&l2::command_script(cx.ai, cs).bytes, off)
}

fn put3(b: &mut [u8], at: usize, v: [f32; 3]) {
    for (i, f) in v.iter().enumerate() {
        wr32(b, at + 4 * i, f.to_bits());
    }
}

/// `25a380` (stack 0 an actor): the actor takes what its command script (`+0x858`) asks of it. Nothing
/// without a script, or with one past state 1 (`+0x30`). The script's flags set the actor's bytes `+0x488`,
/// `+0x4a2` and `+0x4a1` (`+0x45`, `+0x52` with `+0x51`, `+0x7f`). Its first target (kind `+0x48`, 1 a
/// reference `+0x4c`, 2 a scenario point of the first zone) sets the actor's `+0x430`, `+0x434`, `+0x438`
/// and `+0x444` (a point's place from `210850`; the actor's facing `+0x290` for any other kind or for no point,
/// or for state 1 with neither flag `+0x80` nor `+0x52`). Its second (`+0x54`, `+0x58`; with `+0x52` set) sets
/// `+0x41c`, `+0x420` and `+0x424` the same way, a kind-1 object (`badc0`, any type) by its position (`1caa40`)
/// and, with `+0x45`, `+0x490` to `+0x4a0`; `+0x44d` is the script's `+0x50`. Without it, state 1 with
/// `+0x80` clear points at the facing, else `+0x7f` makes `+0x41c` 3 or 2 and `+0x420` 2. The actor's `+0x478`
/// is the script's `+0x75`; the script's `+0x78` is 1 when `1f8660` holds or the actor's word `+0x504` is 3
/// with `+0x76` clear, else 0; `+0x480` is set at state 1 with `+0x81` and `+0x78` clear; `+0x74` calls
/// `1e4290`. With `+0xac` clear and an object `+0xb0`: within the reach `+0xb4` of the actor (squared) the
/// actor lets go of its firing state (`1f86a0` when `1f8660`) and, once, takes its place as the script's
/// point (`26c180`, `+0x27c` to `+0xc0`, `+0xd1`); farther, the object's distance to that point (reach `+0xbc`
/// once taken, else `+0xb8`) decides whether the actor aims at it (`26bfa0`, `1f4460`; `+0x4cc` three
/// quarters of the root of `+0xb4`). Then the behaviour is told (`1a8220`) and `+0x480` cleared. The script's
/// `+0x83` raises the globals countdown (`+0x22`) to two seconds, its `+0x6c` and `+0x64` set the actor's
/// `+0x47c` and `+0x4b4` from `+0x70` and `+0x68` (else 0), and `+0x94` its `+0x450` when set, with `+0x5c` in
/// `+0x449` and `+0x44a`.
///
/// Retail copies a kind-1 object's fourth word from an unwritten stack word whose low half it sets to
/// all ones; the high half is taken as zero here.
pub async fn cs_apply_persistent_state(cx: &mut AiCx<'_>, actor: Handle) {
    let cs = cx.actor(actor).command_script();
    if cs == NONE {
        return;
    }
    let state = cs16(cx, cs, 0x30) as i16;
    if state != 0 && state != 1 {
        return;
    }
    {
        let (b45, b52, b51, b7f) = (cs8(cx, cs, 0x45), cs8(cx, cs, 0x52), cs8(cx, cs, 0x51), cs8(cx, cs, 0x7f));
        let a = cx.actor_mut(actor);
        if b45 != 0 {
            wr8(&mut a.bytes, 0x488, 1);
            wr8(&mut a.bytes, 0x4a2, 1);
            wr8(&mut a.bytes, 0x4a1, 0);
        } else if b52 != 0 {
            if b51 != 0 {
                wr8(&mut a.bytes, 0x4a2, 0);
                wr8(&mut a.bytes, 0x4a1, 1);
            } else {
                wr8(&mut a.bytes, 0x4a2, 1);
                wr8(&mut a.bytes, 0x4a1, 0);
            }
        } else if b7f == 0 {
            wr8(&mut a.bytes, 0x4a2, 0);
            wr8(&mut a.bytes, 0x4a1, 1);
        }
    }
    if cs8(cx, cs, 0x46) != 0 {
        let kind = cs16(cx, cs, 0x48) as i16;
        let handle = cs32(cx, cs, 0x4c);
        let facing_case = match kind {
            1 => {
                let a = cx.actor_mut(actor);
                wr16(&mut a.bytes, 0x430, 2);
                wr16(&mut a.bytes, 0x434, 6);
                wr32(&mut a.bytes, 0x438, handle);
                wr16(&mut a.bytes, 0x444, 0xffff);
                false
            }
            2 if valid_point_ref(cx, handle) => {
                let point = cx.tags.l2.zone0_point(handle, 0x25a380);
                let pos = x::game::ai_point_get_position(cx, point).await;
                let a = cx.actor_mut(actor);
                put3(&mut a.bytes, 0x438, pos);
                wr16(&mut a.bytes, 0x434, 3);
                wr16(&mut a.bytes, 0x430, 2);
                wr16(&mut a.bytes, 0x444, 0xffff);
                false
            }
            _ => true,
        };
        if facing_case {
            let a = cx.actor_mut(actor);
            a.bytes.copy_within(0x290..0x29c, 0x438);
            wr16(&mut a.bytes, 0x434, 4);
            wr16(&mut a.bytes, 0x430, 2);
            wr16(&mut a.bytes, 0x444, 0xffff);
        }
    } else if state == 1 && cs8(cx, cs, 0x80) == 0 && cs8(cx, cs, 0x52) == 0 {
        let a = cx.actor_mut(actor);
        a.bytes.copy_within(0x290..0x29c, 0x438);
        wr16(&mut a.bytes, 0x434, 4);
        wr16(&mut a.bytes, 0x430, 2);
        wr16(&mut a.bytes, 0x444, 0xffff);
    }
    if cs8(cx, cs, 0x52) != 0 {
        let kind = cs16(cx, cs, 0x54) as i16;
        let target = cs32(cx, cs, 0x58);
        let mut tail: Option<[u32; 4]> = None;
        match kind {
            2 if valid_point_ref(cx, target) => {
                let point = cx.tags.l2.zone0_point(target, 0x25a380);
                let pos = x::game::ai_point_get_position(cx, point).await;
                let a = cx.actor_mut(actor);
                wr16(&mut a.bytes, 0x41c, 3);
                wr16(&mut a.bytes, 0x420, 3);
                put3(&mut a.bytes, 0x424, pos);
                tail = Some(point);
            }
            1 if x::obj::object_try_and_get_and_verify_type(cx, Handle::from_raw(target), u32::MAX).await => {
                {
                    let a = cx.actor_mut(actor);
                    wr16(&mut a.bytes, 0x41c, 3);
                    wr16(&mut a.bytes, 0x420, 6);
                    wr32(&mut a.bytes, 0x424, target);
                }
                let p = x::ai::ai_get_center_of_mass(cx, target).await;
                tail = Some([p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), 0xffff]);
            }
            _ => {}
        }
        let b50 = cs8(cx, cs, 0x50);
        match tail {
            Some(w) => {
                let b45 = cs8(cx, cs, 0x45);
                let a = cx.actor_mut(actor);
                if b45 != 0 {
                    wr32(&mut a.bytes, 0x490, w[0]);
                    wr32(&mut a.bytes, 0x494, w[1]);
                    wr32(&mut a.bytes, 0x498, w[2]);
                    wr8(&mut a.bytes, 0x48c, 1);
                    wr32(&mut a.bytes, 0x49c, w[3]);
                    wr8(&mut a.bytes, 0x4a0, 1);
                    wr8(&mut a.bytes, 0x48b, 1);
                }
                wr8(&mut a.bytes, 0x44d, b50);
            }
            None => {
                let a = cx.actor_mut(actor);
                a.bytes.copy_within(0x290..0x29c, 0x424);
                wr16(&mut a.bytes, 0x41c, 3);
                wr16(&mut a.bytes, 0x420, 4);
                wr8(&mut a.bytes, 0x44d, b50);
            }
        }
    } else if state == 1 && cs8(cx, cs, 0x80) == 0 {
        let a = cx.actor_mut(actor);
        a.bytes.copy_within(0x290..0x29c, 0x424);
        wr16(&mut a.bytes, 0x41c, 3);
        wr16(&mut a.bytes, 0x420, 4);
    } else if cs8(cx, cs, 0x7f) != 0 {
        let b45 = cs8(cx, cs, 0x45);
        let a = cx.actor_mut(actor);
        if b45 != 0 {
            wr16(&mut a.bytes, 0x41c, 3);
            wr16(&mut a.bytes, 0x420, 2);
        } else {
            wr16(&mut a.bytes, 0x41c, 2);
            wr16(&mut a.bytes, 0x420, 2);
        }
    }
    let b75 = cs8(cx, cs, 0x75);
    wr8(&mut cx.actor_mut(actor).bytes, 0x478, b75);
    if cs8(cx, cs, 0x78) != 0 {
        let on = x::ai::actor_path_executing(cx, actor).await
            || (rd16(&cx.actor(actor).bytes, 0x504) == 3 && cs8(cx, cs, 0x76) == 0);
        wr8(&mut l2::command_script_mut(cx.ai, cs).bytes, 0x78, u8::from(on));
    }
    if state == 1 && cs8(cx, cs, 0x81) == 0 && cs8(cx, cs, 0x78) == 0 {
        wr8(&mut cx.actor_mut(actor).bytes, 0x480, 1);
    }
    if cs8(cx, cs, 0x74) != 0 {
        x::ai::actor_unit_control_boost(cx, actor, true).await;
    }
    let object = cs32(cx, cs, 0xb0);
    if cs8(cx, cs, 0xac) == 0 && object != NONE {
        let pos = x::obj::object_get_origin(cx, object).await;
        let at = {
            let a = cx.actor(actor);
            [rdf(&a.bytes, 0x238), rdf(&a.bytes, 0x23c), rdf(&a.bytes, 0x240)]
        };
        let (dz, dy, dx) = (pos[2] - at[2], pos[1] - at[1], pos[0] - at[0]);
        let near = (dz * dz + dy * dy) + dx * dx;
        let reach = rdf(&l2::command_script(cx.ai, cs).bytes, 0xb4);
        if reach > near {
            if x::ai::actor_path_executing(cx, actor).await {
                x::ai::actor_path_clear(cx, actor).await;
            }
            if cs8(cx, cs, 0xd1) == 0 {
                x::ai::actor_find_pathfinding_location(cx, actor).await;
                let mut w = [0u8; 16];
                w.copy_from_slice(&cx.actor(actor).bytes[0x27c..0x28c]);
                let c = l2::command_script_mut(cx.ai, cs);
                c.bytes[0xc0..0xd0].copy_from_slice(&w);
                wr8(&mut c.bytes, 0xd1, 1);
            }
        } else {
            let limit = {
                let c = l2::command_script(cx.ai, cs);
                if rd8(&c.bytes, 0xd1) != 0 { rdf(&c.bytes, 0xbc) } else { rdf(&c.bytes, 0xb8) }
            };
            let point = {
                let c = &l2::command_script(cx.ai, cs).bytes;
                [rd32(c, 0xc0), rd32(c, 0xc4), rd32(c, 0xc8), rd32(c, 0xcc)]
            };
            let place = x::game::ai_point_get_position(cx, point).await;
            let (ez, ey, ex) = (pos[2] - place[2], pos[1] - place[1], pos[0] - place[0]);
            let far = (ez * ez + ey * ey) + ex * ex;
            if !(far > limit) && cx.actor(actor).bytes[0x40] != 0 {
                // The point block's fourth word is stack that retail leaves as it was: taken as zero.
                let seed = [place[0].to_bits(), place[1].to_bits(), place[2].to_bits(), 0];
                let (word, area) = x::ai::object_get_pathfinding_location(cx, object, seed).await;
                if x::ai::actor_move_to_point(cx, actor, area, word, object, 0).await {
                    // `[0x45dbd8]` is 0.0; the reach is read again.
                    let reach = rdf(&l2::command_script(cx.ai, cs).bytes, 0xb4);
                    if reach > 0.0 {
                        let x87 = fp::x87();
                        let root = x87.sqrt(fp::ld(&x87, reach));
                        let scaled = x87.mul(root, x87.load32(0x3f40_0000));
                        wr32(&mut cx.actor_mut(actor).bytes, 0x4cc, x87.store32(scaled));
                    }
                }
            }
        }
        crate::behaviour::table::behavior_stimulus_register(cx, actor, [3, 1, 3, 1, 0x2f, 3]);
        wr8(&mut cx.actor_mut(actor).bytes, 0x480, 0);
    }
    if cs8(cx, cs, 0x83) != 0 {
        let ticks = l2::ticks(cx, 2.0) as i16;
        if ticks > cx.ai.globals.countdown() {
            cx.ai.globals.set_countdown(ticks);
        }
    }
    let (f6c, f70, f64, f68, f94, f5c) = {
        let c = &l2::command_script(cx.ai, cs).bytes;
        (rd8(c, 0x6c), rd32(c, 0x70), rd8(c, 0x64), rd32(c, 0x68), rd32(c, 0x94), rd8(c, 0x5c))
    };
    let a = cx.actor_mut(actor);
    wr32(&mut a.bytes, 0x47c, if f6c != 0 { f70 } else { 0 });
    wr32(&mut a.bytes, 0x4b4, if f64 != 0 { f68 } else { 0 });
    if f94 != NONE {
        wr32(&mut a.bytes, 0x450, f94);
    }
    wr8(&mut a.bytes, 0x449, f5c);
    wr8(&mut a.bytes, 0x44a, f5c);
}

/// `25b6b0` (`eax` a prop reference, stack 0 an actor): the actor's reaction to a reference that has
/// gone to state 3. Only for a reference to a projectile (kind byte `+0xaa` 5): with the reference's
/// byte `+0x27` above zero the actor's unit is told of it (`20ba60`, 6); then, when the projectile's
/// object `+0xc8` is live (`badc0`) and its team (`+0xc2`) stands apart from the actor's (`1df560`), the
/// actor takes notice of that object (`25d810`, `25d020` mode 0, but a reference in state 1 or above must
/// have a track last seen three seconds' worth before the tick). The reference's observation is then the
/// projectile's position (`+0x30` and `+4`), the parent's `+0x28` and `+0x2c`, and the bsp's place for the
/// position (`26d0e0`, with `1fa7f0`) in `+0x44` and `+0x48`; with the track and the projectile's `+0x14` none, the
/// track's direction (`+0x94`) is the projectile's `+0x88` and `+0x8c` times -1.0, normalised.
pub async fn actor_stimulus_acknowledged_danger_zone(cx: &mut AiCx<'_>, reference: u32, actor: Handle) {
    let object = l2::prop_ref(cx.ai, reference).object();
    if l2::body_u8(cx, object, 0xaa) == 5 && (l2::prop_ref(cx.ai, reference).o27() as i8) > 0 {
        let unit = cx.actor(actor).unit();
        if unit != NONE {
            x::ai::ai_dialogue_event(cx, 6u32, unit, object, NONE, NONE, None).await;
        }
    }
    if l2::body_u8(cx, object, 0xaa) != 5 {
        return;
    }
    let other = l2::body_u32(cx, object, 0xc8);
    if other == NONE {
        return;
    }
    if !x::obj::object_try_and_get_and_verify_type(cx, Handle::from_raw(other), u32::MAX).await {
        return;
    }
    let team_b = l2::body_u16(cx, object, 0xc2) as i16;
    let team_a = cx.actor(actor).team();
    if !x::game::game_team_is_enemy(cx, team_a, team_b).await {
        return;
    }
    let made = prop_ref_get_by_object_index(cx, other, actor, false).await;
    if made == NONE {
        return;
    }
    let track = f25d740(cx, made);
    if l2::prop_ref(cx.ai, made).o24() >= 1 {
        let Some(t) = track else { return };
        let seen = rd32(l2::track_block(l2::track(cx.ai, t)), 0xc) as i32;
        let due = i32::from(cx.tick.rate_hz as i16).wrapping_mul(3).wrapping_add(seen);
        if !(due < cx.tick.tick as i32) {
            return;
        }
    }
    if !prop_perceive(cx, actor, other, 0, made, NONE).await {
        return;
    }
    let obs = f25d690(cx, made);
    let position = x::obj::object_get_origin(cx, object).await;
    {
        let b = obs.bytes_mut(cx.ai);
        l2::wr_vec(b, 0x30, position);
        l2::wr_vec(b, 0x4, position);
    }
    let parent = x::obj::object_get_ultimate_parent(cx, Handle::from_raw(object)).await;
    let (w28, w2c) = (l2::body_u32(cx, parent, 0x28), l2::body_u32(cx, parent, 0x2c));
    let bsp = x::ai::global_pathfinding_data_get(cx).await;
    let (w44, point) = x::ai::sector_index_from_point(cx, position, bsp).await;
    {
        let b = obs.bytes_mut(cx.ai);
        wr32(b, 0x28, w28);
        wr32(b, 0x2c, w2c);
        wr32(b, 0x44, w44);
        for (i, w) in point.iter().enumerate() {
            wr32(b, 0x48 + 4 * i, *w);
        }
    }
    let Some(t) = track else { return };
    if l2::body_u32(cx, object, 0x14) != NONE {
        return;
    }
    // `[0x45dbcc]` is -1.0.
    let c = -1.0f32;
    let mut v = [l2::body_f32(cx, object, 0x88) * c, l2::body_f32(cx, object, 0x8c) * c, 0.0];
    l2::wr_vec(l2::tb(cx, t), 0x94, v);
    x::math::f30bf0(cx, &mut v);
    l2::wr_vec(l2::tb(cx, t), 0x94, v);
}

/// `25b9f0` (`ebx` a prop reference or none, stack 0 an actor, stack 1 a guest pointer to a vector or 0): the
/// actor's reaction to damage through the reference. The direction it passes on is the reference's track's
/// block `+0x2c` when the reference has a track, else the given vector made a unit vector turned about (the
/// x87's `-1.0 / sqrt` times each part; none when its squared length is not above a quarter). A reference
/// whose prop is hostile (`+0x23`), or none, with the actor under update level 4 reaches `25ace0` at level 5;
/// a hostile prop clears the actor's byte `+0x223`; a reference with the state word `+0x684` not above zero
/// gives state 1 for two seconds' worth with the reference in `+0x68c`.
pub async fn actor_stimulus_damage(cx: &mut AiCx<'_>, reference: u32, actor: Handle, vector: u32) {
    let have = reference != NONE;
    let mut direction: Option<Direction> = None;
    let mut taken = false;
    if have {
        let track = l2::prop_ref(cx.ai, reference).track();
        if track != NONE {
            let b = l2::track_block(l2::track(cx.ai, track));
            direction = Some(Direction::Local([rdf(b, 0x2c), rdf(b, 0x30)]));
            taken = true;
        }
    }
    if !taken && vector != 0 {
        let v = [
            f32::from_bits(cx.mem_u32(vector)),
            f32::from_bits(cx.mem_u32(vector.wrapping_add(4))),
            f32::from_bits(cx.mem_u32(vector.wrapping_add(8))),
        ];
        let len2 = (v[0] * v[0] + v[1] * v[1]) + v[2] * v[2];
        // `[0x45dc20]` is 0.25.
        if len2 > 0.25 {
            let x = fp::x87();
            let root = x.sqrt(fp::ld(&x, len2));
            // `[0x45dbcc]` is -1.0; `fdivr` divides the memory operand by the stack top.
            let r = x.div(x.load32(0xbf80_0000), root);
            let out0 = f32::from_bits(x.store32(x.mul(r, x.load32(v[0].to_bits()))));
            let out1 = f32::from_bits(x.store32(x.mul(r, x.load32(v[1].to_bits()))));
            direction = Some(Direction::Local([out0, out1]));
        }
    }
    let hostile = have && l2::prop(cx.ai, l2::prop_ref(cx.ai, reference).prop()).o23() != 0;
    if (!have || hostile) && cx.actor(actor).update_level() < 4 {
        f25ace0_in(cx, 5, reference, actor, direction).await;
    }
    if hostile {
        cx.actor_mut(actor).set_o223(0);
    }
    if have && cx.actor(actor).o684() <= 0 {
        let ticks = l2::ticks(cx, 2.0);
        let a = cx.actor_mut(actor);
        a.set_o686(ticks as i16);
        a.set_o688(1);
        a.set_o68c(reference);
        a.set_o684(0);
    }
}

/// `25c9d0` (`eax` a prop reference, `bl` a flag, stack 0 an actor, stack 1 a mode word, stack 2 the point
/// (`ecx`), stack 3 the view (`eax`; its `+0xc` is also passed), stack 4 a word): whether the actor looks at the
/// reference's point (`263810`, mode 2), or 0 when it does not. It does not when the actor's squad has bit 0
/// of `+2`, or its update level is 1, or its byte `+0x228` is set; or the reference's object is a unit
/// whose float `+0x2b0` is above 0.05 (0.8 with no flag) and it is of kind 1, or with the flag its `+0x28` is
/// above 4. The call's flag is 0 for an actor whose word `+0x270` is 4 or `+4` is `0xf`, for a reference not of
/// kind 1 or 3, for one at state 1 or 2, and for an actor with `+0x223` set. (Retail also works a level
/// from the actor's `+0x86` and `+0x84` that nothing reads.)
#[allow(clippy::too_many_arguments)]
pub async fn prop_get_visibility(
    cx: &mut AiCx<'_>,
    reference: u32,
    flag: bool,
    actor: Handle,
    mode: u32,
    point: [f32; 3],
    eye: &Eye,
    word: u32,
) -> u32 {
    let squad = cx.actor(actor).squad();
    let (kind, object, state, f28) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.o18(), r.object(), r.o24(), r.o28())
    };
    let squad_flag = squad != NONE && rd8(&l2::squad(cx.ai, squad).bytes, 2) & 1 != 0;
    let mut stop = squad_flag || {
        let a = cx.actor(actor);
        a.update_level() == 1 || rd8(&a.bytes, 0x228) != 0
    };
    let unit = x::obj::object_try_and_get_and_verify_type(cx, Handle::from_raw(object), 3u32).await;
    let is_kind1 = kind == 1;
    if unit {
        let f = l2::body_f32(cx, object, 0x2b0);
        // `[0x45dc1c]` is 0.05 and `[0x44ae88]` is 0.8.
        let pass = if flag { f > f32::from_bits(0x3d4c_cccd) } else { f > f32::from_bits(0x3f4c_cccd) };
        if pass {
            if is_kind1 {
                return 0;
            }
            // `[0x45dc10]` is 4.0.
            stop |= flag && f28 > 4.0;
        }
    }
    if stop {
        return 0;
    }
    let call_flag = {
        let a = cx.actor(actor);
        if rd16(&a.bytes, 0x270) == 4 || a.o4() == 0xf || (!is_kind1 && kind != 3) {
            false
        } else {
            !((1..=2).contains(&state) || a.o223() != 0)
        }
    };
    x::ai::actor_visibility_at_point(cx, actor, point, eye, mode, call_flag, word).await
}

/// `25cb60` (`eax` an object, `dx` a kind, stack 0 an actor, stack 1 the view (`edx`), stack 2 the point
/// (`ecx`), stack 3 the target's location, stack 4 a mode word): whether the actor takes notice of an
/// object's point: 0 for an actor whose squad has bit 1 of `+2`; 3 for kind 1 or 2. The object is looked
/// through to the unit that carries it (its `+0x14`, when a vehicle), or none when its driver (`+0x12c`) is
/// an actor of state `0xf`; with none live (`badc0`, mask 3) it is 0. Else `263ed0`, with the kind word 2
/// in the campaign with the skull (`[0x4f55ea]`), else the unit definition's `+0xc2`.
pub async fn prop_get_audibility(
    cx: &mut AiCx<'_>,
    object: u32,
    kind: i16,
    actor: Handle,
    eye: &Eye,
    point: [f32; 3],
    target: x::coll::Location,
    mode: i16,
) -> u16 {
    let squad = cx.actor(actor).squad();
    if squad != NONE && rd8(&l2::squad(cx.ai, squad).bytes, 2) & 2 != 0 {
        return 0;
    }
    if kind == 1 || kind == 2 {
        return 3;
    }
    let mut chosen = object;
    if x::obj::object_try_and_get_and_verify_type(cx, Handle::from_raw(object), 3u32).await {
        let driver = l2::body_u32(cx, object, 0x12c);
        if driver != NONE && rd16(&cx.actor(Handle::from_raw(driver)).bytes, 4) == 0xf {
            chosen = NONE;
        } else {
            let carrier = l2::body_u32(cx, object, 0x14);
            if carrier != NONE && l2::body_u8(cx, carrier, 0xaa) == 1 {
                chosen = carrier;
            }
        }
    }
    if !x::obj::object_try_and_get_and_verify_type(cx, Handle::from_raw(chosen), 3u32).await {
        return 0;
    }
    let definition = l2::body_u32(cx, chosen, 0);
    let word = if cx.engine_mode() == 1 && cx.skull(14) { 2 } else { cx.tags.unit_definition_words(definition).wc2 };
    actor_audibility_at_point(cx, actor, point, eye, target, word, mode).await
}

/// `26be90` (`eax` an object): whether the object, taken at the root of its carrier chain (`+0x14`
/// until none), may be aimed at for a place: a biped (kind 0) is not when its byte `+0x3dc` is 1 and
/// the low bit of `+0x348` is set, a vehicle (kind 0xc) is not when `+0x17c` is 1 and the high bit of
/// `+0x12c` is set; any other kind is. A none object stops by name (retail indexes slot `0xffff`).
pub(crate) fn object_pathfinding_available(cx: &AiCx, object: u32) -> bool {
    let mut root = NONE;
    let mut at = object;
    while at != NONE {
        root = at;
        at = l2::body_u32(cx, at, 0x14);
    }
    match l2::body_u8(cx, root, 0xaa) as i8 {
        0 if l2::body_u8(cx, root, 0x3dc) == 1 => l2::body_u8(cx, root, 0x348) & 1 == 0,
        0xc if l2::body_u8(cx, root, 0x17c) == 1 => l2::body_u8(cx, root, 0x12c) >> 7 == 0,
        _ => true,
    }
}

/// `26c180` (`edx` an actor): the actor takes its place once. With the byte `+0x278` clear, its position
/// (`+0x238`) is copied to `+0x27c`, the byte is set, the word `+0x288` and the dword `+0x28c` are none, and
/// the place is made: with the byte `+0x229` set, the position of the object `+0x26c` (the unit `+0x18` when
/// none; `1caa40`) is written to `+0x27c`; clear, the object `+0x26c`'s place (`26bfa0`, which fills `+0x27c`
/// and the word `+0x28c`), else the unit's when `26be90` allows it.
pub async fn actor_find_pathfinding_location(cx: &mut AiCx<'_>, actor: Handle) {
    let (object, unit, flag) = {
        let a = cx.actor_mut(actor);
        if a.bytes[0x278] != 0 {
            return;
        }
        let pos: [u8; 12] = a.bytes[0x238..0x244].try_into().expect("twelve bytes");
        a.bytes[0x27c..0x288].copy_from_slice(&pos);
        a.bytes[0x278] = 1;
        wr16(&mut a.bytes, 0x288, 0xffff);
        wr32(&mut a.bytes, 0x28c, NONE);
        (rd32(&a.bytes, 0x26c), rd32(&a.bytes, 0x18), a.bytes[0x229])
    };
    if flag != 0 {
        let at = if object == NONE { unit } else { object };
        let p = x::ai::ai_get_center_of_mass(cx, at).await;
        let a = cx.actor_mut(actor);
        for (i, v) in p.iter().enumerate() {
            wrf(&mut a.bytes, 0x27c + 4 * i, *v);
        }
        return;
    }
    let place = if object != NONE {
        object
    } else if unit != NONE && object_pathfinding_available(cx, unit) {
        unit
    } else {
        return;
    };
    let mut point = [0u32; 4];
    for (i, w) in point.iter_mut().enumerate() {
        *w = rd32(&cx.actor(actor).bytes, 0x27c + 4 * i);
    }
    let (word, point) = x::ai::object_get_pathfinding_location(cx, place, point).await;
    let a = cx.actor_mut(actor);
    for (i, w) in point.iter().enumerate() {
        wr32(&mut a.bytes, 0x27c + 4 * i, *w);
    }
    wr32(&mut a.bytes, 0x28c, word);
}

/// The thunks of the written senses' entries: each reads its registers and stack words, and the
/// blocks its pointer arguments name, and calls the typed port. A null pointer reads as zeros (the
/// callee's early exits never look at it).
mod sense {
    use super::{Eye, Fut};
    use crate::cx::AiCx;
    use crate::entry::{Args, Ret};
    use sim_world::Handle;

    fn words(cx: &mut AiCx<'_>, at: u32, n: usize) -> Vec<u32> {
        if at == 0 {
            return vec![0; n];
        }
        (0..n).map(|i| cx.mem_u32(at.wrapping_add(4 * i as u32))).collect()
    }

    fn point(cx: &mut AiCx<'_>, at: u32) -> [f32; 3] {
        let w = words(cx, at, 3);
        [f32::from_bits(w[0]), f32::from_bits(w[1]), f32::from_bits(w[2])]
    }

    fn eye(cx: &mut AiCx<'_>, at: u32) -> Eye {
        let w = words(cx, at, 14);
        std::array::from_fn(|i| w[i])
    }

    /// A location: the leaf word, then the cluster and bsp words.
    fn location(cx: &mut AiCx<'_>, at: u32) -> crate::x::coll::Location {
        let w = words(cx, at, 2);
        crate::x::coll::Location { leaf: w[0], cluster: w[1] as u16 as i16, bsp: (w[1] >> 16) as u16 as i16 }
    }

    /// `249c20`.
    pub fn thunk_structure_get_cluster_ai_deafening<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move { Ret::al(super::structure_get_cluster_ai_deafening(cx, args.eax() as i32, args.ecx() as i32)) })
    }

    /// `249d60`.
    pub fn thunk_structure_get_cluster_distance<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move { Ret::float(super::structure_get_cluster_distance(cx, args.eax() as i32, args.ecx() as i32)) })
    }

    /// `25a130`.
    pub fn thunk_cs_directmovement_update_facing<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::cs_directmovement_update_facing(cx, Handle::from_raw(args.eax()), args.ecx(), args.edx()).await;
            Ret::none()
        })
    }

    /// `25aa10`.
    pub fn thunk_cs_handle_deleted_object<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::cs_handle_deleted_object(cx, Handle::from_raw(args.eax()), args.stack(0));
            Ret::none()
        })
    }

    /// `25aba0`.
    pub fn thunk_actor_stimulus_clear<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::actor_stimulus_clear(cx, Handle::from_raw(args.eax()));
            Ret::none()
        })
    }

    /// `25ac00`.
    pub fn thunk_stimuli_refresh<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::stimuli_refresh(cx, args.eax(), Handle::from_raw(args.ebx())).await;
            Ret::none()
        })
    }

    /// `25bba0`.
    pub fn thunk_actor_stimulus_bumped<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::actor_stimulus_bumped(cx, Handle::from_raw(args.eax()), args.stack(0));
            Ret::none()
        })
    }

    /// `25bc20`.
    pub fn thunk_actor_stimulus_environmental_noise<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::actor_stimulus_environmental_noise(cx, Handle::from_raw(args.eax()), args.stack(0));
            Ret::none()
        })
    }

    /// `25bcb0`.
    pub fn thunk_actor_stimulus_weapon_detonation<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::actor_stimulus_weapon_detonation(cx, args.eax(), Handle::from_raw(args.ecx())).await;
            Ret::none()
        })
    }

    /// `25bcf0`.
    pub fn thunk_actor_stimulus_heard_shooting<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::actor_stimulus_heard_shooting(cx, args.ecx(), args.edx(), Handle::from_raw(args.stack(0))).await;
            Ret::none()
        })
    }

    /// `25bf10`.
    pub fn thunk_actor_stimulus_prop_just_killed<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::actor_stimulus_prop_just_killed(cx, Handle::from_raw(args.eax()), args.edx(), Handle::from_raw(args.stack(0))).await;
            Ret::none()
        })
    }

    /// `25c3e0`.
    pub fn thunk_prop_initialize_state<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::prop_initialize_state(cx, args.eax());
            Ret::none()
        })
    }

    /// `25c440`.
    pub fn thunk_prop_initialize_view<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::prop_initialize_view(cx, args.eax());
            Ret::none()
        })
    }

    /// `25c9d0`.
    pub fn thunk_prop_get_visibility<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            let (p, e) = (point(cx, args.stack(2)), eye(cx, args.stack(3)));
            let r = super::prop_get_visibility(cx, args.eax(), args.ebx() as u8 != 0, Handle::from_raw(args.stack(0)), args.stack(1), p, &e, args.stack(4)).await;
            Ret::eax(r)
        })
    }

    /// `25cb60`.
    pub fn thunk_prop_get_audibility<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            let (e, p, t) = (eye(cx, args.stack(1)), point(cx, args.stack(2)), location(cx, args.stack(3)));
            let r = super::prop_get_audibility(cx, args.eax(), args.edx() as u16 as i16, Handle::from_raw(args.stack(0)), &e, p, t, args.stack(4) as u16 as i16).await;
            Ret::eax(u32::from(r))
        })
    }

    /// `25cca0`.
    pub fn thunk_prop_get_ineffability<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move { Ret::eax(super::prop_get_ineffability(cx, args.ecx())) })
    }

    /// `25d420`.
    pub fn thunk_actor_prop_abandon_search<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            super::actor_prop_abandon_search(cx, args.ecx(), args.ebx() as u16 as i16, Handle::from_raw(args.stack(0))).await;
            Ret::none()
        })
    }

    /// The slot of the prop reference record at the guest pointer `at`: retail's `25d610`, `25d970`
    /// and `25da00` take the record itself (`[ecx+0x18]`, `[eax+0x24]`), not its handle, so the
    /// array's data (`[[0x502418]+0x44]`, `0x3c` bytes a record) turns it into the slot the ports
    /// index by. Taking the pointer's low word as a handle reads another record, or none.
    fn record_slot(cx: &mut AiCx<'_>, at: u32) -> u32 {
        let header = cx.mem_u32(crate::guest::at::PROP_REFS);
        let data = cx.mem_u32(header.wrapping_add(0x44));
        at.wrapping_sub(data) / 0x3c
    }

    /// `25d610`.
    pub fn thunk_prop_should_refresh_status<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            let slot = record_slot(cx, args.ecx());
            Ret::al(super::prop_should_refresh_status(cx, slot))
        })
    }

    /// `25d970`.
    pub fn thunk_uninspected_orphan<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            let slot = record_slot(cx, args.eax());
            Ret::al(super::uninspected_orphan(cx, slot))
        })
    }

    /// `25da00`.
    pub fn thunk_pref_inspected_orphan<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            let slot = record_slot(cx, args.eax());
            Ret::eax(u32::from(super::pref_inspected_orphan(cx, slot)))
        })
    }

    /// `263ed0`.
    pub fn thunk_actor_audibility_at_point<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
        Box::pin(async move {
            let (p, e, t) = (point(cx, args.ecx()), eye(cx, args.edx()), location(cx, args.stack(0)));
            let r = super::actor_audibility_at_point(cx, Handle::from_raw(args.eax()), p, &e, t, args.stack(1) as u16 as i16, args.stack(2) as u16 as i16).await;
            Ret::eax(u32::from(r))
        })
    }
}

/// `[0x45dbc0]`: `1.0`.
const ONE: f32 = 1.0;

/// `25dd50` (stack 0 an actor, stack 1 a pointer to the view of `0x69c` bytes, stack 2 a count, stack 3 a pointer to
/// `count` candidate records of `0x78` bytes, written): scores each live candidate (byte `+0x4c`) for the actor in the
/// float at `+0x54`, and may retire it (clear `+0x4c`) when the view's byte `+0x14` is clear.
///
/// A candidate is a firing position: `+0` a pointer to it (its flags word is `+0xe` there), `+4` its reference, `+0xc`
/// its place and `+0x1c` its direction, `+0x4d` a byte set when the position is taken for good, `+0x5a` a byte. In
/// the order retail runs them, for each live candidate:
/// - when `262890` says the reference is one of the actor's own, `+0x4d` is set (and the candidate retired unless
///   `+0x14`);
/// - with the view's `+0x51` set, a candidate within `r + 2.5` of the actor's reference place (`+0x3a0`, `r` the float
///   at `+0x39c`) is inside the actor's own space: the squared distance to the segment (`+0x370` along `+0x388 -
///   +0x370`, `11e000`) is under `[+0x36c]` squared (taken, `+0x4d`), or scores up to `20` by how far outside it is;
///   then when the actor's reach (`+0x394`, `+0x398`) allows, a segment test of the position of the actor
///   (`+0x238`) against the direction (`11e000`, `11e130`) may take it too;
/// - the view's list of discs (count `+0x70`, `16` bytes each from `+0x74`: a radius and a place) adds up to `10` for the
///   nearest disc's closeness;
///
/// then a flags pass (`+0x698`: `4` for a position whose flags hold the mask at `+0x69a`; `+0x5a` with no target:
/// `4`), a facing pass against the unit's place and the object at the actor's target (when `+0x5b`: a weight `+0x60`
/// scaled by how nearly the direction faces the object), and a flat `10` for the candidate whose reference is the
/// view's (`+0x694`, when `+0x692`).
pub async fn pre_evaluator_global(cx: &mut AiCx<'_>, actor: Handle, view: u32, count: i16, entries: u32) {
    const ENTRY: usize = 0x78;
    const SCORE: usize = 0x54;
    let n = usize::try_from(count).unwrap_or(0);
    let mut e = vec![0u8; n * ENTRY];
    if n > 0 {
        cx.mem_read(entries, &mut e);
    }
    let mut s = vec![0u8; 0x69c];
    cx.mem_read(view, &mut s);
    let a: Vec<u8> = cx.actor(actor).bytes.to_vec();
    let af = |o: usize| rdf(&a, o);
    let (target, unit) = (rd32(&a, 0x26c), rd32(&a, 0x18));
    let origin = [af(0x370), af(0x374), af(0x378)];
    let at = [af(0x238), af(0x23c), af(0x240)];
    let dir = [af(0x388) - af(0x370), af(0x38c) - af(0x374), af(0x390) - af(0x378)];
    let add = |e: &mut [u8], b: usize, v: f32| {
        let score = rdf(e, b + SCORE);
        wrf(e, b + SCORE, score + v);
    };

    for i in 0..n {
        let b = i * ENTRY;
        if e[b + 0x4c] == 0 {
            continue;
        }
        if x::ai::actor_firing_position_discarded(cx, actor, rd32(&e, b + 4)).await {
            e[b + 0x4d] = 1;
            if s[0x14] == 0 {
                e[b + 0x4c] = 0;
                continue;
            }
        }
        let pos = [rdf(&e, b + 0xc), rdf(&e, b + 0x10), rdf(&e, b + 0x14)];
        if s[0x51] != 0 {
            let reach = af(0x39c) + 2.5;
            let (dz, dy, dx) = (pos[2] - af(0x3a8), pos[1] - af(0x3a4), pos[0] - af(0x3a0));
            let near = (dz * dz + dy * dy) + dx * dx;
            if reach * reach > near {
                let d2 = if f25dd50_segment(dir) {
                    x::math::point_to_line_distance_squared3d(cx, dir, origin, pos).await
                } else {
                    f25dd50_apart(origin, pos)
                };
                let ra = af(0x36c);
                let more = if ra * ra > d2 {
                    e[b + 0x4d] = 1;
                    if s[0x14] == 0 {
                        e[b + 0x4c] = 0;
                        continue;
                    }
                    0.0
                } else if (ra + 2.5) * (ra + 2.5) > d2 {
                    f25dd50_outside(d2, ra)
                } else {
                    20.0
                };
                add(&mut e, b, more);
            }
            let top = af(0x39c) + 3.0;
            if top * top > af(0x398) && af(0x394) > af(0x36c) {
                let ra = af(0x36c);
                if x::math::point_to_line_distance_squared3d(cx, dir, origin, at).await > ra * ra {
                    let v = [rdf(&e, b + 0x1c) * 3.0, rdf(&e, b + 0x20) * 3.0, rdf(&e, b + 0x24) * 3.0];
                    if (v[2] * v[2] + v[1] * v[1]) + v[0] * v[0] > 1e-4f32 {
                        let apart = x::math::vector_to_line_distance_squared3d(cx, dir, v, origin, at).await;
                        if ra * ra > apart {
                            e[b + 0x4d] = 1;
                            if s[0x14] == 0 {
                                e[b + 0x4c] = 0;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        let discs = rd32(&s, 0x70) as i32;
        if discs > 0 {
            let mut best = ONE;
            for j in 0..discs {
                let o = 0x74 + 16 * usize::from(j as i16 as u16);
                let radius = rdf(&s, o);
                let mut v = f32::MAX;
                if radius > 0.0 {
                    let (dx, dy, dz) = (rdf(&s, o + 4) - pos[0], rdf(&s, o + 8) - pos[1], rdf(&s, o + 12) - pos[2]);
                    v = ((dz * dz + dy * dy) + dx * dx) / (radius * radius);
                }
                if best > v {
                    best = v;
                }
            }
            let more = if ONE > best { f25dd50_closeness(best) } else { 10.0 };
            add(&mut e, b, more);
        }
    }

    for i in 0..n {
        let b = i * ENTRY;
        if e[b + 0x4c] == 0 {
            continue;
        }
        if s[0x698] != 0 {
            let mut word = [0u8; 2];
            cx.mem_read(rd32(&e, b).wrapping_add(0xe), &mut word);
            let flags = i16::from_le_bytes(word);
            let mask = rd16(&s, 0x69a) as i16;
            if mask & flags == flags {
                add(&mut e, b, 4.0);
            }
        }
        if e[b + 0x5a] != 0 && target == NONE {
            add(&mut e, b, 4.0);
        }
    }

    if s[0x5b] != 0 && n > 0 {
        let object = if target == NONE { unit } else { target };
        let upos = x::obj::object_get_origin(cx, unit).await;
        let o = |off: u32| l2::body_f32(cx, object, off);
        let facing = [o(0x70), o(0x74), o(0x78)];
        let speed = [o(0x88), o(0x8c), o(0x90)];
        for i in 0..n {
            let b = i * ENTRY;
            if e[b + 0x4c] == 0 {
                continue;
            }
            let (dx, dy, dz) = (rdf(&e, b + 0xc) - upos[0], rdf(&e, b + 0x10) - upos[1], rdf(&e, b + 0x14) - upos[2]);
            let d2 = (dx * dx + dz * dz) + dy * dy;
            if 1e-4f32 > d2.abs() || !(900.0 > d2) {
                continue;
            }
            let c = f25dd50_cosine([dx, dy, dz], facing, d2);
            let still = (speed[0] * speed[0] + speed[1] * speed[1]) + speed[2] * speed[2];
            if (s[0x5c] != 0 || still > 6.25) && 64.0 > d2 && f32::from_bits(0x3f35_04f3) > c {
                e[b + 0x4d] = 1;
                if s[0x14] == 0 {
                    e[b + 0x4c] = 0;
                    continue;
                }
            }
            let mut w = rdf(&s, 0x60);
            w = if w > 0.0 { w * 0.5 } else { 5.0 };
            if 0.0 > c {
                w -= -(w * c);
            } else if c > f32::from_bits(0x3f5d_b3d7) {
                w *= (c - f32::from_bits(0x3f5d_b3d7)) * f32::from_bits(0x40ee_d9ea) + ONE;
            }
            add(&mut e, b, w);
        }
    }

    if s[0x692] != 0 {
        for i in 0..n {
            let b = i * ENTRY;
            if rd32(&e, b + 4) == rd32(&s, 0x694) && e[b + 0x4c] != 0 {
                add(&mut e, b, 10.0);
            }
        }
    }
    if n > 0 {
        cx.mem_write(entries, &e);
    }
}

/// `25dd50`: whether the segment's vector is longer than nothing: `sqrt(z*z + y*y + x*x)` on the x87 is above zero.
fn f25dd50_segment(v: [f32; 3]) -> bool {
    let x = fp::x87();
    let l = |f: f32| fp::ld(&x, f);
    let root = x.sqrt(x.add(x.add(x.mul(l(v[2]), l(v[2])), x.mul(l(v[1]), l(v[1]))), x.mul(l(v[0]), l(v[0]))));
    fp::above(&x, root, l(0.0))
}

/// `25dd50`: the squared distance between two places on the x87, `dz*dz + dy*dy + dx*dx` of `a - b`, stored as a float.
fn f25dd50_apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    let x = fp::x87();
    let l = |f: f32| fp::ld(&x, f);
    let (dx, dy, dz) = (x.sub(l(a[0]), l(b[0])), x.sub(l(a[1]), l(b[1])), x.sub(l(a[2]), l(b[2])));
    f32::from_bits(x.store32(x.add(x.add(x.mul(dz, dz), x.mul(dy, dy)), x.mul(dx, dx))))
}

/// `25dd50`: `(sqrt(d2) - r) * 8` on the x87, stored as a float.
fn f25dd50_outside(d2: f32, r: f32) -> f32 {
    let x = fp::x87();
    let l = |f: f32| fp::ld(&x, f);
    f32::from_bits(x.store32(x.mul(x.sub(x.sqrt(l(d2)), l(r)), l(8.0))))
}

/// `25dd50`: `sqrt(best) * 10` on the x87, stored as a float.
fn f25dd50_closeness(best: f32) -> f32 {
    let x = fp::x87();
    let l = |f: f32| fp::ld(&x, f);
    f32::from_bits(x.store32(x.mul(x.sqrt(l(best)), l(10.0))))
}

/// `25dd50`: `(dz*f.z + dy*f.y + dx*f.x) / sqrt(d2)` on the x87, stored as a float.
fn f25dd50_cosine(d: [f32; 3], f: [f32; 3], d2: f32) -> f32 {
    let x = fp::x87();
    let l = |v: f32| fp::ld(&x, v);
    let dot = x.add(x.add(x.mul(l(d[2]), l(f[2])), x.mul(l(d[1]), l(f[1]))), x.mul(l(d[0]), l(f[0])));
    f32::from_bits(x.store32(x.div(dot, x.sqrt(l(d2)))))
}
