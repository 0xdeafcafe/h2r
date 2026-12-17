use super::*;
use guest_layout::{object::DEPLETED, testing::FakeGuest, view::fake};

fn start() -> Value {
    json!({"action":"start","epoch":5,"index":1,"yard":[3,4,1],"deck":[6,9,5],
        "exit":[24,4,1],"arrivals":[[0,0,1],[4,0,1]],"squad_size":2,
        "target":"yard","objective":"deck","to_deck":[[3,4,1],[6,9,5]]})
}

fn plan_from(p: Value) -> Plan {
    let Request::Start(p) = serde_json::from_value(p).unwrap() else {
        panic!("wrong request")
    };
    p
}

fn plan() -> Plan {
    plan_from(start())
}

#[test]
fn island_arrivals_fit_both_banks_but_stop_at_the_level_body() {
    for side in [-1., 1.] {
        let mut p = plan();
        p.arrivals[0][1] = side * agent_proto::hot::ISLAND_V;
        p.check().unwrap();
        p.arrivals[0][1] = side * 481.;
        assert!(p.check().is_err());
    }
}

#[test]
fn bounded_start_forbids_overlaps_and_client_authored_progress() {
    let mut p = plan();
    p.check().unwrap();
    p.squad_size = 5;
    assert!(p.check().is_err());
    p.squad_size = 2;
    p.arrivals[1] = p.arrivals[0];
    assert!(p.check().is_err());
    let mut p = plan();
    p.sequence = Sequence::Relay;
    p.deck = p.yard;
    assert!(p.check().is_err());
    for (key, value) in [
        ("objective", json!([1, 2, 3])),
        ("sequence", json!("both")),
        ("secured", json!(["deck"])),
        ("native", json!(true)),
        ("mode", json!("native")),
        ("traversal", json!("true")),
    ] {
        let mut p = start();
        p[key] = value;
        assert!(serde_json::from_value::<Request>(p).is_err(), "{key}");
    }
    assert!(
        serde_json::from_value::<Request>(json!({
            "action":"redirect","epoch":5,"index":1,"target":"deck","objective_complete":true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<Request>(json!({
            "action":"redirect","epoch":5,"index":1,"target":[3,4,1]
        }))
        .is_err()
    );
}

fn hold(e: &mut Encounter, zone: Option<Zone>, ticks: u32) -> u32 {
    let player = zone.map(|z| (1, e.plan.point(z)));
    let mut awards = 0;
    for _ in 0..ticks {
        e.objective
            .advance(&e.plan, player, || {
                awards += 1;
                Ok(())
            })
            .unwrap();
    }
    awards
}

#[test]
fn single_is_the_default_and_requires_one_continuous_living_hold() {
    let mut e = Encounter::new(plan(), 1, 1);
    assert_eq!(e.view()["mode"], "opposing_bot_pilot");
    assert_eq!(e.view()["sequence"], "single");
    let [x, y, _] = e.plan.deck;
    e.objective
        .advance(&e.plan, Some((1, [x, y, 1.])), || unreachable!())
        .unwrap();
    assert_eq!(e.objective.held, 0);
    assert_eq!(hold(&mut e, Some(Zone::Yard), HOLD), 0);
    assert_eq!(hold(&mut e, Some(Zone::Deck), HOLD - 1), 0);
    assert_eq!(hold(&mut e, None, 1), 0);
    assert_eq!(e.objective.held, 0);
    assert_eq!(hold(&mut e, Some(Zone::Deck), HOLD), 1);
    assert_eq!(hold(&mut e, None, 1), 0);
    assert_eq!(hold(&mut e, Some(Zone::Deck), HOLD), 0);
    assert_eq!(e.view()["reward"], "exit");
    assert_eq!(e.view()["secured"], json!(["deck"]));
}

#[test]
fn traversal_runs_both_relay_legs_without_a_pilot_or_arrivals() {
    let mut request = start();
    request["sequence"] = json!("relay");
    request["traversal"] = json!(true);
    request["arrivals"] = json!([]);
    let mut p = plan_from(request);
    p.check().unwrap();
    p.traversal = false;
    assert!(p.check().is_err());
    p.traversal = true;
    let mut e = Encounter::new(p, 1, 1);
    assert!(e.pilot.is_none());
    assert_eq!(e.view()["mode"], "traversal");
    assert_eq!(e.view()["enemies"], json!([]));
    assert!(e.redirect(&FakeGuest::new(), Zone::Deck, 2).is_err());
    assert_eq!(hold(&mut e, Some(Zone::Yard), HOLD), 0);
    assert_eq!(hold(&mut e, Some(Zone::Deck), HOLD), 0);
    let status = e.view();
    assert_eq!(status["sequence"], "relay");
    assert_eq!(status["objective"], "yard");
    assert_eq!(status["secured"], json!(["deck"]));
    assert_eq!(status["objective_complete"], false);
    assert_eq!(status["overshield_awarded"], false);
    assert!(status["reward"].is_null());
    assert_eq!(hold(&mut e, Some(Zone::Yard), HOLD - 1), 0);
    hold(&mut e, None, 1);
    assert_eq!(e.view()["progress"], 0.0);
    assert_eq!(e.view()["secured"], json!(["deck"]));
    let (mut m, human, _) = roster(None);
    human.set_position(&mut m, e.plan.yard).unwrap();
    let calls = calls::shared();
    for tick in 1..=u64::from(HOLD) {
        e.tick(&mut m, &calls, CUE + tick).unwrap();
    }
    let status = e.view();
    assert_eq!(status["phase"], "traversal");
    assert_eq!(status["alive"], 0);
    assert_eq!(human.shield(&m).unwrap(), state::SHIELD_MAX as f32);
    assert_eq!(status["secured"], json!(["deck", "yard"]));
    assert_eq!(status["reward"], "exit");
    assert_eq!(status["overshield_awarded"], true);
}

#[test]
fn either_allows_both_choices_without_carrying_ticks_between_them() {
    for choice in [Zone::Yard, Zone::Deck] {
        let mut p = plan();
        p.sequence = Sequence::Either;
        let mut e = Encounter::new(p, 1, 1);
        assert_eq!(e.view()["objective"], "deck");
        assert_eq!(hold(&mut e, Some(choice.other()), HOLD - 1), 0);
        assert_eq!(hold(&mut e, Some(choice), 1), 0);
        assert_eq!(e.objective.held, 1);
        assert_eq!(e.view()["objective"], json!(choice));
        assert_eq!(hold(&mut e, Some(choice), HOLD - 1), 1);
        assert_eq!(hold(&mut e, Some(choice.other()), HOLD), 0);
        assert_eq!(e.view()["secured"], json!([choice]));
    }
}

#[test]
fn a_new_unit_starts_over_and_failed_reward_never_opens_the_exit() {
    let mut e = Encounter::new(plan(), 1, 1);
    hold(&mut e, Some(Zone::Deck), HOLD - 1);
    let replacement = Some((2, e.plan.deck));
    e.objective
        .advance(&e.plan, replacement, || unreachable!())
        .unwrap();
    assert_eq!(e.objective.held, 1);
    hold(&mut e, Some(Zone::Deck), HOLD - 1);
    let failed = e.objective.advance(&e.plan, Some((1, e.plan.deck)), || {
        Err("write failed".into())
    });
    assert!(failed.is_err());
    let status = e.view();
    assert_eq!(status["objective_complete"], false);
    assert_eq!(status["secured"], json!([]));
    assert!(status["reward"].is_null());
}

#[test]
fn a_redirect_reverses_the_ramp_without_revisiting_the_far_end() {
    let mut p = plan();
    let middle = [3., 8., 3.];
    p.to_deck = vec![p.yard, middle, p.deck];
    let here = [3.2, 7.9, 3.];
    assert_eq!(p.approach(here), VecDeque::from([middle, p.yard]));
    p.target = Zone::Deck;
    assert_eq!(p.approach(here), VecDeque::from([middle, p.deck]));
    p.to_deck.resize(25, middle);
    assert!(p.check().is_err());
}

// Only datum records. No real seats, guest calls or spawned patrols.
pub(super) fn roster(bot: Option<PhantomHandle>) -> (FakeGuest, objects::Body, Option<objects::Body>) {
    let mut m = FakeGuest::new();
    m.put_u32(guest_layout::points::PLAYERS.base, 0x8000_0000);
    m.put_u32(guest_layout::points::OBJECTS.base, 0x8010_0000);
    let seats = fake::datums::<players::Player>(&mut m, 0x8000_0000, 16);
    let units = fake::datums::<objects::Header>(&mut m, 0x8010_0000, 16);
    let mut add = |addr, handle: Option<PhantomHandle>| {
        let (unit, header) = fake::push(&mut m, &units);
        m.map(addr, 0x400);
        header.set_body(&mut m, addr).unwrap();
        let b = objects::Body::at(addr);
        b.set_parent(&mut m, None).unwrap();
        let (_, seat) = fake::push(&mut m, &seats);
        seat.set_unit(&mut m, Some(unit)).unwrap();
        seat.set_local_user(&mut m, if handle.is_some() { -1 } else { 0 })
            .unwrap();
        if let Some(handle) = handle {
            seat.set_team(&mut m, 1).unwrap();
            m.put(
                seat.addr + bots::guest::PLAYER_MACHINE,
                &phantom::machine_id(handle),
            );
        }
        b
    };
    let human = add(0x8020_0000, None);
    let bot = bot.map(|handle| add(0x8021_0000, Some(handle)));
    (m, human, bot)
}

fn patrol() -> (FakeGuest, Encounter, objects::Body, objects::Body) {
    let handle = PhantomHandle(0xffff_0123);
    let (m, human, bot) = roster(Some(handle));
    let mut e = Encounter::new(plan(), 1, 1);
    let mut defender = Defender::new(handle, "test".into(), e.plan.arrivals[0]);
    let live = body(&m, Some(handle)).unwrap();
    defender.first = Some(live.unit);
    defender.live = Some(live);
    e.pilot.as_mut().unwrap().defenders.push(defender);
    (m, e, human, bot.unwrap())
}

#[test]
fn redirect_admission_rechecks_both_bodies_before_the_ticker() {
    let (mut m, mut e, human, bot) = patrol();
    let mut cue = Encounter::new(plan(), 1, 1);
    assert!(cue.redirect(&m, Zone::Deck, 2).is_err());
    human.set_damage_flags(&mut m, DEPLETED).unwrap();
    assert!(e.redirect(&m, Zone::Deck, 100).is_err());
    human.set_damage_flags(&mut m, 0).unwrap();
    bot.set_damage_flags(&mut m, DEPLETED).unwrap();
    assert!(e.redirect(&m, Zone::Deck, 101).is_err());
    assert!(e.view()["pending_target"].is_null());
}

#[test]
fn repeated_redirects_preserve_the_warning_deadline_and_the_objective() {
    let (mut m, mut e, _, _) = patrol();
    let calls = calls::shared();
    e.redirect(&m, Zone::Yard, 99).unwrap();
    assert!(e.view()["pending_target"].is_null());
    e.redirect(&m, Zone::Deck, 100).unwrap();
    e.redirect(&m, Zone::Deck, 120).unwrap();
    e.redirect(&m, Zone::Yard, 130).unwrap();
    e.tick(&mut m, &calls, 100 + CUE - 1).unwrap();
    assert_eq!(e.view()["pending_target"], "deck");
    assert_eq!(e.view()["target"], "yard");
    e.tick(&mut m, &calls, 100 + CUE).unwrap();
    assert_eq!(e.view()["target"], "deck");
    assert!(e.view()["pending_target"].is_null());
    assert_eq!(e.view()["objective"], "deck");
    assert_eq!(e.view()["secured"], json!([]));
}

#[test]
fn losing_either_side_on_release_cancels_instead_of_retargeting() {
    for lose_player in [true, false] {
        let (mut m, mut e, human, bot) = patrol();
        e.redirect(&m, Zone::Deck, 100).unwrap();
        let lost = if lose_player { human } else { bot };
        lost.set_damage_flags(&mut m, DEPLETED).unwrap();
        e.tick(&mut m, &calls::shared(), 100 + CUE).unwrap();
        assert!(e.view()["pending_target"].is_null());
        assert_eq!(e.view()["target"], "yard");
        assert!(e.redirect(&m, Zone::Deck, 200).is_err());
    }
}

#[test]
fn final_capture_wins_over_a_due_order_and_grants_one_overshield() {
    let (mut m, mut e, human, _) = patrol();
    e.redirect(&m, Zone::Deck, 100).unwrap();
    human.set_position(&mut m, e.plan.deck).unwrap();
    let calls = calls::shared();
    let due = 100 + CUE;
    for tick in (due + 1 - u64::from(HOLD))..=due {
        e.tick(&mut m, &calls, tick).unwrap();
    }
    assert_eq!(human.shield(&m).unwrap(), state::SHIELD_MAX as f32);
    assert_eq!(e.view()["reward"], "exit");
    assert_eq!(e.view()["target"], "yard");
    assert!(e.view()["pending_target"].is_null());
    assert!(e.redirect(&m, Zone::Deck, 200).is_err());
    human.set_shield(&mut m, 1.0).unwrap();
    e.tick(&mut m, &calls::shared(), 201).unwrap();
    assert_eq!(human.shield(&m).unwrap(), 1.0);
}

#[test]
fn late_arrival_failure_withdraws_the_patrol_and_leaves_capture_open() {
    let (mut m, mut e, _, _) = patrol();
    let due = 2 + CUE + ARRIVAL_TIMEOUT;
    e.redirect(&m, Zone::Deck, due - CUE).unwrap();
    e.pilot.as_mut().unwrap().defenders.push(Defender::new(
        PhantomHandle(0xffff_0124),
        "missing".into(),
        e.plan.arrivals[1],
    ));
    e.tick(&mut m, &calls::shared(), due).unwrap();
    let status = e.view();
    assert_eq!(status["phase"], "cleared");
    assert_eq!(status["objective_complete"], false);
    assert_eq!(status["alive"], 0);
    assert_eq!(status["target"], "yard");
    assert!(status["pending_target"].is_null());
    assert_eq!(hold(&mut e, Some(Zone::Deck), HOLD), 1);
    assert_eq!(e.view()["objective_complete"], true);
}

#[cfg(feature = "rules")]
#[test]
fn guidance_follows_the_live_control_and_replaces_both_choices_at_the_exit() {
    let mut p = plan();
    p.sequence = Sequence::Either;
    let mut e = Encounter::new(p, 1, 1);
    let view = |e: &Encounter| e.objective.guidance(&e.plan, Some(e.plan.deck));
    let choices = view(&e).targets;
    let deck = choices[0].unwrap();
    assert_eq!((deck.label, deck.at, deck.metres), ("Upper deck", e.plan.deck, Some(0)));
    let yard = choices[1].unwrap();
    assert_eq!((yard.label, yard.at), ("Yard", e.plan.yard));
    hold(&mut e, Some(Zone::Yard), HOLD / 2);
    assert_eq!(view(&e).capture, Some(0.5));
    assert_eq!(view(&e).targets, [Some(yard), Some(deck)]);
    hold(&mut e, Some(Zone::Yard), HOLD / 2);
    let exit = view(&e);
    assert_eq!(exit.text, "Proceed to the exit");
    assert_eq!(exit.capture, None);
    assert_eq!(exit.targets[0].unwrap().at, e.plan.exit);
    assert_eq!(exit.targets[1], None);

    let mut p = plan();
    p.sequence = Sequence::Relay;
    let mut e = Encounter::new(p, 1, 1);
    assert_eq!(view(&e).targets, [Some(deck), None]);
    hold(&mut e, Some(Zone::Deck), HOLD);
    assert_eq!(view(&e).targets, [Some(yard), None]);
    assert_eq!(view(&e).text, "2 of 2 - Hold the yard");
}

#[test]
fn native_controls_cannot_bypass_even_one_surviving_defender() {
    for sequence in [Sequence::Single, Sequence::Relay, Sequence::Either] {
        let mut p = plan();
        p.sequence = sequence;
        let mut goal = Objective::new(p.objective);
        for at in [p.yard, p.deck] {
            for _ in 0..=HOLD {
                assert_eq!(
                    goal.advance_native(&p, Some((1, at)), &[p.deck], || unreachable!())
                        .unwrap(),
                    None
                );
            }
        }
        assert!(goal.secured.is_empty());
        assert_eq!(goal.held, 0);
        goal.advance_native(&p, None, &[], || unreachable!())
            .unwrap();
        assert!(!goal.complete());
    }
}

#[test]
fn undefended_intel_can_be_taken_during_combat_but_delivery_requires_clearance() {
    let mut p = plan();
    p.sequence = Sequence::Relay;
    for origin in [Zone::Yard, Zone::Deck] {
        p.objective = origin;
        let mut goal = Objective::new(origin);
        let pickup = p.point(origin);
        let drop = p.point(origin.other());
        let mut at = |unit, pos, enemies: &[Point]| {
            goal.advance_native(&p, Some((unit, pos)), enemies, || unreachable!())
                .unwrap()
        };
        assert_eq!(at(1, pickup, &[pickup]), None);
        assert_eq!(at(1, pickup, &[drop]), Some(origin));
        assert_eq!(at(1, drop, &[pickup]), None);
        assert_eq!(at(2, drop, &[pickup]), None);
        assert_eq!(at(2, pickup, &[drop]), Some(origin));
        assert!(!goal.complete());
        assert_eq!(goal.secured, [origin]);
        goal.advance_native(&p, Some((2, drop)), &[], || Ok(())).unwrap();
        assert!(goal.complete());
    }
}

#[test]
fn native_sweep_requires_the_upper_level_and_awards_once() {
    let p = plan();
    let mut goal = Objective::new(p.objective);
    let at = |point| Some((1, point));
    let [x, y, z] = p.deck;
    for outside in [p.yard, [x + 15.1, y, z], [x, y, z - 1.6]] {
        goal.advance_native(&p, at(outside), &[], || unreachable!())
            .unwrap();
    }
    assert!(
        goal.advance_native(&p, at(p.deck), &[], || Err("failed reward".into()))
            .is_err()
    );
    assert!(!goal.complete());
    assert!(goal.secured.is_empty());
    assert_eq!(
        goal.advance_native(&p, at([x - 10., y, z]), &[], || Ok(()))
            .unwrap(),
        Some(Zone::Deck)
    );
    assert!(goal.complete());
    assert_eq!(
        goal.advance_native(&p, at(p.deck), &[], || unreachable!())
            .unwrap(),
        None
    );
}

#[test]
fn native_intel_must_reach_the_other_site_on_the_same_living_unit() {
    for origin in [Zone::Yard, Zone::Deck] {
        let mut p = plan();
        p.sequence = Sequence::Relay;
        p.objective = origin;
        let mut goal = Objective::new(origin);
        let source = p.point(origin);
        let destination = p.point(origin.other());
        for lost in [None, Some((2, destination))] {
            assert_eq!(
                goal.advance_native(&p, Some((1, source)), &[], || unreachable!())
                    .unwrap(),
                Some(origin)
            );
            assert_eq!(goal.current, origin.other());
            goal.advance_native(&p, lost, &[], || unreachable!())
                .unwrap();
            assert!(goal.secured.is_empty());
            assert_eq!(goal.current, origin);
        }
        goal.advance_native(&p, Some((3, source)), &[], || unreachable!())
            .unwrap();
        goal.advance_native(&p, Some((3, p.exit)), &[], || unreachable!())
            .unwrap();
        assert_eq!(goal.secured, [origin]);
        assert_eq!(
            goal.advance_native(&p, Some((3, destination)), &[], || Ok(()))
                .unwrap(),
            Some(origin.other())
        );
        assert!(goal.complete());
        assert_eq!(goal.secured, [origin, origin.other()]);
    }
}

#[test]
fn native_extraction_accepts_either_site_on_arrival_after_clearance() {
    let mut p = plan();
    p.sequence = Sequence::Either;
    for zone in [Zone::Deck, Zone::Yard] {
        let mut goal = Objective::new(p.objective);
        goal.advance_native(&p, Some((1, p.exit)), &[], || unreachable!())
            .unwrap();
        assert_eq!(
            goal.advance_native(&p, Some((1, p.point(zone))), &[], || Ok(()))
                .unwrap(),
            Some(zone)
        );
        assert_eq!(goal.secured, [zone]);
        assert!(goal.complete());
    }
}

#[cfg(feature = "rules")]
#[test]
fn native_guidance_follows_the_nearest_survivor_then_the_intel_and_exit() {
    let mut p = plan();
    p.sequence = Sequence::Relay;
    let mut goal = Objective::new(p.objective);
    let marker = |goal: &Objective, enemies: &[Point]| {
        let hud = goal.native_guidance(&p, Some(p.deck), enemies);
        assert!(hud.capture.is_none());
        let target = hud.targets[0].unwrap();
        (target.label, target.at)
    };
    assert_eq!(marker(&goal, &[p.yard, p.deck]), ("Defender", p.deck));
    assert_eq!(marker(&goal, &[p.yard]), ("Intel", p.deck));
    let hud = goal.native_guidance(&p, Some(p.deck), &[p.yard]);
    assert_eq!(hud.targets[1].unwrap().at, p.yard);
    assert_eq!(marker(&goal, &[]), ("Intel", p.deck));
    goal.advance_native(&p, Some((1, p.deck)), &[], || unreachable!())
        .unwrap();
    assert_eq!(marker(&goal, &[p.yard]), ("Defender", p.yard));
    assert_eq!(marker(&goal, &[]), ("Yard", p.yard));
    goal.advance_native(&p, Some((1, p.yard)), &[], || Ok(()))
        .unwrap();
    assert_eq!(marker(&goal, &[]), ("Exit", p.exit));
}

#[test]
fn adviser_transitions_are_stable_across_status_reads_and_prioritize_completion() {
    let mut e = Encounter::new(plan(), 0, 0);
    e.advise(1, true, false, false, false);
    assert_eq!(json!(e.advice)["event"], "roster_ready");
    e.advise(2, false, true, false, false);
    e.advise(3, false, true, false, false);
    assert_eq!(json!(e.advice)["tick"], 2);
    assert_eq!(json!(e.advice)["event"], "area_clear");
    e.advise(4, false, true, false, true);
    assert_eq!(json!(e.advice)["event"], "intel_taken");
    e.advise(5, false, true, true, false);
    assert_eq!(json!(e.advice)["event"], "intel_lost");
    e.plan.index = 4;
    e.objective.held = HOLD;
    e.advise(6, false, true, false, true);
    assert_eq!(json!(e.advice)["event"], "expedition_complete");
}

#[test]
fn stores_relay_requires_entry_and_the_same_carrier() {
    let mut p = plan();
    p.sequence = Sequence::Relay;
    p.objective = Zone::Deck;
    let stores = [p.deck[0] + 6., p.deck[1] + 3.5, p.yard[2] + 0.03];
    p.intel = Some(stores);
    let mut goal = Objective::new(p.objective);
    let mut visit = |id, at, guards: &[Point]| {
        goal.advance_native(&p, Some((id, at)), guards, || Ok(())).unwrap()
    };
    assert_eq!(visit(1, p.deck, &[]), None);
    assert_eq!(visit(1, stores, &[stores]), None);
    assert_eq!(visit(1, stores, &[p.deck]), Some(Zone::Deck));
    assert_eq!(visit(1, p.yard, &[p.deck]), None);
    assert_eq!(visit(2, p.yard, &[]), None);
    assert_eq!(visit(2, stores, &[]), Some(Zone::Deck));
    assert_eq!(visit(2, p.yard, &[]), Some(Zone::Yard));
    assert!(goal.complete());
}
