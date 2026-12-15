//! The loop against an invented game: a scripted link, a brain the test
//! plays by hand and a clock the test steps. No game runs.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::*;
use crate::app::rush_run::Runner;
use crate::director::actions::Arrive;
use crate::director::brain::{Scripted, Word};
use crate::director::policy;
use crate::director::trace::read_rows;

#[derive(Default)]
struct Log {
    calls: Vec<(String, Value)>,
    tick: u64,
    seq: u32,
    wave: u8,
    /// The player's position.
    pos: [f32; 3],
}

/// An invented Firefight host: one player standing still, no actors.
#[derive(Clone)]
struct Fake {
    log: Arc<Mutex<Log>>,
    role: &'static str,
    running: bool,
    /// The map `edit.map` names; none: the game lists no `edit.map`.
    map: Option<&'static str>,
}

impl Fake {
    fn new() -> Fake {
        let fake = Fake {
            log: Arc::default(),
            role: "host",
            running: true,
            map: None,
        };
        fake.log.lock().unwrap().wave = 2;
        fake
    }

    fn set_wave(&self, wave: u8) {
        self.log.lock().unwrap().wave = wave;
    }

    fn set_pos(&self, pos: [f32; 3]) {
        self.log.lock().unwrap().pos = pos;
    }

    fn patch_calls(&self) -> Vec<Value> {
        let log = self.log.lock().unwrap();
        log.calls
            .iter()
            .filter(|(m, _)| m == "world.patch.set")
            .map(|(_, p)| p.clone())
            .collect()
    }

    fn set_tick(&self, tick: u64) {
        self.log.lock().unwrap().tick = tick;
    }

    fn commands(&self) -> Vec<Value> {
        let log = self.log.lock().unwrap();
        log.calls
            .iter()
            .filter(|(m, _)| m == "firefight.command")
            .map(|(_, p)| p.clone())
            .collect()
    }
}

