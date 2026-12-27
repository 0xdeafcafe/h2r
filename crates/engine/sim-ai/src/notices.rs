//! The notices (lane 1): player slots and the unit-side entries `1c9500` to `1ca9f0`,
//! and the level's init of the AI (`1c79f6`, `1c8010`). The two functions of lane 6's window that walk
//! the player slots for the units and the behaviours (`1b8d80`, `1bbcc0`) are here with the slots' other
//! walkers: each walks every slot of the store (`Limits::player_slots`), where retail walks its block's two.

use sim_world::{Handle, Pool};

use crate::cx::AiCx;
use crate::foreign;
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::records::AiGlobals;
use crate::store::name;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1b8d80, "notices::unit_seat_disallowed"),
    (0x1bbcc0, "notices::ai_player_handle_vehicle_exit"),
    (0x1c79f6, "notices::f1c79f6"),
    (0x1c8010, "notices::ai_globals_initialize_for_new_map"),
    (0x1c80f0, "notices::ai_player_state_create"),
    (0x1c8150, "notices::ai_player_index_get"),
    (0x1c8180, "notices::ai_player_state_get"),
    (0x1c9c80, "notices::ai_handle_damage"),
    (0x1c9500, "notices::ai_try_vehicle_eviction"),
    (0x1c95d0, "notices::ai_handle_death"),
    (0x1c9a00, "notices::ai_update_team_status"),
    (0x1c9580, "notices::ai_get_unit_responsible_for_damage"),
    (0x1ca2d0, "notices::actor_endangering_player"),
    (0x1ca630, "notices::ai_enemies_can_see_player"),
    (0x1ca670, "notices::ai_enemies_attacking_player"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[
    Entry::new(0x1ca2d0, Sig::new(&[], 1, RetKind::Eax), thunk_actor_endangering_player).replaces_guest(),
    Entry::new(0x1ca630, Sig::new(&[], 1, RetKind::Al), thunk_ai_enemies_can_see_player).replaces_guest(),
    Entry::new(0x1ca670, Sig::new(&[], 0, RetKind::Al), thunk_ai_enemies_attacking_player),
    Entry::new(0x1c9500, Sig::new(&[Reg::Ecx], 2, RetKind::Al), thunk_ai_try_vehicle_eviction).replaces_guest(),
    Entry::new(0x1c95d0, Sig::new(&[], 4, RetKind::None), thunk_ai_handle_death).replaces_guest(),
    Entry::new(0x1c9a00, Sig::new(&[], 0, RetKind::None), thunk_ai_update_team_status).replaces_guest(),
    Entry::new(0x1c9c80, Sig::new(&[Reg::Eax, Reg::Edx], 4, RetKind::None), thunk_ai_handle_damage).replaces_guest(),
    // The player slots past the guest's two: every function that walks the slots for a lifted caller.
    Entry::new(0x1c8010, Sig::new(&[], 0, RetKind::None), thunk_ai_globals_initialize_for_new_map).replaces_guest().reads_no_tags().reads_only_engine_mode(),
    Entry::new(0x1c80f0, Sig::new(&[Reg::Esi], 0, RetKind::None), thunk_ai_player_state_create).replaces_guest().reads_no_tags().reads_only_engine_mode(),
    Entry::new(0x1b8d80, Sig::new(&[Reg::Eax, Reg::Ebx], 2, RetKind::Al), thunk_unit_seat_disallowed).replaces_guest().reads_no_tags(),
    Entry::new(0x1bbcc0, Sig::new(&[Reg::Eax, Reg::Ecx], 1, RetKind::None), thunk_ai_player_handle_vehicle_exit).replaces_guest().reads_no_tags(),
    // The slot lookups: every lifted caller finds any player's slot (`slot_address`).
    Entry::new(0x1c8150, Sig::new(&[Reg::Edx], 0, RetKind::Eax), thunk_ai_player_index_get).replaces_guest().reads_no_tags().reads_no_game(),
    Entry::new(0x1c8180, Sig::new(&[Reg::Ebx], 0, RetKind::Eax), thunk_ai_player_state_get).replaces_guest().reads_no_tags().reads_no_game(),
];

/// `1c8150`'s `eax`: the slot's index, or `0x0000ffff` for none (`mov ax, si` over the loop's count).
fn thunk_ai_player_index_get<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move { Ret::eax(u32::from(ai_player_index_get(cx, args.edx()) as u16)) })
}

/// `1c8180`'s `eax`: the slot's guest address, 0 for none.
fn thunk_ai_player_state_get<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        let slot = ai_player_state_get(cx, args.ebx());
        Ret::eax(slot_address(cx, slot))
    })
}

