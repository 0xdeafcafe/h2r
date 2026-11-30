//! The notices (lane 1): player slots and the unit-side entries `1c9500` to `1ca9f0`,
//! and the level's init of the AI (`1c79f6`, `1c8010`).

use sim_world::{Handle, Pool};

use crate::cx::AiCx;
use crate::foreign;
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::records::{AiGlobals, PLAYER_SLOTS};
use crate::store::name;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1c79f6, "notices::f1c79f6"),
    (0x1c8010, "notices::f1c8010"),
    (0x1c80f0, "notices::f1c80f0"),
    (0x1c8150, "notices::f1c8150"),
    (0x1c8180, "notices::f1c8180"),
    (0x1c9c80, "notices::f1c9c80"),
    (0x1c9500, "notices::f1c9500"),
    (0x1c95d0, "notices::f1c95d0"),
    (0x1c9a00, "notices::f1c9a00"),
    (0x1c9580, "notices::f1c9580"),
    (0x1ca2d0, "notices::f1ca2d0"),
    (0x1ca630, "notices::f1ca630"),
    (0x1ca670, "notices::f1ca670"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[
    Entry::new(0x1ca2d0, Sig::new(&[], 1, RetKind::Eax), thunk_1ca2d0).replaces_guest(),
    Entry::new(0x1ca630, Sig::new(&[], 1, RetKind::Al), thunk_1ca630).replaces_guest(),
    Entry::new(0x1ca670, Sig::new(&[], 0, RetKind::Al), thunk_1ca670),
    Entry::new(0x1c9500, Sig::new(&[Reg::Ecx], 2, RetKind::Al), thunk_1c9500).replaces_guest(),
    Entry::new(0x1c95d0, Sig::new(&[], 4, RetKind::None), thunk_1c95d0).replaces_guest(),
    Entry::new(0x1c9a00, Sig::new(&[], 0, RetKind::None), thunk_1c9a00).replaces_guest(),
    Entry::new(0x1c9c80, Sig::new(&[Reg::Eax, Reg::Edx], 4, RetKind::None), thunk_1c9c80).replaces_guest(),
];

type Fut<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

fn thunk_1c9500<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move { Ret::al(f1c9500(cx, args.ecx(), Handle::from_raw(args.stack(0)), args.stack(1) as u8 != 0).await) })
}

fn thunk_1c95d0<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        f1c95d0(cx, args.stack(0), args.stack(1), args.stack(2) as u16 as i16, args.stack_f32(3)).await;
        Ret::none()
    })
}

fn thunk_1c9a00<'a>(cx: &'a mut AiCx<'_>, _: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        f1c9a00(cx).await;
        Ret::none()
    })
}

fn thunk_1c9c80<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        f1c9c80(cx, args.eax(), args.edx(), args.stack(0) as u16 as i16, args.stack_f32(1), args.stack(2), args.stack(3) as u8 != 0).await;
        Ret::none()
    })
}

fn thunk_1ca2d0<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>> {
    Box::pin(async move { Ret::eax(f1ca2d0(cx, args.stack(0) as u8 != 0).await) })
}

/// The out word is a guest pointer (stack 0): read, handed to the port, and written back only when
/// the function found an actor, as the guest writes it.
fn thunk_1ca630<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>> {
    Box::pin(async move {
        let at = args.stack(0);
        let mut out = cx.mem_u32(at);
        let found = f1ca630(cx, &mut out).await;
        if found {
            cx.set_mem_u32(at, out);
        }
        Ret::al(found)
    })
}

fn thunk_1ca670<'a>(cx: &'a mut AiCx<'_>, _: &'a Args) -> std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>> {
    Box::pin(async move { Ret::al(f1ca670(cx).await) })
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
    f1c8010(cx);
    delete_all(&mut cx.ai.actors, name::ACTOR);
    // `13e210`: the sight cache is emptied; here it is the store's own.
    cx.ai.sight_cache = crate::records::SightCache::default();
    delete_all(&mut cx.ai.swarms, name::SWARM);
    delete_all(&mut cx.ai.props, name::PROP);
    delete_all(&mut cx.ai.prop_refs, name::PROP);
    delete_all(&mut cx.ai.tracks, name::TRACK);
    crate::x::ai::f200b30(cx).await;
    cx.ai.swarm_globals = crate::records::SwarmGlobals::default();
    delete_all(&mut cx.ai.clumps, name::CLUMP);
    delete_all(&mut cx.ai.joints, name::JOINT);
    delete_all(&mut cx.ai.firing_sets, name::FIRING_SET);
    delete_all(&mut cx.ai.command_scripts, name::COMMAND_SCRIPT);
    delete_all(&mut cx.ai.cs_records, name::JOINT);
    cx.ai.cs_context.set_third(NONE);
    cx.ai.cs_context.set_fourth(NONE);
    crate::x::ai::f20b9b0(cx).await;
    cx.ai.flock_globals = crate::records::FlockGlobals::default();
    delete_all(&mut cx.ai.flocks, name::FLOCK);
    crate::flocks::f295970(cx);
    // The globals' words `+0x3c` to `+0x340` are zero, and the update is enabled.
    let g = &mut cx.ai.globals;
    for i in 0x3c..0x340 {
        g.bytes[i] = 0;
    }
    g.set_enabled(1);
}

