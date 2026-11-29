//! What a script game drives in the engine on the host: `role_traits`
//! sets Juggernaut's role through the engine (`rules::roles`), and the
//! objective set, its carriers, `spawn_objective`, `reset_objective`,
//! `delete` and the pickup and drop events read and drive the engine's
//! registry (`rules::objectives`).

use super::*;
use crate::rules::{objectives, roles};

const JUGGERNAUT: i32 = 7;
const ODDBALL: i32 = 3;
const JUGGERNAUT_GLOBALS: u32 = 0x1005_0000;
/// The placement scratch block the objective calls build in.
const SCRATCH: u32 = 0x1005_2000;
/// An objective object's salted datum: the salt is the high 16 bits and
/// has bit 15 set, so the datum is at or above 2^31 like every real one.
const BALL: u32 = 0xE1A3_0012;

/// A runtime whose fetch answers `src`'s blob, and the blob's hash.
fn hosting(store: &Local, src: &str) -> (Arc<Shared>, Sha256) {
    let ir = ::rules::compile(src).unwrap();
    let blob = ir.encode();
    let id = ir.id();
    let s = shared(store, Box::new(move |_: [u8; 8]| Ok::<_, String>(blob.clone())));
    (s, id)
}

/// The game of [`guest`] with the Juggernaut globals and its role mask.
fn juggernaut_guest(block: [u8; LEN], mask: u16) -> (FakeGuest, [u32; 2]) {
    let (mut m, datums) = guest(block, JUGGERNAUT);
    m.put_u32(points::JUGGERNAUT_GLOBALS.base, JUGGERNAUT_GLOBALS);
    m.map(JUGGERNAUT_GLOBALS, 0x10);
    m.put_u16(JUGGERNAUT_GLOBALS + roles::ROLE_MASK, mask);
    (m, datums)
}

/// A script-index game at game tick `tick` with one objective, [`BALL`],
/// registered with team 8 (neutral) and carried by `carrier` (a salted
/// player datum), and the placement scratch block mapped.
fn oddball_guest(block: [u8; LEN], tick: u32, carrier: Option<u32>) -> (FakeGuest, [u32; 2]) {
    let (mut m, datums) = guest(block, i32::from(::rules::SCRIPT_INDEX));
    m.put_u32(GAME_TIME + 8, tick);
    m.map(SCRATCH, crate::rules::world::loadout::SCRATCH_SIZE);
    crate::rules::world::loadout::set_scratch(SCRATCH);
    let record = ENGINE + engine::objectives::OBJECTIVES;
    m.put_u32(ENGINE + engine::objectives::OBJECTIVE_COUNT, 1);
    m.put_u32(record + engine::objectives::RECORD_OBJECT, BALL);
    m.put_u16(record + engine::objectives::RECORD_TEAM, 8);
    m.put_u32(record + engine::objectives::RECORD_UNIT, u32::MAX);
    m.put_u32(record + engine::objectives::RECORD_PLAYER, carrier.unwrap_or(u32::MAX));
    (m, datums)
}

const CROWN: &str = "rules \"Crown\" 1\ntype juggernaut\n\non kill(victim, killer) {\n    if killer != none and killer != victim { role_traits(killer, true) }\n    role_traits(victim, false)\n}\n";

#[test]
fn role_traits_sets_the_juggernaut_role_through_the_engine_at_the_boundary() {
    let store = Local::default();
    let (s, id) = hosting(&store, CROWN);
    // Player 0 is the Juggernaut.
    let (m, datums) = juggernaut_guest(block(prefix(&id), 0), 0b01);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    s.lock().kill(&m, 0, Some(1));
    assert_eq!(
        s.lock().running().unwrap().pending(),
        [
            Call::RoleTraits {
                player: 1,
                on: true
            },
            Call::RoleTraits {
                player: 0,
                on: false
            },
        ]
    );
    let work = s.lock().pre_tick(&m).unwrap();
    let calls = drive(&s, m, work, true);
    assert_eq!(
        calls,
        [
            GuestCall::new(points::GAME_ENGINE_AUTHORITATIVE.base),
            GuestCall::new(points::JUGGERNAUT_ROLE_SET.base)
                .eax(datums[1])
                .ecx(1),
            GuestCall::new(points::JUGGERNAUT_ROLE_SET.base)
                .eax(datums[0])
                .ecx(0),
            GuestCall::new(points::GAME_TICK.base),
        ]
    );
    assert!(s.lock().state().errors.is_empty());
}

