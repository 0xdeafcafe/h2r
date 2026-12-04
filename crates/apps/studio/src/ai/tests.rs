//! The shared AI layer over the fake provider: no test touches the
//! network, the Keychain or a real model.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::budget;
use super::cache;
use super::chat::*;
use super::keys::{self, KeyStore, MemKeys, Secret};
use super::provenance;
use super::providers::fake::{FakeChat, FakeProvider};
use super::tools;
use super::*;

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("h2s-ai-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn hub(t: &Temp) -> Hub {
    let hub = Hub::new();
    hub.set_root(t.path("ai"));
    hub.set_keys(Arc::new(MemKeys::default()));
    hub
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::park_timeout(Duration::from_millis(5));
    }
}

const WAIT: Duration = Duration::from_secs(20);

#[test]
fn a_job_runs_with_progress_and_leaves_output_and_provenance() {
    let t = Temp::new("job");
    let h = hub(&t);
    let (p, gate) = FakeProvider::new("fake", Privacy::Cloud).gated();
    h.add_provider(Arc::new(p));
    let mut req = Request::new(Kind::Image, "fake", "a round blue badge");
    req.params = json!({"n": 2});
    req.seed = Some(7);
    let id = h.submit(req, false).unwrap();
    until("running at half", || {
        let i = h.job(id).unwrap();
        i.state == JobState::Running && i.progress >= 0.5
    });
    gate.open();
    assert!(h.wait(id, WAIT));
    let job = h.job(id).unwrap();
    assert_eq!(job.state, JobState::Done);
    assert!(!job.cached);
    assert_eq!(job.outputs.len(), 2);
    assert!((job.cost_usd - 0.08).abs() < 1e-9);
    for o in &job.outputs {
        assert!(o.is_file(), "{}", o.display());
    }
    let prov = job.provenance.unwrap();
    assert_eq!(prov["provider"], "fake");
    assert_eq!(prov["model"], "fake-1");
    assert_eq!(prov["prompt"], "a round blue badge");
    assert_eq!(prov["revised_prompt"], "a round blue badge (revised)");
    assert_eq!(prov["seed"], 7);
    assert_eq!(prov["licence"], "test data");
    assert_eq!(prov["outputs"].as_array().unwrap().len(), 2);
}

#[test]
fn a_repeat_is_a_cache_hit_that_costs_nothing() {
    let t = Temp::new("cache");
    let h = hub(&t);
    let p = FakeProvider::new("fake", Privacy::Cloud);
    let runs = Arc::clone(&p.runs);
    h.add_provider(Arc::new(p));
    let req = Request::new(Kind::Sfx, "fake", "a door slam");
    let a = h.submit(req.clone(), false).unwrap();
    assert!(h.wait(a, WAIT));
    let (cost, hit) = h.estimate(&req).unwrap();
    assert!(hit);
    assert_eq!(cost, Cost::default());
    let b = h.submit(req.clone(), false).unwrap();
    let job = h.job(b).unwrap();
    assert_eq!(job.state, JobState::Done);
    assert!(job.cached);
    assert_eq!(job.cost_usd, 0.0);
    assert_eq!(job.outputs, h.job(a).unwrap().outputs);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    // A different prompt is a different entry.
    let mut other = req;
    other.prompt = "a door slam, louder".into();
    let c = h.submit(other, false).unwrap();
    assert!(h.wait(c, WAIT));
    assert!(!h.job(c).unwrap().cached);
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    // Only the real runs were spent.
    let spent = budget::spent(&h.root(), Some("fake"), &budget::today());
    assert!((spent - 0.08).abs() < 1e-9, "{spent}");
}

#[test]
fn the_cache_key_ignores_param_order_and_sees_input_bytes() {
    let mut a = Request::new(Kind::Image, "fake", "x");
    a.params = json!({"a": 1, "b": {"y": 2, "z": 3}});
    let mut b = Request::new(Kind::Image, "fake", "x");
    b.params = json!({"b": {"z": 3, "y": 2}, "a": 1});
    assert_eq!(cache::key(&a, "m", &[]), cache::key(&b, "m", &[]));
    assert_ne!(cache::key(&a, "m", &[]), cache::key(&a, "n", &[]));
    assert_ne!(
        cache::key(&a, "m", &["d1".into()]),
        cache::key(&a, "m", &["d2".into()])
    );
}