type Fut<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// `1c8010`.
fn thunk_ai_globals_initialize_for_new_map<'a>(cx: &'a mut AiCx<'_>, _: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        ai_globals_initialize_for_new_map(cx);
        Ret::none()
    })
}

/// `1c80f0`.
fn thunk_ai_player_state_create<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        ai_player_state_create(cx, args.esi());
        Ret::none()
    })
}

/// `1b8d80`.
fn thunk_unit_seat_disallowed<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        let (actor, seat) = (Handle::from_raw(args.eax()), args.ebx() as u16 as i16);
        Ret::al(unit_seat_disallowed(cx, actor, seat, args.stack(0), args.stack(1) as u8 != 0).await)
    })
}

/// `1bbcc0`.
fn thunk_ai_player_handle_vehicle_exit<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        ai_player_handle_vehicle_exit(cx, args.eax(), args.ecx(), args.stack(0) as u16 as i16).await;
        Ret::none()
    })
}

/// `1c9500`.
fn thunk_ai_try_vehicle_eviction<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move { Ret::al(ai_try_vehicle_eviction(cx, args.ecx(), Handle::from_raw(args.stack(0)), args.stack(1) as u8 != 0).await) })
}

/// `1c95d0`.
fn thunk_ai_handle_death<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        ai_handle_death(cx, args.stack(0), args.stack(1), args.stack(2) as u16 as i16, args.stack_f32(3)).await;
        Ret::none()
    })
}

/// `1c9a00`.
fn thunk_ai_update_team_status<'a>(cx: &'a mut AiCx<'_>, _: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        ai_update_team_status(cx).await;
        Ret::none()
    })
}

/// `1c9c80`.
fn thunk_ai_handle_damage<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        ai_handle_damage(cx, args.eax(), args.edx(), args.stack(0) as u16 as i16, args.stack_f32(1), args.stack(2), args.stack(3) as u8 != 0).await;
        Ret::none()
    })
}

/// `1ca2d0`.
fn thunk_actor_endangering_player<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>> {
    Box::pin(async move { Ret::eax(actor_endangering_player(cx, args.stack(0) as u8 != 0).await) })
}

/// The out word is a guest pointer (stack 0): read, handed to the port, and written back only when
/// the function found an actor, as the guest writes it.
/// `1ca630`.
fn thunk_ai_enemies_can_see_player<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>> {
    Box::pin(async move {
        let at = args.stack(0);
        let mut out = cx.mem_u32(at);
        let found = ai_enemies_can_see_player(cx, &mut out).await;
        if found {
            cx.set_mem_u32(at, out);
        }
        Ret::al(found)
    })
}

/// `1ca670`.
fn thunk_ai_enemies_attacking_player<'a>(cx: &'a mut AiCx<'_>, _: &'a Args) -> std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>> {
    Box::pin(async move { Ret::al(ai_enemies_attacking_player(cx).await) })
}

/// `datum_make_valid` then `datum_delete_all` (`16b7a0`): the array is valid and empty, its next
/// salt seeded again from `name`.
fn delete_all<T>(pool: &mut Pool<T>, name: u16) {
    pool.set_valid(true);
    pool.reset(name);
}

/// `1c79f6`: the AI's reset for a level: the globals are set to their level defaults (`1c8010`),
/// every array is emptied, the swarm, flock and script globals zeroed, and the AI enabled.
pub async fn f1c79f6(cx: &mut AiCx<'_>) {
    ai_globals_initialize_for_new_map(cx);
    delete_all(&mut cx.ai.actors, name::ACTOR);
    // `13e210`: the sight cache is emptied; here it is the store's own.
    cx.ai.sight_cache = crate::records::SightCache::default();
    delete_all(&mut cx.ai.swarms, name::SWARM);
    delete_all(&mut cx.ai.props, name::PROP);
    delete_all(&mut cx.ai.prop_refs, name::PROP);
    delete_all(&mut cx.ai.tracks, name::TRACK);
    crate::x::ai::squads_initialize_for_new_map(cx).await;
    cx.ai.swarm_globals = crate::records::SwarmGlobals::default();
    delete_all(&mut cx.ai.clumps, name::CLUMP);
    delete_all(&mut cx.ai.joints, name::JOINT);
    delete_all(&mut cx.ai.firing_sets, name::FIRING_SET);
    delete_all(&mut cx.ai.command_scripts, name::COMMAND_SCRIPT);
    delete_all(&mut cx.ai.cs_records, name::JOINT);
    cx.ai.cs_context.set_third(NONE);
    cx.ai.cs_context.set_fourth(NONE);
    crate::x::ai::ai_dialogue_initialize_for_new_map(cx).await;
    cx.ai.flock_globals = crate::records::FlockGlobals::default();
    delete_all(&mut cx.ai.flocks, name::FLOCK);
    crate::flocks::gravemind_initialize_for_new_map(&mut cx.ai.script_globals);
    // The globals' words `+0x3c` to `+0x340` are zero, and the update is enabled.
    let g = &mut cx.ai.globals;
    for i in 0x3c..0x340 {
        g.bytes[i] = 0;
    }
    g.set_enabled(1);
}