impl GameLink for Fake {
    fn has(&self, method: &str) -> bool {
        matches!(
            method,
            "firefight.state" | "firefight.kit" | "world.ai" | "world.object" | "firefight.command"
        ) || (self.map.is_some() && matches!(method, "edit.map" | "world.patch.set"))
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let mut log = self.log.lock().unwrap();
        log.calls.push((method.to_owned(), params));
        let tick = log.tick;
        Ok(match method {
            "firefight.kit" => json!({
                "kit": true,
                "slots": [0, 1, null],
                "zones": [
                    {"index": 1, "point": [0.0, 0.0, 0.0], "starts": 1},
                    {"index": 2, "point": [100.0, 0.0, 0.0], "starts": 1},
                    {"index": 3, "point": [0.0, 200.0, 0.0], "starts": 1},
                ],
                "classes": {"grunt": 4, "elite": 5},
                "bases": [[-50.0, 0.0, 0.0]],
                "characters": 6,
            }),
            "firefight.state" => json!({
                "running": self.running,
                "role": self.role,
                "team": 1,
                "director": {
                    "phase": "fighting", "round": 0, "wave": log.wave, "reserve": 3, "teams": 1,
                    "pools": [5], "scores": [100], "live_actors": 10, "live_allies": 0,
                    "cap": 20, "players": 1, "skulls": [], "held": false,
                },
                "log": {"seq": log.seq, "tick": tick, "hash": "", "applied": log.seq},
            }),
            "world.ai" => json!({"at": tick, "globals": null, "actors": []}),
            "world.object" => json!({"at": tick, "object": {
                "pos": log.pos, "aim": [0.0, -1.0, 0.0], "body": 1.0, "shield": 1.0,
                "alive": true,
            }}),
            "edit.map" => json!({"name": self.map, "epoch": 3}),
            "world.patch.set" => json!({"set": 1, "live": 1}),
            "firefight.command" => {
                log.seq += 1;
                json!({
                    "appended": {"seq": log.seq, "tick": tick},
                    "held": false,
                    "log": {"seq": log.seq, "tick": tick, "hash": "", "applied": log.seq},
                })
            }
            other => return Err(format!("{other}: no such method")),
        })
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("director-run-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn opts(mode: Mode) -> StartOpts {
    StartOpts {
        mode,
        plan: Some("open-field-1".into()),
        max_turns: 150,
        cadence_s: 8,
        dry_run: false,
        agent: None,
        model: None,
        effort: None,
        period: Duration::from_millis(5),
    }
}

/// A core over the fake, with the brain's two channels left to the test.
fn make(
    name: &str,
    o: &StartOpts,
) -> (
    Core,
    Fake,
    Receiver<Ask>,
    Sender<Result<Vec<BrainEvent>, BrainError>>,
) {
    make_on(name, o, Fake::new())
}

/// [`make`] over a game the test set up.
fn make_on(
    name: &str,
    o: &StartOpts,
    fake: Fake,
) -> (
    Core,
    Fake,
    Receiver<Ask>,
    Sender<Result<Vec<BrainEvent>, BrainError>>,
) {
    let (ask_tx, ask_rx) = mpsc::channel();
    let (ans_tx, ans_rx) = mpsc::channel();
    let asks = matches!(o.mode, Mode::Scripted | Mode::Rush).then_some(ask_tx);
    let (core, _, _) = prepare(
        Box::new(fake.clone()),
        o,
        &tmp(name),
        Arc::default(),
        asks,
        ans_rx,
    )
    .unwrap();
    (core, fake, ask_rx, ans_tx)
}

/// The push the loop sent next; it fails when it sent none.
fn next_push(rx: &Receiver<Ask>) -> Push {
    match rx.try_recv().expect("a push was sent") {
        Ask::Push(p) => p,
        Ask::Interrupt => panic!("an interrupt, not a push"),
    }
}

/// Nothing is waiting in what the loop sent the brain.
fn quiet(rx: &Receiver<Ask>) -> bool {
    rx.try_recv().is_err()
}

fn end_turn(ans: &Sender<Result<Vec<BrainEvent>, BrainError>>, reply: &str) {
    ans.send(Ok(vec![BrainEvent::TurnEnded {
        reply: reply.into(),
    }]))
    .unwrap();
}

fn grunts(zone: u8) -> Action {
    Action::SpawnSquad {
        class: "grunt".into(),
        count: 2,
        zone,
        arrival: Arrive::Pod,
        weapon_tier: 1,
    }
}

/// The session's call, as the Director's socket delivers it.
fn rush_act(core: &mut Core, actions: Vec<Action>) -> Result<Value, String> {
    let run = core.run.clone();
    core.act(Some(run), actions, Some("test".into()), Source::Rush)
}

/// Seconds `from..to` of the run, the game's tick 30 a second.
fn run_secs(core: &mut Core, fake: &Fake, from: u64, to: u64) {
    for s in from..to {
        fake.set_tick(s * 30);
        core.step(s * 1000).unwrap();
    }
}

#[test]
fn a_thirty_second_run_writes_its_rows_in_order() {
    let (mut core, fake, _asks, _ans) = make("rows", &opts(Mode::Policy));
    run_secs(&mut core, &fake, 0, 30);
    let rows = &core.rows;
    assert!(matches!(rows[0], Row::Run(_)));
    assert!(matches!(&rows[1], Row::Plan(p) if p.reason == "named" && p.plan.id == "open-field-1"));
    assert!(matches!(&rows[2], Row::Obs(o) if o.t == 0 && o.plan == "open-field-1"));
    let obs: Vec<u32> = rows
        .iter()
        .filter_map(|r| match r {
            Row::Obs(o) => Some(o.t),
            _ => None,
        })
        .collect();
    assert_eq!(obs, (0..30).collect::<Vec<_>>());
    // The one rule fires at second 11 (12 seconds under 0.12): a decision,
    // its gate row, its apply row, in that order, after that second's Obs.
    let at = rows
        .iter()
        .position(|r| matches!(r, Row::Decision(_)))
        .expect("the rule fired");
    assert!(matches!(&rows[at - 1], Row::Obs(o) if o.t == 11));
    match &rows[at] {
        Row::Decision(d) => {
            assert_eq!(d.source, Source::Policy);
            assert_eq!(d.trigger, "rule:0");
            assert!(matches!(
                &d.reply.actions[0],
                Action::SpawnSquad { class, count: 3, zone: 2, arrival: Arrive::Pod, .. }
                    if class == "grunt"
            ));
        }
        _ => unreachable!(),
    }
    assert!(matches!(&rows[at + 1], Row::Gate(g) if g.verdicts[0].kind == VerdictKind::Ok));
    assert!(matches!(&rows[at + 2], Row::Apply(a) if a.applied.seq == Some(1)));
    assert_eq!(
        rows.iter()
            .filter(|r| matches!(r, Row::Decision(_)))
            .count(),
        1
    );
    // The windows of the apply close 5, 15 and 60 s after it; 30 s run: two.
    let windows: Vec<u16> = rows
        .iter()
        .filter_map(|r| match r {
            Row::Outcome(w) => Some(w.after_s),
            _ => None,
        })
        .collect();
    assert_eq!(windows, vec![5, 15]);
    // The file holds what the core kept.
    let on_disk = read_rows(core.writer.path()).unwrap();
    assert_eq!(on_disk.len(), core.rows.len());
}

#[test]
fn the_firefight_director_is_never_held() {
    let (mut core, fake, _asks, _ans) = make("hold", &opts(Mode::Policy));
    run_secs(&mut core, &fake, 0, 30);
    let commands = fake.commands();
    assert!(!commands.is_empty());
    for p in &commands {
        assert!(p.get("director").is_none(), "{p}");
    }
}

fn rows_of<T>(core: &Core, pick: impl Fn(&Row) -> Option<&T>) -> Vec<&T> {
    core.rows.iter().filter_map(pick).collect()
}

#[test]
fn a_cadence_push_opens_a_turn_and_its_end_closes_it() {
    let (mut core, fake, pushes, ans) = make("turn", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 2);
    let push = next_push(&pushes);
    assert_eq!(push.kind, PushKind::Obs);
    assert_eq!(core.meter.pushes, 1);
    // A turn under way: no second push.
    run_secs(&mut core, &fake, 2, 7);
    assert!(quiet(&pushes));
    end_turn(&ans, "held back");
    run_secs(&mut core, &fake, 7, 8);
    let sent = rows_of(&core, |r| match r {
        Row::Push(p) => Some(p),
        _ => None,
    });
    assert_eq!(sent[0].id, push.id);
    assert_eq!(sent[0].trigger, "cadence");
    assert!(!sent[0].mid_turn);
    let turns = rows_of(&core, |r| match r {
        Row::Turn(t) => Some(t),
        _ => None,
    });
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].push, push.id);
    assert_eq!(turns[0].reply, "held back");
    assert!(!turns[0].interrupted);
    assert_eq!(core.meter.turns, 1);
}