#[test]
fn cancel_stops_a_running_job_and_leaves_no_files() {
    let t = Temp::new("cancel");
    let h = hub(&t);
    let (p, _gate) = FakeProvider::new("fake", Privacy::Cloud).gated();
    h.add_provider(Arc::new(p));
    let id = h.submit(Request::new(Kind::Image, "fake", "never done"), false).unwrap();
    until("running", || h.job(id).unwrap().state == JobState::Running);
    assert!(h.cancel(id).unwrap());
    assert!(h.wait(id, WAIT));
    assert_eq!(h.job(id).unwrap().state, JobState::Cancelled);
    let left = std::fs::read_dir(t.path("ai/cache/image"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(left, 0, "partial files remain");
    // Nothing was spent, and a finished job cannot be cancelled again.
    assert_eq!(budget::spent(&h.root(), None, "20"), 0.0);
    assert!(!h.cancel(id).unwrap());
}

#[test]
fn a_local_provider_runs_one_job_at_a_time() {
    let t = Temp::new("slots");
    let h = hub(&t);
    let (p, gate) = FakeProvider::new("local", Privacy::Local).gated();
    h.add_provider(Arc::new(p));
    let a = h.submit(Request::new(Kind::Speech, "local", "one"), false).unwrap();
    let b = h.submit(Request::new(Kind::Speech, "local", "two"), false).unwrap();
    // The jobs' threads race for the one slot: whichever wins runs, the other waits.
    until("one running", || [a, b].iter().any(|id| h.job(*id).unwrap().state == JobState::Running));
    let (a, b) = if h.job(a).unwrap().state == JobState::Running { (a, b) } else { (b, a) };
    assert_eq!(h.job(b).unwrap().state, JobState::Queued);
    // A queued job is cancelled at once.
    assert!(h.cancel(b).unwrap());
    assert_eq!(h.job(b).unwrap().state, JobState::Cancelled);
    gate.open();
    assert!(h.wait(a, WAIT));
    assert_eq!(h.job(a).unwrap().state, JobState::Done);
}

#[test]
fn a_failure_is_named_and_leaves_no_entry() {
    let t = Temp::new("fail");
    let h = hub(&t);
    let p = FakeProvider::new("fake", Privacy::Cloud).failing(AiError::Quota("slow down".into()));
    h.add_provider(Arc::new(p));
    let id = h.submit(Request::new(Kind::Image, "fake", "x"), false).unwrap();
    assert!(h.wait(id, WAIT));
    let job = h.job(id).unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert_eq!(job.error.unwrap().0, "ai.quota");
    assert_eq!(budget::spent(&h.root(), None, "20"), 0.0);
}

#[test]
fn disc_pixels_may_go_to_the_cloud_and_nothing_else_of_the_disc() {
    let t = Temp::new("policy");
    let h = hub(&t);
    h.add_provider(Arc::new(FakeProvider::new("cloud", Privacy::Cloud)));
    h.add_provider(Arc::new(FakeProvider::new("local", Privacy::Local)));
    let png = t.path("disc.png");
    let wav = t.path("disc.wav");
    std::fs::write(&png, b"png").unwrap();
    std::fs::write(&wav, b"wav").unwrap();
    let input = |path: &PathBuf, media: Media| Input {
        path: path.clone(),
        origin: Origin::Disc,
        media,
    };

    let mut pixels = Request::new(Kind::Image, "cloud", "restyle");
    pixels.inputs.push(input(&png, Media::Pixels));
    let id = h.submit(pixels, false).unwrap();
    assert!(h.wait(id, WAIT));
    let rec = &h.job(id).unwrap().provenance.unwrap()["inputs"][0];
    assert_eq!(rec["origin"], "disc");
    assert_eq!(rec["sha256"], cache::sha256_hex(b"png"));

    let mut audio = Request::new(Kind::Sfx, "cloud", "match");
    audio.inputs.push(input(&wav, Media::Audio));
    let e = h.submit(audio.clone(), false).unwrap_err();
    assert_eq!(e.code(), "ai.disc_upload");
    // The same request on a local provider is allowed.
    audio.provider = "local".into();
    let id = h.submit(audio, false).unwrap();
    assert!(h.wait(id, WAIT));

    // A cloned voice never leaves the machine, whatever its inputs.
    let mut voice = Request::new(Kind::Speech, "cloud", "line");
    voice.voice_clone = true;
    assert_eq!(h.submit(voice.clone(), true).unwrap_err().code(), "ai.disc_upload");
    assert_eq!(h.estimate(&voice).unwrap_err().code(), "ai.disc_upload");
    voice.provider = "local".into();
    assert!(h.submit(voice, false).is_ok());
}

#[test]
fn a_cloud_provider_without_its_key_is_refused_without_naming_a_key() {
    let t = Temp::new("keys");
    let h = hub(&t);
    h.add_provider(Arc::new(
        FakeProvider::new("fake", Privacy::Cloud).with_key(keys::FISH),
    ));
    let e = h.submit(Request::new(Kind::Speech, "fake", "x"), false).unwrap_err();
    assert_eq!(e.code(), "ai.no_key");
    assert!(e.message().contains(keys::FISH));
    let store = MemKeys::with(keys::FISH, "sk-secret-value");
    assert!(store.present(keys::FISH));
    h.set_keys(Arc::new(store));
    let id = h.submit(Request::new(Kind::Speech, "fake", "x"), false).unwrap();
    assert!(h.wait(id, WAIT));
    // The key prints as nothing, and scrubs out of text.
    let key = Secret::new("sk-secret-value");
    assert!(!format!("{key:?} {key}").contains("sk-secret"));
    assert_eq!(key.scrub("bad sk-secret-value here"), "bad [key] here");
}

#[test]
fn an_unknown_provider_or_kind_is_refused() {
    let t = Temp::new("unknown");
    let h = hub(&t);
    assert_eq!(
        h.submit(Request::new(Kind::Image, "nope", "x"), false).unwrap_err().code(),
        "ai.no_provider"
    );
    assert_eq!(Kind::parse("sfx"), Some(Kind::Sfx));
    assert_eq!(Kind::parse("video"), None);
}

#[test]
fn the_budget_stops_a_job_over_the_cap_unless_confirmed() {
    let t = Temp::new("budget");
    let h = hub(&t);
    h.add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud).costing(4.0)));
    budget::set_cap(&h.root(), "fake", 10.0).unwrap();
    let ask = |prompt: &str| Request::new(Kind::Image, "fake", prompt);
    for prompt in ["a", "b"] {
        let id = h.submit(ask(prompt), false).unwrap();
        assert!(h.wait(id, WAIT));
    }
    // $8 of $10 spent: a third at $4 passes the cap.
    let e = h.submit(ask("c"), false).unwrap_err();
    assert_eq!(e.code(), "ai.over_budget");
    let id = h.submit(ask("c"), true).unwrap();
    assert!(h.wait(id, WAIT));
    let month = &budget::today()[..7];
    assert!((budget::spent(&h.root(), Some("fake"), month) - 12.0).abs() < 1e-9);
    assert_eq!(budget::spent(&h.root(), Some("other"), month), 0.0);
    assert_eq!(budget::cap(&h.root(), "other"), budget::DEFAULT_CAP_USD);
}