/// `1c8010`: the AI's level defaults: the globals zero but for the flags and the none handles
/// the level starts with, the player slots empty, and each player of the players array added (`1c80f0`).
pub fn ai_globals_initialize_for_new_map(cx: &mut AiCx) {
    cx.ai.globals = AiGlobals::default();
    {
        let g = &mut cx.ai.globals;
        g.set_on(1);
        g.set_ran(1);
        g.set_o14(NONE);
        g.set_o340(1);
        g.set_o20(1);
        g.set_o364(NONE);
        g.set_o36c(NONE);
        g.set_pairs([NONE; 6]);
    }
    for i in 0..cx.ai.player_slot_count() {
        let mut s = cx.ai.player_slot(i);
        s.set_player(NONE);
        s.set_near_object(NONE);
        s.set_near_timer(0);
        cx.ai.set_player_slot(i, &s);
    }
    let players: Vec<sim_world::Handle> = cx.players.players.iter().map(|(h, _)| h).collect();
    for h in players {
        ai_player_state_create(cx, h.raw());
    }
}

/// `1c80f0` (`esi` a player handle): in a game whose engine mode is 1, the player takes the first
/// player slot that holds none, with nothing noticed near it. Retail looks at its block's two
/// (`mov edi, 2`); here every slot of the store, so a third player and on take slots 2 and up, and
/// slots of the store's own whose player has left are emptied first ([`forget_departed_players`]).
pub fn ai_player_state_create(cx: &mut AiCx, player: u32) {
    if cx.engine_mode() != 1 {
        return;
    }
    forget_departed_players(cx);
    for i in 0..cx.ai.player_slot_count() {
        let mut s = cx.ai.player_slot(i);
        if s.player() == NONE {
            s = crate::records::PlayerSlot::default();
            s.set_player(player);
            s.set_near_object(NONE);
            s.set_near_word(-1);
            s.set_near_timer(0);
            cx.ai.set_player_slot(i, &s);
            return;
        }
    }
}

/// The AI part of the players' delete `14c540` and of each side of the swap `14c320`: each slot of
/// `slots` that holds `player` holds none, its other words kept (`mov dword [eax], -1`). True when a
/// slot changed. Retail does it to its block's two in a game whose engine mode is 1; the lifted bodies
/// still do that, and their hooks (`sim-bridge`'s `sim_ai_entries`) run this over the slots past the two
/// in their home ([`crate::guest::forget_player_at_home`]), so a delete or swap of any player empties
/// its slot when retail empties the first two.
pub fn forget_player(slots: &mut [crate::records::PlayerSlot], player: u32) -> bool {
    let mut changed = false;
    for s in slots.iter_mut().filter(|s| s.player() == player) {
        s.set_player(NONE);
        changed = true;
    }
    changed
}

/// The store's own player slots (2 and up) whose player has left the players array take none for
/// their player. The players' delete `14c540` and swap `14c320` empty them as they empty the guest's
/// two ([`forget_player`]); this catches a player that left by another path (and the store of a
/// harness, which has no home for them). The guest's two are left to the lifted bodies, so a game of
/// one or two players is untouched.
pub fn forget_departed_players(cx: &mut AiCx) {
    for k in 0..cx.ai.more_player_slots.len() {
        let player = cx.ai.more_player_slots[k].player();
        if player == NONE {
            continue;
        }
        let live = cx.players.players.handle_at(player as u16).is_some_and(|h| h.raw() == player);
        if !live {
            cx.ai.more_player_slots[k].set_player(NONE);
        }
    }
}

/// `1c9500` (`ecx` an object, stdcall: `actor`, `flag`): whether the object is a unit driven by
/// an actor of another team (`1df560`); with `flag`, that actor is also told of this one (`25c050`).
pub async fn ai_try_vehicle_eviction(cx: &mut AiCx<'_>, object: u32, actor: Handle, flag: bool) -> bool {
    if object == NONE {
        return false;
    }
    let (link, other_team) = {
        let body = cx.obj(object);
        (body.field(foreign::UNIT_ACTOR_13C), body.field(foreign::UNIT_TEAM_138))
    };
    if link == NONE {
        return false;
    }
    let team = cx.actor(actor).team();
    if crate::x::game::game_team_is_enemy(cx, team, other_team).await {
        return false;
    }
    if flag {
        crate::x::ai::actor_stimulus_vehicle_eviction(cx, link, actor).await;
    }
    true
}