#[test]
fn a_turn_that_never_ends_times_out_and_is_interrupted() {
    let (mut core, fake, pushes, _ans) = make("timeout", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 2);
    next_push(&pushes);
    run_secs(&mut core, &fake, 2, 40);
    let turns = rows_of(&core, |r| match r {
        Row::Turn(t) => Some(t),
        _ => None,
    });
    assert!(turns[0].interrupted);
    assert!(
        core.rows
            .iter()
            .any(|r| matches!(r, Row::Fallback(f) if f.why == "turn_timeout" && f.push == Some(0)))
    );
    // The session was told once to stop the turn, and nothing was held.
    assert!(matches!(pushes.try_recv(), Ok(Ask::Interrupt)));
    assert_eq!(core.meter.interrupts, 1);
    let interrupted = rows_of(&core, |r| match r {
        Row::Turn(t) => Some(t),
        _ => None,
    });
    assert_eq!(interrupted.len(), 1, "one interrupt, one turn row");
    assert!(
        !core
            .rows
            .iter()
            .any(|r| matches!(r, Row::Decision(d) if d.source == Source::Rush)),
        "an interrupted turn is not a wait"
    );
}

#[test]
fn a_run_out_of_turns_stops_pushing() {
    let mut o = opts(Mode::Scripted);
    o.max_turns = 1;
    let (mut core, fake, pushes, ans) = make("turns", &o);
    run_secs(&mut core, &fake, 0, 2);
    next_push(&pushes);
    end_turn(&ans, "done");
    run_secs(&mut core, &fake, 2, 30);
    assert!(quiet(&pushes), "no push once the turns are used");
    let out: Vec<&FallbackRow> = rows_of(&core, |r| match r {
        Row::Fallback(f) => Some(f),
        _ => None,
    });
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].why, "out_of_turns");
    assert_eq!(core.meter.turns_left(), 0);
}

#[test]
fn a_failed_push_is_a_fallback_and_the_policy_goes_on() {
    let (mut core, fake, pushes, ans) = make("fallback", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 2);
    next_push(&pushes);
    ans.send(Err(BrainError::Send("invented".into()))).unwrap();
    run_secs(&mut core, &fake, 2, 15);
    assert!(
        core.rows
            .iter()
            .any(|r| matches!(r, Row::Fallback(f) if f.why == "send_failed"))
    );
    assert!(
        core.rows
            .iter()
            .any(|r| matches!(r, Row::Decision(d) if d.source == Source::Policy))
    );
    assert_eq!(core.meter.fallbacks, 1);
}

#[test]
fn a_dry_run_judges_and_sends_nothing() {
    let mut o = opts(Mode::Policy);
    o.dry_run = true;
    let (mut core, fake, _asks, _ans) = make("dry", &o);
    run_secs(&mut core, &fake, 0, 30);
    assert!(fake.commands().is_empty());
    assert!(core.rows.iter().any(|r| matches!(r, Row::Decision(_))));
    assert!(
        core.rows
            .iter()
            .any(|r| matches!(r, Row::Gate(g) if g.verdicts[0].kind == VerdictKind::Ok))
    );
    assert!(!core.rows.iter().any(|r| matches!(r, Row::Apply(_))));
    assert!(lock(&core.shared).entries.iter().all(|e| e.dry));
}

#[test]
fn a_watching_run_changes_nothing() {
    let (mut core, fake, _asks, _ans) = make("watch", &opts(Mode::Off));
    run_secs(&mut core, &fake, 0, 30);
    assert!(fake.commands().is_empty());
    assert!(!core.rows.iter().any(|r| matches!(r, Row::Decision(_))));
    assert_eq!(lock(&core.shared).snapshot.state, State::Watching);
    assert!(core.act(None, vec![], None, Source::Manual).is_err());
}

#[test]
fn act_goes_through_the_gate_as_manual() {
    let (mut core, fake, _asks, _ans) = make("act", &opts(Mode::Policy));
    run_secs(&mut core, &fake, 0, 2);
    let out = core
        .act(
            None,
            vec![Action::SetSkull {
                id: agent_proto::firefight::Skull::LowGravity,
                on: true,
            }],
            Some("demo".into()),
            Source::Manual,
        )
        .unwrap();
    assert_eq!(out["verdicts"][0]["kind"], "ok");
    assert_eq!(out["verdicts"][0]["applied"]["seq"], 1);
    let cmds = fake.commands();
    assert_eq!(cmds[0]["command"]["skull"]["id"], "low_gravity");
    assert!(
        core.rows
            .iter()
            .any(|r| matches!(r, Row::Decision(d) if d.source == Source::Manual))
    );
}