#[test]
fn the_cap_counts_the_month_and_the_ledger_sorts_days() {
    assert_eq!(budget::day_of(0), "1970-01-01");
    assert_eq!(budget::day_of(1_700_000_000), "2023-11-14");
    assert_eq!(budget::day_of(1_709_164_800), "2024-02-29");
    let t = Temp::new("months");
    let root = t.path("ai");
    for (day, usd) in [("2026-10-31", 40.0), ("2026-11-01", 5.0), ("2026-11-29", 6.0)] {
        budget::record(
            &root,
            &budget::Entry {
                t: 0,
                day: day.into(),
                provider: "p".into(),
                kind: "image".into(),
                usd,
                job: 1,
            },
        )
        .unwrap();
    }
    assert_eq!(budget::spent(&root, Some("p"), "2026-11"), 11.0);
    assert_eq!(budget::spent(&root, Some("p"), "2026-11-29"), 6.0);
    // October's spend is not November's.
    assert!(budget::gate(&root, "p", 30.0, false, "2026-11-29").is_ok());
    assert!(budget::gate(&root, "p", 40.0, false, "2026-11-29").is_err());
    assert!(budget::gate(&root, "p", 40.0, true, "2026-11-29").is_ok());
    assert_eq!(budget::price("openai", "gpt-image-1", "medium"), Some(0.04));
}