/// `1c9580` (`edi` an object, `flag` on the stack): the object that carries it (a unit's driver,
/// or its vehicle with `flag`: `+0x24c`, else `+0x248`), the object itself when nothing carries it,
/// none for a non-unit.
pub async fn ai_get_unit_responsible_for_damage(cx: &mut AiCx<'_>, object: u32, flag: bool) -> u32 {
    if object == NONE {
        return NONE;
    }
    if !crate::x::obj::object_try_and_get_and_verify_type(cx, Handle::from_raw(object), 3).await {
        return NONE;
    }
    let body = cx.obj(object);
    if flag {
        let v = body.field(foreign::VEHICLE_24C);
        if v != NONE {
            return v;
        }
    }
    let carrier = body.field(foreign::VEHICLE_CARRIER);
    if carrier == NONE { object } else { carrier }
}

/// `1c95d0` (stdcall: `object`, `source`, `kind`, `amount`): a unit has been hurt by `source` (the damage
/// notice): when the unit's actor and the source's carrier are on teams in relation, a notice goes to
/// the unit (`20ba60`), the unit's actor is told (`1fbac0`) and the actor's clump raises the carrier's
/// prop by `amount` (at most 1).
pub async fn ai_handle_death(cx: &mut AiCx<'_>, object: u32, source: u32, kind: i16, amount: f32) {
    if cx.ai.globals.enabled() == 0 {
        return;
    }
    let (owner, link) = {
        let body = cx.obj(object);
        (body.field(foreign::BODY_12C_WORD), body.field(foreign::UNIT_ACTOR_13C))
    };
    if owner == NONE && link == NONE {
        return;
    }
    let carrier = ai_get_unit_responsible_for_damage(cx, source, kind != 9).await;
    let mut notice: Option<[u32; 3]> = None;
    'pick: {
        if owner == NONE || carrier == NONE {
            break 'pick;
        }
        let actor = Handle::from_raw(owner);
        let obj_team: i16 = cx.obj(object).field(foreign::UNIT_TEAM_138);
        let carrier_team: i16 = cx.obj(carrier).field(foreign::UNIT_TEAM_138);
        if obj_team == carrier_team {
            break 'pick;
        }
        if !crate::actors::game_team_is_ally(cx, obj_team, carrier_team).await {
            break 'pick;
        }
        let clump = cx.actor(actor).clump();
        let (mut cl, mut dl) = (false, true);
        if clump != NONE {
            cl = crate::slot!(cx.ai, clumps, clump).o26() < 3;
        }
        match kind {
            3 => {
                if !cl {
                    dl = false;
                }
                cl = false;
                if !dl {
                    break 'pick;
                }
            }
            4 | 9
                if !cl => {
                    break 'pick;
                }
            _ => {}
        }
        notice = Some([
            1,
            NONE,
            (u32::from(obj_team as u16) << 16) | u32::from(carrier_team as u16),
        ]);
        let _ = cl;
    }
    crate::x::ai::ai_dialogue_queue_handle_unit_death(cx, Handle::from_raw(object)).await;
    if cx.obj(object).field(foreign::UNIT_ACTOR_13C) != NONE {
        crate::x::ai::ai_dialogue_queue_obsess(cx, Handle::from_raw(object)).await;
    }
    crate::x::ai::ai_dialogue_event(cx, 0, Handle::from_raw(object), carrier, NONE, kind, notice).await;
    let owner = cx.obj(object).field(foreign::BODY_12C_WORD);
    if owner == NONE {
        return;
    }
    let actor = Handle::from_raw(owner);
    crate::x::ai::handle_sound(cx, actor, Handle::from_raw(object), 1, 1, [0x0001_0000, 6, NONE, 0, 0, 0]).await;
    let clump = cx.actor(actor).clump();
    if clump == NONE {
        return;
    }
    let prop = crate::x::ai::clump_get_clump_prop(cx, clump, carrier).await;
    if prop == NONE {
        return;
    }
    let add = if amount > 1.0 { 1.0 } else { amount };
    let p = crate::slot_mut!(cx.ai, props, prop);
    p.set_o2c(p.o2c() + add);
}

