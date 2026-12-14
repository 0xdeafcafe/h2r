//! The loop against an invented game: a scripted link, a brain the test
//! plays by hand and a clock the test steps. No game runs.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::*;
use crate::director::actions::Arrive;
use crate::director::brain::Scripted;
use crate::director::policy;
use crate::director::trace::read_rows;

#[derive(Default)]
struct Log {
    calls: Vec<(String, Value)>,
    tick: u64,
    seq: u32,
}

/// An invented Firefight host: one player standing still, no actors.
#[derive(Clone)]
struct Fake {
    log: Arc<Mutex<Log>>,
    role: &'static str,
    running: bool,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            log: Arc::default(),
            role: "host",
            running: true,
        }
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
        )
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
                    "phase": "fighting", "round": 0, "wave": 2, "reserve": 3, "teams": 1,
                    "pools": [5], "scores": [100], "live_actors": 10, "live_allies": 0,
                    "cap": 20, "players": 1, "skulls": [], "held": false,
                },
                "log": {"seq": log.seq, "tick": tick, "hash": "", "applied": log.seq},
            }),
            "world.ai" => json!({"at": tick, "globals": null, "actors": []}),
            "world.object" => json!({"at": tick, "object": {
                "pos": [0.0, 0.0, 0.0], "aim": [0.0, -1.0, 0.0], "body": 1.0, "shield": 1.0,
                "alive": true,
            }}),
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
        usd_cap: 0.25,
        cadence_s: 8,
        dry_run: false,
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
    Receiver<(u32, Ask)>,
    Sender<(u32, Result<Answer, BrainError>)>,
) {
    let fake = Fake::new();
    let (ask_tx, ask_rx) = mpsc::channel();
    let (ans_tx, ans_rx) = mpsc::channel();
    let asks = (o.mode == Mode::Scripted).then_some(ask_tx);
    let (core, _) = prepare(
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

/// Seconds `from..to` of the run, the game's tick 30 a second.
fn run_secs(core: &mut Core, fake: &Fake, from: u64, to: u64) {
    for s in from..to {
        fake.set_tick(s * 30);
        core.step(s * 1000).unwrap();
    }
}

fn answer(reply: Reply, usd: f32) -> Answer {
    Answer {
        usd,
        latency_ms: 800,
        tokens_in: 1200,
        tokens_out: 40,
        cache_read: 1000,
        model: Some("invented-model".into()),
        ..Answer::free(reply)
    }
}

fn wait_reply(tick: u64) -> Reply {
    Reply {
        based_on_tick: tick,
        plan: "open-field-1".into(),
        actions: vec![Action::Wait {
            reason: "quiet".into(),
        }],
        why: "nothing to add".into(),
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

#[test]
fn a_slow_answer_is_stale_and_the_policy_acted_meanwhile() {
    let (mut core, fake, asks, ans) = make("slow", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 2);
    let (id, ask) = asks.try_recv().expect("the cadence asked at once");
    assert_eq!(ask.trigger, "cadence");
    run_secs(&mut core, &fake, 2, 14);
    ans.send((id, Ok(answer(wait_reply(ask.obs.tick), 0.001))))
        .unwrap();
    run_secs(&mut core, &fake, 14, 15);
    let decisions: Vec<(Source, Vec<VerdictKind>)> = core
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::Decision(d) => Some(d.source),
            _ => None,
        })
        .zip(core.rows.iter().filter_map(|r| match r {
            Row::Gate(g) => Some(g.verdicts.iter().map(|v| v.kind).collect()),
            _ => None,
        }))
        .collect();
    assert_eq!(
        decisions,
        vec![
            (Source::Policy, vec![VerdictKind::Ok]),
            (Source::Haiku, vec![VerdictKind::Stale]),
        ]
    );
    assert_eq!(core.meter.stale, 1);
    assert_eq!(core.meter.calls, 1);
}

#[test]
fn a_run_over_its_usd_cap_stops_asking() {
    let (mut core, fake, asks, ans) = make("cap", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 2);
    let (id, ask) = asks.try_recv().expect("asked at once");
    ans.send((id, Ok(answer(wait_reply(ask.obs.tick), 0.3))))
        .unwrap();
    run_secs(&mut core, &fake, 2, 30);
    assert!(asks.try_recv().is_err(), "no ask once the cap is passed");
    let over: Vec<&FallbackRow> = core
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::Fallback(f) => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(over.len(), 1);
    assert_eq!(over[0].why, "over_cap");
    assert!(core.meter.usd >= 0.25);
}

#[test]
fn a_failed_ask_is_a_fallback_and_the_policy_goes_on() {
    let (mut core, fake, asks, ans) = make("fallback", &opts(Mode::Scripted));
    run_secs(&mut core, &fake, 0, 2);
    let (id, _) = asks.try_recv().unwrap();
    ans.send((id, Err(BrainError::Timeout))).unwrap();
    run_secs(&mut core, &fake, 2, 15);
    assert!(
        core.rows
            .iter()
            .any(|r| matches!(r, Row::Fallback(f) if f.why == "timeout"))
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
    assert!(core.act(vec![], None).is_err());
}

#[test]
fn act_goes_through_the_gate_as_manual() {
    let (mut core, fake, _asks, _ans) = make("act", &opts(Mode::Policy));
    run_secs(&mut core, &fake, 0, 2);
    let out = core
        .act(
            vec![Action::SetSkull {
                id: agent_proto::firefight::Skull::LowGravity,
                on: true,
            }],
            Some("demo".into()),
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
            Some(Box::new(Scripted::new([]))),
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
    assert_eq!(h.snapshot().state, State::Running);
    assert!(h.obs().is_some());
    let out = h.stop().unwrap();
    assert_eq!(out["run"], run);
    assert!(h.worker.is_none());
    assert_eq!(h.snapshot().state, State::Idle);
    let path = PathBuf::from(started["trace"].as_str().unwrap());
    let rows = read_rows(&path).unwrap();
    assert!(matches!(rows.last(), Some(Row::Score(_))));
    // The empty brain timed out: a fallback, never a hold.
    assert!(
        rows.iter()
            .any(|r| matches!(r, Row::Fallback(f) if f.why == "timeout"))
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