#[test]
fn stop_joins_both_threads_and_writes_the_score() {
    let fake = Fake::new();
    let mut h = Handle::default();
    let started = h
        .start_with(
            Box::new(fake.clone()),
            opts(Mode::Scripted),
            Some(Box::new(Scripted::new(|_| vec![BrainEvent::Gone]))),
            tmp("stop"),
        )
        .unwrap();
    let run = started["run"].as_str().unwrap().to_owned();
    assert_eq!(started["plan"], "open-field-1");
    assert!(started["catalogue"]["classes"].as_array().unwrap().len() == 2);
    assert!(
        h.start_with(Box::new(fake.clone()), opts(Mode::Off), None, tmp("stop2"))
            .is_err()
    );
    let until = Instant::now() + Duration::from_secs(10);
    while h.snapshot().t.unwrap_or(0) < 3 {
        assert!(Instant::now() < until, "the run never reached second 3");
        std::thread::sleep(Duration::from_millis(5));
    }
    while h.status()["meter"]["fallbacks"].as_u64().unwrap_or(0) < 1 {
        assert!(Instant::now() < until, "the session's end never showed");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(h.snapshot().state, State::Running);
    assert!(h.obs().is_some());
    let out = h.stop().unwrap();
    assert_eq!(out["run"], run);
    assert!(h.worker.is_none());
    assert_eq!(h.snapshot().state, State::Idle);
    let path = PathBuf::from(started["trace"].as_str().unwrap());
    let rows = read_rows(&path).unwrap();
    assert!(matches!(rows.last(), Some(Row::Score(_))));
    // The brain's session ended: a fallback, never a hold.
    assert!(
        rows.iter()
            .any(|r| matches!(r, Row::Fallback(f) if f.why == "session_gone"))
    );
    assert!(h.stop().is_err());
    assert!(fake.commands().iter().all(|p| p.get("director").is_none()));
}

#[test]
fn start_refusals() {
    let mut h = Handle::default();
    let mut replica = Fake::new();
    replica.role = "replica";
    let e = h
        .start_with(Box::new(replica), opts(Mode::Off), None, tmp("r1"))
        .unwrap_err();
    assert!(e.contains("host"), "{e}");
    let mut idle = Fake::new();
    idle.running = false;
    assert!(
        h.start_with(Box::new(idle), opts(Mode::Off), None, tmp("r2"))
            .is_err()
    );
    let mut o = opts(Mode::Off);
    o.plan = Some("no-such-plan".into());
    let e = h
        .start_with(Box::new(Fake::new()), o, None, tmp("r3"))
        .unwrap_err();
    assert!(e.contains("no plan named"), "{e}");
    assert_eq!(h.snapshot().state, State::Idle);
}

#[test]
fn the_six_plans_load_and_name_their_zones() {
    let plans = plan::load();
    assert_eq!(plans.len(), 6);
    let ids: std::collections::BTreeSet<_> = plans.iter().map(|p| p.plan.id.clone()).collect();
    assert_eq!(ids.len(), 6);
    let p = &plans[0];
    assert_eq!(p.zones, vec![Some(plan::ZoneWord::Unseen)]);
    assert_eq!(p.to_json()["rules"][0]["then"]["zone"], "unseen");
}

#[test]
fn zone_words_resolve_against_reach() {
    let (mut core, fake, _a, _b) = make("zones", &opts(Mode::Off));
    run_secs(&mut core, &fake, 0, 1);
    let obs = core.obs.clone().unwrap();
    // Zone 1 is under the player, 2 is 100 wu away, 3 is 200 wu away.
    assert_eq!(
        policy::resolve(plan::ZoneWord::Far, &obs, 4.0, 12.0),
        Some(3)
    );
    assert_eq!(
        policy::resolve(plan::ZoneWord::Near, &obs, 4.0, 12.0),
        Some(2)
    );
    assert_eq!(
        policy::resolve(plan::ZoneWord::Unseen, &obs, 4.0, 12.0),
        Some(2)
    );
}

fn rows_where<T: Clone>(core: &Core, pick: impl Fn(&Row) -> Option<&T>) -> Vec<T> {
    core.rows.iter().filter_map(pick).cloned().collect()
}

fn decisions_of(core: &Core, source: Source) -> Vec<DecisionRow> {
    rows_where(core, |r| match r {
        Row::Decision(d) if d.source == source => Some(d),
        _ => None,
    })
}

#[test]
fn a_call_in_time_is_the_sessions_and_the_turn_ends_with_it() {
    let (mut core, fake, pushes, ans) = make("call", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 3);
    let push = next_push(&pushes);
    core.clock_ms = 2_400;
    let out = rush_act(&mut core, vec![grunts(2)]).unwrap();
    assert_eq!(out["verdicts"][0]["kind"], "ok");
    assert_eq!(out["now"]["tick"], 60);
    assert_eq!(out["now"]["phase"], "fighting");
    assert_eq!(
        out["now"]["actions_left_10s"],
        core.gate.tuning.actions_per_10s - 1
    );
    let d = &decisions_of(&core, Source::Rush)[0];
    assert_eq!(d.push, Some(push.id));
    assert_eq!(d.obs_tick, push.tick);
    assert_eq!(d.latency_ms, 2_400);
    assert_eq!(d.trigger, "cadence");
    assert_eq!(core.meter.acts, 1);
    assert_eq!(core.meter.ok, 1);
    assert_eq!(core.meter.act_ms, vec![2_400]);
    end_turn(&ans, "placed a pod");
    run_secs(&mut core, &fake, 3, 4);
    let turns = rows_where(&core, |r| match r {
        Row::Turn(t) => Some(t),
        _ => None,
    });
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].acts, 1);
    assert_eq!(turns[0].length_ms, 3_000);
    assert_eq!(core.meter.waits, 0, "a turn with a call is not a wait");
}