/// `1c9a00`: each active actor refreshes the props it holds references to: the team of the prop's object,
/// whether the actor's team is hostile to it (`1df560`) and its other relation (`1df5d0`), and the
/// reference's track gets `265d30`'s value.
pub async fn ai_update_team_status(cx: &mut AiCx<'_>) {
    let mut it = crate::actors::ActorIter::new(true);
    while let Some(a) = crate::actors::actor_iterator_next(cx, &mut it) {
        let team = cx.actor(a).team();
        let mut pr = cx.actor(a).prop_refs();
        while pr != NONE {
            let (prop, object, next, track) = {
                let r = crate::slot!(cx.ai, prop_refs, pr);
                (r.prop(), r.object(), r.next(), r.track())
            };
            let object_team: i16 = cx.obj(object).field(foreign::UNIT_TEAM_138);
            {
                let hostile = crate::x::game::game_team_is_enemy(cx, team, object_team).await;
                let other = crate::actors::game_team_is_ally(cx, team, object_team).await;
                let p = crate::slot_mut!(cx.ai, props, prop);
                p.set_team(object_team);
                p.set_o23(u8::from(hostile));
                p.set_o24(u8::from(other));
            }
            if track != NONE {
                let value = crate::x::ai::actor_compute_prop_target_weight(cx, a, Handle::from_raw(pr)).await;
                crate::slot_mut!(cx.ai, tracks, track).set_o_ac(value);
            }
            pr = next;
        }
    }
}

/// `1c8150` (`edx` a player handle): the index of the player's slot, -1 when it has none. Retail
/// looks at its block's two (`cmp eax, 2`); here every slot of the store. Its lifted callers use the
/// index as a word: `1bbf40` compares it with the actor's `+0x31c`, `264940` stores it in the actor's
/// `+0x310`, whose one reader that indexes the block with it (`266640`, ported) bounds it first
/// (`26692d`: `cmp ax, 2`), so an index of 2 to 15 stays in bounds.
pub fn ai_player_index_get(cx: &mut AiCx, player: u32) -> i16 {
    match ai_player_state_get(cx, player) {
        Some(i) => i as i16,
        None => -1,
    }
}

/// `1c8180` (`ebx` a player handle): the index of the player's slot, none when it has none. Retail
/// looks at its block's two (`cmp ecx, 2`) and answers the slot's address; here every slot of the
/// store, by index ([`slot_address`] is the address its entry answers).
pub fn ai_player_state_get(cx: &mut AiCx, player: u32) -> Option<usize> {
    (0..cx.ai.player_slot_count()).find(|&i| cx.ai.player_slot(i).player() == player)
}

/// The guest address of player slot `slot`, as `1c8180` answers it: 0 for none, slots 0 and 1 in the
/// guest's block (`[0x4f55cc] + i * 0x1c`, retail's answer), the rest in their home
/// ([`crate::guest::home_slot_at`]), which every crossing mirrors. A lifted caller reads and
/// writes the slot through it (`1bbc00`, `1bbf40`, `1fbac0` and the lifted copies of `267770`,
/// `267c50`, `26ba60`). A slot with no home (none mapped, or past it) is a gap that answers 0, no
/// slot, as retail answers a third player.
pub fn slot_address(cx: &mut AiCx, slot: Option<usize>) -> u32 {
    slot_address_at(cx, slot, crate::guest::more_player_slots_home())
}

/// [`slot_address`] with the home at `home`.
pub fn slot_address_at(cx: &mut AiCx, slot: Option<usize>, home: u32) -> u32 {
    use crate::records::{GUEST_PLAYER_SLOTS, PlayerSlot};
    let Some(i) = slot else { return 0 };
    if i < GUEST_PLAYER_SLOTS {
        return cx.mem_u32(crate::guest::at::PLAYER_SLOTS).wrapping_add((i * PlayerSlot::SIZE) as u32);
    }
    match crate::guest::home_slot_at(home, i) {
        Some(at) => at,
        None => crate::gap!(0, "a player slot past the guest's two with no home in guest memory", 0x1c8180u32),
    }
}

/// `[0x4e0300]`: the object array (`+0x44` the headers, 12 bytes each).
const OBJECTS: u32 = 0x004e_0300;