#[test]
fn a_player_already_in_the_asked_role_is_left_alone() {
    let store = Local::default();
    let (s, id) = hosting(&store, CROWN);
    // Player 1 already holds the role and player 0 does not.
    let (m, _) = juggernaut_guest(block(prefix(&id), 0), 0b10);
    s.lock().start(&m, false);
    s.lock().kill(&m, 0, Some(1));
    let work = s.lock().pre_tick(&m).unwrap();
    let calls = drive(&s, m, work, true);
    assert_eq!(
        calls,
        [
            GuestCall::new(points::GAME_ENGINE_AUTHORITATIVE.base),
            GuestCall::new(points::GAME_TICK.base),
        ]
    );
    assert!(s.lock().state().errors.is_empty());
}

#[test]
fn role_traits_without_the_juggernaut_globals_is_an_engine_refusal() {
    let (mut m, _) = guest([0; LEN], JUGGERNAUT);
    m.put_u32(points::JUGGERNAUT_GLOBALS.base, 0);
    let why = roles::plan(&m, 1, true).unwrap_err().to_string();
    assert!(why.contains("Juggernaut globals are not set up"), "{why}");
    let (m, _) = juggernaut_guest([0; LEN], 0);
    assert_eq!(roles::plan(&m, 1, false).unwrap(), roles::Plan::Already);
    let why = roles::plan(&m, 5, true).unwrap_err().to_string();
    assert!(why.contains("no player in slot 5"), "{why}");
}

#[test]
fn every_supported_record_answers_script_role_traits_and_leaves_nonholders_to_its_engine() {
    let src = CROWN.replace("type juggernaut", "type slayer");
    let store = Local::default();
    let (s, id) = hosting(&store, &src);
    for engine in [1, 2, 3, 4, 6, 7, 8, 9] {
        let (mut m, players) = guest(block(prefix(&id), 0), engine);
        // Camo and resistance in an edited Juggernaut record. On any
        // other record arbitrary values in this area are unrelated.
        m.put_u8(GAME_GLOBALS + guest::VARIANT + variants::record::TYPE_AREA.start as u32, 0x44);
        assert!(s.lock().start(&m, false).contains("Crown"));
        s.lock().kill(&m, 0, Some(1));
        assert_eq!(roles::network_state(&m, &s.lock()), None, "before authority");
        s.lock().finish(TICK, Some(true), Vec::new());
        let state = roles::network_state(&m, &s.lock()).unwrap();
        assert_eq!(state.prefix, prefix(&id));
        assert_eq!(state.mask, 2);
        let traits = if engine == JUGGERNAUT { [true, false, true] } else { [false, true, false] };
        for (i, on) in traits.into_iter().enumerate() {
            let id = i as u32 + 1;
            assert_eq!(roles::answer(&m, state, players[1], id), Some(on));
            assert_eq!(roles::answer(&m, state, players[0], id), None);
            assert_eq!(roles::answer(&m, state, players[1] ^ (1 << 16), id), None);
        }
        assert_eq!(roles::answer(&m, state, players[1], 4), None);
        if engine != JUGGERNAUT {
            assert!(s.lock().running().unwrap().pending().is_empty(), "VM owns the role");
        }
        s.lock().kill(&m, 1, Some(0));
        let transferred = roles::network_state(&m, &s.lock()).unwrap();
        assert_eq!(transferred.mask, 1);
        assert_eq!(roles::answer(&m, transferred, players[1], 2), None);
    }
}

#[test]
fn a_released_native_juggernaut_has_normal_variant_traits_before_the_setter_runs() {
    let store = Local::default();
    let (s, id) = hosting(&store, CROWN);
    let (mut m, players) = juggernaut_guest(block(prefix(&id), 0), 2);
    m.put_u32(GAME_GLOBALS + guest::VARIANT + guest::VARIANT_FLAGS, 1 << 13);
    s.lock().start(&m, false);
    s.lock().kill(&m, 1, Some(0));
    s.lock().finish(TICK, Some(true), Vec::new());
    let state = roles::network_state(&m, &s.lock()).unwrap();
    assert_eq!(state.mask, 1);
    assert_eq!(roles::answer(&m, state, players[1], 1), Some(false));
    assert_eq!(roles::answer(&m, state, players[1], 2), Some(false));
    assert_eq!(roles::answer(&m, state, players[1], 3), Some(true));
    m.put_u16(JUGGERNAUT_GLOBALS + roles::ROLE_MASK, 0);
    assert_eq!(roles::answer(&m, state, players[1], 3), None);
}

