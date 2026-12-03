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
        for core in ["session__methods", "review__list", "pair__status", "doc__save"] {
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
