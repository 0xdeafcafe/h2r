//! The gate against a scripted game and invented names.

use agent_proto::firefight::{CommandParams, Refusal, Skull, State};
use serde_json::{Value, json};

use super::apply::{self, commands, sun_params};
use super::*;
use crate::director::actions::{Arrive, SendAt};

struct Link {
    methods: Vec<&'static str>,
    calls: Vec<(String, Value)>,
    seq: u32,
    fail: Option<&'static str>,
}

impl Link {
    fn new() -> Self {
        Link {
            methods: vec!["firefight.command", "render.sun"],
            calls: Vec::new(),
            seq: 0,
            fail: None,
        }
    }
}

impl GameLink for Link {
    fn has(&self, method: &str) -> bool {
        self.methods.contains(&method)
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.calls.push((method.to_owned(), params));
        if let Some(f) = self.fail {
            return Err(f.into());
        }
        if method == "render.sun" {
            return Ok(
                json!({"live": {"yaw": 10.0, "pitch": 40.0, "scale": 1.0, "sweeping": false}}),
            );
        }
        self.seq += 1;
        Ok(
            json!({"appended": {"seq": self.seq, "tick": 400}, "held": false,
            "log": {"seq": self.seq, "tick": 400, "hash": "", "applied": 0}}),
        )
    }
}

fn tuning() -> GateTuning {
    GateTuning {
        class_cost: [("zorp", 1), ("blob", 4)]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
        ..GateTuning::default()
    }
}

/// A place of the given lattice cells; the first player of `obs()` is far from all.
fn place(id: &str, cells: &[[i32; 2]]) -> crate::director::places::Place {
    crate::director::places::Place {
        id: id.into(),
        note: format!("the {id} ground"),
        spec: serde_json::from_value(json!({"cells": cells})).unwrap(),
    }
}

fn gate() -> Gate {
    Gate::new(
        Catalogue {
            classes: ["zorp", "blob"].into_iter().map(String::from).collect(),
            zones: [1u8, 2, 3].into_iter().collect(),
            max_count: 8,
            max_tier: 3,
            places: vec![place("a", &[[0, 0], [1, 0]]), place("b", &[[0, 5]]), place("c", &[[0, 9], [1, 9]])],
        },
        tuning(),
    )
}

fn obs() -> Obs {
    serde_json::from_value(json!({
        "v": 1, "t": 12, "tick": 1000, "phase": "fighting", "set": 0, "round": 1, "wave": 1,
        "plan": "calm",
        "team": {"lives": 5, "score": 0, "alive": 1, "down": 0, "skulls": []},
        "players": [{"id": 0, "alive": true, "hp": 1.0, "shield": 1.0, "zone": 1, "zone_wu": 5.0,
            "base_wu": 50.0, "vehicle": null, "weapon": null, "speed": 3.0, "hit_10s": 0.0,
            "deaths": 0, "since_death": 0, "idle": 0, "look_zone": null, "look_at": "away"}],
        "zones": [
            {"id": 1, "player_wu": 5.0, "reach_s": 2.0, "actors": 0, "looked_30s": false, "visited": true},
            {"id": 2, "player_wu": 60.0, "reach_s": 24.0, "actors": 0, "looked_30s": false, "visited": false},
            {"id": 3, "player_wu": 90.0, "reach_s": 3.0, "actors": 0, "looked_30s": false, "visited": false}],
        "threat": {"live": 0, "cap": 20, "reserve": 0, "allies": 0, "mine": 0, "by_class": {},
            "engaging": 0, "nearest_wu": null, "far": 0},
        "pace": {"now": 0.5, "avg_30s": 0.5, "avg_120s": 0.5, "target": 0.5, "kills_30s": 0,
            "since_kill": 0, "since_spawn": 0, "since_action": 0},
        "budget": {"actors_free": 6, "threat_left": 12, "actions_left_10s": 3, "turns_left": 100,
            "frame_ms_p99": null},
        "last": [], "events": [], "gaps": []
    }))
    .unwrap()
}