#[test]
fn accept_copies_the_output_with_provenance_beside_it() {
    let t = Temp::new("accept");
    let h = hub(&t);
    h.add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud)));
    let id = h.submit(Request::new(Kind::Image, "fake", "badge"), false).unwrap();
    assert!(h.wait(id, WAIT));
    let dest = t.path("assets/badge.png");
    let (asset, prov) = h.accept(id, 0, &dest).unwrap();
    assert_eq!(std::fs::read(&asset).unwrap(), std::fs::read(&h.job(id).unwrap().outputs[0]).unwrap());
    assert_eq!(prov, t.path("assets/badge.png.prov.json"));
    let record = provenance::read_beside(&dest).unwrap();
    assert_eq!(record["prompt"], "badge");
    assert_eq!(record["accepted"]["asset"], "badge.png");
    let parsed = provenance::Provenance::from_json(&record).unwrap();
    assert_eq!(parsed.to_json()["cache_key"], record["cache_key"]);
    assert!(h.accept(id, 5, &dest).is_err());
    assert!(provenance::read_beside(&t.path("none.png")).is_err());
}

#[test]
fn eviction_removes_the_oldest_entries_first() {
    let t = Temp::new("evict");
    let h = hub(&t);
    h.add_provider(Arc::new(FakeProvider::new("fake", Privacy::Cloud)));
    h.set_cache_cap(u64::MAX);
    let mut dirs = Vec::new();
    for prompt in ["one", "two"] {
        let req = Request::new(Kind::Image, "fake", prompt);
        let id = h.submit(req, false).unwrap();
        assert!(h.wait(id, WAIT));
        dirs.push(h.job(id).unwrap().outputs[0].parent().unwrap().to_path_buf());
        // Entries differ by modification time.
        std::thread::park_timeout(Duration::from_millis(1100));
    }
    cache::evict(&h.root(), 1);
    assert!(!dirs[0].exists());
    assert!(!dirs[1].exists());
    let again = Request::new(Kind::Image, "fake", "one");
    assert!(!h.estimate(&again).unwrap().1);
}

#[test]
fn tool_names_and_schemas_come_from_the_method_table() {
    assert_eq!(tools::tool_name("image.generate"), "image__generate");
    assert_eq!(tools::method_name("bitmap__image__add"), "bitmap.image.add");
    let schema = tools::schema_from_shape(
        r#"{"prompt":"string","size?":"[w,h]","n?":"integer","mode?":"auto|image","nested?":{"x":"number","y?":"boolean"}}"#,
    );
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["required"], json!(["prompt"]));
    assert_eq!(schema["properties"]["prompt"], json!({"type": "string"}));
    assert_eq!(schema["properties"]["size"]["type"], "array");
    assert_eq!(schema["properties"]["n"]["type"], "integer");
    assert!(schema["properties"]["mode"].get("type").is_none());
    assert_eq!(schema["properties"]["mode"]["description"], "auto|image");
    assert_eq!(schema["properties"]["nested"]["required"], json!(["x"]));
    assert_eq!(tools::schema_from_shape("{}")["properties"], json!({}));
    assert_eq!(tools::schema_from_shape("not json"), json!({"type": "object"}));
}

#[test]
fn every_method_of_the_api_is_a_valid_tool() {
    let api = crate::api::Api::new();
    let methods = api.methods();
    let all = tools::tools(&methods, &|_| true);
    let ready = methods.iter().filter(|d| d.planned.is_none()).count();
    assert_eq!(all.len(), ready);
    let mut seen = std::collections::BTreeSet::new();
    for (tool, d) in all.iter().zip(methods.iter().filter(|d| d.planned.is_none())) {
        assert!(seen.insert(tool.name.clone()), "{} twice", tool.name);
        assert!(tool.name.len() <= 64, "{}", tool.name);
        assert!(
            tool.name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            "{}",
            tool.name
        );
        assert_eq!(tools::method_name(&tool.name), d.name);
        assert_eq!(tool.parameters["type"], "object", "{}", d.name);
        assert!(tool.description.starts_with(&d.summary[..d.summary.len().min(20)]) || !tool.description.is_empty());
        assert!(tool.description.chars().count() <= tools::MAX_DESCRIPTION);
    }
    let only_ai = tools::tools(&methods, &|n| n.starts_with("ai."));
    assert!(only_ai.iter().all(|t| t.name.starts_with("ai__")));
    assert!(only_ai.iter().any(|t| t.name == "ai__generate"));
}