#[test]
fn a_turn_with_no_call_is_one_wait_decision() {
    let (mut core, fake, pushes, ans) = make("wait", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 2);
    let push = next_push(&pushes);
    let long = format!("wait: the pace is right\n{}", "x".repeat(400));
    end_turn(&ans, &long);
    run_secs(&mut core, &fake, 2, 3);
    let waits = decisions_of(&core, Source::Rush);
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0].push, Some(push.id));
    assert!(matches!(
        &waits[0].reply.actions[..],
        [Action::Wait { reason }] if reason == "wait: the pace is right"
    ));
    assert_eq!(core.meter.waits, 1);
    assert!(!core.rows.iter().any(|r| matches!(r, Row::Apply(_))));
    let turn = rows_where(&core, |r| match r {
        Row::Turn(t) => Some(t),
        _ => None,
    });
    assert!(turn[0].reply.len() <= TURN_REPLY_BYTES);
}

#[test]
fn a_call_past_the_stale_window_is_stale_and_the_policy_acted_meanwhile() {
    let (mut core, fake, pushes, _ans) = make("stale", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 14);
    next_push(&pushes);
    let out = rush_act(&mut core, vec![grunts(2)]).unwrap();
    assert_eq!(out["verdicts"][0]["kind"], "stale");
    assert_eq!(core.meter.stale, 1);
    assert!(!decisions_of(&core, Source::Policy).is_empty());
    assert_eq!(decisions_of(&core, Source::Rush).len(), 1);
}

#[test]
fn an_idle_cadence_trigger_in_a_turn_is_skipped_and_counted() {
    let (mut core, fake, pushes, _ans) = make("skip", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 2);
    next_push(&pushes);
    run_secs(&mut core, &fake, 2, 12);
    assert!(quiet(&pushes), "the cadence at 8 s pushed nothing");
    assert!(core.meter.skipped >= 1);
    assert_eq!(core.meter.fallbacks, 0);
    let score = score_of(&core.rows);
    assert_eq!(u32::from(score.skipped), core.meter.skipped);
    assert_eq!(score.fallbacks, 0);
}

#[test]
fn a_new_wave_in_a_turn_is_pushed_into_it_and_moves_the_calls_tick() {
    let (mut core, fake, pushes, _ans) = make("mid", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 3);
    let first = next_push(&pushes);
    fake.set_wave(3);
    run_secs(&mut core, &fake, 3, 4);
    let event = next_push(&pushes);
    assert_eq!(event.kind, PushKind::Event);
    assert!(
        event.text.starts_with("[event t=3 tick=90]"),
        "{}",
        event.text
    );
    let sent = rows_of(&core, |r| match r {
        Row::Push(p) => Some(p),
        _ => None,
    });
    assert_eq!(sent.len(), 2);
    assert!(!sent[0].mid_turn && sent[1].mid_turn);
    assert_eq!(sent[1].trigger, "wave");
    assert_eq!((core.meter.pushes, core.meter.mid_turn), (2, 1));
    // The turn is still the first push's.
    assert_eq!(core.in_flight.as_ref().map(|t| t.push), Some(first.id));
    rush_act(&mut core, vec![grunts(2)]).unwrap();
    let d = &decisions_of(&core, Source::Rush)[0];
    assert_eq!(d.obs_tick, event.tick);
    assert_eq!(d.push, Some(event.id));
}

#[test]
fn the_session_opens_with_its_first_message_before_any_push() {
    let (mut core, fake, pushes, ans) = make("opening", &opts(Mode::Rush));
    run_secs(&mut core, &fake, 0, 10);
    assert!(quiet(&pushes), "nothing is pushed into the opening turn");
    end_turn(&ans, "wait: ready");
    run_secs(&mut core, &fake, 10, 12);
    let push = next_push(&pushes);
    assert_eq!(push.id, 0);
    assert_eq!(core.meter.turns, 0, "the opening turn is no push's turn");
    assert!(!core.rows.iter().any(|r| matches!(r, Row::Turn(_))));
    assert!(
        matches!(&core.rows[0], Row::Run(r) if r.source == Source::Rush && r.first_sha256.is_some())
    );
}

#[test]
fn an_opening_that_never_ends_lets_the_loop_push_after_a_minute() {
    let (mut core, fake, pushes, _ans) = make("opening-late", &opts(Mode::Rush));
    run_secs(&mut core, &fake, 0, 70);
    assert!(
        core.rows
            .iter()
            .any(|r| matches!(r, Row::Fallback(f) if f.why == "opening_timeout"))
    );
    assert_eq!(next_push(&pushes).id, 0);
}

#[test]
fn the_push_lists_the_squads_the_director_placed() {
    let (mut core, fake, pushes, ans) = make("mine", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 4);
    let first = next_push(&pushes);
    assert!(first.text.contains("\nmine: none"), "{}", first.text);
    rush_act(&mut core, vec![grunts(2)]).unwrap();
    end_turn(&ans, "placed");
    fake.set_wave(3);
    run_secs(&mut core, &fake, 4, 7);
    let second = next_push(&pushes);
    assert_eq!(second.kind, PushKind::Obs);
    assert!(
        second.text.contains("mine: slot 15 grunt x2 zone 2"),
        "{}",
        second.text
    );
}

#[test]
fn a_new_round_plan_rides_the_next_push() {
    let (mut core, fake, pushes, ans) = make("plan", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 2);
    assert!(!next_push(&pushes).text.contains("[plan"));
    end_turn(&ans, "wait");
    // An unnamed plan follows the round; the fake never changes round, so
    // the pending flag is set by hand as a round change sets it.
    core.pending_plan = true;
    fake.set_wave(3);
    run_secs(&mut core, &fake, 2, 5);
    let p = next_push(&pushes);
    assert!(p.text.starts_with("[plan open-field-1]"), "{}", p.text);
    assert!(p.text.contains("[obs t="), "{}", p.text);
    assert!(!core.pending_plan);
}