#[test]
fn script_index_role_options_reach_the_holder_and_a_guest_with_the_same_record() {
    let src = CROWN.replace("type juggernaut", "type slayer\noption role_active_camo: bool = false \"Camo\" \"Role holder camo\"");
    let store = Local::default();
    let (s, id) = hosting(&store, &src);
    let (m, players) = guest(block(prefix(&id), 1), i32::from(::rules::SCRIPT_INDEX));
    s.lock().start(&m, false);
    s.lock().kill(&m, 0, Some(1));
    s.lock().finish(TICK, Some(true), Vec::new());
    let state = roles::network_state(&m, &s.lock()).unwrap();
    assert_eq!(state.traits, 3);
    let received = roles::guest_state(&m, Some(state)).unwrap();
    assert_eq!(roles::answer(&m, received, players[1], 1), Some(true));
    let (other_game, _) = guest(block([0xee; 8], 1), i32::from(::rules::SCRIPT_INDEX));
    assert_eq!(roles::guest_state(&other_game, Some(state)), None);
}

#[test]
fn a_role_given_at_init_lasts_for_the_first_round_and_expires_at_the_next_reset() {
    let src = "rules \"Opening role\" 1\ntype slayer\non init { for each players p { role_traits(p, true) } }\n";
    for index in [i32::from(::rules::SCRIPT_INDEX), JUGGERNAUT] {
        let store = Local::default();
        let (s, id) = hosting(&store, src);
        let (m, _) = guest(block(prefix(&id), 0), index);
        s.lock().start(&m, false);
        s.lock().finish(TICK, Some(true), Vec::new());
        assert_eq!(roles::network_state(&m, &s.lock()).unwrap().mask, 3);
        let old_calls = s.lock().running().unwrap().pending().len();
        s.lock().round_start(&m);
        assert_eq!(roles::network_state(&m, &s.lock()).unwrap().mask, 0);
        let rt = s.lock();
        let released = &rt.running().unwrap().pending()[old_calls..];
        if index == JUGGERNAUT {
            assert_eq!(released, [
                Call::RoleTraits { player: 0, on: false },
                Call::RoleTraits { player: 1, on: false },
            ]);
        } else {
            assert!(released.is_empty());
        }
    }
}

const RETURN: &str = "rules \"Return\" 1\ntype oddball\n\non tick {\n    for each objectives b {\n        if b.carrier == none { reset_objective(b) }\n    }\n}\n";

#[test]
fn reset_objective_runs_on_every_record_and_reload() {
    for index in [SLAYER, ODDBALL, i32::from(::rules::SCRIPT_INDEX)] {
        let store = Local::default();
        let (s, id) = hosting(&store, RETURN);
        let (m, _) = guest(block(prefix(&id), 0), index);
        let line = s.lock().start(&m, false);
        assert!(s.lock().state().running, "{index}: {line}");
        let ir = ::rules::compile(RETURN).unwrap();
        assert!(s.lock().swap(ir).is_ok(), "{index}");
    }
}

#[test]
fn reset_objective_returns_an_objective_to_where_it_was_made() {
    let store = Local::default();
    let (s, id) = hosting(&store, RETURN);
    let (m, _) = oddball_guest(block(prefix(&id), 0), TICK, None);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    // The start forgets the last game's places; this game made the ball.
    objectives::remember_made(BALL, [1.0, -2.0, 0.5]);
    let work = s.lock().pre_tick(&m).unwrap();
    drive(&s, m, work, true);
    // The tick finds the ball on the ground and queues its return.
    let (m, _) = oddball_guest(block(prefix(&id), 0), TICK + 1, None);
    s.lock().post_tick(&m, &[]);
    let work = s.lock().pre_tick(&m).expect("the queued return");
    assert_eq!(work.calls, [Call::ResetObjective(BALL)]);
    let run = run_entry(&s, m, work);
    assert_eq!(
        run.calls,
        [
            GuestCall::new(points::OBJECTIVE_RETURN.base).esi(BALL).args([SCRATCH]),
            GuestCall::new(points::GAME_TICK.base),
        ]
    );
    // The place the return reads: three floats at the scratch block.
    assert_eq!(run.guest.vec3(SCRATCH), Ok([1.0, -2.0, 0.5]));
    assert!(s.lock().state().errors.is_empty(), "{:?}", s.lock().state().errors);
}

