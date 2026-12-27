//! The Director's types against literal JSON, and its first method.

use serde_json::{Value, json};

use super::actions::{Action, Arrive, Reply, SendAt, Source};
use super::brain::{Brain, BrainError, BrainEvent, Push, PushKind, Scripted};
use super::gate::{Applied, Check, GateTuning, Verdict, VerdictKind};
use super::obs::{
    Budget, LastAction, Look, Obs, Pace, PaceTuning, Phase, PlayerObs, TeamObs, Threat, ZoneObs,
};
use super::plan::{RoomPlan, Rule, When};
use super::run::Handle;
use super::trace::{
    DecisionRow, FallbackRow, Feel, Moved, PushRow, Rating, Row, RunRow, Score, TurnRow,
};
use crate::App;
use crate::api::Api;
use studio_proto::{code, method as m};

fn round_trip<T>(v: &T, literal: &str)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let want: Value = serde_json::from_str(literal).unwrap();
    assert_eq!(serde_json::to_value(v).unwrap(), want, "{literal}");
    let back: T = serde_json::from_str(literal).unwrap();
    assert_eq!(&back, v, "{literal}");
}

fn reply(actions: Vec<Action>) -> Reply {
    Reply {
        based_on_tick: 900,
        plan: "open".into(),
        actions,
        why: "quiet".into(),
    }
}

fn obs() -> Obs {
    Obs {
        v: 1,
        t: 12,
        tick: 360,
        phase: Phase::Fighting,
        set: 1,
        round: 2,
        wave: 3,
        plan: "open".into(),
        team: TeamObs {
            lives: 5,
            score: 100,
            alive: 1,
            down: 0,
            skulls: vec!["famine".into()],
        },
        players: vec![PlayerObs {
            id: 0,
            alive: true,
            hp: Some(1.0),
            shield: None,
            zone: 2,
            zone_wu: 30.5,
            base_wu: 80.0,
            vehicle: None,
            weapon: Some("rifle".into()),
            speed: 3.0,
            hit_10s: 0.0,
            deaths: 0,
            since_death: 12,
            idle: 0,
            look_zone: Some(1),
            look_at: Look::Enemy,
            pos: Some([10.0, -20.0, 1.5]),
        }],
        zones: vec![ZoneObs {
            id: 2,
            player_wu: 30.5,
            reach_s: 12.25,
            actors: 3,
            looked_30s: true,
            visited: false,
        }],
        threat: Threat {
            live: 3,
            cap: 20,
            reserve: 4,
            allies: 0,
            mine: 1,
            by_class: [("grunt".to_owned(), 3)].into_iter().collect(),
            engaging: 2,
            nearest_wu: Some(25.0),
            far: 0,
        },
        pace: Pace {
            now: 0.5,
            avg_30s: 0.25,
            avg_120s: 0.125,
            target: 0.5,
            kills_30s: 2,
            since_kill: 4,
            since_spawn: 6,
            since_action: 8,
        },
        budget: Budget {
            actors_free: 17,
            threat_left: 20,
            actions_left_10s: 3,
            turns_left: 100,
            frame_ms_p99: None,
        },
        last: vec![LastAction {
            verb: "wait".into(),
            tick: 300,
            gate: VerdictKind::Ok,
            out: None,
        }],
        events: vec!["wave".into()],
        gaps: vec!["perf".into()],
    }
}