#[test]
fn a_dry_run_judges_the_sessions_call_and_sends_nothing() {
    let mut o = opts(Mode::Scripted);
    o.dry_run = true;
    let (mut core, fake, _pushes, _ans) = make("dry-rush", &o);
    run_secs(&mut core, &fake, 0, 3);
    let out = rush_act(&mut core, vec![grunts(2)]).unwrap();
    assert_eq!(out["verdicts"][0]["kind"], "ok");
    assert!(fake.commands().is_empty());
}

#[test]
fn the_sessions_call_needs_this_runs_id_and_the_owners_does_not() {
    let (mut core, fake, _pushes, _ans) = make("ids", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 2);
    let e = core
        .act(None, vec![grunts(2)], None, Source::Rush)
        .unwrap_err();
    assert!(e.contains("run is required"), "{e}");
    let e = core
        .act(Some("r-other".into()), vec![grunts(2)], None, Source::Rush)
        .unwrap_err();
    assert!(e.contains("not the run on"), "{e}");
    assert!(
        core.act(None, vec![grunts(2)], None, Source::Manual)
            .is_ok()
    );
    assert_eq!(decisions_of(&core, Source::Manual).len(), 1);
    assert_eq!(core.meter.acts, 0, "the owner's call is not the session's");
}

#[test]
fn a_session_that_never_started_leaves_the_policy_to_carry_the_run() {
    let (mut core, fake, pushes, ans) = make("never", &opts(Mode::Rush));
    run_secs(&mut core, &fake, 0, 2);
    ans.send(Err(BrainError::SignedOut)).unwrap();
    run_secs(&mut core, &fake, 2, 30);
    assert!(quiet(&pushes));
    let why: Vec<String> = rows_where(&core, |r| match r {
        Row::Fallback(f) => Some(&f.why),
        _ => None,
    });
    assert_eq!(why, vec!["no_account".to_owned()]);
    assert!(!decisions_of(&core, Source::Policy).is_empty());
}

#[test]
fn the_meter_stretches_the_cadence_and_calls_a_slow_session_slow() {
    let mut m = Meter {
        cadence_base: 15,
        stale_ms: 10_000,
        max_turns: 150,
        ..Meter::default()
    };
    assert_eq!(m.cadence_in_use(), 15);
    m.turn_ms = vec![8_000];
    assert_eq!(m.cadence_in_use(), 15, "1.5 times 8 s is under the cadence");
    m.turn_ms = vec![20_000];
    assert_eq!(m.cadence_in_use(), 30);
    assert!(!m.slow(), "no call yet");
    m.act_ms = vec![4_000];
    assert!(!m.slow());
    m.act_ms = vec![6_000];
    assert!(m.slow());
    let j = m.to_json();
    for k in [
        "pushes",
        "mid_turn",
        "skipped",
        "turns",
        "acts",
        "ok",
        "clipped",
        "refused",
        "stale",
        "waits",
        "interrupts",
        "fallbacks",
        "act_ms_p50",
        "act_ms_p95",
        "turn_ms_p50",
        "turn_ms_p95",
        "cadence_s",
        "slow",
        "turns_left",
    ] {
        assert!(j.get(k).is_some(), "meter lacks {k}");
    }
    assert!(j.get("approvals").is_none() && j.get("denials").is_none());
    assert_eq!(j["cadence_s"], 30);
    assert_eq!(j["slow"], true);
}

/// A brain that counts how often it was stopped.
struct Counted(Arc<AtomicU32>);

impl Brain for Counted {
    fn push(&mut self, _: &Push) -> Result<(), BrainError> {
        Ok(())
    }

    fn poll(&mut self) -> Vec<BrainEvent> {
        Vec::new()
    }

    fn interrupt(&mut self) {}