#[test]
fn reset_objective_of_an_objective_this_game_did_not_make_is_refused_by_name() {
    let store = Local::default();
    let (s, id) = hosting(&store, RETURN);
    let (m, _) = oddball_guest(block(prefix(&id), 0), TICK, None);
    s.lock().start(&m, false);
    let work = s.lock().pre_tick(&m).unwrap();
    drive(&s, m, work, true);
    let (m, _) = oddball_guest(block(prefix(&id), 0), TICK + 1, None);
    s.lock().post_tick(&m, &[]);
    let work = s.lock().pre_tick(&m).unwrap();
    let calls = drive(&s, m, work, true);
    assert_eq!(calls, [GuestCall::new(points::GAME_TICK.base)]);
    let errors = s.lock().state().errors;
    assert!(
        errors.iter().any(|e| e.error.contains("was not made by spawn_objective")),
        "{errors:?}"
    );
}

/// Runs the boundary's body over `m` with no callee answering, and keeps
/// the guest it leaves.
fn run_entry(shared: &Arc<Shared>, m: FakeGuest, work: Work) -> testing::Run {
    let s = Arc::clone(shared);
    let entry =
        move |cx: Cx| -> EntryFuture { Box::pin(run_work(cx, Arc::clone(&s), work.clone(), 0)) };
    testing::run(&entry, m, Regs::default(), |_, _| Regs::default())
}

#[test]
fn spawn_objective_makes_places_registers_and_enrolls_the_objective() {
    const TAG: u32 = 0xE2B0_0444;
    let (m, _) = oddball_guest([0; LEN], TICK, None);
    let entry = move |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            let made = objectives::spawn(&cx, TAG, [4.0, 5.0, 6.0], Some(1)).await;
            assert_eq!(made.ok(), Some(BALL));
            Ok(Ret::new(0, 0))
        })
    };
    let run = testing::run(&entry, m, Regs::default(), |c, _| Regs {
        eax: if c.target == agent::sim::calls::addr::OBJECT_NEW { BALL } else { 0 },
        ..Default::default()
    });
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    use agent::sim::calls::addr;
    assert_eq!(
        run.calls,
        [
            GuestCall::new(addr::PLACEMENT_NEW).esi(SCRATCH).args([TAG, u32::MAX, 0]),
            GuestCall::new(addr::OBJECT_NEW).args([SCRATCH]),
            GuestCall::new(points::OBJECTIVE_REGISTER.base).args([BALL, 1]),
            GuestCall::new(points::SIM_ENROLL_OBJECT.base).args([BALL]),
        ]
    );
    assert_eq!(run.guest.vec3(SCRATCH + addr::PLACEMENT_POSITION), Ok([4.0, 5.0, 6.0]));
    assert_eq!(objectives::made_at(BALL), Some([4.0, 5.0, 6.0]));
}

#[test]
fn a_spawn_the_registry_did_not_take_is_refused() {
    let (m, _) = guest([0; LEN], i32::from(::rules::SCRIPT_INDEX));
    let mut m = m;
    m.map(SCRATCH, crate::rules::world::loadout::SCRATCH_SIZE);
    crate::rules::world::loadout::set_scratch(SCRATCH);
    let entry = move |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            let why = objectives::spawn(&cx, 0xE2B0_0444, [0.0; 3], None).await.unwrap_err().to_string();
            assert!(why.contains("the registry did not take"), "{why}");
            Ok(Ret::new(0, 0))
        })
    };
    let run = testing::run(&entry, m, Regs::default(), |c, _| Regs {
        eax: if c.target == agent::sim::calls::addr::OBJECT_NEW { BALL } else { 0 },
        ..Default::default()
    });
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    // Registered with the neutral team, and not enrolled.
    assert_eq!(
        run.calls.last(),
        Some(&GuestCall::new(points::OBJECTIVE_REGISTER.base).args([BALL, objectives::NEUTRAL]))
    );
}

#[test]
fn delete_unregisters_an_objective_first() {
    use guest_layout::view::objects::Header;
    const OBJECTS: u32 = 0x1007_0000;
    const BODY: u32 = 0x1008_0000;
    let (mut m, _) = oddball_guest([0; LEN], TICK, None);
    m.put_u32(points::OBJECTS.base, OBJECTS);
    let array = fake::datums::<Header>(&mut m, OBJECTS, 4);
    let (flag, header) = fake::push(&mut m, &array);
    m.map(BODY, 0x400);
    header.set_body(&mut m, BODY).unwrap();
    let flag = flag.raw();
    // The registry's one record is the flag.
    m.put_u32(ENGINE + engine::objectives::OBJECTIVES + engine::objectives::RECORD_OBJECT, flag);
    let entry = move |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            objectives::delete(&cx, flag).await.unwrap();
            Ok(Ret::new(0, 0))
        })
    };
    let run = testing::run(&entry, m, Regs::default(), |_, _| Regs::default());
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    assert_eq!(
        run.calls,
        [
            GuestCall::new(points::OBJECTIVE_UNREGISTER.base).eax(flag),
            GuestCall::new(agent::sim::calls::addr::OBJECT_DELETE).args([flag]),
        ]
    );
}