fn plan() -> RoomPlan {
    serde_json::from_value(json!({
        "id": "calm", "note": "", "pace_target": [0.5, 0.5, 0.5, 0.5, 0.5], "threat_points": 20,
        "verbs": ["spawn_squad", "send_squad", "withdraw_squad", "set_skull", "give_lives",
            "bring_back", "bonus_round", "set_sun", "open_place"],
        "skulls": ["famine", "low_gravity"], "sun": null, "rules": []
    }))
    .unwrap()
}

fn reply(actions: Vec<Action>) -> Reply {
    Reply {
        based_on_tick: 1000,
        plan: "calm".into(),
        actions,
        why: "x".into(),
    }
}

fn spawn(class: &str, count: u8, zone: u8, arrival: Arrive) -> Action {
    Action::SpawnSquad {
        class: class.into(),
        count,
        zone,
        arrival,
        weapon_tier: 1,
    }
}

fn judge1(g: &mut Gate, a: Action, o: &Obs, source: Source) -> Verdict {
    let mut v = g.judge(&reply(vec![a]), o, &plan(), source);
    assert_eq!(v.len(), 1);
    v.remove(0)
}

fn refused(v: &Verdict, check: Check) {
    assert_eq!(v.kind, VerdictKind::Refused, "{v:?}");
    assert_eq!(v.check, check, "{v:?}");
    assert!(!v.reason.is_empty() && v.reason.len() <= 120);
}

#[test]
fn shape_refuses() {
    let mut g = gate();
    let o = obs();
    let wait = Action::Wait { reason: "r".into() };
    let v = g.judge(&reply(vec![wait.clone(); 4]), &o, &plan(), Source::Policy);
    assert_eq!(v.len(), 4);
    v.iter().for_each(|v| refused(v, Check::Shape));

    let mut r = reply(vec![wait]);
    r.why = "y".repeat(161);
    refused(&g.judge(&r, &o, &plan(), Source::Policy)[0], Check::Shape);

    refused(
        &judge1(
            &mut g,
            Action::Jump { round: 0, wave: 0 },
            &o,
            Source::Rush,
        ),
        Check::Shape,
    );
    refused(
        &judge1(&mut g, spawn("zorp", 0, 2, Arrive::Pod), &o, Source::Policy),
        Check::Shape,
    );
    refused(
        &judge1(&mut g, spawn("zorp", 9, 2, Arrive::Pod), &o, Source::Policy),
        Check::Shape,
    );
    refused(
        &judge1(&mut g, Action::GiveLives { add: 4 }, &o, Source::Policy),
        Check::Shape,
    );
    refused(
        &judge1(
            &mut g,
            Action::BonusRound { seconds: 10 },
            &o,
            Source::Policy,
        ),
        Check::Shape,
    );
    let mut p = plan();
    p.verbs.retain(|v| v != "set_sun");
    let sun = Action::SetSun {
        yaw: Some(1.0),
        pitch: None,
        scale: None,
        seconds: 0,
    };
    let v = g.judge(&reply(vec![sun]), &o, &p, Source::Rush);
    refused(&v[0], Check::Shape);
}

#[test]
fn ids_refuse() {
    let mut g = gate();
    let o = obs();
    refused(
        &judge1(&mut g, spawn("nope", 1, 2, Arrive::Pod), &o, Source::Policy),
        Check::Ids,
    );
    refused(
        &judge1(&mut g, spawn("zorp", 1, 9, Arrive::Pod), &o, Source::Policy),
        Check::Ids,
    );
    refused(
        &judge1(
            &mut g,
            Action::SendSquad {
                slot: 16,
                at: SendAt::Base,
            },
            &o,
            Source::Policy,
        ),
        Check::Ids,
    );
    refused(
        &judge1(
            &mut g,
            Action::SendSquad {
                slot: 3,
                at: SendAt::Base,
            },
            &o,
            Source::Policy,
        ),
        Check::Ids,
    );
    refused(
        &judge1(&mut g, Action::BringBack { player: 2 }, &o, Source::Policy),
        Check::Ids,
    );
}