const OBS: &str = r#"{"v":1,"t":12,"tick":360,"phase":"fighting","set":1,"round":2,"wave":3,"plan":"open",
"team":{"lives":5,"score":100,"alive":1,"down":0,"skulls":["famine"]},
"players":[{"id":0,"alive":true,"hp":1.0,"shield":null,"zone":2,"zone_wu":30.5,"base_wu":80.0,"vehicle":null,
"weapon":"rifle","speed":3.0,"hit_10s":0.0,"deaths":0,"since_death":12,"idle":0,"look_zone":1,"look_at":"enemy","pos":[10.0,-20.0,1.5]}],
"zones":[{"id":2,"player_wu":30.5,"reach_s":12.25,"actors":3,"looked_30s":true,"visited":false}],
"threat":{"live":3,"cap":20,"reserve":4,"allies":0,"mine":1,"by_class":{"grunt":3},"engaging":2,"nearest_wu":25.0,"far":0},
"pace":{"now":0.5,"avg_30s":0.25,"avg_120s":0.125,"target":0.5,"kills_30s":2,"since_kill":4,"since_spawn":6,"since_action":8},
"budget":{"actors_free":17,"threat_left":20,"actions_left_10s":3,"turns_left":100,"frame_ms_p99":null},
"last":[{"verb":"wait","tick":300,"gate":"ok","out":null}],"events":["wave"],"gaps":["perf"]}"#;

#[test]
fn obs_round_trips() {
    round_trip(&obs(), OBS);
}

#[test]
fn every_verb_round_trips() {
    round_trip(
        &Action::Wait {
            reason: "calm".into(),
        },
        r#"{"verb":"wait","reason":"calm"}"#,
    );
    round_trip(
        &Action::SpawnSquad {
            class: "grunt".into(),
            count: 3,
            zone: 2,
            arrival: Arrive::Pod,
            weapon_tier: 1,
        },
        r#"{"verb":"spawn_squad","class":"grunt","count":3,"zone":2,"arrival":"pod","weapon_tier":1}"#,
    );
    round_trip(
        &Action::SendSquad {
            slot: 4,
            at: SendAt::Players,
        },
        r#"{"verb":"send_squad","slot":4,"at":"players"}"#,
    );
    round_trip(
        &Action::WithdrawSquad { slot: 4 },
        r#"{"verb":"withdraw_squad","slot":4}"#,
    );
    round_trip(
        &Action::SetSkull {
            id: agent_proto::firefight::Skull::LowGravity,
            on: true,
        },
        r#"{"verb":"set_skull","id":"low_gravity","on":true}"#,
    );
    round_trip(
        &Action::GiveLives { add: 2 },
        r#"{"verb":"give_lives","add":2}"#,
    );
    round_trip(
        &Action::BringBack { player: 0 },
        r#"{"verb":"bring_back","player":0}"#,
    );
    round_trip(
        &Action::BonusRound { seconds: 30 },
        r#"{"verb":"bonus_round","seconds":30}"#,
    );
    round_trip(
        &Action::Jump { round: 2, wave: 1 },
        r#"{"verb":"jump","round":2,"wave":1}"#,
    );
    round_trip(
        &Action::SetSun {
            yaw: Some(1.5),
            pitch: None,
            scale: None,
            seconds: 20,
        },
        r#"{"verb":"set_sun","yaw":1.5,"pitch":null,"scale":null,"seconds":20}"#,
    );
    round_trip(
        &reply(vec![Action::Wait {
            reason: "calm".into(),
        }]),
        r#"{"based_on_tick":900,"plan":"open","actions":[{"verb":"wait","reason":"calm"}],"why":"quiet"}"#,
    );
}