/// `1b8d80` (`eax` an actor, `bx` a seat; stdcall: `object`, `flag`; `AI_SEAT_HELD`): whether the seat
/// `seat` of `object` is held against the actor. A vehicle (header type 1) holds a seat whose bit is set in
/// its `+0x3b0`, or in its `+0x3b4` when `flag` is clear. Then, when the actor's team is the players' (mode 1:
/// its pair bit with team 1, `bfe60`; mode 2: not `15e020`'s answer; else team 1), a player slot that
/// holds a player and was last noticed near this seat of this object with ticks left holds it. Last, the
/// actor holds it itself while its `+0x2f2` counts and its `+0x2e8`, `+0x2ec` name the seat.
///
/// Retail looks at its block's two slots (`1b8e7a`: `cmp cx, 2`); here every slot of the store, so a
/// third player's seat is held as the first two's are.
pub async fn unit_seat_disallowed(cx: &mut AiCx<'_>, actor: Handle, seat: i16, object: u32, flag: bool) -> bool {
    let (kind, body_addr) = {
        let o = cx.obj(object);
        (o.kind, o.body_addr)
    };
    // `eax` as the team's call finds it: the body's address for a vehicle, else the header's.
    let held_eax = if kind == 1 {
        if (0..0x20).contains(&seat) {
            let bit = 1u32 << seat;
            if crate::l2::body_u32(cx, object, 0x3b0) & bit != 0 {
                return true;
            }
            if !flag && crate::l2::body_u32(cx, object, 0x3b4) & bit != 0 {
                return true;
            }
        }
        body_addr
    } else {
        let array = cx.mem_u32(OBJECTS);
        let headers = cx.mem_u32(array.wrapping_add(0x44));
        headers.wrapping_add((object & 0xffff) * 12)
    };
    let team = cx.actor(actor).team();
    if team != -1 {
        let players_side = match cx.engine_mode() {
            1 => (0..16).contains(&team) && crate::x::game::fbfe60(cx, i32::from(team) * 16 + 1),
            2 => !crate::x::game::game_engine_team_is_enemy(cx, (held_eax & 0xffff_0000) | u32::from(team as u16), 1u32).await,
            _ => team == 1,
        };
        if players_side {
            for i in 0..cx.ai.player_slot_count() {
                let s = cx.ai.player_slot(i);
                if s.player() != NONE && s.near_object() == object && s.near_word() == seat && s.near_timer() > 0 {
                    return true;
                }
            }
        }
    }
    let a = cx.actor(actor);
    a.o2f2() as i16 > 0 && a.o2e8() == object && a.o2ec() == seat
}

/// `1bbcc0` (`eax` an object, `ecx` a player; stdcall: `seat`; `AI_PLAYER_SEAT_NOTICE`): a player has
/// taken the seat `seat` of `object` (the units' `eaaa5`). With the AI enabled and the player in a slot,
/// the slot notes the object and the seat for ten seconds of ticks, and the actor of every unit the
/// object carries (`d0620`, `d0690`) faces that slot (`+0x31c`) for two seconds (`+0x31e`), its lost count
/// (`+0x320`) zero.
///
/// Retail looks at its block's two slots (`1bbcf8`: `cmp ecx, 2`, and the address `1c8180` answers); here
/// every slot of the store.
pub async fn ai_player_handle_vehicle_exit(cx: &mut AiCx<'_>, object: u32, player: u32, seat: i16) {
    if cx.ai.globals.enabled() == 0 {
        return;
    }
    let Some(i) = ai_player_state_get(cx, player) else { return };
    let rate = f32::from(cx.tick.rate_hz as i16);
    let fpu = crate::fp::x87();
    // `cvtsi2ss`, `mulss` by `[0x45dc00]` (10.0), then `fld` and `fistp` at the game's rounding.
    let ticks = fpu.fist32(crate::fp::ld(&fpu, rate * 10.0)) as i16;
    let mut s = cx.ai.player_slot(i);
    s.set_near_object(object);
    s.set_near_word(seat);
    s.set_near_timer(ticks);
    cx.ai.set_player_slot(i, &s);
    let mut walk = crate::x::unit::fd0620(cx, object).await;
    if !crate::x::unit::fd0690(cx, &mut walk).await {
        return;
    }
    loop {
        let link = crate::l2::body_u32(cx, walk[4], 0x12c);
        if link != NONE {
            // `[0x45dc0c]` (2.0).
            let facing = fpu.fist32(crate::fp::ld(&fpu, f32::from(cx.tick.rate_hz as i16) * 2.0)) as i16;
            let a = cx.actor_mut(Handle::from_raw(link));
            a.set_o31c(i as i16);
            a.set_o31e(facing);
            a.set_o320(0);
        }
        if !crate::x::unit::fd0690(cx, &mut walk).await {
            return;
        }
    }
}