#[test]
fn reply_301_ticks_old_is_stale() {
    let mut g = gate();
    let mut o = obs();
    o.tick = 1301;
    let v = judge1(
        &mut g,
        Action::Wait { reason: "r".into() },
        &o,
        Source::Policy,
    );
    assert_eq!((v.kind, v.check), (VerdictKind::Stale, Check::Stale));
    o.tick = 1300;
    let v = judge1(
        &mut g,
        Action::Wait { reason: "r".into() },
        &o,
        Source::Policy,
    );
    assert_eq!(v.kind, VerdictKind::Ok);
}

#[test]
fn wave_change_is_stale() {
    let mut g = gate();
    let o = obs();
    g.judge(&reply(vec![]), &o, &plan(), Source::Policy);
    let mut later = obs();
    later.tick = 1030;
    later.wave = 2;
    let v = judge1(
        &mut g,
        Action::Wait { reason: "r".into() },
        &later,
        Source::Policy,
    );
    assert_eq!(v.kind, VerdictKind::Stale);
}

#[test]
fn count_clips_to_the_engine_budget_then_the_threat() {
    let mut g = gate();
    let mut o = obs();
    let j = g.judge_actions(
        &reply(vec![spawn("zorp", 8, 2, Arrive::Pod)]),
        &o,
        &plan(),
        Source::Policy,
    );
    assert_eq!(
        (j[0].verdict.kind, j[0].verdict.check),
        (VerdictKind::Clipped, Check::EngineBudget)
    );
    assert!(matches!(
        j[0].action,
        Some(Action::SpawnSquad { count: 6, .. })
    ));

    // 12 points, blob costs 4: 3 fit.
    o.budget.actors_free = 8;
    let mut g = gate();
    let j = g.judge_actions(
        &reply(vec![spawn("blob", 5, 2, Arrive::Pod)]),
        &o,
        &plan(),
        Source::Policy,
    );
    assert_eq!(
        (j[0].verdict.kind, j[0].verdict.check),
        (VerdictKind::Clipped, Check::DirectorBudget)
    );
    assert!(matches!(
        j[0].action,
        Some(Action::SpawnSquad { count: 3, .. })
    ));

    o.budget.actors_free = 0;
    let mut g = gate();
    refused(
        &judge1(&mut g, spawn("zorp", 1, 2, Arrive::Pod), &o, Source::Policy),
        Check::EngineBudget,
    );
    o.budget.actors_free = 6;
    o.budget.threat_left = 3;
    refused(
        &judge1(&mut g, spawn("blob", 1, 2, Arrive::Pod), &o, Source::Policy),
        Check::DirectorBudget,
    );
    o.budget.threat_left = 12;
    o.budget.frame_ms_p99 = Some(25.0);
    refused(
        &judge1(&mut g, spawn("zorp", 1, 2, Arrive::Pod), &o, Source::Policy),
        Check::EngineBudget,
    );
}

#[test]
fn a_second_spawn_in_a_reply_sees_the_first() {
    let mut g = gate();
    let o = obs();
    let r = reply(vec![
        spawn("zorp", 5, 2, Arrive::Pod),
        spawn("zorp", 5, 2, Arrive::Pod),
    ]);
    let j = g.judge_actions(&r, &o, &plan(), Source::Policy);
    assert!(matches!(
        j[1].action,
        Some(Action::SpawnSquad { count: 1, .. })
    ));
}