#[test]
fn delete_refuses_a_placement_and_an_object_that_is_gone() {
    let (mut m, _) = oddball_guest([0; LEN], TICK, None);
    m.put_u32(points::OBJECTS.base, 0);
    let entry = move |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            // The objective's object is not in the fake's object list.
            let why = objectives::delete(&cx, BALL).await.unwrap_err().to_string();
            assert!(why.contains("not a live object"), "{why}");
            let why = objectives::delete(&cx, crate::rules::census::HANDLE | 7).await.unwrap_err().to_string();
            assert!(why.contains("map placement"), "{why}");
            Ok(Ret::new(0, 0))
        })
    };
    let run = testing::run(&entry, m, Regs::default(), |_, _| Regs::default());
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    assert!(run.calls.is_empty(), "{:?}", run.calls);
}

#[test]
fn a_pickup_and_a_drop_reach_the_script_and_its_calls_wait_for_the_boundary() {
    const HELD: &str = "rules \"Held\" 1\ntype oddball\n\non pickup(p, o) { if is_objective(o) { score(p, 1) } }\non drop(p, o) { score(p, -1) }\n";
    let store = Local::default();
    let (s, id) = hosting(&store, HELD);
    let (m, _) = oddball_guest(block(prefix(&id), 0), TICK, None);
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    s.lock().pickup(&m, 1, BALL);
    s.lock().drop_objective(&m, 1, BALL);
    assert_eq!(
        s.lock().running().unwrap().pending(),
        [Call::Score { player: 1, delta: 1 }, Call::Score { player: 1, delta: -1 }]
    );
}

#[test]
fn a_carried_salted_objective_is_visited_and_its_carrier_read() {
    let store = Local::default();
    let (s, id) = hosting(&store, RETURN);
    let (mut m, datums) = oddball_guest(block(prefix(&id), 0), TICK, None);
    m.put_u32(
        ENGINE + engine::objectives::OBJECTIVES + engine::objectives::RECORD_PLAYER,
        datums[0],
    );
    s.lock().start(&m, false);
    assert!(s.lock().state().running);
    let work = s.lock().pre_tick(&m).unwrap();
    drive(&s, m, work, true);
    let (mut m, datums) = oddball_guest(block(prefix(&id), 0), TICK + 1, None);
    m.put_u32(
        ENGINE + engine::objectives::OBJECTIVES + engine::objectives::RECORD_PLAYER,
        datums[0],
    );
    s.lock().post_tick(&m, &[]);
    // The carried ball was visited, its carrier read as a player, and no
    // return was queued.
    let queued = s.lock().pre_tick(&m).map(|w| w.calls);
    assert!(queued.as_ref().is_none_or(|c| c.is_empty()), "a carried ball is not returned: {queued:?}");
    assert!(s.lock().state().errors.is_empty(), "{:?}", s.lock().state().errors);
}

#[test]
fn the_game_lists_the_objectives_and_who_carries_them() {
    let (m, _) = guest([0; LEN], ODDBALL);
    let (carried, datums) = oddball_guest([0; LEN], TICK, None);
    let mut carried = carried;
    carried.put_u32(
        ENGINE + engine::objectives::OBJECTIVES + engine::objectives::RECORD_PLAYER,
        datums[1],
    );
    let mut calls = Vec::new();
    let carrier = |g: &mut GuestGame<'_>, o: Option<u32>| {
        g.read(&VmCall {
            entry: caps::entry_named("carrier_of").unwrap(),
            args: vec![Arg::Object(o)],
        })
    };
    let mut g = GuestGame::new(&m, &mut calls);
    assert!(g.objectives().is_empty(), "no objective registered");
    assert_eq!(carrier(&mut g, Some(BALL)), ::rules::ty::NONE);
    let mut g = GuestGame::new(&carried, &mut calls);
    assert_eq!(g.objectives(), [BALL]);
    assert_eq!(carrier(&mut g, Some(BALL)), 1);
    assert_eq!(carrier(&mut g, Some(0x0003_0006)), ::rules::ty::NONE);
    assert_eq!(carrier(&mut g, None), ::rules::ty::NONE);
}
