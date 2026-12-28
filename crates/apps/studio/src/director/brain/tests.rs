//! The Rush brain against a recording runner, and the text it sends.
//! No process starts and no socket opens; the JSON is what `rush session
//! wait` and `rush session info` printed in the probes.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::rush::{RushBrain, StartSpec};
use super::text::{Mine, canonical, first_message, plan_text, push_text};
use super::{Brain, BrainError, BrainEvent, Push, PushKind};
use crate::app::rush_session::{Harness, short_id};
use crate::app::rush_run::{Invocation, Runner};
use crate::director::obs::{
    Budget, Look, Obs, Pace, Phase, PlayerObs, TeamObs, Threat, ZoneObs,
};
use crate::director::plan::RoomPlan;
use crate::director::trace::WindowRow;

/// `session wait --until turn --since 0 --json`, exit 0 (probe row 6).
const TURN_1: &str = r#"{"session":"c4d2269b","name":"Director","event":"turn","turn":1,"at":"2026-12-14T03:40:11Z","needsYou":null,"lastReply":""}"#;
const TURN_2: &str = r#"{"session":"c4d2269b","name":"Director","event":"turn","turn":2,"at":"2026-12-14T03:40:19Z","needsYou":null,"lastReply":""}"#;
/// `session wait` exit 2 (probe row 2).
const NOTHING: &str = r#"{"error":"nothing happened in 30s"}"#;
/// `session info --json`: `detail` is the reply's first line (probe row 7).
const INFO: &str = r#"{"id":"c4d2269b","state":"idle","detail":"wait: pace is on target"}"#;

/// `session read --last 1 --json`, as the live probe printed it.
const READ: &str = r#"{"agent":"claude","entries":[{"at":"2026-12-14T06:35:43.713Z","text":"pace is low, adding grunts","who":"assistant","turn":2},{"at":"2026-12-14T06:35:44.100Z","text":"running a command","tool":"Bash","turn":2,"who":"tool"}],"name":"Director","session":"c4d2269b"}"#;

#[derive(Default)]
struct Script {
    /// What `session read` answers; a failure when none.
    read: Option<(bool, String)>,
    log: Vec<Invocation>,
    waits: VecDeque<(bool, String)>,
    /// Make a send fail.
    fail_send: bool,
    /// Make `session start` fail with this text.
    fail_start: Option<String>,
}

type Shared = Arc<Mutex<Script>>;

