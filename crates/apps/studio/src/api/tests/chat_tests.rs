//! `chat.*` and the chat session over the fake chat provider: no test
//! touches the network, the Keychain or a real model. The model's calls
//! run through `Api::call`, one a frame; the tests drive those frames with
//! `Api::settle_waits`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::ai::chat::{ChatReply, ToolCall};
use crate::ai::keys::MemKeys;
use crate::ai::providers::fake::FakeChat;
use crate::ai::session::approval_reason;
use crate::ai::tools;

fn text(t: &str) -> ChatReply {
    ChatReply { text: t.into(), finish: "stop".into(), ..Default::default() }
}

fn calling(t: &str, id: &str, tool: &str, args: &str) -> ChatReply {
    ChatReply {
        text: t.into(),
        calls: vec![ToolCall { id: id.into(), name: tool.into(), arguments: args.into() }],
        finish: "tool_calls".into(),
        ..Default::default()
    }
}

/// What the every-method test needs: a chat that answers.
pub(super) fn setup(app: &mut App, _t: &Temp) {
    app.ai.set_keys(Arc::new(MemKeys::default()));
    app.ai.add_chat(Arc::new(FakeChat::new("openai", vec![text("Hello")])));
}

fn fake(app: &mut App, script: Vec<ChatReply>) -> Arc<FakeChat> {
    app.ai.set_keys(Arc::new(MemKeys::default()));
    let chat = Arc::new(FakeChat::new("openai", script));
    app.ai.add_chat(chat.clone());
    chat
}

/// Runs frames until `done` holds, or fails after a few seconds.
fn until(api: &mut Api, app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        api.settle_waits(app);
        if done(app) {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::park_timeout(Duration::from_millis(2));
    }
}

fn idle(api: &mut Api, app: &mut App) {
    until(api, app, "the turn to end", |a| !a.chat.busy());
}

fn history(api: &mut Api, app: &mut App) -> Value {
    call(api, app, "chat.history", json!({}))
}