    fn stop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn stop_ends_the_brain_and_a_refused_second_start_ends_its_brain() {
    let fake = Fake::new();
    let mut h = Handle::default();
    let (first, second) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    h.start_with(
        Box::new(fake.clone()),
        opts(Mode::Scripted),
        Some(Box::new(Counted(first.clone()))),
        tmp("counted"),
    )
    .unwrap();
    let refused = h.start_with(
        Box::new(fake.clone()),
        opts(Mode::Scripted),
        Some(Box::new(Counted(second.clone()))),
        tmp("counted2"),
    );
    assert!(refused.is_err());
    assert_eq!(second.load(Ordering::SeqCst), 1);
    assert_eq!(first.load(Ordering::SeqCst), 0);
    h.stop().unwrap();
    assert_eq!(first.load(Ordering::SeqCst), 1);
    assert!(h.worker.is_none());
}

#[test]
fn a_handle_that_drops_ends_its_brain() {
    let stops = Arc::new(AtomicU32::new(0));
    {
        let mut h = Handle::default();
        h.start_with(
            Box::new(Fake::new()),
            opts(Mode::Scripted),
            Some(Box::new(Counted(stops.clone()))),
            tmp("dropped"),
        )
        .unwrap();
    }
    assert_eq!(stops.load(Ordering::SeqCst), 1);
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_scripted_brain_acts_through_the_runs_command_channel() {
    let fake = Fake::new();
    let mut h = Handle::default();
    let seat = Seat::Make(Box::new(|ctx: &BrainCtx| {
        let port = ctx.acts.clone().expect("the run's port");
        let run = ctx.run_id.clone();
        Ok(Made {
            brain: Box::new(Scripted::new(move |_| {
                let out = port.act(&run, vec![grunts(2)], Some("go".into()));
                vec![BrainEvent::TurnEnded {
                    reply: format!("acted {}", out.is_ok()),
                }]
            })),
            session: Some("abc12345".into()),
        })
    }));
    h.start_link(
        Box::new(fake.clone()),
        opts(Mode::Scripted),
        Some(seat),
        tmp("port"),
    )
    .unwrap();
    wait_for("the session's call never landed", || {
        h.status()["meter"]["acts"].as_u64().unwrap_or(0) >= 1
    });
    assert_eq!(h.brain_info().2.as_deref(), Some("abc12345"));
    wait_for("the turn never ended", || {
        h.status()["meter"]["turns"].as_u64().unwrap_or(0) >= 1
    });
    let rows = h.decisions(0, 20);
    assert_eq!(rows["rows"][0]["decision"]["source"], "rush");
    assert_eq!(rows["rows"][0]["gate"][0]["kind"], "ok");
    h.stop().unwrap();
    assert!(!fake.commands().is_empty());
}

#[test]
fn a_brain_that_cannot_be_made_is_a_fallback_and_the_run_goes_on() {
    let mut h = Handle::default();
    let seat = Seat::Make(Box::new(|_: &BrainCtx| Err(BrainError::SignedOut)));
    let started = h
        .start_link(
            Box::new(Fake::new()),
            opts(Mode::Rush),
            Some(seat),
            tmp("unmade"),
        )
        .unwrap();
    wait_for("the fallback never showed", || {
        h.status()["meter"]["fallbacks"].as_u64().unwrap_or(0) >= 1
    });
    assert_eq!(h.snapshot().state, State::Running);
    h.stop().unwrap();
    let rows = read_rows(&PathBuf::from(started["trace"].as_str().unwrap())).unwrap();
    assert!(
        rows.iter()
            .any(|r| matches!(r, Row::Fallback(f) if f.why == "no_account"))
    );
}

#[test]
fn a_rush_run_with_no_session_to_talk_to_is_refused() {
    let mut h = Handle::default();
    let e = h
        .start_with(Box::new(Fake::new()), opts(Mode::Rush), None, tmp("noseat"))
        .unwrap_err();
    assert!(e.contains("session"), "{e}");
}

#[test]
fn the_account_check_runs_on_a_thread_and_is_kept() {
    let calls = Arc::new(AtomicU32::new(0));
    let seen = calls.clone();
    let run: Runner = Arc::new(move |inv: &crate::app::rush_run::Invocation| {
        seen.fetch_add(1, Ordering::SeqCst);
        Ok(match inv.args[0].as_str() {
            "--version" => (true, "rush 0.1.0-beta.48 (abc)".to_owned()),
            "spawn" if inv.args[1] == "codex" => (true, "Logged in using ChatGPT".to_owned()),
            _ => (false, "Not logged in".to_owned()),
        })
    });
    let h = Handle::default();
    assert!(h.account().is_none());
    h.check_account_with(run.clone(), || Ok(PathBuf::from("/x/rush")));
    wait_for("the check never answered", || h.account().is_some());
    let probe = h.account().unwrap();
    assert!(probe.current && probe.accounts.codex && !probe.accounts.claude);
    // A second ask inside the minute runs nothing.
    let after = calls.load(Ordering::SeqCst);
    h.check_account_with(run, || Ok(PathBuf::from("/x/rush")));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(calls.load(Ordering::SeqCst), after);
}

#[test]
fn the_session_and_each_turns_words_are_in_the_trace() {
    let fake = Fake::new();
    let mut h = Handle::default();
    let seat = Seat::Make(Box::new(|_: &BrainCtx| {
        let mut turns = 0;
        Ok(Made {
            brain: Box::new(Scripted::new(move |_| {
                turns += 1;
                let words = if turns == 1 {
                    Ok(vec![
                        Word {
                            at_unix_ms: None,
                            role: "assistant".into(),
                            text: Some("x".repeat(5000)),
                            tool: None,
                            args: None,
                            result: None,
                        },
                        Word {
                            at_unix_ms: None,
                            role: "tool".into(),
                            text: None,
                            tool: Some("director.act".into()),
                            args: Some(json!({"why": "go"})),
                            result: Some(json!({"ok": true})),
                        },
                    ])
                } else {
                    Err("rush session read: gone".to_owned())
                };
                vec![
                    BrainEvent::Words(words),
                    BrainEvent::TurnEnded { reply: "done".into() },
                ]
            })),
            session: Some("abc12345".into()),
        })
    }));
    let started = h
        .start_link(Box::new(fake.clone()), opts(Mode::Scripted), Some(seat), tmp("words"))
        .unwrap();
    wait_for("two turns never ended", || {
        h.status()["meter"]["turns"].as_u64().unwrap_or(0) >= 2
    });
    h.stop().unwrap();
    let rows = read_rows(&PathBuf::from(started["trace"].as_str().unwrap())).unwrap();
    assert!(rows.iter().any(|r| matches!(r, Row::Session(s) if s.session == "abc12345")));
    let words: Vec<&WordsRow> = rows
        .iter()
        .filter_map(|r| if let Row::Words(w) = r { Some(w) } else { None })
        .collect();
    assert!(words.len() >= 2);
    let items = words[0].items.as_ref().unwrap();
    assert_eq!(items[0].text.as_ref().unwrap().chars().count(), 4000);
    assert_eq!(items[1].tool.as_deref(), Some("director.act"));
    assert_eq!(words[1].error.as_deref(), Some("rush session read: gone"));
    assert!(words[1].items.is_none());
}

fn open_knoll() -> Action {
    Action::OpenPlace {
        place: "knoll".into(),
    }
}

/// A scripted run on the Coagulation fake, the brain's two channel ends leaked
/// so no send to it fails.
fn on_coagulation(name: &str, pos: [f32; 3]) -> (Core, Fake) {
    let mut fake = Fake::new();
    fake.map = Some("Coagulation");
    fake.set_pos(pos);
    let (core, fake, asks, ans) = make_on(name, &opts(Mode::Scripted), fake);
    std::mem::forget((asks, ans));
    (core, fake)
}

fn place_rows(core: &Core) -> Vec<PlaceRow> {
    rows_where(core, |r| match r {
        Row::Place(p) => Some(p),
        _ => None,
    })
}

#[test]
fn open_place_opens_the_map_bank_through_the_gate_and_traces_it() {
    let (mut core, fake) = on_coagulation("place-ok", [0.0, 0.0, 0.0]);
    assert_eq!(core.gate.catalogue.places.len(), 1);
    assert_eq!(
        core.gate.place_lines(),
        vec![format!(
            "knoll: {} (2 cells, closed)",
            core.gate.catalogue.places[0].note
        )]
    );
    run_secs(&mut core, &fake, 0, 3);
    let out = rush_act(&mut core, vec![open_knoll()]).unwrap();
    assert_eq!(out["verdicts"][0]["kind"], "ok", "{out}");
    assert_eq!(out["verdicts"][0]["applied"]["method"], "world.patch.set");
    let patches = fake.patch_calls();
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0]["patches"][0]["id"], "knoll:2,-4");
    assert!(
        core.gate.place_lines()[0].ends_with("(2 cells, open)"),
        "{:?}",
        core.gate.place_lines()
    );
    assert_eq!(lock(&core.shared).open, vec!["knoll".to_owned()]);
    let rows = place_rows(&core);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].id.as_str(), rows[0].cells, rows[0].source, rows[0].verdict),
        ("knoll", 2, Source::Rush, VerdictKind::Ok)
    );
    // A second open of the same place is refused and sends nothing.
    run_secs(&mut core, &fake, 3, 5);
    let out = rush_act(&mut core, vec![open_knoll()]).unwrap();
    assert_eq!(out["verdicts"][0]["kind"], "refused");
    assert_eq!(out["verdicts"][0]["check"], "ids");
    assert_eq!(fake.patch_calls().len(), 1);
    assert_eq!(place_rows(&core).len(), 2);
}