#[test]
fn director_budget_rate_skull_and_lives() {
    let mut g = gate();
    let o = obs();
    let skull = |on| Action::SetSkull {
        id: Skull::LowGravity,
        on,
    };
    assert_eq!(
        judge1(&mut g, skull(true), &o, Source::Policy).kind,
        VerdictKind::Ok
    );
    refused(
        &judge1(&mut g, skull(false), &o, Source::Policy),
        Check::DirectorBudget,
    );
    refused(
        &judge1(
            &mut gate(),
            Action::SetSkull {
                id: Skull::Angry,
                on: true,
            },
            &o,
            Source::Policy,
        ),
        Check::DirectorBudget,
    );
    // Manual skips the gap.
    assert_eq!(
        judge1(&mut g, skull(false), &o, Source::Manual).kind,
        VerdictKind::Ok
    );

    let mut g = gate();
    assert_eq!(
        judge1(&mut g, Action::GiveLives { add: 1 }, &o, Source::Policy).kind,
        VerdictKind::Ok
    );
    refused(
        &judge1(&mut g, Action::GiveLives { add: 1 }, &o, Source::Policy),
        Check::DirectorBudget,
    );

    let mut g = gate();
    let acts = vec![
        Action::GiveLives { add: 1 },
        Action::BringBack { player: 0 },
        Action::SetSkull {
            id: Skull::Famine,
            on: true,
        },
    ];
    assert!(
        g.judge(&reply(acts), &o, &plan(), Source::Policy)
            .iter()
            .all(|v| v.kind == VerdictKind::Ok)
    );
    let v = judge1(&mut g, Action::BringBack { player: 0 }, &o, Source::Policy);
    refused(&v, Check::DirectorBudget);
}

#[test]
fn reach_foot_refused_pod_and_ship_allowed() {
    let mut g = gate();
    let o = obs();
    // Zone 3 is 3.0 s away: under the 4 s line.
    refused(
        &judge1(
            &mut g,
            spawn("zorp", 1, 3, Arrive::Foot),
            &o,
            Source::Policy,
        ),
        Check::Reach,
    );
    // Zone 1 is 5 wu away.
    refused(
        &judge1(
            &mut g,
            spawn("zorp", 1, 1, Arrive::Foot),
            &o,
            Source::Policy,
        ),
        Check::Reach,
    );
    // The same with the player in a vehicle (the zone's reach is that vehicle's).
    let mut v = obs();
    v.players[0].vehicle = Some("jeep".into());
    v.zones[2].reach_s = 3.0;
    refused(
        &judge1(
            &mut g,
            spawn("zorp", 1, 3, Arrive::Foot),
            &v,
            Source::Policy,
        ),
        Check::Reach,
    );
    let j = g.judge(
        &reply(vec![
            spawn("zorp", 1, 3, Arrive::Pod),
            spawn("zorp", 1, 3, Arrive::Ship),
        ]),
        &o,
        &plan(),
        Source::Policy,
    );
    assert!(j.iter().all(|v| v.kind == VerdictKind::Ok), "{j:?}");
    // Far enough on foot.
    assert_eq!(
        judge1(
            &mut gate(),
            spawn("zorp", 1, 2, Arrive::Foot),
            &o,
            Source::Policy
        )
        .kind,
        VerdictKind::Ok
    );
}

#[test]
fn phases_gate_the_verbs() {
    let mut g = gate();
    let mut o = obs();
    refused(
        &judge1(
            &mut g,
            Action::BonusRound { seconds: 30 },
            &o,
            Source::Policy,
        ),
        Check::EngineBudget,
    );
    refused(
        &judge1(
            &mut g,
            Action::Jump { round: 1, wave: 0 },
            &o,
            Source::Manual,
        ),
        Check::EngineBudget,
    );
    let sun = Action::SetSun {
        yaw: Some(5.0),
        pitch: None,
        scale: None,
        seconds: 0,
    };
    refused(
        &judge1(&mut g, sun.clone(), &o, Source::Policy),
        Check::EngineBudget,
    );
    o.phase = Phase::Intermission;
    assert_eq!(
        judge1(&mut g, sun, &o, Source::Policy).kind,
        VerdictKind::Ok
    );
    assert_eq!(
        judge1(
            &mut g,
            Action::Jump { round: 1, wave: 0 },
            &o,
            Source::Manual
        )
        .kind,
        VerdictKind::Ok
    );
    o.phase = Phase::Bonus;
    refused(
        &judge1(&mut g, Action::BringBack { player: 0 }, &o, Source::Policy),
        Check::EngineBudget,
    );
}

fn sent(a: &Action, slots: &mut Slots, link: &mut Link) -> Value {
    let n = link.calls.len();
    let ap = apply::send(link, a, slots);
    assert_eq!(ap.engine_error, None, "{ap:?}");
    assert_eq!(link.calls.len(), n + 1);
    link.calls.last().unwrap().1.clone()
}