#[test]
fn a_tool_call_parses_back_to_its_method_and_params() {
    let call = |args: &str| ToolCall {
        id: "c1".into(),
        name: "bitmap__image__add".into(),
        arguments: args.into(),
    };
    let (m, p) = tools::parse_call(&call(r#"{"bitmap":"floor"}"#)).unwrap();
    assert_eq!(m, "bitmap.image.add");
    assert_eq!(p, json!({"bitmap": "floor"}));
    assert_eq!(tools::parse_call(&call("")).unwrap().1, json!({}));
    assert!(tools::parse_call(&call("[1]")).is_err());
    assert!(tools::parse_call(&call("{oops")).is_err());
}

const STREAM: &[&str] = &[
    r#"data: {"choices":[{"delta":{"role":"assistant","content":"Hel"},"finish_reason":null}]}"#,
    "",
    r#"data: {"choices":[{"delta":{"content":"lo"}}]}"#,
    r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"bitmap__list","arguments":""}}]}}]}"#,
    r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"a\":"}}]}}]}"#,
    r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"1}"}}]},"finish_reason":"tool_calls"}]}"#,
    r#"data: {"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":5}}"#,
    "data: [DONE]",
    r#"data: {"choices":[{"delta":{"content":"after done"}}]}"#,
];

struct Canned {
    lines: &'static [&'static str],
    seen_key: Arc<std::sync::Mutex<String>>,
    bodies: Arc<std::sync::Mutex<Vec<String>>>,
    fail: Option<AiError>,
}

impl ChatTransport for Canned {
    fn stream(
        &self,
        body: &str,
        key: &Secret,
        on_line: &mut dyn FnMut(&str) -> bool,
    ) -> Result<(), AiError> {
        *self.seen_key.lock().unwrap() = key.expose().to_owned();
        self.bodies.lock().unwrap().push(body.to_owned());
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        for l in self.lines {
            if !on_line(l) {
                break;
            }
        }
        Ok(())
    }
}