fn runner(script: Shared) -> Runner {
    Arc::new(move |inv: &Invocation| {
        let mut s = script.lock().unwrap();
        s.log.push(inv.clone());
        Ok(match (inv.args[0].as_str(), inv.args[1].as_str()) {
            ("session", "start") => match &s.fail_start {
                Some(t) => (false, t.clone()),
                None => (true, r#"{"id":"c4d2269b","state":"idle"}"#.into()),
            },
            ("session", "wait") => s
                .waits
                .pop_front()
                .unwrap_or((false, NOTHING.to_owned())),
            ("session", "info") => (true, INFO.into()),
            ("session", "read") => s.read.clone().unwrap_or((true, READ.into())),
            ("session", "send") if s.fail_send => (false, "rush: no such session".into()),
            ("session", "send") => (true, "sent to c4d2269b".into()),
            _ => (true, String::new()),
        })
    })
}

fn spec(agent: Harness, name: &str) -> StartSpec {
    let dir = std::env::temp_dir().join(format!("director-brain-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    StartSpec {
        run_id: "r1".into(),
        agent,
        model: "gpt-6-luna".into(),
        effort: "low".into(),
        socket: "/tmp/studio-director.sock".into(),
        editor: "/Apps/h2studio".into(),
        dir,
        catalogue: json!({"zones": {"2": {"base_wu": 40}}, "classes": {"jackal": 3}}),
        plan: json!({"id": "calm", "verbs": ["spawn_squad"]}),
        places: Vec::new(),
    }
}

fn start(agent: Harness, name: &str, waits: &[(bool, &str)]) -> (RushBrain, Shared, StartSpec) {
    let script: Shared = Arc::default();
    script.lock().unwrap().waits = waits.iter().map(|(b, t)| (*b, (*t).to_owned())).collect();
    let spec = spec(agent, name);
    let brain = RushBrain::start("/x/rush".into(), runner(script.clone()), spec.clone()).unwrap();
    (brain, script, spec)
}

fn count(script: &Shared, verb: &str) -> usize {
    script
        .lock()
        .unwrap()
        .log
        .iter()
        .filter(|i| i.args.get(1).is_some_and(|a| a == verb))
        .count()
}

fn until(mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn poll_events(brain: &mut RushBrain, want: usize) -> Vec<BrainEvent> {
    let mut got = Vec::new();
    until(|| {
        got.extend(brain.poll());
        got.len() >= want
    });
    got
}

fn push(id: u32, text: &str) -> Push {
    Push {
        id,
        tick: 100,
        kind: PushKind::Obs,
        text: text.into(),
    }
}

/// The short id of the session the start line named.
fn sid(script: &Shared) -> String {
    short_id(&start_line(script).args[7])
}

fn start_line(script: &Shared) -> Invocation {
    script
        .lock()
        .unwrap()
        .log
        .iter()
        .find(|i| i.args[1] == "start")
        .cloned()
        .unwrap()
}

#[test]
fn rush_brain_start_line_has_every_flag_for_codex() {
    let (mut brain, script, spec) = start(Harness::Codex, "codex", &[]);
    let line = start_line(&script);
    let cwd = spec.dir.join("session");
    let want: Vec<String> = [
        "session",
        "start",
        "--cwd",
        &cwd.display().to_string(),
        "--agent",
        "codex",
        "--session-id",
    ]
    .map(str::to_owned)
    .into();
    assert_eq!(line.args[..7], want[..]);
    let rest = &line.args[8..];
    let want_rest: Vec<String> = [
            "--name",
            "Director",
            "--prompt-file",
            spec.dir.join("first.md").to_str().unwrap(),
            "--meta",
            "studio=director",
            "--meta",
            "studioRun=r1",
            "--model",
            "gpt-6-luna",
            "--effort",
            "low",
            "--permission-mode",
            "full-access",
            "--env",
            "H2_STUDIO=/tmp/studio-director.sock",
            "--env",
            "H2_STUDIO_EDITOR=/Apps/h2studio",
            "--env",
            "H2_STUDIO_CHAT=director",
            "--env",
            "H2_DIRECTOR_RUN=r1",
            "--json",
        ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(rest, want_rest);
    // The scope word is never the assistant's, and the folder is empty.
    assert!(!line.args.iter().any(|a| a == "H2_STUDIO_CHAT=full"));
    assert_eq!(std::fs::read_dir(&cwd).unwrap().count(), 0);
    assert!(spec.dir.join("first.md").is_file());
    brain.stop();
}

#[test]
fn rush_brain_claude_start_line_has_no_permission_mode() {
    let (mut brain, script, _) = start(Harness::Claude, "claude", &[]);
    let line = start_line(&script);
    assert!(line.args.windows(2).any(|w| w == ["--agent", "claude"]));
    assert!(!line.args.iter().any(|a| a == "--permission-mode"));
    brain.stop();
}

#[test]
fn rush_brain_start_reports_why_it_did_not_start() {
    let script: Shared = Arc::default();
    script.lock().unwrap().fail_start = Some("Not logged in".into());
    let r = RushBrain::start("/x/rush".into(), runner(script.clone()), spec(Harness::Codex, "out"));
    assert_eq!(r.err(), Some(BrainError::SignedOut));
    script.lock().unwrap().fail_start = Some("boom".into());
    let r = RushBrain::start("/x/rush".into(), runner(script), spec(Harness::Codex, "boom"));
    assert_eq!(r.err(), Some(BrainError::Send("boom".into())));
}

#[test]
fn rush_brain_push_goes_on_stdin_without_now() {
    let (mut brain, script, _) = start(Harness::Codex, "push", &[]);
    brain.push(&push(1, "[obs t=1 tick=30] fighting")).unwrap();
    until(|| count(&script, "send") == 1);
    let send = script
        .lock()
        .unwrap()
        .log
        .iter()
        .find(|i| i.args[1] == "send")
        .cloned()
        .unwrap();
    assert_eq!(send.args, ["session", "send", sid(&script).as_str()].map(str::to_owned));
    assert!(!send.args.iter().any(|a| a == "--now"));
    assert_eq!(send.input.as_deref(), Some("[obs t=1 tick=30] fighting"));
    brain.stop();
}

#[test]
fn rush_brain_a_failed_send_comes_back_at_the_next_push() {
    let (mut brain, script, _) = start(Harness::Codex, "sendfail", &[]);
    script.lock().unwrap().fail_send = true;
    brain.push(&push(1, "a")).unwrap();
    until(|| count(&script, "send") == 1);
    let mut err = None;
    until(|| {
        err = brain.push(&push(2, "b")).err();
        err.is_some()
    });
    assert_eq!(err, Some(BrainError::Send("rush: no such session".into())));
    brain.stop();
}

#[test]
fn rush_brain_exit_0_is_a_turn_end_with_the_replys_first_line() {
    let (mut brain, script, _) = start(Harness::Codex, "turn", &[(true, TURN_1), (true, TURN_2)]);
    let ev: Vec<BrainEvent> = poll_events(&mut brain, 4)
        .into_iter()
        .filter(|e| matches!(e, BrainEvent::TurnEnded { .. }))
        .collect();
    until(|| count(&script, "wait") >= 3);
    assert_eq!(
        ev,
        vec![
            BrainEvent::TurnEnded {
                reply: "wait: pace is on target".into()
            };
            2
        ]
    );
    // The second wait asks since the first turn.
    let waits: Vec<Vec<String>> = script
        .lock()
        .unwrap()
        .log
        .iter()
        .filter(|i| i.args[1] == "wait")
        .map(|i| i.args.clone())
        .collect();
    assert_eq!(
        waits[0],
        [
            "session", "wait", sid(&script).as_str(), "--until", "turn", "--since", "0",
            "--timeout", "30s", "--json"
        ]
        .map(str::to_owned)
    );
    assert_eq!(waits[1][6], "1");
    assert_eq!(waits[2][6], "2");
    assert!(count(&script, "info") >= 2);
    brain.stop();
}

#[test]
fn rush_brain_exit_2_is_nothing() {
    let (mut brain, script, _) = start(Harness::Codex, "nothing", &[(false, NOTHING), (false, NOTHING)]);
    until(|| count(&script, "wait") >= 3);
    assert!(brain.poll().is_empty());
    brain.stop();
}

#[test]
fn rush_brain_exit_3_is_gone_and_stop_runs_once() {
    let (mut brain, script, _) = start(
        Harness::Codex,
        "gone",
        &[(false, r#"{"error":"session c4d2269b is gone"}"#)],
    );
    assert_eq!(poll_events(&mut brain, 1), vec![BrainEvent::Gone]);
    assert_eq!(count(&script, "stop"), 0);
    assert_eq!(brain.push(&push(1, "x")), Err(BrainError::Gone));
    brain.stop();
    brain.stop();
    drop(brain);
    assert_eq!(count(&script, "stop"), 1);
    let stop = script
        .lock()
        .unwrap()
        .log
        .iter()
        .find(|i| i.args[1] == "stop")
        .cloned()
        .unwrap();
    assert_eq!(stop.args, ["session", "stop", sid(&script).as_str()].map(str::to_owned));
}

#[test]
fn rush_brain_interrupt_runs_session_interrupt() {
    let (mut brain, script, _) = start(Harness::Codex, "interrupt", &[]);
    brain.interrupt();
    assert_eq!(count(&script, "interrupt"), 1);
    brain.stop();
    // Nothing goes after a stop.
    brain.interrupt();
    assert_eq!(count(&script, "interrupt"), 1);
}

#[test]
fn rush_brain_never_runs_anything_but_session_commands() {
    let (mut brain, script, _) = start(Harness::Codex, "verbs", &[(true, TURN_1)]);
    brain.push(&push(1, "a")).unwrap();
    poll_events(&mut brain, 1);
    until(|| count(&script, "send") == 1);
    brain.interrupt();
    brain.stop();
    for i in &script.lock().unwrap().log {
        assert_eq!(i.args[0], "session", "{:?}", i.args);
        assert!(["start", "send", "wait", "info", "read", "interrupt", "stop"].contains(&i.args[1].as_str()));
        assert!(!i.args.iter().any(|a| a == "--now" || a == "answer"));
    }
}

#[test]
fn text_first_message_is_byte_stable_and_complete() {
    let a = json!({"zones": {"2": {"base_wu": 40}, "1": {"base_wu": 10}}, "classes": {"b": 1, "a": 2}});
    let mut m = serde_json::Map::new();
    m.insert("classes".into(), json!({"a": 2, "b": 1}));
    m.insert("zones".into(), json!({"1": {"base_wu": 10}, "2": {"base_wu": 40}}));
    let b = Value::Object(m);
    let plan = json!({"id": "calm"});
    let one = first_message(&a, &plan, &[], "r1");
    assert_eq!(one, first_message(&b, &plan, &[], "r1"));
    assert!(one.contains("Catalogue:\n{\"classes\":{\"a\":2,\"b\":1},\"zones\":{\"1\":"));
    let line = crate::director::templates::first_message_line();
    assert!(one.contains(&format!("\n\nPlan:\n{{\"id\":\"calm\"}}\n\n{line}\n\nRun: r1\n")));
    assert!(one.contains("The command only talks to Studio."));
    assert!(!one.contains("is denied"));
    assert_eq!(canonical(&json!({"b": 1, "a": [{"d": 1, "c": 2}]})), r#"{"a":[{"c":2,"d":1}],"b":1}"#);
    // An `f32` fraction reads as written, not as its nearest `f64`.
    assert_eq!(canonical(&json!({"pace": 0.3f32, "n": 7, "p": [75.5, -0.25]})), r#"{"n":7,"p":[75.5,-0.25],"pace":0.3}"#);
}

fn player() -> PlayerObs {
    PlayerObs {
        id: 0,
        alive: true,
        hp: Some(1.0),
        shield: Some(1.0),
        zone: 3,
        zone_wu: 18.0,
        base_wu: 200.0,
        vehicle: Some("warthog".into()),
        weapon: None,
        speed: 9.1,
        hit_10s: 0.0,
        deaths: 0,
        since_death: 99,
        idle: 0,
        look_zone: Some(5),
        look_at: Look::Enemy,
        pos: None,
    }
}

fn zone(id: u8, reach: f32, actors: u16, looked: bool) -> ZoneObs {
    ZoneObs {
        id,
        player_wu: reach * 9.0,
        reach_s: reach,
        actors,
        looked_30s: looked,
        visited: false,
    }
}

fn obs() -> Obs {
    Obs {
        v: 1,
        t: 412,
        tick: 12360,
        phase: Phase::Fighting,
        set: 1,
        round: 1,
        wave: 2,
        plan: "calm".into(),
        team: TeamObs {
            lives: 5,
            score: 0,
            alive: 1,
            down: 0,
            skulls: vec![],
        },
        players: vec![player()],
        zones: vec![zone(1, 14.0, 0, false), zone(5, 6.0, 3, true), zone(7, 31.0, 1, false)],
        threat: Threat {
            live: 4,
            cap: 14,
            reserve: 0,
            allies: 0,
            mine: 0,
            by_class: BTreeMap::new(),
            engaging: 1,
            nearest_wu: Some(46.0),
            far: 3,
        },
        pace: Pace {
            now: 0.31,
            avg_30s: 0.28,
            avg_120s: 0.25,
            target: 0.60,
            kills_30s: 2,
            since_kill: 21,
            since_spawn: 34,
            since_action: 40,
        },
        budget: Budget {
            actors_free: 10,
            threat_left: 22,
            actions_left_10s: 3,
            turns_left: 100,
            frame_ms_p99: None,
        },
        last: vec![],
        events: vec!["wave 1 cleared in 38s".into()],
        gaps: vec![],
    }
}

fn window() -> WindowRow {
    WindowRow {
        decision: 40,
        index: 0,
        after_s: 15,
        pace: 0.5,
        pace_delta: 0.12,
        vitals_lost: 0.0,
        deaths: 0,
        kills: 2,
        lives_delta: 0,
        live_delta: 1,
    }
}

#[test]
fn text_first_push_lists_everything() {
    let mine = [Mine {
        slot: 41,
        class: "jackal".into(),
        count: 3,
        zone: 5,
    }];
    let text = push_text(None, &obs(), &[window()], &mine);
    assert_eq!(
        text,
        "[obs t=412 tick=12360] fighting r1 w2 | pace 0.31, target 0.60, avg30 0.28\n\
p0 hp 1.0 sh 1.0 | zone 3 at 18 wu | warthog, speed 9.1 | idle 0 | looking at zone 5, enemy\n\
threat live 4 of 14, mine 0, far 3, nearest 46 wu, engaging 1 | since kill 21, spawn 34\n\
budget actors 10, threat 22, acts 3\n\
mine: slot 41 jackal x3 zone 5\n\
zones: 1 reach 14s actors 0 unseen | 5 reach 6s actors 3 looked | 7 reach 31s actors 1 unseen\n\
after: #40.0 +15s: pace +0.12, deaths 0, kills 2\n\
events: wave 1 cleared in 38s"
    );
}

#[test]
fn text_later_push_lists_only_what_changed_and_says_mine_none() {
    let before = obs();
    let mut now = obs();
    now.events.clear();
    // Zone 5 gains an actor; zone 7's reach moves by more than a quarter;
    // zone 1 does not change.
    now.zones[1].actors = 4;
    now.zones[2].reach_s = 20.0;
    let text = push_text(Some(&before), &now, &[], &[]);
    assert!(text.contains("\nmine: none\n"), "{text}");
    assert!(text.contains("\nzones: 5 reach 6s actors 4 looked | 7 reach 20s actors 1 unseen"), "{text}");
    assert!(!text.contains("after:") && !text.contains("events:") && !text.contains("gaps:"));
    // Nothing moved: no zones line.
    let same = push_text(Some(&before), &before, &[], &[]);
    assert!(!same.contains("zones:"), "{same}");
}

#[test]
fn text_gaps_appear_when_the_list_changes() {
    let before = obs();
    let mut now = obs();
    now.gaps = vec!["vitals".into()];
    now.players[0].hp = None;
    let text = push_text(Some(&before), &now, &[], &[]);
    assert!(text.contains("\ngaps: vitals"), "{text}");
    assert!(text.contains("p0 hp ? sh 1.0"), "{text}");
    assert!(!push_text(Some(&now), &now, &[], &[]).contains("gaps:"));
}

#[test]
fn text_plan_push_carries_the_plans_fields() {
    let plan: RoomPlan = serde_json::from_value(json!({
        "id": "calm", "note": "quiet", "pace_target": [0.2, 0.3, 0.4, 0.5, 0.6],
        "threat_points": 40, "verbs": ["spawn_squad"], "skulls": [],
        "sun": null, "rules": []
    }))
    .unwrap();
    let text = plan_text(&plan, &[]);
    assert!(text.starts_with("[plan calm] {"));
    let body: Value = serde_json::from_str(text.split_once("] ").unwrap().1).unwrap();
    assert_eq!(
        body,
        json!({"id": "calm", "note": "quiet", "pace_target": [0.2, 0.3, 0.4, 0.5, 0.6],
               "skulls": [], "threat_points": 40, "verbs": ["spawn_squad"]})
    );
}

#[test]
fn rush_brain_reads_the_turn_before_it_reports_the_turn_ended() {
    let (mut brain, script, _) = start(Harness::Codex, "words", &[(true, TURN_1)]);
    let ev = poll_events(&mut brain, 2);
    let BrainEvent::Words(Ok(words)) = &ev[0] else {
        panic!("words first: {ev:?}");
    };
    assert!(matches!(ev[1], BrainEvent::TurnEnded { .. }));
    assert_eq!(words.len(), 2);
    assert_eq!(words[0].role, "assistant");
    assert_eq!(words[0].text.as_deref(), Some("pace is low, adding grunts"));
    assert_eq!(words[1].tool.as_deref(), Some("Bash"));
    assert_eq!(words[0].at_unix_ms, Some(1_797_230_143_713));
    let read = script
        .lock()
        .unwrap()
        .log
        .iter()
        .find(|i| i.args[1] == "read")
        .cloned()
        .unwrap();
    assert_eq!(
        read.args,
        ["session", "read", sid(&script).as_str(), "--last", "1", "--json"].map(str::to_owned)
    );
    brain.stop();
}

#[test]
fn rush_brain_a_session_rush_cannot_read_is_asked_once() {
    // What a Codex session answered on the lab run, every turn.
    let (mut brain, script, _) = start(Harness::Codex, "unreadable", &[]);
    script.lock().unwrap().read =
        Some((false, r#"{"error":"session 8b79774e has no conversation rush can read"}"#.into()));
    {
        let mut s = script.lock().unwrap();
        s.waits.push_back((true, TURN_1.to_owned()));
        s.waits.push_back((true, TURN_1.to_owned()));
    }
    let ev = poll_events(&mut brain, 3);
    assert!(matches!(&ev[0], BrainEvent::Words(Err(e)) if e.contains("no conversation")));
    assert!(matches!(ev[1], BrainEvent::TurnEnded { .. }));
    assert!(matches!(ev[2], BrainEvent::TurnEnded { .. }), "the second turn reads nothing: {ev:?}");
    assert_eq!(count(&script, "read"), 1);
    brain.stop();
}

#[test]
fn rush_brain_a_failed_read_is_an_error_and_the_turn_still_ends() {
    let (mut brain, script, _) = start(Harness::Codex, "readfail", &[]);
    script.lock().unwrap().read = Some((false, "rush: no such session".into()));
    script.lock().unwrap().waits.push_back((true, TURN_1.to_owned()));
    let ev = poll_events(&mut brain, 2);
    assert!(matches!(&ev[0], BrainEvent::Words(Err(e)) if e.contains("no such session")));
    assert!(matches!(ev[1], BrainEvent::TurnEnded { .. }));
    brain.stop();
}

#[test]
fn iso_times_become_unix_milliseconds() {
    use super::rush::iso_unix_ms;
    assert_eq!(iso_unix_ms("1970-01-01T00:00:01.5Z"), Some(1500));
    assert_eq!(iso_unix_ms("2000-03-01T00:00:00Z"), Some(951_868_800_000));
    assert_eq!(iso_unix_ms("nonsense"), None);
}

#[test]
fn text_lists_the_places_in_the_first_message_and_each_plan_push() {
    let places = vec![
        "knoll: a raised knoll (2 cells, closed)".to_owned(),
        "gully: a dry gully (1 cells, open)".to_owned(),
    ];
    let a = json!({"zones": {}, "classes": {}});
    let one = first_message(&a, &json!({"id": "calm"}), &places, "r1");
    assert!(
        one.contains(&format!(
            "\n\nPlan:\n{{\"id\":\"calm\"}}\n\nplaces:\n  knoll: a raised knoll (2 cells, closed)\n  gully: a dry gully (1 cells, open)\n\n{}\n\nRun: r1\n",
            crate::director::templates::first_message_line()
        )),
        "{one}"
    );
    assert!(one.contains("open_place"));
    let plan: RoomPlan = serde_json::from_value(json!({
        "id": "calm", "note": "quiet", "pace_target": [0.2, 0.3, 0.4, 0.5, 0.6],
        "threat_points": 40, "verbs": ["open_place"], "skulls": [],
        "sun": null, "rules": []
    }))
    .unwrap();
    let text = plan_text(&plan, &places);
    let (head, tail) = text.split_once("\nplaces:\n").unwrap();
    assert!(head.starts_with("[plan calm] {"));
    assert_eq!(
        tail,
        "  knoll: a raised knoll (2 cells, closed)\n  gully: a dry gully (1 cells, open)"
    );
    assert!(!text.contains("seed"), "the spec is never shown");
}