#[test]
fn every_verb_maps_to_its_command_json() {
    let mut s = Slots::new();
    s.refresh(&[], 1000, 5);
    let mut l = Link::new();
    assert_eq!(
        sent(&spawn("zorp", 2, 2, Arrive::Foot), &mut s, &mut l),
        json!({"command": {"place_squad": {"slot": 15, "class": "zorp", "count": 2, "zone": 2, "weapon_tier": 1}}})
    );
    assert_eq!(
        sent(&spawn("zorp", 2, 2, Arrive::Pod), &mut s, &mut l),
        json!({"command": {"drop_squad": {"slot": 14, "class": "zorp", "count": 2, "zone": 2,
            "weapon_tier": 1, "arrival": "pod", "ship": "phantom"}}})
    );
    assert_eq!(
        sent(&spawn("zorp", 2, 2, Arrive::Ship), &mut s, &mut l)["command"]["drop_squad"]["arrival"],
        "ship"
    );
    assert_eq!(
        sent(
            &Action::SendSquad {
                slot: 15,
                at: SendAt::Players
            },
            &mut s,
            &mut l
        ),
        json!({"command": {"target": {"slot": 15, "team": 0}}})
    );
    assert_eq!(
        sent(
            &Action::SendSquad {
                slot: 15,
                at: SendAt::Base
            },
            &mut s,
            &mut l
        ),
        json!({"command": {"hunt": {"slot": 15}}})
    );
    assert_eq!(
        sent(&Action::WithdrawSquad { slot: 14 }, &mut s, &mut l),
        json!({"command": {"erase_squad": {"slot": 14}}})
    );
    assert_eq!(
        sent(
            &Action::SetSkull {
                id: Skull::LowGravity,
                on: true
            },
            &mut s,
            &mut l
        ),
        json!({"command": {"skull": {"id": "low_gravity", "on": true}}})
    );
    assert_eq!(
        sent(&Action::GiveLives { add: 2 }, &mut s, &mut l),
        json!({"command": {"lives": {"pool": 7}}})
    );
    assert_eq!(
        sent(&Action::BringBack { player: 0 }, &mut s, &mut l),
        json!({"command": {"respawn": {"player": 0}}})
    );
    assert_eq!(
        sent(&Action::BonusRound { seconds: 30 }, &mut s, &mut l),
        json!({"command": {"bonus": {"on": true, "ticks": 900}}})
    );
    // Every command parses back as CommandParams.
    for (_, p) in &l.calls {
        serde_json::from_value::<CommandParams>(p.clone()).unwrap();
    }
    // jump: two calls, round then wave.
    let n = l.calls.len();
    let ap = apply::send(&mut l, &Action::Jump { round: 2, wave: 1 }, &mut s);
    assert_eq!(ap.seq, Some(l.seq));
    assert_eq!(l.calls[n].1, json!({"command": {"round": {"index": 2}}}));
    assert_eq!(l.calls[n + 1].1, json!({"command": {"wave": {"index": 1}}}));
    assert_eq!(
        commands(&Action::Wait { reason: "r".into() }, None, 0),
        vec![]
    );
}

#[test]
fn sun_sets_and_sweeps() {
    let mut s = Slots::new();
    let mut l = Link::new();
    let a = Action::SetSun {
        yaw: Some(80.0),
        pitch: Some(30.0),
        scale: Some(0.5),
        seconds: 0,
    };
    assert_eq!(
        sent(&a, &mut s, &mut l),
        json!({"yaw": 80.0, "pitch": 30.0, "scale": 0.5})
    );
    let a = Action::SetSun {
        yaw: Some(80.0),
        pitch: None,
        scale: None,
        seconds: 20,
    };
    let ap = apply::send(&mut l, &a, &mut s);
    assert_eq!((ap.method.as_str(), ap.seq), ("render.sun", None));
    assert_eq!(
        l.calls.last().unwrap().1,
        json!({"sweep": {"from": 10.0, "to": 80.0, "seconds": 20}})
    );
    assert_eq!(sun_params(&Action::Wait { reason: "r".into() }, None), None);
}