/// `1c9c80` (`eax` the hurt object, `edx` the source; stdcall: `kind`, `amount`, `a`, `b`): a unit
/// has been hurt by `source` for at least the least amount: the carrier's actor raises its prop of
/// the object and the track, a player's slot notes the tick, and the object's actor is told (`1e2570`).
pub async fn ai_handle_damage(cx: &mut AiCx<'_>, object: u32, source: u32, kind: i16, amount: f32, a: u32, b: bool) {
    if cx.ai.globals.enabled() == 0 {
        return;
    }
    // `[0x45dbd8]` is 0.0.
    if amount < 0.0 {
        return;
    }
    let carrier = ai_get_unit_responsible_for_damage(cx, source, kind != 9).await;
    let have_carrier = carrier != NONE;
    let carrier_actor = if have_carrier { cx.obj(carrier).field(foreign::BODY_12C_WORD) } else { NONE };
    if have_carrier && carrier_actor != NONE {
        let r = crate::x::ai::prop_ref_get_acknowledged_by_object_index(cx, carrier_actor, object).await;
        if r != NONE {
            let prop = crate::slot!(cx.ai, prop_refs, r).prop();
            if let Some(t) = crate::x::ai::f25d740(cx, Handle::from_raw(r)) {
                let tr = crate::slot_mut!(cx.ai, tracks, t);
                tr.set_o54(tr.o54() + 0.2);
            }
            let p = crate::slot_mut!(cx.ai, props, prop);
            p.set_o28(amount + p.o28());
        }
        let link = cx.obj(carrier).field(foreign::UNIT_ACTOR_13C);
        let object_word: i16 = cx.obj(object).field(foreign::OBJECT_1FC);
        if link != NONE && object_word != -1 {
            let object_team: i16 = cx.obj(object).field(foreign::UNIT_TEAM_138);
            let carrier_team: i16 = cx.obj(carrier).field(foreign::UNIT_TEAM_138);
            if !crate::x::game::game_team_is_enemy(cx, carrier_team, object_team).await {
                if let Some(i) = ai_player_state_get(cx, link) {
                    let tick = cx.tick.tick;
                    let parent: u32 = cx.obj(object).field(foreign::OBJECT_14);
                    let value = crate::l2::object_get_root_object(cx, parent);
                    let mut s = cx.ai.player_slot(i);
                    s.set_noticed_at(tick);
                    s.set_noticed_value(value);
                    cx.ai.set_player_slot(i, &s);
                }
            }
        }
    }
    let actor = cx.obj(object).field(foreign::BODY_12C_WORD);
    if actor == NONE {
        return;
    }
    if !b && kind != 1 {
        crate::actors::actor_handle_damage(cx, Handle::from_raw(actor), kind, carrier, amount, a).await;
    }
    if have_carrier {
        let object_team: i16 = cx.obj(object).field(foreign::UNIT_TEAM_138);
        let carrier_team: i16 = cx.obj(carrier).field(foreign::UNIT_TEAM_138);
        crate::x::ai::game_allegiance_provoke(cx, carrier_team, object_team).await;
    }
}

/// The prop in the slot `raw` names (the low word, no salt compare; a free slot as [`crate::slots`]).
#[track_caller]
pub(crate) fn prop_at<'a>(cx: &'a AiCx<'_>, raw: u32) -> &'a crate::records::Prop {
    crate::slot!(cx.ai, props, raw)
}

/// The track in the slot `raw` names (the low word, no salt compare; a free slot as [`crate::slots`]).
#[track_caller]
pub(crate) fn track_at<'a>(cx: &'a AiCx<'_>, raw: u32) -> &'a crate::records::Track {
    crate::slot!(cx.ai, tracks, raw)
}

/// The prop in the slot `raw` names, writable.
#[track_caller]
pub(crate) fn prop_at_mut<'a>(cx: &'a mut AiCx<'_>, raw: u32) -> &'a mut crate::records::Prop {
    crate::slot_mut!(cx.ai, props, raw)
}

/// The track in the slot `raw` names, writable.
#[track_caller]
pub(crate) fn track_at_mut<'a>(cx: &'a mut AiCx<'_>, raw: u32) -> &'a mut crate::records::Track {
    crate::slot_mut!(cx.ai, tracks, raw)
}