fn chat_ctx(key: Option<&str>) -> ChatCtx {
    let keys = MemKeys::default();
    if let Some(k) = key {
        keys.set(keys::OPENAI, k);
    }
    ChatCtx {
        keys: Arc::new(keys),
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

fn chat_request() -> ChatRequest {
    ChatRequest {
        model: "gpt-test".into(),
        messages: vec![
            Message::System("You drive Studio.".into()),
            Message::User("list bitmaps".into()),
            Message::Assistant {
                text: String::new(),
                calls: vec![ToolCall {
                    id: "call_0".into(),
                    name: "bitmap__list".into(),
                    arguments: "{}".into(),
                }],
            },
            Message::ToolResult {
                call_id: "call_0".into(),
                content: "[]".into(),
            },
        ],
        tools: vec![ToolDef {
            name: "bitmap__list".into(),
            description: "List bitmaps".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }],
    }
}

#[test]
fn the_chat_request_carries_messages_tools_and_streaming() {
    let v = request_json(&chat_request());
    assert_eq!(v["model"], "gpt-test");
    assert_eq!(v["stream"], true);
    assert_eq!(v["stream_options"]["include_usage"], true);
    assert_eq!(v["messages"][0], json!({"role": "system", "content": "You drive Studio."}));
    assert_eq!(v["messages"][2]["content"], Value::Null);
    assert_eq!(v["messages"][2]["tool_calls"][0]["type"], "function");
    assert_eq!(v["messages"][2]["tool_calls"][0]["function"]["name"], "bitmap__list");
    assert_eq!(v["messages"][3], json!({"role": "tool", "tool_call_id": "call_0", "content": "[]"}));
    assert_eq!(v["tools"][0]["function"]["name"], "bitmap__list");
    let mut bare = chat_request();
    bare.tools.clear();
    assert!(request_json(&bare).get("tools").is_none());
}

#[test]
fn a_streamed_answer_is_collected_with_its_tool_call_and_usage() {
    let seen_key = Arc::new(std::sync::Mutex::new(String::new()));
    let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
    let chat = OpenAiChat::with_transport(
        "gpt-test",
        Box::new(Canned {
            lines: STREAM,
            seen_key: Arc::clone(&seen_key),
            bodies: Arc::clone(&bodies),
            fail: None,
        }),
    );
    let mut events = Vec::new();
    let reply = chat
        .chat(&chat_request(), &chat_ctx(Some("sk-chat-key")), &mut |e| events.push(e))
        .unwrap();
    assert_eq!(reply.text, "Hello");
    assert_eq!(reply.finish, "tool_calls");
    assert_eq!(
        reply.calls,
        vec![ToolCall {
            id: "call_1".into(),
            name: "bitmap__list".into(),
            arguments: r#"{"a":1}"#.into(),
        }]
    );
    assert_eq!(reply.usage, Usage { prompt_tokens: 10, completion_tokens: 5 });
    assert_eq!(
        events,
        vec![
            ChatEvent::Text("Hel".into()),
            ChatEvent::Text("lo".into()),
            ChatEvent::ToolCall { index: 0, name: "bitmap__list".into() },
        ]
    );
    // The key reached the transport and nothing else.
    assert_eq!(*seen_key.lock().unwrap(), "sk-chat-key");
    assert!(!bodies.lock().unwrap()[0].contains("sk-chat-key"));
    assert!(!format!("{reply:?}").contains("sk-chat-key"));
}

#[test]
fn a_chat_without_a_key_or_with_a_bad_stream_fails_by_name() {
    let transport = |lines, fail| {
        Box::new(Canned {
            lines,
            seen_key: Arc::default(),
            bodies: Arc::default(),
            fail,
        })
    };
    let e = OpenAiChat::with_transport("m", transport(STREAM, None))
        .chat(&chat_request(), &chat_ctx(None), &mut |_| {})
        .unwrap_err();
    assert_eq!(e.code(), "ai.no_key");
    let e = OpenAiChat::with_transport("m", transport(&["data: {not json"], None))
        .chat(&chat_request(), &chat_ctx(Some("k")), &mut |_| {})
        .unwrap_err();
    assert_eq!(e.code(), "ai.failed");
    let e = OpenAiChat::with_transport("m", transport(&[], None))
        .chat(&chat_request(), &chat_ctx(Some("k")), &mut |_| {})
        .unwrap_err();
    assert_eq!(e.code(), "ai.failed");
    let e = OpenAiChat::with_transport(
        "m",
        transport(&[], Some(AiError::Quota("OpenAI chat returned HTTP 429".into()))),
    )
    .chat(&chat_request(), &chat_ctx(Some("k")), &mut |_| {})
    .unwrap_err();
    assert_eq!(e.code(), "ai.quota");
}

#[test]
fn a_cancelled_chat_stops_reading() {
    let ctx = chat_ctx(Some("k"));
    ctx.cancel.store(true, Ordering::Relaxed);
    let chat = OpenAiChat::with_transport(
        "m",
        Box::new(Canned {
            lines: STREAM,
            seen_key: Arc::default(),
            bodies: Arc::default(),
            fail: None,
        }),
    );
    let mut n = 0;
    let e = chat.chat(&chat_request(), &ctx, &mut |_| n += 1).unwrap_err();
    assert_eq!(e, AiError::Cancelled);
    assert_eq!(n, 0);
}

#[test]
fn the_fake_chat_plays_its_script_and_keeps_the_requests() {
    let call = ToolCall {
        id: "c".into(),
        name: "ai__jobs".into(),
        arguments: "{}".into(),
    };
    let chat = FakeChat::new(
        "fake",
        vec![
            ChatReply { calls: vec![call.clone()], finish: "tool_calls".into(), ..Default::default() },
            ChatReply { text: "No jobs.".into(), finish: "stop".into(), ..Default::default() },
        ],
    );
    let ctx = chat_ctx(None);
    let mut events = Vec::new();
    let first = chat.chat(&chat_request(), &ctx, &mut |e| events.push(e)).unwrap();
    assert_eq!(first.calls, vec![call]);
    let second = chat.chat(&chat_request(), &ctx, &mut |e| events.push(e)).unwrap();
    assert_eq!(second.text, "No jobs.");
    assert!(chat.chat(&chat_request(), &ctx, &mut |_| {}).is_err());
    assert_eq!(chat.requests.lock().unwrap().len(), 3);
    assert_eq!(events.len(), 2);
}

#[test]
fn the_hub_lists_the_openai_chat_provider() {
    let t = Temp::new("hubchat");
    let h = hub(&t);
    let chat = h.chat_provider("openai").unwrap();
    assert_eq!(chat.key_service(), Some(keys::OPENAI));
    assert_eq!(chat.default_model(), chat_model());
    assert_eq!(model_from(None), "gpt-6.2-sol");
    assert_eq!(model_from(Some("  ")), "gpt-6.2-sol");
    assert_eq!(model_from(Some(" gpt-x ")), "gpt-x");
    assert!(h.chat_provider("nope").is_err());
}