#[test]
fn slots_take_the_highest_free_and_guard_own_squads() {
    let mut g = gate();
    let o = obs();
    g.slots.refresh(&[15, 14], 1000, 5);
    let mut l = Link::new();
    let j = g.run(
        &mut l,
        &reply(vec![spawn("zorp", 1, 2, Arrive::Pod)]),
        &o,
        &plan(),
        Source::Policy,
    );
    assert_eq!(j[0].applied.as_ref().unwrap().slot, Some(13));
    // Not its own: refused. Its own: allowed.
    refused(
        &judge1(
            &mut g,
            Action::WithdrawSquad { slot: 14 },
            &o,
            Source::Policy,
        ),
        Check::Ids,
    );
    assert_eq!(
        judge1(
            &mut g,
            Action::SendSquad {
                slot: 13,
                at: SendAt::Base
            },
            &o,
            Source::Manual
        )
        .kind,
        VerdictKind::Ok
    );
    // A player looking at its zone holds the withdraw.
    let mut looking = obs();
    looking.players[0].look_zone = Some(2);
    refused(
        &judge1(
            &mut g,
            Action::WithdrawSquad { slot: 13 },
            &looking,
            Source::Manual,
        ),
        Check::Reach,
    );
    // Gone past the grace: stale.
    g.slots.refresh(&[15, 14], 1200, 5);
    let v = judge1(
        &mut g,
        Action::SendSquad {
            slot: 13,
            at: SendAt::Base,
        },
        &o,
        Source::Manual,
    );
    assert_eq!((v.kind, v.check), (VerdictKind::Stale, Check::Stale));
    assert_eq!(g.slots.highest_free(), Some(13));
}

#[test]
fn a_failed_call_gives_the_slot_back_and_a_missing_method_is_not_called() {
    let mut s = Slots::new();
    let mut l = Link::new();
    l.fail = Some("REFUSED");
    let ap = apply::send(&mut l, &spawn("zorp", 1, 2, Arrive::Pod), &mut s);
    assert_eq!(
        (ap.seq, ap.engine_error.as_deref()),
        (None, Some("REFUSED"))
    );
    assert_eq!(s.free_count(), 16);
    let mut l = Link::new();
    l.methods.clear();
    let ap = apply::send(&mut l, &Action::BringBack { player: 0 }, &mut s);
    assert!(ap.engine_error.is_some() && l.calls.is_empty());
}

#[test]
fn confirm_names_the_engine_error_for_its_seq() {
    let mut g = gate();
    let o = obs();
    let mut l = Link::new();
    let mut v = g.run(
        &mut l,
        &reply(vec![
            Action::BringBack { player: 0 },
            Action::GiveLives { add: 1 },
        ]),
        &o,
        &plan(),
        Source::Policy,
    );
    assert_eq!(v[0].applied.as_ref().unwrap().seq, Some(1));
    let state = State {
        errors: vec![
            Refusal {
                seq: Some(1),
                tick: 410,
                error: "player is not down".into(),
            },
            Refusal {
                seq: None,
                tick: 411,
                error: "ai switch".into(),
            },
        ],
        ..State::default()
    };
    apply::confirm(&state, &mut v);
    assert_eq!(
        v[0].applied.as_ref().unwrap().engine_error.as_deref(),
        Some("player is not down")
    );
    assert_eq!(v[1].applied.as_ref().unwrap().engine_error, None);
}

#[test]
fn judge_does_not_call_the_game() {
    // `judge` has no link; `run` is the only caller, and skips waits.
    let mut g = gate();
    let mut l = Link::new();
    let v = g.run(
        &mut l,
        &reply(vec![Action::Wait { reason: "r".into() }]),
        &obs(),
        &plan(),
        Source::Policy,
    );
    assert!(l.calls.is_empty() && v[0].applied.is_none());
}

fn open(id: &str) -> Action {
    Action::OpenPlace { place: id.into() }
}

