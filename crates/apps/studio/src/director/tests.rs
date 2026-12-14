//! The Director's types against literal JSON, and its first method.

use serde_json::{Value, json};

use super::actions::{Action, Arrive, Reply, SendAt, Source};
use super::brain::{Answer, Ask, Brain, BrainError, Scripted};
use super::gate::{Applied, Check, GateTuning, Verdict, VerdictKind};
use super::obs::{
    Budget, LastAction, Look, Obs, Pace, PaceTuning, Phase, PlayerObs, TeamObs, Threat, ZoneObs,
};
use super::plan::{RoomPlan, Rule, When};
use super::run::Handle;
use super::trace::{Feel, Moved, Rating, Row, Score};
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
        }],
        zones: vec![ZoneObs {
            id: 2,
            player_wu: 30.5,
            reach_s: 12.2,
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
            usd_left: 0.25,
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
"weapon":"rifle","speed":3.0,"hit_10s":0.0,"deaths":0,"since_death":12,"idle":0,"look_zone":1,"look_at":"enemy"}],
"zones":[{"id":2,"player_wu":30.5,"reach_s":12.2,"actors":3,"looked_30s":true,"visited":false}],
"threat":{"live":3,"cap":20,"reserve":4,"allies":0,"mine":1,"by_class":{"grunt":3},"engaging":2,"nearest_wu":25.0,"far":0},
"pace":{"now":0.5,"avg_30s":0.25,"avg_120s":0.125,"target":0.5,"kills_30s":2,"since_kill":4,"since_spawn":6,"since_action":8},
"budget":{"actors_free":17,"threat_left":20,"actions_left_10s":3,"usd_left":0.25,"frame_ms_p99":null},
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
        (90, 3, 45)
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
        usd: 0.0,
        rating: Some(Rating {
            good: true,
            feel: Some(Feel::Right),
            note: None,
        }),
        total: 0.75,
    };
    let literal = r#"{"kind":"score","v":1,"seconds":60,"flow":0.5,"close_calls":1,"deaths":0,"cheap_deaths":0,"idle_s":0,
"zones_visited":0.5,"stale":0,"refused":0,"fallbacks":0,"engine_errors":0,"usd":0.0,
"rating":{"good":true,"feel":"right","note":null},"total":0.75}"#;
    round_trip(&Row::Score(score), literal);
    round_trip(&Moved::Toward, r#""toward""#);
    round_trip(&Source::Policy, r#""policy""#);
    let row: Row = serde_json::from_str(&format!(r#"{{"kind":"obs",{}"#, &OBS[1..])).unwrap();
    assert_eq!(row, Row::Obs(obs()));
}

#[test]
fn a_scripted_brain_answers_in_order_then_times_out() {
    let ask = Ask {
        obs: obs(),
        plan: serde_json::from_value(json!({
            "id":"open","note":"","pace_target":[0.5,0.5,0.5,0.5,0.5],"threat_points":0,"verbs":[],"skulls":[],"sun":null,"rules":[]
        }))
        .unwrap(),
        trigger: "cadence".into(),
    };
    let mut b = Scripted::new([Ok(Answer::free(reply(vec![]))), Err(BrainError::NoKey)]);
    assert_eq!(b.decide(&ask).unwrap().reply, reply(vec![]));
    assert_eq!(b.decide(&ask), Err(BrainError::NoKey));
    assert_eq!(b.decide(&ask), Err(BrainError::Timeout));
    assert_eq!(BrainError::Http(529).why(), "http 529");
}

#[test]
fn status_on_a_fresh_app_is_idle() {
    let mut app = App::new();
    let mut api = Api::new();
    let v = api.call(&mut app, m::DIRECTOR_STATUS, Value::Null).unwrap();
    assert_eq!(v["state"], "idle");
    assert_eq!(v["game"]["paired"], false);
    assert!(v["key_present"].is_boolean());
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
fn the_chat_is_refused_the_three_owner_only_methods() {
    for method in [m::DIRECTOR_START, m::DIRECTOR_ACT, m::DIRECTOR_RATE] {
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
        m::DIRECTOR_STOP,
        m::DIRECTOR_OBS,
        m::DIRECTOR_DECISIONS,
        m::DIRECTOR_RUNS,
    ] {
        assert!(
            crate::api::scope::chat_refusal(method).is_none(),
            "{method}"
        );
    }
}