fn roles(h: &Value) -> Vec<String> {
    h["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["role"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_model_calls_a_read_method_and_answers_with_what_it_found() {
    let t = Temp::new("chat-read");
    let mut app = app(&t);
    let mut api = Api::new();
    let chat = fake(
        &mut app,
        vec![calling("Looking.", "c1", "review__list", "{}"), text("Nothing to review.")],
    );
    let r = call(&mut api, &mut app, "chat.send", json!({"text": "What is in review?"}));
    assert_eq!(r["turn"], 1);
    assert_eq!(r["model"], "fake-chat");
    // The words are in the history before the first frame runs.
    assert_eq!(roles(&history(&mut api, &mut app)), ["user"]);
    idle(&mut api, &mut app);

    let h = history(&mut api, &mut app);
    assert_eq!(roles(&h), ["user", "assistant", "call", "assistant"]);
    let row = &h["entries"][2];
    assert_eq!((row["method"].as_str(), row["state"].as_str()), (Some("review.list"), Some("done")));
    assert!(row["result"].as_str().unwrap().contains("\"items\""), "{row}");
    assert_eq!(h["entries"][3]["text"], "Nothing to review.");
    assert_eq!(h["running"], false);
    assert_eq!(h["error"], Value::Null);
    // `since` reads on from where the last read ended.
    assert_eq!(call(&mut api, &mut app, "chat.history", json!({"since": h["next"]}))["entries"], json!([]));

    // The model saw the context and Studio's methods as tools, and the
    // result of its call.
    let sent = chat.requests.lock().unwrap().clone();
    assert_eq!(sent.len(), 2);
    let system = sent[0]["messages"][0]["content"].as_str().unwrap();
    for line in ["- scope: ", "- front document: ", "- selection: ", "- game pairing: "] {
        assert!(system.contains(line), "{system}");
    }
    let names: Vec<&str> = sent[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"review__list") && names.contains(&"session__methods"));
    assert!(names.iter().all(|n| !n.starts_with("chat__")));
    let last = sent[1]["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((last["role"].as_str(), last["tool_call_id"].as_str()), (Some("tool"), Some("c1")));
    // It ran as a command of the app: the Log has it.
    assert!(app.log().iter().any(|l| format!("{:?}", l.status).contains("Chat called review.list")));
}

#[test]
fn a_call_that_writes_or_starts_a_game_waits_for_the_owner() {
    let t = Temp::new("chat-approve");
    let mut app = app(&t);
    let mut api = Api::new();
    // ai.generate with no params fails once it runs: the failure shows it ran.
    let ask = || calling("Making it.", "g1", "ai__generate", "{}");
    fake(&mut app, vec![ask(), text("Declined, then."), ask(), text("Failed, then.")]);

    call(&mut api, &mut app, "chat.send", json!({"text": "make a badge"}));
    until(&mut api, &mut app, "the approval", |a| a.chat.pending().is_some());
    let h = history(&mut api, &mut app);
    assert_eq!(h["pending"]["method"], "ai.generate");
    assert_eq!(h["pending"]["asks"], "writes files");
    assert_eq!(h["running"], true);
    // Nothing ran while it asked.
    assert_eq!(h["entries"].as_array().unwrap().last().unwrap()["state"], "waiting");

    assert_eq!(call(&mut api, &mut app, "chat.approve", json!({"allow": false}))["resolved"], true);
    idle(&mut api, &mut app);
    let h = history(&mut api, &mut app);
    let row = h["entries"].as_array().unwrap().iter().find(|e| e["role"] == "call").unwrap().clone();
    assert_eq!(row["state"], "denied");
    assert_eq!(h["pending"], Value::Null);

    // Allowed, it runs through the API and fails there with the API's error.
    call(&mut api, &mut app, "chat.send", json!({"text": "again"}));
    until(&mut api, &mut app, "the approval", |a| a.chat.pending().is_some());
    call(&mut api, &mut app, "chat.approve", json!({"allow": true}));
    idle(&mut api, &mut app);
    let h = history(&mut api, &mut app);
    let calls: Vec<&Value> = h["entries"].as_array().unwrap().iter().filter(|e| e["role"] == "call").collect();
    assert_eq!(calls[1]["state"], "failed");
    assert!(calls[1]["result"].as_str().unwrap().contains("\"code\""), "{}", calls[1]);

    // Nothing waits: approving answers false.
    assert_eq!(call(&mut api, &mut app, "chat.approve", json!({"allow": true}))["resolved"], false);
}

#[test]
fn auto_runs_every_call_without_asking() {
    let t = Temp::new("chat-auto");
    let mut app = app(&t);
    let mut api = Api::new();
    fake(&mut app, vec![calling("", "g1", "ai__generate", "{}"), text("Done.")]);
    call(&mut api, &mut app, "chat.send", json!({"text": "go", "auto": true}));
    idle(&mut api, &mut app);
    let h = history(&mut api, &mut app);
    assert_eq!(h["auto"], true);
    assert_eq!(roles(&h), ["user", "call", "assistant"]);
    assert_eq!(h["entries"][1]["state"], "failed");
}

#[test]
fn stop_ends_the_turn_and_denies_the_calls_not_run() {
    let t = Temp::new("chat-stop");
    let mut app = app(&t);
    let mut api = Api::new();
    fake(&mut app, vec![calling("Making it.", "g1", "ai__generate", "{}"), text("Back again.")]);
    assert_eq!(call(&mut api, &mut app, "chat.stop", json!({}))["stopped"], false);
    call(&mut api, &mut app, "chat.send", json!({"text": "make a badge"}));
    until(&mut api, &mut app, "the approval", |a| a.chat.pending().is_some());
    assert_eq!(call(&mut api, &mut app, "chat.stop", json!({}))["stopped"], true);
    let h = history(&mut api, &mut app);
    assert_eq!(h["running"], false);
    assert_eq!(roles(&h), ["user", "assistant", "call", "notice"]);
    assert_eq!(h["entries"][2]["state"], "denied");
    assert_eq!(h["entries"][3]["text"], "Stopped");
    // The chat takes the next send.
    call(&mut api, &mut app, "chat.send", json!({"text": "again"}));
    idle(&mut api, &mut app);
    assert_eq!(history(&mut api, &mut app)["entries"].as_array().unwrap().last().unwrap()["text"], "Back again.");
}

#[test]
fn a_bad_send_is_refused_by_name() {
    let t = Temp::new("chat-refuse");
    let mut app = app(&t);
    let mut api = Api::new();
    fake(&mut app, vec![calling("", "g1", "ai__generate", "{}")]);
    assert_eq!(code_of(api.call(&mut app, "chat.send", json!({"text": "  "}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, "chat.send", json!({}))), code::INVALID_PARAMS);
    call(&mut api, &mut app, "chat.send", json!({"text": "one"}));
    // One turn at a time.
    assert_eq!(code_of(api.call(&mut app, "chat.send", json!({"text": "two"}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, "chat.approve", json!({}))), code::INVALID_PARAMS);
    call(&mut api, &mut app, "chat.stop", json!({}));

    // The real provider with no key in the Keychain stand-in: ai.no_key.
    let t = Temp::new("chat-refuse-key");
    let mut app = super::app(&t);
    app.ai.set_keys(Arc::new(MemKeys::default()));
    let e = api.call(&mut app, "chat.send", json!({"text": "hello"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(e.data.unwrap()["error"], "ai.no_key");
    assert!(app.chat.entries.is_empty());
}

#[test]
fn the_providers_failure_is_in_the_history_not_a_crash() {
    let t = Temp::new("chat-fail");
    let mut app = app(&t);
    let mut api = Api::new();
    fake(&mut app, vec![]);
    call(&mut api, &mut app, "chat.send", json!({"text": "hello"}));
    idle(&mut api, &mut app);
    let h = history(&mut api, &mut app);
    assert_eq!(h["error"]["what"], "The chat failed");
    assert!(h["error"]["why"].as_str().unwrap().contains("no more replies"));
    // The next send clears it.
    app.ai.add_chat(Arc::new(FakeChat::new("openai", vec![text("Back.")])));
    call(&mut api, &mut app, "chat.send", json!({"text": "hello again"}));
    idle(&mut api, &mut app);
    assert_eq!(history(&mut api, &mut app)["error"], Value::Null);
}

#[test]
fn the_panels_outbox_is_sent_by_the_driver() {
    let t = Temp::new("chat-outbox");
    let mut app = app(&t);
    let mut api = Api::new();
    fake(&mut app, vec![text("Hi.")]);
    app.chat.outbox = Some("hello".into());
    until(&mut api, &mut app, "the answer", |a| a.chat.entries.len() == 2 && !a.chat.busy());
    assert_eq!(roles(&history(&mut api, &mut app)), ["user", "assistant"]);
}

#[test]
fn a_model_that_names_a_chat_method_is_refused_it() {
    let t = Temp::new("chat-self");
    let mut app = app(&t);
    let mut api = Api::new();
    fake(&mut app, vec![calling("", "s1", "chat__send", r#"{"text":"x"}"#), text("Ok.")]);
    call(&mut api, &mut app, "chat.send", json!({"text": "loop"}));
    idle(&mut api, &mut app);
    let h = history(&mut api, &mut app);
    assert_eq!(h["entries"][1]["state"], "failed");
    assert!(h["entries"][1]["result"].as_str().unwrap().contains("not tools"));
}

#[test]
fn the_tools_are_the_method_table_cut_to_the_limit() {
    let api = Api::new();
    let methods = api.methods();
    for scope in ["project", "level", "engine", "disc", "package", "other"] {
        let tools = tools::chat_tools(&methods, scope);
        assert!(tools.len() <= tools::MAX_TOOLS, "{scope}: {}", tools.len());
        assert!(tools.iter().all(|t| !t.name.starts_with("chat__")));
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        for core in ["session__methods", "review__list", "game__status", "doc__save"] {
            assert!(names.contains(&core), "{scope} lacks {core}");
        }
    }
    // The scope's own methods come before the rest.
    let level = tools::chat_tools(&methods, "level");
    assert!(level.iter().any(|t| t.name == "tag__read"));
    let engine = tools::chat_tools(&methods, "engine");
    assert!(engine.iter().any(|t| t.name.starts_with("variant__")));
}

#[test]
fn what_writes_files_or_starts_a_game_asks_first() {
    for m in [
        "doc.save", "ai.generate", "image.generate", "bitmap.export", "package.build",
        "game.start", "game.connect", "game.play", "game.preview", "game.audio", "project.play",
    ] {
        assert!(approval_reason(m).is_some(), "{m}");
    }
    for m in [
        "tag.read", "review.list", "ui.render", "model.render", "session.methods", "game.status",
        "doc.undo", "chat.send", "doc.open",
    ] {
        assert_eq!(approval_reason(m), None, "{m}");
    }
}

// The everyday flows the system prompt says how to do ("How to"), each a
// scripted model that does what the how-to says: the tests assert the
// calls it made, what it was told, and the state they changed.

fn calls(h: &Value) -> Vec<Value> {
    h["entries"].as_array().unwrap().iter().filter(|e| e["role"] == "call").cloned().collect()
}

fn methods(h: &Value) -> Vec<String> {
    calls(h).iter().map(|c| c["method"].as_str().unwrap().to_owned()).collect()
}

fn result(call: &Value) -> Value {
    serde_json::from_str(call["result"].as_str().unwrap()).unwrap()
}

fn flat(z: f32) -> Vec<scenario_edit::geometry::Tri> {
    let c = |x: f32, y: f32| [x, y, z];
    let n = [0.0, 0.0, 1.0];
    vec![
        scenario_edit::geometry::Tri { p: [c(-100.0, -100.0), c(100.0, -100.0), c(100.0, 100.0)], n },
        scenario_edit::geometry::Tri { p: [c(-100.0, -100.0), c(100.0, 100.0), c(-100.0, 100.0)], n },
    ]
}

/// "place 10 blasters": the model is told where the owner looks, finds
/// the tag by plain words and scatters ten round the aim point, as one
/// undo step.
#[test]
fn place_ten_where_the_owner_looks() {
    let t = Temp::new("chat-flow-place");
    let mut app = app(&t);
    let mut api = Api::new();
    app.dispatch(Action::SetAllowGrowth(true));
    app.session.set_world_for_tests(flat(0.0));
    // The owner looks down at (30, 40) on the floor.
    call(&mut api, &mut app, m::VIEW_CAMERA, json!({"target": [30, 40, 0], "yaw": 45, "pitch": 40, "distance": 20}));
    let before = app.session.scenario().unwrap().block(BlockKind::Weapons).len();
    let chat = fake(
        &mut app,
        vec![
            calling("", "a1", "view__aim", "{}"),
            calling("", "s1", "tag__search", r#"{"query":"10 blasters"}"#),
            calling(
                "",
                "p1",
                "place__scatter",
                r#"{"item":{"tag":"tag:weap:objects\\test\\blaster"},"area":{"circle":{"center":[30,40,0],"radius":6.7}},"count":10,"spacing":1.5}"#,
            ),
            text("Placed 10 blasters around where you are looking."),
        ],
    );
    call(&mut api, &mut app, "chat.send", json!({"text": "place 10 blasters"}));
    idle(&mut api, &mut app);

    let h = history(&mut api, &mut app);
    assert_eq!(h["error"], Value::Null, "{h}");
    assert_eq!(methods(&h), ["view.aim", "tag.search", "place.scatter"]);
    let c = calls(&h);
    for call in &c {
        assert_eq!(call["state"], "done", "{call}");
    }
    // The aim is the floor under the view's centre.
    let aim = result(&c[0]);
    assert_eq!(aim["aim"]["on"], "surface", "{aim}");
    let point = aim["aim"]["point"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect::<Vec<_>>();
    assert!((point[0] - 30.0).abs() < 0.01 && (point[1] - 40.0).abs() < 0.01 && point[2].abs() < 0.01, "{aim}");
    // The plural found the tag, placeable here.
    let found = result(&c[1]);
    let best = &found["hits"][0];
    assert_eq!(best["tag"], "tag:weap:objects\\test\\blaster", "{found}");
    assert_eq!(best["here"], true);
    assert_eq!(best["palette"]["block"], "weapons", "{found}");

    // Ten more weapons, all round the aim point on the floor, selected,
    // and one undo takes them all back.
    let s = app.session.scenario().unwrap();
    assert_eq!(s.block(BlockKind::Weapons).len(), before + 10);
    for i in before..before + 10 {
        let at = s.get(BlockKind::Weapons, i, "position").unwrap().as_vec3().unwrap();
        assert!((at[0] - 30.0).hypot(at[1] - 40.0) <= 6.8 && at[2].abs() < 1e-3, "{i}: {at:?}");
    }
    assert_eq!(app.session.selection().len(), 10);
    app.dispatch(Action::Undo);
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::Weapons).len(), before);

    // The model was told the aim and the how-to before its first step, and
    // had the flow's tools first.
    let sent = chat.requests.lock().unwrap().clone();
    let system = sent[0]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("- aim (") && system.contains("30.00, 40.00"), "{system}");
    assert!(system.contains("place 10 halo 3 elites"), "{system}");
    let names: Vec<&str> = sent[0]["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
    assert_eq!(names[..3], ["view__aim", "tag__search", "place__scatter"]);
    assert_eq!(h["entries"].as_array().unwrap().last().unwrap()["text"], "Placed 10 blasters around where you are looking.");
}

/// "change the time to evening": env.set takes the word, and the paired
/// game's sun stands at 18:30.
#[test]
fn change_the_time_to_evening() {
    let t = Temp::new("chat-flow-env");
    let (mut app, mut api) = super::bench_tests::ready(&t);
    app.pairing.published = Some(json!({"map": "maps/Example.map"}));
    app.pairing.engine.params = Some(crate::play::engine::params_of(&json!({"params": [
        {"name": "sun.yaw", "value": 0.0, "default": 0.0, "about": "", "set": false}
    ]})));
    let chat = fake(
        &mut app,
        vec![calling("", "e1", "env__set", r#"{"time":"evening"}"#), text("The sun is at 18:30 now.")],
    );
    call(&mut api, &mut app, "chat.send", json!({"text": "change the time to evening"}));
    idle(&mut api, &mut app);

    let h = history(&mut api, &mut app);
    assert_eq!(methods(&h), ["env.set"]);
    let c = calls(&h);
    assert_eq!(c[0]["state"], "done", "{}", c[0]);
    // Changing the time of a paired game asks nobody: it writes no file.
    assert_eq!(c[0]["asks"], Value::Null);
    let set = result(&c[0]);
    assert_eq!(set["clock"], "18:30", "{set}");
    let hour = app.pairing.environment.draft.hour.unwrap();
    assert!((hour - 18.5).abs() < 1e-4, "{hour}");
    assert!(set["sent"].is_object(), "the game was told: {set}");
    let system = chat.requests.lock().unwrap()[0]["messages"][0]["content"].as_str().unwrap().to_owned();
    assert!(system.contains("evening 18.5"), "{system}");
}

/// "review player spawns": the spawns, their static checks and a picture
/// of one, then an answer that names each spawn from what the calls
/// gave back.
#[test]
fn review_player_spawns() {
    let t = Temp::new("chat-flow-spawns");
    let mut app = app(&t);
    let mut api = Api::new();
    app.dispatch(Action::SetAllowGrowth(true));
    let had = call(&mut api, &mut app, m::SCENARIO_LIST, json!({"block": "starting_locations"})).as_array().unwrap().len();
    for at in [[1, 2, 3], [10, 20, 3]] {
        call(&mut api, &mut app, m::SCENARIO_ADD, json!({"block": "starting_locations", "position": at}));
    }
    let (a, b) = (had, had + 1);
    let shot = t.path("spawn.png");
    let snapshot = json!({"out": shot.display().to_string(), "size": [64, 48], "camera": {"target": [1, 2, 3.7], "distance": 3, "pitch": 15}}).to_string();
    let answer = format!(
        "{} player spawns. starting_locations {a} at [1, 2, 3] and starting_locations {b} at [10, 20, 3]: no static problems.",
        had + 2
    );
    let chat = fake(
        &mut app,
        vec![
            calling("Reading the spawns.", "l1", "scenario__list", r#"{"block":"starting_locations"}"#),
            calling("", "p1", "playtest__static", r#"{"wait":true}"#),
            calling("", "c1", "check__run", r#"{"what":"markers"}"#),
            calling("", "v1", "view__snapshot", &snapshot),
            text(&answer),
        ],
    );
    call(&mut api, &mut app, "chat.send", json!({"text": "review player spawns"}));
    idle(&mut api, &mut app);

    let h = history(&mut api, &mut app);
    assert_eq!(h["error"], Value::Null, "{h}");
    assert_eq!(methods(&h), ["scenario.list", "playtest.static", "check.run", "view.snapshot"]);
    let c = calls(&h);
    for call in &c[..3] {
        assert_eq!(call["state"], "done", "{call}");
    }
    // The model got every spawn back, with its position.
    let spawns = result(&c[0]);
    assert_eq!(spawns.as_array().unwrap().len(), had + 2, "{spawns}");
    assert_eq!(spawns[a]["index"], a);
    assert_eq!(spawns[b]["position"], json!([10.0, 20.0, 3.0]));
    let sent = chat.requests.lock().unwrap().clone();
    let told = sent.last().unwrap()["messages"].to_string();
    assert!(told.contains("starting_locations") && told.contains("findings"), "{told}");
    // The picture shows inline when there is a renderer; without one the
    // step says plainly that it failed.
    match c[3]["state"].as_str().unwrap() {
        "done" => {
            let images = c[3]["images"].as_array().unwrap();
            assert!(images.len() == 1 && images[0].as_str().unwrap().ends_with("spawn.png"), "{}", c[3]);
        }
        "failed" => assert!(c[3]["failure"].as_str().unwrap().contains("renderer"), "{}", c[3]),
        other => panic!("view.snapshot {other}: {}", c[3]),
    }
    // The answer names each spawn.
    let said = h["entries"].as_array().unwrap().last().unwrap()["text"].as_str().unwrap().to_owned();
    assert!(said.contains(&format!("starting_locations {a}")) && said.contains(&format!("starting_locations {b}")), "{said}");
    assert!(sent[0]["messages"][0]["content"].as_str().unwrap().contains("review player spawns"));
}

#[test]
fn a_failed_step_goes_back_to_the_model_and_says_what_failed() {
    let t = Temp::new("chat-flow-fail");
    let mut app = app(&t);
    let mut api = Api::new();
    let chat = fake(
        &mut app,
        vec![
            calling("", "p1", "place__scatter", r#"{"item":{"tag":"tag:bipd:halo3\\objects\\characters\\elite\\elite"},"area":{"circle":{"center":[0,0,0],"radius":5}},"count":10}"#),
            text("This level cannot place Halo 3 elites yet: it does not hold the tag."),
        ],
    );
    call(&mut api, &mut app, "chat.send", json!({"text": "place 10 halo 3 elites"}));
    idle(&mut api, &mut app);
    let h = history(&mut api, &mut app);
    let c = calls(&h);
    assert_eq!(c[0]["state"], "failed");
    assert!(c[0]["failure"].as_str().unwrap().contains("not in the open scenario"), "{}", c[0]);
    // The model got the error and a hint to retry or say so.
    let sent = chat.requests.lock().unwrap().clone();
    let last = sent[1]["messages"].as_array().unwrap().last().unwrap().clone();
    let content = last["content"].as_str().unwrap();
    assert!(content.contains("\"error\"") && content.contains("hint"), "{content}");
}

#[test]
fn a_call_that_only_saves_when_asked_asks_first_then() {
    use crate::ai::session::approval_for;
    assert_eq!(approval_for("env.set", r#"{"time":"evening"}"#), None);
    assert_eq!(approval_for("env.set", r#"{"time":"evening","save":true}"#), Some("writes files"));
    assert_eq!(approval_for("doc.save", "{}"), Some("writes files"));
    assert_eq!(approval_for("chat.send", r#"{"save":true}"#), None);
}

#[test]
fn a_result_that_names_a_picture_shows_it() {
    use crate::ai::session::images_in;
    let t = Temp::new("chat-flow-images");
    let png = t.path("shot.png");
    std::fs::write(&png, b"not read here").unwrap();
    let gone = t.path("gone.png");
    let r = json!({"path": png.display().to_string(), "other": [gone.display().to_string(), "shot.png", 3]}).to_string();
    assert_eq!(images_in(&r), [png]);
    assert!(images_in("not json").is_empty());
}

/// A big ask ("make a new multiplayer map ...") has no flow of its own:
/// the model gets the getting-started guide built from the repo's Studio
/// skills, the skills' methods among its tools, and none of the owner's
/// verdicts, and works the ask out from there.
#[test]
fn a_big_ask_gets_the_skills_guide_and_their_tools() {
    let t = Temp::new("chat-guide");
    let mut app = app(&t);
    let mut api = Api::new();
    // A model that reaches for the owner's Accept anyway is refused it,
    // even with Auto on.
    let chat = fake(
        &mut app,
        vec![calling("", "a1", "plan__accept", r#"{"id":1}"#), text("The proposal is in Review for you.")],
    );
    let ask = "make a new multiplayer map, small island, forerunner structure, 2v2 ctf, monsoon/forest vibes";
    call(&mut api, &mut app, "chat.send", json!({"text": ask, "auto": true}));
    idle(&mut api, &mut app);
    let h = history(&mut api, &mut app);
    assert_eq!(methods(&h), ["plan.accept"]);
    let c = calls(&h);
    assert_eq!(c[0]["state"], "failed", "{}", c[0]);
    assert!(c[0]["failure"].as_str().unwrap_or("").contains("owner's verdict"), "{}", c[0]);

    let sent = chat.requests.lock().unwrap()[0].clone();
    let system = sent["messages"][0]["content"].as_str().unwrap().to_owned();
    for part in [
        "Getting started.",
        "=== h2-studio-agent ===",
        "=== h2-blockout ===",
        "=== h2-art-bible ===",
        "=== h2-concepts-look ===",
        "=== h2-studio-content ===",
        "=== h2-rules ===",
        "map.new",
        "reference.brief",
        "review.add",
    ] {
        assert!(system.contains(part), "the system prompt lacks {part}");
    }
    assert!(!system.contains("## 1. Find the right Studio"), "no socket-finding in the window");
    let names: Vec<String> = sent["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().or(t["name"].as_str()).unwrap_or("").to_owned())
        .collect();
    assert!(!names.is_empty(), "{sent}");
    for owner in tools::OWNER_ONLY {
        assert!(!names.contains(&tools::tool_name(owner)), "{owner} is the owner's");
    }

    // The level scope carries the block-out and concept steps the skills name.
    let methods = api.methods();
    let level: Vec<String> = tools::chat_tools(&methods, "level").into_iter().map(|t| t.name).collect();
    for m in [
        "map.new", "reference.brief", "plan.set", "plan.generate", "plan.result", "blockout.build",
        "review.add", "review.wait", "playtest.static", "view.snapshot", "concept.estimate",
        "concept.generate", "concept.result",
    ] {
        assert!(level.contains(&tools::tool_name(m)), "level lacks {m}");
    }
    for owner in tools::OWNER_ONLY {
        assert!(!level.contains(&tools::tool_name(owner)), "{owner} is the owner's");
    }
}