/// `obs()` with its player at `pos` and the clock at `tick`.
fn obs_at(pos: Option<[f32; 3]>, tick: u64) -> Obs {
    let mut o = obs();
    o.tick = tick;
    o.players[0].pos = pos;
    o
}

fn reply_at(o: &Obs, actions: Vec<Action>) -> Reply {
    Reply {
        based_on_tick: o.tick,
        plan: "calm".into(),
        actions,
        why: "x".into(),
    }
}

fn judge_at(g: &mut Gate, o: &Obs, a: Action, source: Source) -> Verdict {
    g.judge(&reply_at(o, vec![a]), o, &plan(), source).remove(0)
}

/// Far from every cell of `place()`: the ground is around x 0..64, y 0..320.
const FAR: [f32; 3] = [500.0, 500.0, 0.0];

#[test]
fn open_place_ids_names_a_place_of_the_map_not_open_already() {
    let mut g = gate();
    let o = obs_at(Some(FAR), 1000);
    refused(&judge_at(&mut g, &o, open("nowhere"), Source::Policy), Check::Ids);
    let v = judge_at(&mut g, &o, open("a"), Source::Policy);
    assert_eq!((v.kind, v.check), (VerdictKind::Ok, Check::Confirm));
    assert_eq!(g.open_ids().collect::<Vec<_>>(), ["a"]);
    // Open: a second open of the same place is refused, later too.
    let later = obs_at(Some(FAR), 1000 + 61 * 30);
    let v = judge_at(&mut g, &later, open("a"), Source::Policy);
    refused(&v, Check::Ids);
    assert!(v.reason.contains("open already"));
}

#[test]
fn open_place_needs_the_plan_to_list_the_verb_for_a_model() {
    let mut g = gate();
    let o = obs_at(Some(FAR), 1000);
    let mut p = plan();
    p.verbs.retain(|v| v != "open_place");
    let v = g.judge(&reply_at(&o, vec![open("a")]), &o, &p, Source::Rush);
    refused(&v[0], Check::Shape);
    let v = g.judge(&reply_at(&o, vec![open("a")]), &o, &plan(), Source::Rush);
    assert_eq!(v[0].kind, VerdictKind::Ok);
}

#[test]
fn open_place_is_one_in_place_gap_s() {
    let mut g = gate();
    let o = obs_at(Some(FAR), 1000);
    assert_eq!(judge_at(&mut g, &o, open("a"), Source::Policy).kind, VerdictKind::Ok);
    let soon = obs_at(Some(FAR), 1000 + 59 * 30);
    refused(&judge_at(&mut g, &soon, open("b"), Source::Policy), Check::DirectorBudget);
    let then = obs_at(Some(FAR), 1000 + 60 * 30);
    assert_eq!(judge_at(&mut g, &then, open("b"), Source::Policy).kind, VerdictKind::Ok);
}

#[test]
fn open_place_stops_at_place_cells_open_in_all() {
    let mut g = gate();
    g.tuning.place_cells = 3;
    g.tuning.place_gap_s = 0;
    let o = obs_at(Some(FAR), 1000);
    assert_eq!(judge_at(&mut g, &o, open("a"), Source::Policy).kind, VerdictKind::Ok);
    assert_eq!(g.open_cells(), 2);
    // `c` has two cells: 2 + 2 is over 3.
    let v = judge_at(&mut g, &o, open("c"), Source::Policy);
    refused(&v, Check::DirectorBudget);
    assert!(v.reason.contains("3 cells"), "{}", v.reason);
    // `b` has one: 2 + 1 fits.
    assert_eq!(judge_at(&mut g, &o, open("b"), Source::Policy).kind, VerdictKind::Ok);
    assert_eq!(g.open_cells(), 3);
}