/// `1c8010`: the AI's level defaults: the globals zero but for the flags and the none handles
/// the level starts with, the player slots empty, and each player of the players array added (`1c80f0`).
pub fn f1c8010(cx: &mut AiCx) {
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
    for i in 0..PLAYER_SLOTS {
        let mut s = cx.ai.player_slots.slot(i);
        s.set_player(NONE);
        s.set_near_object(NONE);
        s.set_near_timer(0);
        cx.ai.player_slots.set_slot(i, &s);
    }
    let players: Vec<sim_world::Handle> = cx.players.players.iter().map(|(h, _)| h).collect();
    for h in players {
        f1c80f0(cx, h.raw());
    }
}

/// `1c80f0` (`esi` a player handle): in a game whose engine mode is 1, the player takes the first
/// player slot that holds none, with nothing noticed near it.
pub fn f1c80f0(cx: &mut AiCx, player: u32) {
    if cx.engine_mode() != 1 {
        return;
    }
    for i in 0..PLAYER_SLOTS {
        let mut s = cx.ai.player_slots.slot(i);
        if s.player() == NONE {
            s = crate::records::PlayerSlot::default();
            s.set_player(player);
            s.set_near_object(NONE);
            s.set_near_word(-1);
            s.set_near_timer(0);
            cx.ai.player_slots.set_slot(i, &s);
            return;
        }
    }
}

/// `1c9500` (`ecx` an object, stdcall: `actor`, `flag`): whether the object is a unit driven by
/// an actor of another team (`1df560`); with `flag`, that actor is also told of this one (`25c050`).
pub async fn f1c9500(cx: &mut AiCx<'_>, object: u32, actor: Handle, flag: bool) -> bool {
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
    if crate::x::game::f1df560(cx, team, other_team).await {
        return false;
    }
    if flag {
        crate::x::ai::f25c050(cx, link, actor).await;
    }
    true
}

