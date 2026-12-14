//! The trace: rows on disk, windows, the score and `rate` / `runs`.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::*;
use crate::director::actions::Source;
use crate::director::gate::{Applied, Check, Verdict, VerdictKind};
use crate::director::obs::{Budget, Look, Obs, Pace, Phase, PlayerObs, TeamObs, Threat, ZoneObs};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("trace-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn run_row(id: &str) -> RunRow {
    RunRow {
        v: 1,
        run: id.into(),
        started_unix: 1_000,
        studio_commit: "abc".into(),
        game_commit: None,
        obs_v: 1,
        actions_v: 1,
        source: Source::Policy,
        agent: None,
        model: None,
        effort: None,
        session: None,
        first_sha256: None,
        catalogue_sha256: "00".into(),
        players: 1,
        difficulty: None,
        max_turns: 150,
        cadence_s: 10,
        tuning: json!({}),
        film: None,
    }
}

fn obs(t: u32) -> Obs {
    Obs {
        v: 1,
        t,
        tick: u64::from(t) * 30,
        phase: Phase::Fighting,
        set: 1,
        round: 1,
        wave: 1,
        plan: "p".into(),
        team: TeamObs {
            lives: 5,
            score: 0,
            alive: 1,
            down: 0,
            skulls: vec![],
        },
        players: vec![PlayerObs {
            id: 0,
            alive: true,
            hp: Some(1.0),
            shield: Some(1.0),
            zone: 0,
            zone_wu: 10.0,
            base_wu: 10.0,
            vehicle: None,
            weapon: None,
            speed: 3.0,
            hit_10s: 0.0,
            deaths: 0,
            since_death: t,
            idle: 0,
            look_zone: None,
            look_at: Look::Sky,
            pos: None,
        }],
        zones: vec![ZoneObs {
            id: 3,
            player_wu: 50.0,
            reach_s: 10.0,
            actors: 0,
            looked_30s: false,
            visited: false,
        }],
        threat: Threat {
            live: 4,
            cap: 20,
            reserve: 0,
            allies: 0,
            mine: 0,
            by_class: Default::default(),
            engaging: 0,
            nearest_wu: None,
            far: 0,
        },
        pace: Pace {
            now: 0.5,
            avg_30s: 0.5,
            avg_120s: 0.5,
            target: 0.5,
            kills_30s: 0,
            since_kill: 0,
            since_spawn: 0,
            since_action: 0,
        },
        budget: Budget {
            actors_free: 16,
            threat_left: 0,
            actions_left_10s: 3,
            turns_left: 100,
            frame_ms_p99: None,
        },
        last: vec![],
        events: vec![],
        gaps: vec![],
    }
}

fn apply(decision: u32) -> Row {
    Row::Apply(ApplyRow {
        decision,
        index: 0,
        applied: Applied {
            tick: 0,
            seq: Some(1),
            method: "firefight.command".into(),
            slot: None,
            engine_error: None,
        },
    })
}

fn path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.jsonl"))
}