#[test]
fn open_place_reach_refuses_a_live_player_within_place_clear_wu() {
    let mut g = gate();
    // Cells [0, 0] and [1, 0] span x 0..64, y 0..32: 12 wu east of them is 76.
    let near = obs_at(Some([76.0, 16.0, 3.0]), 1000);
    let v = judge_at(&mut g, &near, open("a"), Source::Policy);
    refused(&v, Check::Reach);
    assert!(v.reason.contains("12 wu"), "{}", v.reason);
    // The owner's own call meets it too.
    refused(&judge_at(&mut g, &near, open("a"), Source::Manual), Check::Reach);
    assert!(g.open_ids().next().is_none(), "a refusal opens nothing");
    let clear = obs_at(Some([76.5, 16.0, 3.0]), 1000);
    assert_eq!(judge_at(&mut g, &clear, open("a"), Source::Policy).kind, VerdictKind::Ok);
}

#[test]
fn open_place_reach_ignores_the_dead_and_refuses_an_unknown_position() {
    let mut g = gate();
    let mut o = obs_at(None, 1000);
    let v = judge_at(&mut g, &o, open("a"), Source::Policy);
    refused(&v, Check::Reach);
    assert!(v.reason.contains("not known"), "{}", v.reason);
    o.players[0].alive = false;
    assert_eq!(judge_at(&mut g, &o, open("a"), Source::Policy).kind, VerdictKind::Ok);
}

/// A game that lists what a place needs.
struct PlaceLink {
    calls: Vec<(String, Value)>,
    fail_patch: bool,
}

impl GameLink for PlaceLink {
    fn has(&self, method: &str) -> bool {
        matches!(method, "edit.map" | "world.patch.set")
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.calls.push((method.to_owned(), params));
        match method {
            "edit.map" => Ok(json!({"epoch": 4})),
            "world.patch.set" if self.fail_patch => Err("the game refused the patches".into()),
            _ => Ok(json!({"set": 2, "tick": 777})),
        }
    }
}

#[test]
fn open_place_is_sent_as_its_terrain_and_marked_open() {
    let mut g = gate();
    let mut l = PlaceLink { calls: Vec::new(), fail_patch: false };
    let o = obs_at(Some(FAR), 1000);
    let v = g.run(&mut l, &reply_at(&o, vec![open("a")]), &o, &plan(), Source::Policy);
    assert_eq!(v[0].kind, VerdictKind::Ok);
    let ap = v[0].applied.as_ref().unwrap();
    assert_eq!((ap.method.as_str(), ap.tick, ap.seq, ap.engine_error.clone()), ("world.patch.set", 777, None, None));
    let names: Vec<&str> = l.calls.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(names, ["edit.map", "world.patch.set"]);
    let ids: Vec<&Value> = l.calls[1].1["patches"].as_array().unwrap().iter().map(|p| &p["id"]).collect();
    assert_eq!(ids, [&json!("a:0,0"), &json!("a:1,0")]);
    assert!(g.place_lines()[0].ends_with("(2 cells, open)"));
    assert!(g.place_lines()[1].ends_with("(1 cells, closed)"));
}

#[test]
fn a_failed_apply_leaves_the_place_closed_and_free_to_try_again() {
    let mut g = gate();
    let mut l = PlaceLink { calls: Vec::new(), fail_patch: true };
    let o = obs_at(Some(FAR), 1000);
    let v = g.run(&mut l, &reply_at(&o, vec![open("a")]), &o, &plan(), Source::Policy);
    let ap = v[0].applied.as_ref().unwrap();
    assert!(ap.engine_error.as_deref().unwrap().contains("refused the patches"));
    assert_eq!(ap.method, "world.patch.set");
    assert!(g.open_ids().next().is_none());
    assert_eq!(g.open_cells(), 0);
    l.fail_patch = false;
    let v = g.run(&mut l, &reply_at(&o, vec![open("a")]), &o, &plan(), Source::Policy);
    assert_eq!(v[0].applied.as_ref().unwrap().engine_error, None);
    assert_eq!(g.open_cells(), 2);
}

#[test]
fn a_game_without_the_patch_methods_fails_the_apply() {
    let mut g = gate();
    let mut l = Link::new();
    let o = obs_at(Some(FAR), 1000);
    let v = g.run(&mut l, &reply_at(&o, vec![open("a")]), &o, &plan(), Source::Policy);
    assert!(v[0].applied.as_ref().unwrap().engine_error.is_some());
    assert!(g.open_ids().next().is_none());
}