#[test]
fn open_place_is_refused_while_a_player_stands_near_the_ground() {
    let (mut core, fake) = on_coagulation("place-near", [80.0, -110.0, 0.0]);
    run_secs(&mut core, &fake, 0, 3);
    let out = rush_act(&mut core, vec![open_knoll()]).unwrap();
    assert_eq!(out["verdicts"][0]["kind"], "refused", "{out}");
    assert_eq!(out["verdicts"][0]["check"], "reach");
    assert!(fake.patch_calls().is_empty());
    let rows = place_rows(&core);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].verdict, VerdictKind::Refused);
    assert!(rows[0].reason.contains("within 12 wu"), "{}", rows[0].reason);
}

#[test]
fn the_directors_terrain_meets_the_same_clear_and_cell_checks() {
    let spec: terrain::Spec = serde_json::from_value(json!({"cells": [[2, -4]]})).unwrap();
    let (mut core, fake) = on_coagulation("terrain-near", [80.0, -110.0, 0.0]);
    run_secs(&mut core, &fake, 0, 3);
    let Err(Fail::Game(why)) = core.terrain(spec.clone(), "den".into()) else {
        panic!("a player stands on the cell");
    };
    assert!(why.contains("within 12 wu"), "{why}");
    assert!(fake.patch_calls().is_empty());
    assert_eq!(place_rows(&core)[0].verdict, VerdictKind::Refused);

    let (mut core, fake) = on_coagulation("terrain-far", [0.0, 0.0, 0.0]);
    run_secs(&mut core, &fake, 0, 3);
    let v = core.terrain(spec.clone(), "den".into()).unwrap();
    assert_eq!(v["applied"], 1);
    assert_eq!(fake.patch_calls().len(), 1);
    assert_eq!(core.gate.open_cells(), 1);
    assert_eq!(place_rows(&core)[0].verdict, VerdictKind::Ok);
    // The cell budget: 64 cells are open at most.
    let many: Vec<[i32; 2]> = (0..64).map(|i| [i, 40]).collect();
    let big: terrain::Spec = serde_json::from_value(json!({"cells": many})).unwrap();
    let Err(Fail::Game(why)) = core.terrain(big, "wide".into()) else {
        panic!("over the budget");
    };
    assert!(why.contains("64 cells"), "{why}");
}

#[test]
fn a_run_with_no_observation_refuses_the_directors_terrain() {
    let (mut core, _fake) = on_coagulation("terrain-none", [0.0, 0.0, 0.0]);
    let spec: terrain::Spec = serde_json::from_value(json!({"cells": [[0, 0]]})).unwrap();
    assert!(matches!(core.terrain(spec, "den".into()), Err(Fail::Game(_))));
}