#[test]
fn a_reply_the_model_got_wrong_is_an_error() {
    let parse = |s: &str| serde_json::from_str::<Reply>(s);
    // An unknown verb.
    assert!(
        parse(r#"{"based_on_tick":1,"plan":"p","actions":[{"verb":"say","text":"hi"}],"why":""}"#)
            .is_err()
    );
    // A fourth action's verb is no verb of ours: `cue` is not one.
    assert!(
        parse(r#"{"based_on_tick":1,"plan":"p","actions":[{"verb":"cue","name":"x"}],"why":""}"#)
            .is_err()
    );
    // An extra field on the reply.
    assert!(parse(r#"{"based_on_tick":1,"plan":"p","actions":[],"why":"","extra":1}"#).is_err());
    // An extra field on an action.
    assert!(parse(r#"{"based_on_tick":1,"plan":"p","actions":[{"verb":"wait","reason":"x","more":1}],"why":""}"#).is_err());
    // A missing field.
    assert!(parse(r#"{"based_on_tick":1,"plan":"p","actions":[]}"#).is_err());
    assert!(parse(r#"{"based_on_tick":1,"plan":"p","actions":[],"why":""}"#).is_ok());
}

#[test]
fn gate_types_round_trip() {
    round_trip(
        &Verdict {
            index: 1,
            kind: VerdictKind::Clipped,
            check: Check::EngineBudget,
            reason: "clipped to 2".into(),
            applied: Some(Applied {
                tick: 400,
                seq: Some(7),
                method: "firefight.command".into(),
                slot: Some(3),
                engine_error: None,
            }),
        },
        r#"{"index":1,"kind":"clipped","check":"engine_budget","reason":"clipped to 2","applied":{"tick":400,"seq":7,"method":"firefight.command","slot":3,"engine_error":null}}"#,
    );
    assert_eq!(Check::Confirm as u8, 9);
    let tuning = GateTuning::default();
    assert_eq!(
        (
            tuning.stale_ticks,
            tuning.actions_per_10s,
            tuning.skull_gap_s
        ),
        (300, 3, 45)
    );
    assert_eq!(tuning.class_cost["hunter"], 8);
    assert_eq!(PaceTuning::default().near_cap, 8);
}

#[test]
fn plans_and_rules_round_trip() {
    let plan = RoomPlan {
        id: "open".into(),
        note: "wide and quiet".into(),
        pace_target: [0.25, 0.5, 0.5, 0.75, 1.0],
        threat_points: 30,
        verbs: vec!["spawn_squad".into()],
        skulls: vec![agent_proto::firefight::Skull::Famine],
        sun: None,
        rules: vec![Rule {
            when: When {
                phase: Some(Phase::Fighting),
                pace_under: Some(0.25),
                pace_over: None,
                for_s: 20,
                idle_s: None,
            },
            then: Action::Wait {
                reason: "idle".into(),
            },
            cooldown_s: 30,
        }],
    };
    round_trip(
        &plan,
        r#"{"id":"open","note":"wide and quiet","pace_target":[0.25,0.5,0.5,0.75,1.0],"threat_points":30,
"verbs":["spawn_squad"],"skulls":["famine"],"sun":null,"rules":[{"when":{"phase":"fighting","pace_under":0.25,
"pace_over":null,"for_s":20,"idle_s":null},"then":{"verb":"wait","reason":"idle"},"cooldown_s":30}]}"#,
    );
    assert!(serde_json::from_str::<RoomPlan>(r#"{"id":"x","extra":1}"#).is_err());
}

#[test]
fn trace_rows_round_trip() {
    let score = Score {
        v: 1,
        seconds: 60,
        flow: 0.5,
        close_calls: 1,
        deaths: 0,
        cheap_deaths: 0,
        idle_s: 0,
        zones_visited: 0.5,
        stale: 0,
        refused: 0,
        fallbacks: 0,
        engine_errors: 0,
        turns: 12,
        skipped: 3,
        rating: Some(Rating {
            good: true,
            feel: Some(Feel::Right),
            note: None,
        }),
        total: 0.75,
    };
    let literal = r#"{"kind":"score","v":1,"seconds":60,"flow":0.5,"close_calls":1,"deaths":0,"cheap_deaths":0,"idle_s":0,
"zones_visited":0.5,"stale":0,"refused":0,"fallbacks":0,"engine_errors":0,"turns":12,"skipped":3,
"rating":{"good":true,"feel":"right","note":null},"total":0.75}"#;
    round_trip(&Row::Score(score), literal);
    round_trip(&Moved::Toward, r#""toward""#);
    round_trip(&Source::Policy, r#""policy""#);
    let row: Row = serde_json::from_str(&format!(r#"{{"kind":"obs",{}"#, &OBS[1..])).unwrap();
    assert_eq!(row, Row::Obs(obs()));
}

#[test]
fn every_source_has_its_wire_name() {
    for (source, word) in [
        (Source::Off, "off"),
        (Source::Policy, "policy"),
        (Source::Rush, "rush"),
        (Source::Scripted, "scripted"),
        (Source::Manual, "manual"),
    ] {
        round_trip(&source, &format!("\"{word}\""));
    }
    assert!(serde_json::from_str::<Source>("\"haiku\"").is_err());
}

#[test]
fn the_new_trace_rows_round_trip() {
    let run = RunRow {
        v: 1,
        run: "20261214-101500-00ab".into(),
        started_unix: 1_000,
        studio_commit: "abc".into(),
        game_commit: None,
        obs_v: 1,
        actions_v: 1,
        source: Source::Rush,
        agent: Some("claude".into()),
        model: Some("invented-model".into()),
        effort: Some("low".into()),
        session: Some("0f0f0f0f-0000-4000-8000-000000000000".into()),
        first_sha256: Some("11".into()),
        catalogue_sha256: "00".into(),
        players: 1,
        difficulty: None,
        max_turns: 150,
        cadence_s: 15,
        tuning: json!({}),
        film: None,
        original: false,
        stock_variant: None,
    };
    round_trip(
        &Row::Run(run),
        r#"{"kind":"run","v":1,"run":"20261214-101500-00ab","started_unix":1000,"studio_commit":"abc","game_commit":null,
"obs_v":1,"actions_v":1,"source":"rush","agent":"claude","model":"invented-model","effort":"low",
"session":"0f0f0f0f-0000-4000-8000-000000000000","first_sha256":"11","catalogue_sha256":"00","players":1,
"difficulty":null,"max_turns":150,"cadence_s":15,"tuning":{},"film":null}"#,
    );
    round_trip(
        &Row::Push(PushRow {
            id: 4,
            tick: 900,
            sent_ms: 30_000,
            trigger: "cadence".into(),
            mid_turn: false,
            bytes: 210,
            text_sha256: "22".into(),
        }),
        r#"{"kind":"push","id":4,"tick":900,"sent_ms":30000,"trigger":"cadence","mid_turn":false,"bytes":210,"text_sha256":"22"}"#,
    );
    round_trip(
        &Row::Turn(TurnRow {
            push: 4,
            ended_ms: 33_000,
            length_ms: 3_000,
            acts: 2,
            approvals: 0,
            denials: 1,
            reply: "held back".into(),
            interrupted: false,
        }),
        r#"{"kind":"turn","push":4,"ended_ms":33000,"length_ms":3000,"acts":2,"approvals":0,"denials":1,"reply":"held back","interrupted":false}"#,
    );
    round_trip(
        &Row::Fallback(FallbackRow {
            tick: 900,
            why: "turn_timeout".into(),
            push: Some(4),
        }),
        r#"{"kind":"fallback","tick":900,"why":"turn_timeout","push":4}"#,
    );
    round_trip(
        &Row::Decision(DecisionRow {
            id: 1,
            source: Source::Rush,
            push: Some(4),
            obs_tick: 900,
            asked_ms: 30_000,
            replied_ms: 31_000,
            latency_ms: 1_000,
            trigger: "cadence".into(),
            reply: reply(vec![]),
        }),
        r#"{"kind":"decision","id":1,"source":"rush","push":4,"obs_tick":900,"asked_ms":30000,"replied_ms":31000,
"latency_ms":1000,"trigger":"cadence","reply":{"based_on_tick":900,"plan":"open","actions":[],"why":"quiet"}}"#,
    );
}

#[test]
fn a_scripted_brain_runs_its_closure_on_each_push() {
    let mut n = 0;
    let mut b = Scripted::new(move |p: &Push| {
        n += 1;
        if n == 1 {
            vec![BrainEvent::TurnEnded {
                reply: format!("saw {}", p.id),
            }]
        } else {
            vec![BrainEvent::Gone]
        }
    });
    let push = |id| Push {
        id,
        tick: 900,
        kind: PushKind::Obs,
        text: "[obs]".into(),
    };
    assert!(b.poll().is_empty());
    b.push(&push(7)).unwrap();
    assert_eq!(
        b.poll(),
        vec![BrainEvent::TurnEnded {
            reply: "saw 7".into()
        }]
    );
    assert!(b.poll().is_empty());
    b.push(&push(8)).unwrap();
    assert_eq!(b.poll(), vec![BrainEvent::Gone]);
    assert_eq!(BrainError::NoRush.why(), "no_account");
    assert_eq!(BrainError::OldRush("0.1".into()).why(), "no_account");
    assert_eq!(BrainError::SignedOut.why(), "no_account");
    assert_eq!(BrainError::Send("x".into()).why(), "send_failed");
    assert_eq!(BrainError::Gone.why(), "session_gone");
}

#[test]
fn status_on_a_fresh_app_is_idle() {
    let mut app = App::new();
    let mut api = Api::new();
    let v = api.call(&mut app, m::DIRECTOR_STATUS, Value::Null).unwrap();
    assert_eq!(v["state"], "idle");
    assert_eq!(v["game"]["paired"], false);
    assert_eq!(v["account"]["state"], "checking");
    assert!(v.get("key_present").is_none());
    assert_eq!(app.director.snapshot(), Handle::default().snapshot());
    let v = api.call(&mut app, m::DIRECTOR_PLANS, Value::Null).unwrap();
    assert_eq!(v["plans"].as_array().unwrap().len(), 6);
    assert_eq!(v["plans"][0]["rules"][0]["then"]["zone"], "unseen");
}

#[test]
fn the_methods_answer_for_an_idle_director() {
    let mut app = App::new();
    let mut api = Api::new();
    for (method, params) in [
        (m::DIRECTOR_STOP, json!({})),
        (m::DIRECTOR_OBS, json!({})),
        (m::DIRECTOR_ACT, json!({"actions": []})),
    ] {
        let e = api.call(&mut app, method, params).unwrap_err();
        assert_eq!(e.code, code::REFUSED, "{method}");
    }
    let e = api
        .call(&mut app, m::DIRECTOR_START, json!({"source": "haiku"}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = api
        .call(&mut app, m::DIRECTOR_START, json!({"source": "rush"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    let e = api
        .call(&mut app, m::DIRECTOR_START, json!({}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    // Unpaired: the start is refused before it reaches a game.
    let e = api
        .call(&mut app, m::DIRECTOR_START, json!({"source": "off"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    let v = api
        .call(&mut app, m::DIRECTOR_DECISIONS, json!({}))
        .unwrap();
    assert_eq!(v["rows"], json!([]));
    let e = api
        .call(&mut app, m::DIRECTOR_RATE, json!({"good": true}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    api.call(&mut app, m::DIRECTOR_RUNS, json!({})).unwrap();
}

#[test]
fn director_replay_writes_the_page_and_refuses_a_bad_trace() {
    let dir = std::env::temp_dir().join(format!("h2s-replay-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("pages")).unwrap();
    std::fs::create_dir_all(dir.join("runs")).unwrap();
    let trace = dir.join("runs/run.jsonl");
    std::fs::write(&trace, super::replay::tests::sample()).unwrap();
    std::fs::write(
        dir.join("runs/frames.jsonl"),
        "{\"frame\":1,\"tick\":120}\n{\"frame\":0,\"tick\":100}\n",
    )
    .unwrap();
    let out = dir.join("pages/replay.html");
    let mut app = App::new();
    let mut api = Api::new();
    let p = |extra: Value| {
        let mut v = json!({"trace": trace.display().to_string(), "out": out.display().to_string()});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };

    // Without a video: a scrubber page.
    let r = api.call(&mut app, m::DIRECTOR_REPLAY, p(json!({}))).unwrap();
    let html = std::fs::read_to_string(&out).unwrap();
    assert_eq!(r["out"], out.display().to_string());
    assert_eq!(r["cards"], 8);
    assert_eq!(r["decisions"], 1);
    assert_eq!(r["bytes"], html.len());
    assert!(!html.contains("__DATA__"));

    // With one: referenced relative to the page, with its frames.
    let video = dir.join("runs/run.mp4");
    let r = api
        .call(
            &mut app,
            m::DIRECTOR_REPLAY,
            p(json!({
                "video": video.display().to_string(),
                "frames": dir.join("runs/frames.jsonl").display().to_string(),
            })),
        )
        .unwrap();
    assert_eq!(r["cards"], 8);
    let html = std::fs::read_to_string(&out).unwrap();
    assert!(html.contains(r#""src":"../runs/run.mp4""#), "relative to the page");
    assert!(html.contains(r#""frames":[[0,100],[1,120]]"#), "sorted frames");

    // Refused: the video's companions without a video, a missing trace, a
    // bad row (with its line).
    for extra in [json!({"video_fps": 24}), json!({"video_start_tick": 5}), json!({"frames": "x"})] {
        let e = api.call(&mut app, m::DIRECTOR_REPLAY, p(extra)).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS);
    }
    let e = api
        .call(&mut app, m::DIRECTOR_REPLAY, json!({"trace": dir.join("none.jsonl").display().to_string(), "out": out.display().to_string()}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = api.call(&mut app, m::DIRECTOR_REPLAY, json!({"out": out.display().to_string()})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    std::fs::write(&trace, "{\"kind\":\"run\",\"run\":\"r\",\"source\":\"off\"}\nnot json\n").unwrap();
    let e = api.call(&mut app, m::DIRECTOR_REPLAY, p(json!({}))).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("line 2"), "{}", e.message);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_chat_is_refused_the_three_owner_only_methods() {
    for method in [
        m::DIRECTOR_START,
        m::DIRECTOR_ACT,
        m::DIRECTOR_RATE,
        m::DIRECTOR_TEMPLATE,
    ] {
        let e = crate::api::scope::chat_refusal(method).unwrap_or_else(|| panic!("{method}"));
        assert_eq!(e.code, code::REFUSED, "{method}");
        let data = e.data.as_ref().unwrap();
        assert_eq!(data["scope"], "chat");
        assert_eq!(data["why"], "owner_only");
        assert_eq!(data["method"], method);
    }
    for method in [
        m::DIRECTOR_STATUS,
        m::DIRECTOR_PLANS,
        m::DIRECTOR_PLACES,
        m::DIRECTOR_TEMPLATES,
        m::DIRECTOR_STOP,
        m::DIRECTOR_OBS,
        m::DIRECTOR_DECISIONS,
        m::DIRECTOR_RUNS,
        m::DIRECTOR_REPLAY,
    ] {
        assert!(
            crate::api::scope::chat_refusal(method).is_none(),
            "{method}"
        );
    }
}

#[test]
fn a_rule_squad_takes_the_kits_nearest_class() {
    use super::policy::fit_class;
    use std::collections::{BTreeMap, BTreeSet};
    let cost: BTreeMap<String, u16> = [("grunt", 1), ("jackal", 2), ("elite", 4), ("hunter", 8)]
        .into_iter()
        .map(|(c, n)| (c.to_owned(), n))
        .collect();
    let squad = |class: &str, count: u8| Action::SpawnSquad {
        class: class.to_owned(),
        count,
        zone: 5,
        arrival: Arrive::Pod,
        weapon_tier: 0,
    };
    let kit = |names: &[&str]| names.iter().map(|c| (*c).to_owned()).collect::<BTreeSet<_>>();
    // A class the kit has is left alone.
    assert_eq!(fit_class(squad("grunt", 3), &kit(&["grunt", "elite"]), &cost), squad("grunt", 3));
    // Three grunts on an Elite-only kit are one Elite, never none.
    assert_eq!(fit_class(squad("grunt", 3), &kit(&["elite"]), &cost), squad("elite", 1));
    // Two hunters are four Elites; the nearer class wins, the cheaper on a tie.
    assert_eq!(fit_class(squad("hunter", 2), &kit(&["elite", "grunt"]), &cost), squad("elite", 4));
    assert_eq!(fit_class(squad("jackal", 2), &kit(&["grunt", "elite"]), &cost), squad("grunt", 4));
    // Anything else passes through.
    let lives = Action::GiveLives { add: 1 };
    assert_eq!(fit_class(lives.clone(), &kit(&["elite"]), &cost), lives);
}

#[test]
fn director_terrain_builds_without_a_game_and_applying_needs_one() {
    let mut app = App::new();
    let mut api = Api::new();
    let spec = json!({"cells": [[0, 0], [1, 0]], "base": 1, "relief": {"amplitude": 0}});
    let r = api
        .call(&mut app, m::DIRECTOR_TERRAIN, json!({"spec": spec, "prefix": "den"}))
        .unwrap();
    assert_eq!(r["report"]["cells"], 2);
    assert_eq!(r["report"]["seams_ok"], true);
    assert_eq!(r["patches"][0]["id"], "den:0,0");
    assert!(r.get("applied").is_none());
    // A default prefix.
    let r = api.call(&mut app, m::DIRECTOR_TERRAIN, json!({"spec": spec})).unwrap();
    assert_eq!(r["patches"][1]["id"], "terrain:1,0");

    for params in [
        json!({}),
        json!({"spec": {"cells": []}}),
        json!({"spec": {"cells": [[0, 0]], "bogus": 1}}),
        json!({"spec": spec, "prefix": 4}),
        json!({"spec": spec, "apply": "yes"}),
        json!({"spec": {"cells": [[0, 0]]}, "apply": true, "prefix": ""}),
    ] {
        let e = api.call(&mut app, m::DIRECTOR_TERRAIN, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{params}");
    }
    // Unpaired: applying is refused.
    let e = api
        .call(&mut app, m::DIRECTOR_TERRAIN, json!({"spec": spec, "apply": true}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
}

#[test]
fn director_places_lists_a_maps_bank_without_the_spec() {
    let mut app = App::new();
    let mut api = Api::new();
    let v = api
        .call(&mut app, m::DIRECTOR_PLACES, json!({"map": "Coagulation"}))
        .unwrap();
    assert_eq!(v["map"], "Coagulation");
    let places = v["places"].as_array().unwrap();
    assert_eq!(places.len(), 1);
    assert_eq!(places[0]["id"], "knoll");
    assert_eq!(places[0]["cells"], 2);
    assert_eq!(places[0]["open"], false);
    assert!(places[0]["note"].as_str().unwrap().len() <= 120);
    assert!(places[0].get("spec").is_none());
    // An unknown map has none.
    let v = api
        .call(&mut app, m::DIRECTOR_PLACES, json!({"map": "nowhere"}))
        .unwrap();
    assert_eq!(v["places"], json!([]));
    // With no run and no map there is nothing to name.
    let e = api.call(&mut app, m::DIRECTOR_PLACES, json!({})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = api
        .call(&mut app, m::DIRECTOR_PLACES, json!({"map": 3}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}


#[test]
fn director_shader_roles_match_the_full_map_builder() {
    for (name, _) in starter_map::TEMPLATES {
        let template = starter_map::Template::named(name).unwrap();
        let roles = super::templates::roles_for(name);
        for (role, path) in template.multiplayer.roles {
            assert_eq!(
                roles.resolve(&format!("role:{role}")).unwrap(),
                format!("shad:{path}"),
                "{name}: {role}"
            );
        }
    }
}