/// `1ca2d0` (stdcall: `flag`): the first prop reference, in slot order, whose actor sees its prop
/// as a threat to a player: the prop is a hostile unit with an actor, the holder is active and not
/// held back by a flagged unit, and the object is near or was seen lately. Returns the holder's
/// actor handle, none when no reference qualifies. `flag` also asks that a reference whose value
/// is over 15 be its holder's target.
pub async fn actor_endangering_player(cx: &mut AiCx<'_>, flag: bool) -> u32 {
    let fpu = crate::fp::x87();
    let now = cx.tick.tick as i32;
    let rate = f32::from(cx.tick.rate_hz as i16);
    // Its own x87 per call: a closure holding `&fpu` across an await would
    // make the future not `Send` (`X87` holds a `Cell`).
    let ticks_of = move |scale: f32| {
        let fpu = crate::fp::x87();
        let product = rate * scale;
        fpu.fist32(crate::fp::ld(&fpu, product))
    };
    let mut cursor: i32 = -1;
    loop {
        let from = cursor.wrapping_add(1);
        if from < 0 {
            return NONE;
        }
        let high_water = cx.ai.prop_refs.high_water() as i32;
        let found = if from >= high_water {
            None
        } else {
            (from..high_water).find(|&i| cx.ai.prop_refs.handle_at(i as u16).is_some())
        };
        let Some(i) = found else {
            return NONE;
        };
        let reference = cx.ai.prop_refs.handle_at(i as u16).expect("a slot just found is live");
        cursor = i;
        let (holder, prop_raw, track_raw, object_raw, level, value) = {
            let r = cx.ai.prop_refs.get(reference).expect("live");
            (r.actor(), r.prop(), r.track(), r.object(), r.o24(), r.o28())
        };
        let (seen, hostile, prop_object) = {
            let p = prop_at(cx, prop_raw);
            (p.o25(), p.o23(), p.object())
        };
        if seen == 0 || hostile == 0 {
            continue;
        }
        if cx.obj(prop_object).field(foreign::UNIT_ACTOR_13C) == NONE {
            continue;
        }
        let actor = Handle::from_raw(holder);
        let (inactive, has_other, unit, target, position, word_6fe) = {
            let a = cx.actor(actor);
            (a.active() == 0, a.o7() != 0, a.unit(), a.o338(), a.o238(), a.o6fe())
        };
        let mut blocked = inactive;
        if !has_other {
            let definition = cx.obj(unit).field(sim_objects::ObjectCore::DEFINITION).0;
            if cx.tags.unit_definition_flags(definition) >> 19 & 1 != 0 && value > 4.0 {
                blocked = true;
            }
        }
        if flag && value > 15.0 && (word_6fe == 0 || target != reference.raw()) {
            continue;
        }
        if blocked {
            continue;
        }
        let at = crate::x::obj::object_get_origin(cx, object_raw).await;
        let dz = fpu.sub(crate::fp::ld(&fpu, at[2]), crate::fp::ld(&fpu, position[2]));
        let dy = fpu.sub(crate::fp::ld(&fpu, at[1]), crate::fp::ld(&fpu, position[1]));
        let dx = fpu.sub(crate::fp::ld(&fpu, at[0]), crate::fp::ld(&fpu, position[0]));
        // The differences are loaded `x`, `y`, `z`; the sums run `z*z + y*y`, then `+ x*x`.
        let sum = fpu.add(fpu.add(fpu.mul(dz, dz), fpu.mul(dy, dy)), fpu.mul(dx, dx));
        let distance = f32::from_bits(fpu.store32(fpu.sqrt(sum)));
        if track_raw != NONE {
            let seen_at = track_at(cx, track_raw).o80();
            if !(1..=2).contains(&level) && seen_at != NONE {
                let ticks = ticks_of(3.0);
                if now.wrapping_sub(seen_at as i32) < ticks && 12.0 > distance {
                    return holder;
                }
            }
        }
        if 4.0 > distance {
            return holder;
        }
        if target != reference.raw() {
            continue;
        }
        let mut range = 15.0f32;
        let weapon = crate::actors::held_weapon_of_actor(cx, actor);
        if weapon != NONE {
            let definition = cx.obj(weapon).field(sim_objects::ObjectCore::DEFINITION).0;
            if let Some(w) = crate::actors::character_weapon_properties_get(cx, actor, definition) {
                if w.flags & 4 != 0 {
                    let widened = w.f0c + 5.0;
                    if !(15.0 > widened) {
                        range = widened;
                    }
                }
            }
        }
        if (1..=2).contains(&level) && range > distance {
            return holder;
        }
        if level < 3 {
            continue;
        }
        let Some(track) = crate::x::ai::f25d740(cx, reference) else {
            continue;
        };
        if !(12.0 > distance) {
            continue;
        }
        let seen_at = crate::slot!(cx.ai, tracks, track).o80();
        if now.wrapping_sub(seen_at as i32) < ticks_of(5.0) {
            return holder;
        }
    }
}

/// `1ca630` (stdcall: `out`): `1ca2d0` without the flag; when it finds an actor, its unit goes to `out`.
pub async fn ai_enemies_can_see_player(cx: &mut AiCx<'_>, out: &mut u32) -> bool {
    let found = actor_endangering_player(cx, false).await;
    if found == NONE {
        return false;
    }
    *out = cx.actor(Handle::from_raw(found)).unit();
    true
}

/// `1ca670`: whether `1ca2d0` with the flag finds an actor.
pub async fn ai_enemies_attacking_player(cx: &mut AiCx<'_>) -> bool {
    actor_endangering_player(cx, true).await != NONE
}