/// `1c9580` (`edi` an object, `flag` on the stack): the object that carries it (a unit's driver,
/// or its vehicle with `flag`: `+0x24c`, else `+0x248`), the object itself when nothing carries it,
/// none for a non-unit.
pub async fn f1c9580(cx: &mut AiCx<'_>, object: u32, flag: bool) -> u32 {
    if object == NONE {
        return NONE;
    }
    if !crate::x::obj::fbadc0(cx, Handle::from_raw(object), 3).await {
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
pub async fn f1c95d0(cx: &mut AiCx<'_>, object: u32, source: u32, kind: i16, amount: f32) {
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
    let carrier = f1c9580(cx, source, kind != 9).await;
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
        if !crate::actors::f1df5d0(cx, obj_team, carrier_team).await {
            break 'pick;
        }
        let clump = cx.actor(actor).clump();
        let (mut cl, mut dl) = (false, true);
        if clump != NONE {
            let Some(h) = cx.ai.clumps.handle_at(clump as u16) else {
                panic!("sim-ai: clump slot {:#x} is free", clump & 0xffff);
            };
            cl = cx.ai.clumps.get(h).expect("live").o26() < 3;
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
            4 | 9 => {
                if !cl {
                    break 'pick;
                }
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
    crate::x::ai::f20ff50(cx, Handle::from_raw(object)).await;
    if cx.obj(object).field(foreign::UNIT_ACTOR_13C) != NONE {
        crate::x::ai::f210180(cx, Handle::from_raw(object)).await;
    }
    crate::x::ai::f20ba60(cx, 0, Handle::from_raw(object), carrier, NONE, kind, notice).await;
    let owner = cx.obj(object).field(foreign::BODY_12C_WORD);
    if owner == NONE {
        return;
    }
    let actor = Handle::from_raw(owner);
    crate::x::ai::f1fbac0(cx, actor, Handle::from_raw(object), 1, 1, [0x0001_0000, 6, NONE, 0, 0, 0]).await;
    let clump = cx.actor(actor).clump();
    if clump == NONE {
        return;
    }
    let prop = crate::x::ai::f26b230(cx, clump, carrier).await;
    if prop == NONE {
        return;
    }
    let Some(h) = cx.ai.props.handle_at(prop as u16) else {
        panic!("sim-ai: prop slot {:#x} is free", prop & 0xffff);
    };
    let add = if amount > 1.0 { 1.0 } else { amount };
    let p = cx.ai.props.get_mut(h).expect("live");
    p.set_o2c(p.o2c() + add);
}

/// `1c9a00`: each active actor refreshes the props it holds references to: the team of the prop's object,
/// whether the actor's team is hostile to it (`1df560`) and its other relation (`1df5d0`), and the
/// reference's track gets `265d30`'s value.
pub async fn f1c9a00(cx: &mut AiCx<'_>) {
    let mut it = crate::actors::ActorIter::new(true);
    while let Some(a) = crate::actors::f1e46c0(cx, &mut it) {
        let team = cx.actor(a).team();
        let mut pr = cx.actor(a).prop_refs();
        while pr != NONE {
            let (prop, object, next, track) = {
                let Some(h) = cx.ai.prop_refs.handle_at(pr as u16) else {
                    panic!("sim-ai: prop reference slot {:#x} is free", pr & 0xffff);
                };
                let r = cx.ai.prop_refs.get(h).expect("live");
                (r.prop(), r.object(), r.next(), r.track())
            };
            let object_team: i16 = cx.obj(object).field(foreign::UNIT_TEAM_138);
            {
                let Some(h) = cx.ai.props.handle_at(prop as u16) else {
                    panic!("sim-ai: prop slot {:#x} is free", prop & 0xffff);
                };
                let hostile = crate::x::game::f1df560(cx, team, object_team).await;
                let other = crate::actors::f1df5d0(cx, team, object_team).await;
                let p = cx.ai.props.get_mut(h).expect("live");
                p.set_team(object_team);
                p.set_o23(u8::from(hostile));
                p.set_o24(u8::from(other));
            }
            if track != NONE {
                let value = crate::x::ai::f265d30(cx, a, Handle::from_raw(pr)).await;
                let Some(t) = cx.ai.tracks.handle_at(track as u16) else {
                    panic!("sim-ai: track slot {:#x} is free", track & 0xffff);
                };
                cx.ai.tracks.get_mut(t).expect("live").set_o_ac(value);
            }
            pr = next;
        }
    }
}

/// `1c8150` (`edx` a player handle): the index of the player's slot, -1 when it has none.
pub fn f1c8150(cx: &mut AiCx, player: u32) -> i16 {
    for i in 0..PLAYER_SLOTS {
        if cx.ai.player_slots.slot(i).player() == player {
            return i as i16;
        }
    }
    -1
}

/// `1c8180` (`ebx` a player handle): the index of the player's slot, none when it has none.
pub fn f1c8180(cx: &mut AiCx, player: u32) -> Option<usize> {
    (0..PLAYER_SLOTS).find(|&i| cx.ai.player_slots.slot(i).player() == player)
}

/// `1c9c80` (`eax` the hurt object, `edx` the source; stdcall: `kind`, `amount`, `a`, `b`): a unit
/// has been hurt by `source` for at least the least amount: the carrier's actor raises its prop of
/// the object and the track, a player's slot notes the tick, and the object's actor is told (`1e2570`).
pub async fn f1c9c80(cx: &mut AiCx<'_>, object: u32, source: u32, kind: i16, amount: f32, a: u32, b: bool) {
    if cx.ai.globals.enabled() == 0 {
        return;
    }
    // `[0x45dbd8]` is 0.0.
    if amount < 0.0 {
        return;
    }
    let carrier = f1c9580(cx, source, kind != 9).await;
    let have_carrier = carrier != NONE;
    let carrier_actor = if have_carrier { cx.obj(carrier).field(foreign::BODY_12C_WORD) } else { NONE };
    if have_carrier && carrier_actor != NONE {
        let r = crate::x::ai::f25d770(cx, carrier_actor, object).await;
        if r != NONE {
            let Some(rh) = cx.ai.prop_refs.handle_at(r as u16) else {
                panic!("sim-ai: prop reference slot {:#x} is free", r & 0xffff);
            };
            let prop = cx.ai.prop_refs.get(rh).expect("live").prop();
            let track = crate::x::ai::f25d740(cx, rh);
            if let Some(t) = track {
                let tr = cx.ai.tracks.get_mut(t).expect("live");
                tr.set_o54(tr.o54() + 0.2);
            }
            let Some(ph) = cx.ai.props.handle_at(prop as u16) else {
                panic!("sim-ai: prop slot {:#x} is free", prop & 0xffff);
            };
            let p = cx.ai.props.get_mut(ph).expect("live");
            p.set_o28(amount + p.o28());
        }
        let link = cx.obj(carrier).field(foreign::UNIT_ACTOR_13C);
        let object_word: i16 = cx.obj(object).field(foreign::OBJECT_1FC);
        if link != NONE && object_word != -1 {
            let object_team: i16 = cx.obj(object).field(foreign::UNIT_TEAM_138);
            let carrier_team: i16 = cx.obj(carrier).field(foreign::UNIT_TEAM_138);
            if !crate::x::game::f1df560(cx, carrier_team, object_team).await {
                if let Some(i) = f1c8180(cx, link) {
                    let tick = cx.tick.tick;
                    let word = cx.obj(object).field(foreign::OBJECT_14);
                    let value = crate::x::obj::fbaf40(cx, word).await;
                    let mut s = cx.ai.player_slots.slot(i);
                    s.set_noticed_at(tick);
                    s.set_noticed_value(value);
                    cx.ai.player_slots.set_slot(i, &s);
                }
            }
        }
    }
    let actor = cx.obj(object).field(foreign::BODY_12C_WORD);
    if actor == NONE {
        return;
    }
    if !b && kind != 1 {
        crate::actors::f1e2570(cx, Handle::from_raw(actor), kind, carrier, amount, a).await;
    }
    if have_carrier {
        let object_team: i16 = cx.obj(object).field(foreign::UNIT_TEAM_138);
        let carrier_team: i16 = cx.obj(carrier).field(foreign::UNIT_TEAM_138);
        crate::x::ai::f1df950(cx, object_team, carrier_team).await;
    }
}

/// The prop in the slot `raw` names (the low word, no salt compare).
pub(crate) fn prop_at<'a>(cx: &'a AiCx<'_>, raw: u32) -> &'a crate::records::Prop {
    match cx.ai.props.handle_at(raw as u16).and_then(|h| cx.ai.props.get(h)) {
        Some(p) => p,
        None => panic!("sim-ai: prop slot {:#x} is free", raw & 0xffff),
    }
}

/// The track in the slot `raw` names (the low word, no salt compare).
pub(crate) fn track_at<'a>(cx: &'a AiCx<'_>, raw: u32) -> &'a crate::records::Track {
    match cx.ai.tracks.handle_at(raw as u16).and_then(|h| cx.ai.tracks.get(h)) {
        Some(t) => t,
        None => panic!("sim-ai: track slot {:#x} is free", raw & 0xffff),
    }
}

/// The prop in the slot `raw` names, writable.
pub(crate) fn prop_at_mut<'a>(cx: &'a mut AiCx<'_>, raw: u32) -> &'a mut crate::records::Prop {
    let Some(h) = cx.ai.props.handle_at(raw as u16) else {
        panic!("sim-ai: prop slot {:#x} is free", raw & 0xffff);
    };
    cx.ai.props.get_mut(h).expect("a handle just read is live")
}

/// The track in the slot `raw` names, writable.
pub(crate) fn track_at_mut<'a>(cx: &'a mut AiCx<'_>, raw: u32) -> &'a mut crate::records::Track {
    let Some(h) = cx.ai.tracks.handle_at(raw as u16) else {
        panic!("sim-ai: track slot {:#x} is free", raw & 0xffff);
    };
    cx.ai.tracks.get_mut(h).expect("a handle just read is live")
}

/// `1ca2d0` (stdcall: `flag`): the first prop reference, in slot order, whose actor sees its prop
/// as a threat to a player: the prop is a hostile unit with an actor, the holder is active and not
/// held back by a flagged unit, and the object is near or was seen lately. Returns the holder's
/// actor handle, none when no reference qualifies. `flag` also asks that a reference whose value
/// is over 15 be its holder's target.
pub async fn f1ca2d0(cx: &mut AiCx<'_>, flag: bool) -> u32 {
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
        let at = crate::x::obj::fb9dd0(cx, object_raw).await;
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
            if let Some(w) = crate::actors::f1e5280(cx, actor, definition) {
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
        let seen_at = cx.ai.tracks.get(track).expect("live").o80();
        if now.wrapping_sub(seen_at as i32) < ticks_of(5.0) {
            return holder;
        }
    }
}

/// `1ca630` (stdcall: `out`): `1ca2d0` without the flag; when it finds an actor, its unit goes to `out`.
pub async fn f1ca630(cx: &mut AiCx<'_>, out: &mut u32) -> bool {
    let found = f1ca2d0(cx, false).await;
    if found == NONE {
        return false;
    }
    *out = cx.actor(Handle::from_raw(found)).unit();
    true
}

/// `1ca670`: whether `1ca2d0` with the flag finds an actor.
pub async fn f1ca670(cx: &mut AiCx<'_>) -> bool {
    f1ca2d0(cx, true).await != NONE
}