#[test]
fn rows_read_back_in_order() {
    let dir = tmp("order");
    let mut w = Writer::create(&dir, &run_row("20261214-101500-00ab")).unwrap();
    let rows = vec![
        Row::Obs(obs(1)),
        apply(1),
        Row::Fallback(FallbackRow {
            tick: 5,
            why: "turn_timeout".into(),
            push: Some(9),
        }),
        Row::Obs(obs(2)),
    ];
    for r in &rows {
        w.push(r).unwrap();
    }
    let back = read_rows(w.path()).unwrap();
    assert_eq!(back[0], Row::Run(run_row("20261214-101500-00ab")));
    assert_eq!(&back[1..], &rows[..]);
    // One line a row, flushed already.
    let text = std::fs::read_to_string(w.path()).unwrap();
    assert_eq!(text.lines().count(), 5);
    assert!(Writer::create(&dir, &run_row("20261214-101500-00ab")).is_err());
    assert!(Writer::create(&dir, &run_row("../x")).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn run_id_shape() {
    assert_eq!(run_id(0, 0xab), "19700101-000000-00ab");
    assert_eq!(run_id(1_700_000_000, 1), "20231114-221320-0001");
}

#[test]
fn outcome_closes_at_the_right_second_with_deltas() {
    let mut w = Windows::default();
    w.open(7, 1, None, &obs(10));
    assert!(w.observe(&obs(14)).is_empty());
    let mut o = obs(15);
    o.pace.now = 0.8;
    o.team.lives = 4;
    o.threat.live = 6;
    o.events = vec!["kill grunt".into(), "wave".into()];
    o.players[0].hp = Some(0.5);
    o.players[0].deaths = 1;
    let rows = w.observe(&o);
    assert_eq!(rows.len(), 2);
    let Row::Outcome(r) = &rows[0] else { panic!() };
    assert_eq!((r.decision, r.index, r.after_s), (7, 1, 5));
    assert!((r.pace_delta - 0.3).abs() < 1e-6);
    assert!((r.vitals_lost - 0.5).abs() < 1e-6);
    assert_eq!(
        (r.deaths, r.kills, r.lives_delta, r.live_delta),
        (1, 1, -1, 2)
    );
    assert!(matches!(rows[1], Row::Reaction(_)));
    // 15 s and 60 s close later, then nothing is pending.
    assert!(matches!(&w.observe(&obs(25))[..], [Row::Outcome(r)] if r.after_s == 15));
    assert_eq!(w.pending(), 1);
    assert!(matches!(&w.observe(&obs(70))[..], [Row::Outcome(r)] if r.after_s == 60));
    assert_eq!(w.pending(), 0);
}

#[test]
fn spawn_reaction_looks_and_moves() {
    let mut w = Windows::default();
    w.open(1, 0, Some(3), &obs(0));
    let mut a = obs(2);
    a.players[0].look_at = Look::Enemy;
    assert!(w.observe(&a).is_empty());
    let mut b = obs(5);
    b.zones[0].player_wu = 20.0;
    let rows = w.observe(&b);
    let Row::Reaction(r) = &rows[1] else { panic!() };
    assert_eq!(r.looked_3s, Some(true));
    assert_eq!(r.moved, Some(Moved::Toward));
    assert!(!r.died_2s);
}

#[test]
fn score_over_a_hand_made_run() {
    let mut rows = vec![Row::Run(run_row("20261214-101500-00ab"))];
    for t in 0..=20 {
        let mut o = obs(t);
        if t >= 10 {
            o.pace.now = 0.9; // 10 of 21 fighting seconds off target
        }
        if t == 4 {
            o.players[0].shield = Some(0.0);
            o.players[0].hp = Some(0.4);
        }
        o.players[0].idle = if t >= 15 { t - 14 } else { 0 };
        o.zones[0].visited = t >= 8;
        rows.push(Row::Obs(o));
    }
    rows.push(Row::Gate(GateRow {
        decision: 1,
        verdicts: vec![
            Verdict {
                index: 0,
                kind: VerdictKind::Stale,
                check: Check::Stale,
                reason: "x".into(),
                applied: None,
            },
            Verdict {
                index: 1,
                kind: VerdictKind::Refused,
                check: Check::Reach,
                reason: "x".into(),
                applied: None,
            },
            Verdict {
                index: 2,
                kind: VerdictKind::Ok,
                check: Check::Confirm,
                reason: String::new(),
                applied: None,
            },
        ],
    }));
    rows.push(Row::Fallback(FallbackRow {
        tick: 1,
        why: "turn_timeout".into(),
        push: None,
    }));
    let s = score_of(&rows);
    assert_eq!(s.seconds, 20);
    assert!((s.flow - 10.0 / 21.0).abs() < 1e-6);
    assert_eq!((s.close_calls, s.deaths, s.cheap_deaths), (1, 0, 0));
    assert_eq!(s.idle_s, 6);
    assert_eq!((s.stale, s.refused, s.fallbacks), (1, 1, 1));
    assert!((s.zones_visited - 1.0).abs() < 1e-6);
    let want = 0.5 * s.flow + 0.3 / 6.0 + 0.2 * (1.0 - 6.0 / 120.0);
    assert!((s.total - want).abs() < 1e-6);
    assert!(s.rating.is_none());
}

#[test]
fn a_death_soon_after_an_apply_is_one_cheap_death() {
    let mut rows = vec![Row::Obs(obs(10)), apply(1), apply(2)];
    let mut o = obs(11);
    o.players[0].deaths = 1;
    rows.push(Row::Obs(o));
    let mut late = obs(40);
    late.players[0].deaths = 2;
    rows.push(Row::Obs(late));
    let s = score_of(&rows);
    assert_eq!((s.deaths, s.cheap_deaths), (2, 1));
    assert_eq!(s.total, 0.0);
}

#[test]
fn rate_appends_a_second_score_and_never_rewrites() {
    let dir = tmp("rate");
    let id = "20261214-101500-00ab";
    let mut w = Writer::create(&dir, &run_row(id)).unwrap();
    w.push(&Row::Obs(obs(1))).unwrap();
    let before = std::fs::read(path(&dir, id)).unwrap();
    w.push(&Row::Score(score_of(&read_rows(&path(&dir, id)).unwrap())))
        .unwrap();
    let mid = std::fs::read(path(&dir, id)).unwrap();
    assert!(mid.starts_with(&before));

    let out = rate(
        &dir,
        &json!({"run": id, "good": true, "feel": "right", "note": "fun"}),
    )
    .unwrap();
    assert_eq!(out["rating"]["feel"], "right");
    let after = std::fs::read(path(&dir, id)).unwrap();
    assert!(after.starts_with(&mid) && after.len() > mid.len());
    let rows = read_rows(&path(&dir, id)).unwrap();
    let scores: Vec<_> = rows.iter().filter(|r| matches!(r, Row::Score(_))).collect();
    assert_eq!(scores.len(), 2);
    let Row::Score(last) = scores[1] else {
        panic!()
    };
    assert_eq!(
        last.rating,
        Some(Rating {
            good: true,
            feel: Some(Feel::Right),
            note: Some("fun".into())
        })
    );

    assert!(rate(&dir, &json!({"run": id})).is_err());
    assert!(rate(&dir, &json!({"run": id, "good": true, "feel": "meh"})).is_err());
    assert!(rate(&dir, &json!({"run": "../x", "good": true})).is_err());
    assert!(rate(&dir, &json!({"run": "20000101-000000-0000", "good": true})).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runs_lists_newest_first() {
    let dir = tmp("runs");
    assert_eq!(runs(&dir, &json!({})).unwrap()["runs"], json!([]));
    for (id, at) in [("20261214-000001-0001", 10), ("20261214-000002-0002", 20)] {
        let mut r = run_row(id);
        r.started_unix = at;
        Writer::create(&dir, &r)
            .unwrap()
            .push(&Row::Obs(obs(3)))
            .unwrap();
    }
    let out = runs(&dir, &json!({})).unwrap();
    let list = out["runs"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["run"], "20261214-000002-0002");
    assert_eq!(list[0]["seconds"], 3);
    assert_eq!(
        runs(&dir, &json!({"limit": 1})).unwrap()["runs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let _ = std::fs::remove_dir_all(&dir);
}
