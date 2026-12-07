//! `concept.*` and the owner's Key, Pick, Keep, Accept and Settle
//! (docs/apps/studio/concepts.md, "Slices and proof": One painting, Spend,
//! The board) over an invented block-out: a floor plate and a block. The
//! source is always the fake: no test runs Codex. Nothing is written to the
//! package before the owner's Accept; Accept is one undo step of the
//! block-out; the socket can neither choose, accept nor settle money.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::ai::keys::MemKeys;
use crate::app::concepts::{ConceptAction, Outcome};
use crate::app::review::{ReviewAction, State};
use crate::concepts::{self as concepts, FRAMING, LFS_RULE, TOP_FRAMING};
use crate::imagegen::fake::FakeSource;
use crate::imagegen::{GenError, GenRequest};

const MAP: &str = "yard";
const YARD: &str = "map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n  - {id: floor, shape: floor_plate, size: [1000, 1000, 16], at: [-5, -5, -0.16]}\n  - {id: block, shape: block, size: [128, 128, 128], at: [0, 0, 0]}\n";

/// The package's directory and its block-out's.
fn package(t: &Temp) -> (PathBuf, PathBuf) {
    let pkg = t.path("data").join("maps").join(MAP);
    let sources = pkg.join("sources").join(MAP);
    std::fs::create_dir_all(&sources).unwrap();
    // As the block-out writes it, so its undo writes the same bytes.
    let doc = blockout_build::Document::parse(YARD).unwrap();
    std::fs::write(sources.join("blockout.yaml"), doc.to_yaml().unwrap()).unwrap();
    (pkg, sources)
}

/// The app in block-out mode on the yard, concepts on `source` with their
/// cache under `t`.
fn open(t: &Temp, source: FakeSource) -> (App, Api, Arc<std::sync::Mutex<Vec<GenRequest>>>) {
    let mut app = app(t);
    let mut api = Api::new();
    package(t);
    let requests = Arc::clone(&source.requests);
    app.concepts.set_source(Arc::new(source));
    app.concepts.set_root(t.path("concepts"));
    app.ai.set_root(t.path("ai"));
    call(&mut api, &mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": MAP}));
    (app, api, requests)
}

/// A square view of the block's front: the fake's square picture registers.
fn view() -> Value {
    json!({"eye": [0.64, -6.0, 3.0], "look": [0.64, 0.64, 0.64], "width": 64, "height": 64})
}

/// One eye view (`view`), one painting unless `extra` says otherwise.
fn estimate(api: &mut Api, app: &mut App, extra: Value) -> Value {
    let mut p = json!({"map": MAP, "view": view(), "candidates": 1});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    call(api, app, m::CONCEPT_ESTIMATE, p)
}

/// Waits until the set has no cell queued or running.
fn settle(api: &mut Api, app: &mut App, set: &str) -> Value {
    for _ in 0..2000 {
        let r = call(api, app, m::CONCEPT_RESULT, json!({"set": set}));
        if r["state"] != "running" {
            return r;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("set {set} did not settle");
}

fn generate(api: &mut Api, app: &mut App, estimate: &Value, request: &str) -> String {
    let g = call(api, app, m::CONCEPT_GENERATE, json!({"estimate": estimate["estimate"], "request_id": request}));
    g["set"].as_str().unwrap().to_owned()
}

fn sha(path: &Path) -> String {
    concepts::sha256_hex(&std::fs::read(path).unwrap())
}

/// One painting generated, chosen and accepted by the owner: the app, the
/// API, the set and the package's directory.
fn accepted(t: &Temp) -> (App, Api, String, PathBuf) {
    let (mut app, mut api, _) = open(t, FakeSource::new());
    let e = estimate(&mut api, &mut app, json!({"unbriefed": true}));
    let set = generate(&mut api, &mut app, &e, "r1");
    settle(&mut api, &mut app, &set);
    app.dispatch(Action::Concept(ConceptAction::Key { set: set.clone(), cell: Some("eye/s1".into()) }));
    let r = app.concept_accept(&set).expect("the owner's Accept");
    assert_eq!(r["key"], json!("eye/s1"));
    (app, api, set, t.path("data").join("maps").join(MAP))
}

#[test]
fn the_clay_pass_is_the_only_image_sent_and_nothing_is_written_before_accept() {
    let t = Temp::new("concept-clay");
    let (mut app, mut api, requests) = open(&t, FakeSource::new());
    let e = estimate(&mut api, &mut app, json!({"unbriefed": true, "steering": {"mood": "overcast dusk"}}));
    assert_eq!(e["source"], json!("codex"));
    assert_eq!(e["accounting"], json!("chatgpt_allowance"));
    assert_eq!(e["usd"], Value::Null);
    assert_eq!((e["images"].clone(), e["hits"].clone(), e["calls"].clone()), (json!(1), json!(0), json!(1)));
    assert_eq!(e["unbriefed"], json!(true));
    let v = &e["views"][0];
    assert_eq!(v["name"], json!("eye"));
    assert_eq!(v["renderer"], json!(crate::concepts::passes::RECIPE));
    let clay = PathBuf::from(v["passes"]["clay"]["path"].as_str().unwrap());
    let mask = PathBuf::from(v["passes"]["mask"]["path"].as_str().unwrap());
    assert_eq!(sha(&clay), v["passes"]["clay"]["sha256"].as_str().unwrap());
    let legend: Value = serde_json::from_str(&std::fs::read_to_string(v["passes"]["legend"]["path"].as_str().unwrap()).unwrap()).unwrap();
    let brushes: Vec<&str> = legend["ids"].as_array().unwrap().iter().map(|l| l["brush"].as_str().unwrap()).collect();
    assert!(brushes.contains(&"block") && brushes.contains(&"floor"), "{legend}");

    let set = generate(&mut api, &mut app, &e, "r1");
    let r = settle(&mut api, &mut app, &set);
    assert_eq!(r["state"], json!("ready"), "{r}");
    let cell = &r["cells"][0];
    assert_eq!((cell["state"].clone(), cell["sent"].clone(), cell["hit"].clone()), (json!("ready"), json!(true), json!(false)));
    assert_eq!(cell["adherence"]["registered"], json!(true), "{cell}");

    // Exactly one request: the staged clay as the edit input with its open
    // mask, no reference picture, the framing in the prompt.
    let sent = requests.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    let req = &sent[0];
    let edit = req.edit.as_ref().expect("the clay is the edit input");
    assert_eq!(edit.image, clay);
    assert_eq!(edit.mask, mask);
    assert_eq!(sha(&edit.image), v["passes"]["clay"]["sha256"].as_str().unwrap());
    assert!(req.references.is_empty(), "no other picture is sent");
    assert_eq!(req.size, Some((1024, 1024)));
    assert!(req.prompt.starts_with("Unbriefed"), "{}", req.prompt);
    assert!(req.prompt.contains(FRAMING) && req.prompt.contains("Mood: overcast dusk."), "{}", req.prompt);
    assert!(!req.prompt.contains("style reference"));

    // The painting is in the cache; the package holds nothing new.
    assert!(!t.path("data").join("maps").join(MAP).join("sources").join(MAP).join("concepts").exists());
    assert!(!t.path("data").join("maps").join(MAP).join(".gitattributes").exists());

    // The same request ID resumes its set; another reuses the painting.
    let again = call(&mut api, &mut app, m::CONCEPT_GENERATE, json!({"estimate": e["estimate"], "request_id": "r1"}));
    assert_eq!((again["set"].clone(), again["resumed"].clone()), (json!(set), json!(true)));
    let twin = estimate(&mut api, &mut app, json!({"unbriefed": true, "steering": {"mood": "overcast dusk"}}));
    assert_eq!(twin["estimate"], e["estimate"], "the same request freezes to the same digest");
    assert_eq!((twin["hits"].clone(), twin["calls"].clone()), (json!(1), json!(0)));
    let other = generate(&mut api, &mut app, &twin, "r2");
    let r2 = settle(&mut api, &mut app, &other);
    assert_eq!(r2["cells"][0]["hit"], json!(true));
    assert_eq!(requests.lock().unwrap().len(), 1, "a cache hit makes no call");
    // A changed block-out refuses a late generate.
    call(&mut api, &mut app, m::BLOCKOUT_SET, json!({"id": "block", "at": [1.0, 0.0, 0.0]}));
    let late = api.call(&mut app, m::CONCEPT_GENERATE, json!({"estimate": e["estimate"], "request_id": "r3"})).unwrap_err();
    assert_eq!(late.code, code::REFUSED);
    assert!(late.message.contains("changed after the estimate"), "{}", late.message);
}

#[test]
fn only_the_owner_accepts_and_accept_is_one_undo_step_with_the_lfs_rule() {
    let t = Temp::new("concept-accept");
    let (mut app, mut api, _) = open(&t, FakeSource::new());
    let (pkg, sources) = (t.path("data").join("maps").join(MAP), t.path("data").join("maps").join(MAP).join("sources").join(MAP));
    let blockout = std::fs::read(sources.join("blockout.yaml")).unwrap();
    let e = estimate(&mut api, &mut app, json!({"unbriefed": true}));
    let set = generate(&mut api, &mut app, &e, "r1");
    settle(&mut api, &mut app, &set);

    // The agent leaves the set for review; its verdict cannot accept it.
    let item = call(&mut api, &mut app, m::REVIEW_ADD, json!({
        "kind": "concept_set", "title": "Yard concepts", "note": "s1 keeps the block's outline",
        "target": {"concept_set": set},
    }))["id"].as_u64().unwrap();
    let e2 = api.call(&mut app, m::REVIEW_RESOLVE, json!({"id": item, "verdict": "accepted"})).unwrap_err();
    assert_eq!(e2.code, code::REFUSED, "{}", e2.message);
    assert!(e2.message.contains("only the owner"), "{}", e2.message);
    let unknown = api.call(&mut app, m::REVIEW_ADD, json!({
        "kind": "concept_set", "title": "x", "note": "y", "target": {"concept_set": "nope"},
    }));
    assert!(unknown.is_err());
    assert!(!sources.join("concepts").exists());

    // The owner keeps s1 as the key and accepts in the Review panel.
    app.dispatch(Action::Concept(ConceptAction::Key { set: set.clone(), cell: Some("eye/s1".into()) }));
    app.dispatch(Action::Review(ReviewAction::Resolve { id: item, verdict: State::Accepted, comment: None }));
    let r = call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set}));
    assert_eq!(r["state"], json!("accepted"), "{r}");
    assert_eq!(r["key"], json!("eye/s1"));
    let got = call(&mut api, &mut app, m::REVIEW_GET, json!({"id": item}));
    assert_eq!(got["state"], json!("accepted"));

    let dir = sources.join("concepts").join(&set);
    for f in ["set.yaml", "eye/clay.png", "eye/id.png", "eye/legend.json", "eye/s1.png", "eye/s1.prov.json"] {
        assert!(dir.join(f).is_file(), "{f}");
    }
    assert_eq!(sha(&dir.join("eye/clay.png")), e["views"][0]["passes"]["clay"]["sha256"].as_str().unwrap());
    let chosen: Value = serde_json::from_str(&std::fs::read_to_string(sources.join("concepts").join("chosen.yaml")).unwrap()).unwrap();
    assert_eq!(chosen, json!({"set": set, "key": "eye/s1", "overrides": []}));
    let prov: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("eye/s1.prov.json")).unwrap()).unwrap();
    assert_eq!(prov["source"], json!("codex"));
    assert_eq!(prov["accounting"], json!({"basis": "chatgpt_allowance", "usd": null}));
    assert_eq!(prov["inputs"]["clay"], e["views"][0]["passes"]["clay"]["sha256"]);
    assert_eq!(prov["unbriefed"], json!(true));
    assert_eq!(prov["output"]["sha256"], json!(sha(&dir.join("eye/s1.png"))));
    let record: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("set.yaml")).unwrap()).unwrap();
    assert_eq!(record["views"][0]["passes"]["id"]["path"], json!("eye/id.png"));
    assert_eq!(record["choice"], json!({"key": "eye/s1", "overrides": []}));
    assert_eq!(record["adherence_version"], json!(crate::concepts::adherence::VERSION));
    // Kept PNGs go through Git LFS: the package's attributes say so.
    let attributes = std::fs::read_to_string(pkg.join(".gitattributes")).unwrap();
    assert!(attributes.lines().any(|l| l == LFS_RULE), "{attributes}");

    // A repeated Accept answers the same receipt and writes nothing more.
    let receipt = r["receipt"].clone();
    assert_eq!(app.concept_accept(&set).unwrap(), receipt);

    // One undo step takes every file back out, the attributes included;
    // redo puts them back. The block-out document is untouched throughout.
    app.dispatch(Action::Undo);
    assert!(!dir.exists(), "undo removes the set");
    assert!(!sources.join("concepts").exists());
    assert!(!pkg.join(".gitattributes").exists(), "the attributes file was not there before");
    assert_eq!(std::fs::read(sources.join("blockout.yaml")).unwrap(), blockout);
    let r = call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set}));
    assert_eq!(r["state"], json!("ready"), "undone, the set is no longer in the package");
    app.dispatch(Action::Redo);
    assert!(dir.join("eye/s1.png").is_file());
    assert_eq!(std::fs::read_to_string(pkg.join(".gitattributes")).unwrap(), attributes);
    assert_eq!(std::fs::read(sources.join("blockout.yaml")).unwrap(), blockout);
}

#[test]
fn an_accepted_set_reads_back_from_its_package_files_in_a_new_session() {
    let t = Temp::new("concept-reopen");
    let (mut app, mut api, set, pkg) = accepted(&t);
    // A new session: nothing of the set in memory.
    app.concepts = Default::default();
    let r = call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set, "map": MAP}));
    assert_eq!((r["state"].clone(), r["from"].clone()), (json!("accepted"), json!("package")));
    assert_eq!(r["key"], json!("eye/s1"));
    assert_eq!(r["chosen"], json!(true));
    assert_eq!(r["unbriefed"], json!(true));
    assert_eq!(r["cells"][0]["verified"], json!(true), "{r}");
    assert_eq!(r["views"][0]["passes"]["clay"]["verified"], json!(true), "{r}");
    assert_eq!(r["views"][0]["passes"]["id"]["verified"], json!(true), "{r}");
    // A changed file is named as not what was accepted.
    let s1 = pkg.join("sources").join(MAP).join("concepts").join(&set).join("eye").join("s1.png");
    std::fs::write(&s1, b"not the painting").unwrap();
    let r = call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set, "map": MAP}));
    assert_eq!(r["cells"][0]["verified"], json!(false));
    // A set neither here nor accepted is unknown.
    let e = api.call(&mut app, m::CONCEPT_RESULT, json!({"set": "nope", "map": MAP})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

/// A brief file in the data root's briefs, as reference.brief keeps one.
fn brief(t: &Temp, proposed: &[&str], index: &str) -> String {
    let mut b = reference_kit::brief::Brief {
        for_: reference_kit::brief::For::Image,
        index_revision: index.into(),
        allow_proposed: !proposed.is_empty(),
        budget: 1600,
        cards: vec!["forerunner-wall".into()],
        proposed: proposed.iter().map(|s| s.to_string()).collect(),
        text: "Forerunner walls: tall, grey, banded.".into(),
        bindings: Default::default(),
        params: Default::default(),
        dropped: Vec::new(),
        articles: Vec::new(),
        sha256: String::new(),
    };
    b.sha256 = b.digest();
    let dir = t.path("data").join("reference").join("briefs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{}.brief.json", b.sha256)), b.to_json()).unwrap();
    b.sha256
}

#[test]
fn a_set_needs_an_approved_current_brief_or_an_explicit_unbriefed() {
    let t = Temp::new("concept-brief");
    let (mut app, mut api, requests) = open(&t, FakeSource::new());
    let p = |extra: Value| {
        let mut p = json!({"map": MAP, "view": view(), "candidates": 1});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    };
    // Neither: refused, naming the opt-in.
    let e = api.call(&mut app, m::CONCEPT_ESTIMATE, p(json!({}))).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(e.data.unwrap()["error"], json!("concept.unbriefed"));
    let e = api.call(&mut app, m::CONCEPT_ESTIMATE, p(json!({"unbriefed": false}))).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "false is not the opt-in");

    let current = crate::api::reference::index_revision().expect("the checkout's cards read");
    let good = brief(&t, &[], &current);
    let stale = brief(&t, &[], &"0".repeat(64));
    let proposed = brief(&t, &["forerunner-wall"], &current);
    let e = api.call(&mut app, m::CONCEPT_ESTIMATE, p(json!({"brief": stale}))).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("cut it again"), "{}", e.message);
    let e = api.call(&mut app, m::CONCEPT_ESTIMATE, p(json!({"brief": proposed}))).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("approved cards only"), "{}", e.message);
    let e = api.call(&mut app, m::CONCEPT_ESTIMATE, p(json!({"brief": good, "unbriefed": true}))).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);

    let est = call(&mut api, &mut app, m::CONCEPT_ESTIMATE, p(json!({"brief": good})));
    assert_eq!(est["brief"]["sha256"], json!(good));
    assert_eq!(est["unbriefed"], json!(false));
    let set = generate(&mut api, &mut app, &est, "briefed");
    settle(&mut api, &mut app, &set);
    let sent = requests.lock().unwrap().clone();
    assert!(sent[0].prompt.starts_with("Forerunner walls: tall, grey, banded.\n\n"), "{}", sent[0].prompt);
    assert!(sent[0].prompt.contains(FRAMING));
}

#[test]
fn codex_runs_with_an_openai_key_present_and_records_no_spend() {
    let t = Temp::new("concept-codex");
    let (mut app, mut api, requests) = open(&t, FakeSource::new());
    app.ai.set_keys(Arc::new(MemKeys::with("openai", "sk-test")));
    assert!(app.ai.keys().present("openai"));
    let e = estimate(&mut api, &mut app, json!({"unbriefed": true}));
    assert_eq!(e["source"], json!("codex"), "the Keychain key does not pick OpenAI");
    assert_eq!(e["usd"], Value::Null);
    let set = generate(&mut api, &mut app, &e, "codex");
    let r = settle(&mut api, &mut app, &set);
    assert_eq!(r["source"], json!("codex"));
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert!(!t.path("ai").join("ledger.jsonl").exists(), "no ledger entry for a Codex run");
    // An explicit OpenAI run needs its quality, and an estimate sends and
    // charges nothing.
    let e = api.call(&mut app, m::CONCEPT_ESTIMATE, json!({"map": MAP, "view": view(), "unbriefed": true, "source": "openai"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let quoted = estimate(&mut api, &mut app, json!({"unbriefed": true, "source": "openai", "quality": "low"}));
    assert_eq!(quoted["source"], json!("openai"));
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert!(!t.path("ai").join("ledger.jsonl").exists());
}

#[test]
fn a_quota_part_way_keeps_the_paintings_made_and_sends_no_more() {
    let t = Temp::new("concept-quota");
    let (mut app, mut api, requests) = open(&t, FakeSource::failing_after(1, GenError::Quota("usage limit reached".into())));
    let e = estimate(&mut api, &mut app, json!({"unbriefed": true, "candidates": 3}));
    assert_eq!(e["samples"], json!(["s1", "s2", "s3"]));
    let set = generate(&mut api, &mut app, &e, "quota");
    let r = settle(&mut api, &mut app, &set);
    assert_eq!(r["state"], json!("partial"), "{r}");
    let cells = r["cells"].as_array().unwrap();
    assert_eq!(cells[0]["state"], json!("ready"));
    assert_eq!((cells[1]["state"].clone(), cells[1]["error"].clone()), (json!("failed"), json!("quota")));
    assert_eq!((cells[2]["state"].clone(), cells[2]["error"].clone(), cells[2]["sent"].clone()), (json!("failed"), json!("quota"), json!(false)));
    assert!(cells[2]["reason"].as_str().unwrap().contains("not sent"));
    assert_eq!(requests.lock().unwrap().len(), 2, "the third is not sent after the quota");
    // The painting made is kept and accepted.
    app.dispatch(Action::Concept(ConceptAction::Keep { set: set.clone(), cell: "eye/s1".into(), keep: true }));
    let receipt = app.concept_accept(&set).expect("a partial set accepts its kept painting");
    assert_eq!(receipt["kept"], json!(["eye/s1"]));
    assert_eq!(receipt["key"], Value::Null, "no key: the set is saved alone");
    assert!(!t.path("data").join("maps").join(MAP).join("sources").join(MAP).join("concepts").join("chosen.yaml").exists());
    // A failed painting cannot be kept.
    assert!(app.concept_keep(&set, "eye/s2", true).is_err());
}

#[test]
fn more_than_nine_images_need_confirm_and_twenty_four_is_the_most() {
    let t = Temp::new("concept-count");
    let (mut app, mut api, _) = open(&t, FakeSource::new());
    let ask = |n: usize, confirm: bool| json!({"map": MAP, "view": view(), "unbriefed": true, "candidates": n, "confirm": confirm});
    call(&mut api, &mut app, m::CONCEPT_ESTIMATE, ask(9, false));
    let e = api.call(&mut app, m::CONCEPT_ESTIMATE, ask(10, false)).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(e.data.unwrap()["error"], json!("concept.confirm"));
    assert_eq!(call(&mut api, &mut app, m::CONCEPT_ESTIMATE, ask(10, true))["images"], json!(10));
    assert_eq!(code_of(api.call(&mut app, m::CONCEPT_ESTIMATE, ask(25, true))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::CONCEPT_ESTIMATE, ask(0, true))), code::INVALID_PARAMS);
}

#[test]
fn a_missing_cache_refuses_generate_and_accept_and_leaves_the_package_alone() {
    let t = Temp::new("concept-cache");
    let (mut app, mut api, requests) = open(&t, FakeSource::new());
    let sources = t.path("data").join("maps").join(MAP).join("sources").join(MAP);
    let e = estimate(&mut api, &mut app, json!({"unbriefed": true}));
    std::fs::remove_file(e["views"][0]["passes"]["clay"]["path"].as_str().unwrap()).unwrap();
    let late = api.call(&mut app, m::CONCEPT_GENERATE, json!({"estimate": e["estimate"], "request_id": "gone"})).unwrap_err();
    assert_eq!(late.code, code::REFUSED);
    assert!(late.message.contains("missing cache"), "{}", late.message);
    assert!(requests.lock().unwrap().is_empty());

    // Estimating again recaptures the clay; then the painting goes missing.
    let e = estimate(&mut api, &mut app, json!({"unbriefed": true}));
    let set = generate(&mut api, &mut app, &e, "cache");
    let r = settle(&mut api, &mut app, &set);
    app.dispatch(Action::Concept(ConceptAction::Key { set: set.clone(), cell: Some("eye/s1".into()) }));
    std::fs::remove_file(r["cells"][0]["painting"].as_str().unwrap()).unwrap();
    let why = app.concept_accept(&set).unwrap_err();
    assert!(why.contains("missing cache"), "{why}");
    assert!(!sources.join("concepts").exists(), "nothing is written");
    assert!(!t.path("data").join("maps").join(MAP).join(".gitattributes").exists());
}

#[test]
fn cancel_stops_the_cells_not_sent_and_keeps_the_one_running() {
    let t = Temp::new("concept-cancel");
    let (source, go) = FakeSource::gated();
    let (mut app, mut api, requests) = open(&t, source);
    let e = estimate(&mut api, &mut app, json!({"unbriefed": true, "candidates": 3}));
    let set = generate(&mut api, &mut app, &e, "cancel");
    for _ in 0..2000 {
        if !requests.lock().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let c = call(&mut api, &mut app, m::CONCEPT_CANCEL, json!({"set": set}));
    assert_eq!(c["cancelled"], json!(["eye/s2", "eye/s3"]), "{c}");
    assert_eq!(c["sent"], json!(["eye/s1"]), "{c}");
    drop(go);
    let r = settle(&mut api, &mut app, &set);
    let states: Vec<&str> = r["cells"].as_array().unwrap().iter().map(|c| c["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["ready", "cancelled", "cancelled"], "{r}");
    assert_eq!(r["state"], json!("partial"));
    assert_eq!(requests.lock().unwrap().len(), 1);
}

// ---- Spend: the paid `openai` source (docs/apps/studio/concepts.md, "Spend") ----
//
// The paid source is a FakeSource set as the OpenAI slot, priced as
// gpt-image-1: a call at `medium` quotes 0.04 + 0.011 for the clay input.

use crate::ai::budget;

/// USD one `medium` call is quoted at.
const MEDIUM: f64 = 0.051;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The app with a Codex fake and a separate paid fake priced as `model`:
/// the paid source's requests.
fn open_paid(t: &Temp, paid: FakeSource, model: &str) -> (App, Api, Arc<std::sync::Mutex<Vec<GenRequest>>>) {
    let (mut app, api, _) = open(t, FakeSource::new());
    let requests = Arc::clone(&paid.requests);
    app.concepts.set_paid_source(Arc::new(paid), model);
    (app, api, requests)
}

fn paid_estimate(api: &mut Api, app: &mut App, extra: Value) -> Value {
    let mut p = json!({"unbriefed": true, "source": "openai", "quality": "medium"});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    estimate(api, app, p)
}

fn ledger(t: &Temp) -> Vec<Value> {
    std::fs::read_to_string(t.path("ai").join("ledger.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn held(t: &Temp) -> f64 {
    budget::held(&t.path("ai"), "openai", &budget::today()[..7])
}

fn refusal(api: &mut Api, app: &mut App, method: &str, params: Value) -> (String, Value) {
    let e = api.call(app, method, params).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{}", e.message);
    (e.message.clone(), e.data.unwrap_or(Value::Null))
}

#[test]
fn spend_openai_quotes_nine_ten_twenty_four_and_refuses_twenty_five_cells() {
    let t = Temp::new("spend-cells");
    let (mut app, mut api, requests) = open_paid(&t, FakeSource::new(), "gpt-image-1");
    let nine = paid_estimate(&mut api, &mut app, json!({"candidates": 9}));
    assert_eq!((nine["source"].clone(), nine["accounting"].clone()), (json!("openai"), json!("openai_api")));
    assert_eq!(nine["images"], json!(9));
    assert!(close(nine["usd"].as_f64().unwrap(), 9.0 * MEDIUM), "{nine}");
    assert_eq!(nine["spend"]["estimate"], json!(true));
    assert_eq!(nine["spend"]["model"], json!("gpt-image-1"));
    assert!(close(nine["spend"]["quote_usd"].as_f64().unwrap(), 9.0 * MEDIUM));
    // More than nine needs confirm, with or without money.
    let ask = |n: usize, quality: &str, confirm: bool| json!({"map": MAP, "view": view(), "unbriefed": true, "source": "openai", "quality": quality, "candidates": n, "confirm": confirm});
    let e = api.call(&mut app, m::CONCEPT_ESTIMATE, ask(10, "medium", false)).unwrap_err();
    assert_eq!((e.code, e.data.unwrap()["error"].clone()), (code::REFUSED, json!("concept.confirm")));
    let ten = call(&mut api, &mut app, m::CONCEPT_ESTIMATE, ask(10, "medium", true));
    assert_eq!(ten["images"], json!(10));
    assert!(close(ten["usd"].as_f64().unwrap(), 10.0 * MEDIUM));
    // 24 at high is over the 2 USD set threshold: confirmed, it says so.
    let most = call(&mut api, &mut app, m::CONCEPT_ESTIMATE, ask(24, "high", true));
    assert!(close(most["usd"].as_f64().unwrap(), 24.0 * 0.181), "{most}");
    assert_eq!(most["spend"]["confirmed"], json!(true));
    assert!(most["spend"]["exceeded"][0].as_str().unwrap().contains("set threshold"), "{most}");
    assert_eq!(code_of(api.call(&mut app, m::CONCEPT_ESTIMATE, ask(25, "medium", true))), code::INVALID_PARAMS);
    // Nothing was sent, held or charged by any estimate.
    assert!(requests.lock().unwrap().is_empty());
    assert!(ledger(&t).is_empty() && held(&t) == 0.0);
}

#[test]
fn spend_a_quote_over_the_cap_needs_confirm_and_the_set_is_charged_per_image() {
    let t = Temp::new("spend-charge");
    let (mut app, mut api, requests) = open_paid(&t, FakeSource::new(), "gpt-image-1");
    budget::set_cap(&t.path("ai"), "openai", 0.10).unwrap();
    // Three calls are 0.153 against a 0.10 cap.
    let (why, data) = refusal(&mut api, &mut app, m::CONCEPT_ESTIMATE, json!({"map": MAP, "view": view(), "unbriefed": true, "source": "openai", "quality": "medium", "candidates": 3}));
    assert_eq!(data["error"], json!("concept.spend_confirm"), "{why}");
    assert!(data["exceeded"][0].as_str().unwrap().contains("cap"), "{data}");
    let e = paid_estimate(&mut api, &mut app, json!({"candidates": 3, "confirm": true}));
    let set = generate(&mut api, &mut app, &e, "paid");
    let r = settle(&mut api, &mut app, &set);
    assert_eq!(r["state"], json!("ready"), "{r}");
    assert_eq!(r["source"], json!("openai"));
    assert_eq!(requests.lock().unwrap().len(), 3);
    // One ledger line per finished image, none held after.
    let lines = ledger(&t);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines.iter().all(|l| l["provider"] == "openai" && close(l["usd"].as_f64().unwrap(), MEDIUM)));
    assert!(close(budget::spent(&t.path("ai"), Some("openai"), &budget::today()[..7]), 3.0 * MEDIUM));
    assert_eq!(held(&t), 0.0);
    for cell in r["cells"].as_array().unwrap() {
        assert_eq!(cell["billing"], json!("charged"), "{cell}");
    }
    assert!(close(r["usd_charged"].as_f64().unwrap(), 3.0 * MEDIUM));
}

#[test]
fn spend_a_changed_quote_refuses_the_stale_estimate() {
    let t = Temp::new("spend-stale");
    let (mut app, mut api, requests) = open_paid(&t, FakeSource::new(), "gpt-image-1");
    let e = paid_estimate(&mut api, &mut app, json!({"candidates": 2}));
    assert!(close(e["usd"].as_f64().unwrap(), 2.0 * MEDIUM));
    let set = generate(&mut api, &mut app, &e, "first");
    settle(&mut api, &mut app, &set);
    assert_eq!(requests.lock().unwrap().len(), 2);
    // The paintings are cached now: the same estimate would quote 0, not
    // what it was asked under.
    let (why, data) = refusal(&mut api, &mut app, m::CONCEPT_GENERATE, json!({"estimate": e["estimate"], "request_id": "second"}));
    assert_eq!(data["error"], json!("concept.quote_changed"), "{why}");
    assert!(close(data["was"].as_f64().unwrap(), 2.0 * MEDIUM) && data["now"] == json!(0.0), "{data}");
    assert_eq!(requests.lock().unwrap().len(), 2);
    assert_eq!(ledger(&t).len(), 2);
}

#[test]
fn spend_an_unpriced_model_or_quality_is_refused() {
    let t = Temp::new("spend-unpriced");
    let (mut app, mut api, requests) = open_paid(&t, FakeSource::new(), "gpt-image-9");
    let (why, data) = refusal(&mut api, &mut app, m::CONCEPT_ESTIMATE, json!({"map": MAP, "view": view(), "unbriefed": true, "source": "openai", "quality": "medium"}));
    assert_eq!(data["error"], json!("concept.unpriced"), "{why}");
    assert_eq!(data["model"], json!("gpt-image-9"));
    // A quality outside the table is a bad parameter, not a guess.
    let bad = json!({"map": MAP, "view": view(), "unbriefed": true, "source": "openai", "quality": "auto"});
    assert_eq!(code_of(api.call(&mut app, m::CONCEPT_ESTIMATE, bad)), code::INVALID_PARAMS);
    let none = json!({"map": MAP, "view": view(), "unbriefed": true, "source": "openai"});
    assert_eq!(code_of(api.call(&mut app, m::CONCEPT_ESTIMATE, none)), code::INVALID_PARAMS);
    // Codex has no quality.
    let codex = json!({"map": MAP, "view": view(), "unbriefed": true, "quality": "low"});
    assert_eq!(code_of(api.call(&mut app, m::CONCEPT_ESTIMATE, codex)), code::INVALID_PARAMS);
    assert!(requests.lock().unwrap().is_empty() && ledger(&t).is_empty());
}

#[test]
fn spend_cache_hits_cost_nothing() {
    let t = Temp::new("spend-hits");
    let (mut app, mut api, requests) = open_paid(&t, FakeSource::new(), "gpt-image-1");
    let e = paid_estimate(&mut api, &mut app, json!({"candidates": 2}));
    let set = generate(&mut api, &mut app, &e, "one");
    settle(&mut api, &mut app, &set);
    assert_eq!((requests.lock().unwrap().len(), ledger(&t).len()), (2, 2));
    // The same request again, estimated now: both are hits, quote zero.
    let again = paid_estimate(&mut api, &mut app, json!({"candidates": 2}));
    assert_eq!((again["hits"].clone(), again["calls"].clone()), (json!(2), json!(0)));
    assert_eq!(again["usd"], json!(0.0));
    let set2 = generate(&mut api, &mut app, &again, "two");
    let r = settle(&mut api, &mut app, &set2);
    assert_eq!(r["state"], json!("ready"), "{r}");
    for cell in r["cells"].as_array().unwrap() {
        assert_eq!((cell["hit"].clone(), cell["billing"].clone()), (json!(true), Value::Null), "{cell}");
    }
    assert_eq!((requests.lock().unwrap().len(), ledger(&t).len()), (2, 2), "a hit makes no call and no charge");
    assert_eq!(held(&t), 0.0);
    // Another quality is another painting: not a hit.
    let high = paid_estimate(&mut api, &mut app, json!({"candidates": 2, "quality": "high"}));
    assert_eq!(high["hits"], json!(0));
}

#[test]
fn spend_the_same_request_id_charges_once() {
    let t = Temp::new("spend-dup");
    let (source, go) = FakeSource::gated();
    let (mut app, mut api, requests) = open_paid(&t, source, "gpt-image-1");
    let e = paid_estimate(&mut api, &mut app, json!({}));
    let set = generate(&mut api, &mut app, &e, "dup");
    // While the call is out, the same request ID answers the same set and
    // holds nothing more.
    let again = call(&mut api, &mut app, m::CONCEPT_GENERATE, json!({"estimate": e["estimate"], "request_id": "dup"}));
    assert_eq!((again["set"].clone(), again["resumed"].clone()), (json!(set), json!(true)));
    assert!(close(held(&t), MEDIUM), "{}", held(&t));
    drop(go);
    settle(&mut api, &mut app, &set);
    let again = call(&mut api, &mut app, m::CONCEPT_GENERATE, json!({"estimate": e["estimate"], "request_id": "dup"}));
    assert_eq!(again["resumed"], json!(true));
    assert_eq!((requests.lock().unwrap().len(), ledger(&t).len()), (1, 1));
    // A charge for the same dispatch ID is not written twice.
    let id = format!("{set}/eye/s1");
    assert!(!budget::charge(&t.path("ai"), &id, "openai", MEDIUM, &budget::today()).unwrap());
    assert_eq!(ledger(&t).len(), 1);
    assert_eq!(held(&t), 0.0);
}

#[test]
fn spend_two_sets_near_the_monthly_cap_cannot_both_hold_it() {
    let t = Temp::new("spend-cap");
    let (source, go) = FakeSource::gated();
    let (mut app, mut api, requests) = open_paid(&t, source, "gpt-image-1");
    budget::set_cap(&t.path("ai"), "openai", 0.10).unwrap();
    // Each alone fits (0.051 of 0.10); both estimated before either holds.
    let a = paid_estimate(&mut api, &mut app, json!({"steering": {"mood": "set a"}}));
    let b = paid_estimate(&mut api, &mut app, json!({"steering": {"mood": "set b"}}));
    assert_ne!(a["estimate"], b["estimate"]);
    let set_a = generate(&mut api, &mut app, &a, "a");
    assert!(close(held(&t), MEDIUM));
    let (why, data) = refusal(&mut api, &mut app, m::CONCEPT_GENERATE, json!({"estimate": b["estimate"], "request_id": "b"}));
    assert_eq!(data["error"], json!("concept.over_budget"), "{why}");
    assert!(why.contains("held"), "{why}");
    assert!(close(held(&t), MEDIUM), "the refused set holds nothing");
    drop(go);
    settle(&mut api, &mut app, &set_a);
    assert_eq!(ledger(&t).len(), 1);
    // After A's charge, B still does not fit: 0.051 spent + 0.051.
    let (_, data) = refusal(&mut api, &mut app, m::CONCEPT_GENERATE, json!({"estimate": b["estimate"], "request_id": "b2"}));
    assert_eq!(data["error"], json!("concept.over_budget"));
    assert_eq!(requests.lock().unwrap().len(), 1);
    // A confirmed estimate goes on past the cap.
    let b = paid_estimate(&mut api, &mut app, json!({"steering": {"mood": "set b"}, "confirm": true}));
    let set_b = generate(&mut api, &mut app, &b, "b3");
    assert_eq!(settle(&mut api, &mut app, &set_b)["state"], json!("ready"));
    assert_eq!(ledger(&t).len(), 2);
}

#[test]
fn spend_cancel_during_a_paid_call_charges_the_sent_cell_and_releases_the_rest() {
    let t = Temp::new("spend-cancel");
    let (source, go) = FakeSource::gated();
    let (mut app, mut api, requests) = open_paid(&t, source, "gpt-image-1");
    let e = paid_estimate(&mut api, &mut app, json!({"candidates": 3}));
    let set = generate(&mut api, &mut app, &e, "cancel");
    assert!(close(held(&t), 3.0 * MEDIUM), "all three calls are held before any is sent");
    for _ in 0..2000 {
        if !requests.lock().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let c = call(&mut api, &mut app, m::CONCEPT_CANCEL, json!({"set": set}));
    assert_eq!((c["cancelled"].clone(), c["sent"].clone()), (json!(["eye/s2", "eye/s3"]), json!(["eye/s1"])), "{c}");
    assert!(close(held(&t), MEDIUM), "only the call in flight stays held: {}", held(&t));
    drop(go);
    let r = settle(&mut api, &mut app, &set);
    let billing: Vec<Value> = r["cells"].as_array().unwrap().iter().map(|c| c["billing"].clone()).collect();
    assert_eq!(billing, [json!("charged"), json!("released"), json!("released")], "{r}");
    assert_eq!((requests.lock().unwrap().len(), ledger(&t).len()), (1, 1));
    assert!(close(budget::spent(&t.path("ai"), Some("openai"), &budget::today()[..7]), MEDIUM));
    assert_eq!(held(&t), 0.0);
}

#[test]
fn spend_unknown_billing_keeps_its_hold_and_survives_a_restart() {
    let t = Temp::new("spend-unknown");
    let source = FakeSource::failing(GenError::Failed("OpenAI Images connection failed".into()));
    let (mut app, mut api, requests) = open_paid(&t, source, "gpt-image-1");
    let e = paid_estimate(&mut api, &mut app, json!({"candidates": 2}));
    let set = generate(&mut api, &mut app, &e, "lost");
    let r = settle(&mut api, &mut app, &set);
    let cells = r["cells"].as_array().unwrap();
    assert_eq!((cells[0]["state"].clone(), cells[0]["billing"].clone()), (json!("failed"), json!("unknown")), "{r}");
    // The cell after it is not sent and its hold ends.
    assert_eq!((cells[1]["sent"].clone(), cells[1]["error"].clone(), cells[1]["billing"].clone()), (json!(false), json!("billing_unknown"), Value::Null), "{r}");
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert!(ledger(&t).is_empty(), "nothing is charged without a picture");
    assert!(close(held(&t), MEDIUM), "the unknown call keeps its hold: {}", held(&t));
    assert_eq!(budget::pending(&t.path("ai")).len(), 1);

    // A new session over the same ledger: the same request ID is an
    // ambiguous submission, not a retry.
    let (mut app2, mut api2, requests2) = open_paid(&t, FakeSource::new(), "gpt-image-1");
    let e2 = paid_estimate(&mut api2, &mut app2, json!({"candidates": 2}));
    assert_eq!(e2["estimate"], e["estimate"]);
    assert_eq!(e2["spend"]["pending_reconciliation"], json!(1));
    assert!(close(e2["spend"]["month"]["held_usd"].as_f64().unwrap(), MEDIUM));
    let (why, _) = refusal(&mut api2, &mut app2, m::CONCEPT_GENERATE, json!({"estimate": e2["estimate"], "request_id": "lost"}));
    assert!(why.contains("may already have been billed"), "{why}");
    assert!(requests2.lock().unwrap().is_empty());
    // A reservation another run left in flight is just as ambiguous.
    let id = format!("{}-orphan/eye/s1", &e2["estimate"].as_str().unwrap()[..8]);
    budget::reserve_many_as(&t.path("ai"), "openai", &[(id, MEDIUM)], false, &budget::today(), "another-run").unwrap();
    let (why, _) = refusal(&mut api2, &mut app2, m::CONCEPT_GENERATE, json!({"estimate": e2["estimate"], "request_id": "orphan"}));
    assert!(why.contains("may already have been billed"), "{why}");
    assert!(requests2.lock().unwrap().is_empty());
    // The owner reconciles: the first call was not billed. Both holds end.
    budget::resolve(&t.path("ai"), &format!("{set}/eye/s1"), "openai", None, &budget::today()).unwrap();
    budget::resolve(&t.path("ai"), &format!("{}-orphan/eye/s1", &e2["estimate"].as_str().unwrap()[..8]), "openai", Some(MEDIUM), &budget::today()).unwrap();
    assert_eq!(held(&t), 0.0);
    assert_eq!(ledger(&t).len(), 1, "the reconciled charge is the one ledger line");
    assert!(budget::pending(&t.path("ai")).is_empty());
    // With the holds resolved, the same estimate goes ahead under a new request ID.
    let again = generate(&mut api2, &mut app2, &e2, "lost2");
    assert_eq!(settle(&mut api2, &mut app2, &again)["state"], json!("ready"));
}

#[test]
fn spend_codex_writes_no_ledger_and_never_falls_back_to_a_paid_source() {
    let t = Temp::new("spend-nofallback");
    let (mut app, mut api, requests) = open(&t, FakeSource::failing(GenError::Quota("usage limit reached".into())));
    let paid = FakeSource::new();
    let paid_requests = Arc::clone(&paid.requests);
    app.concepts.set_paid_source(Arc::new(paid), "gpt-image-1");
    app.ai.set_keys(Arc::new(MemKeys::with("openai", "sk-test")));
    let e = estimate(&mut api, &mut app, json!({"unbriefed": true, "candidates": 3}));
    assert_eq!((e["source"].clone(), e["usd"].clone()), (json!("codex"), Value::Null));
    assert!(e.get("spend").is_none());
    let set = generate(&mut api, &mut app, &e, "quota");
    let r = settle(&mut api, &mut app, &set);
    assert_eq!(r["state"], json!("failed"), "{r}");
    assert_eq!(r["cells"][0]["error"], json!("quota"));
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert!(paid_requests.lock().unwrap().is_empty(), "the paid source is never tried after a Codex quota");
    for file in ["ledger.jsonl", "reservations.jsonl"] {
        assert!(!t.path("ai").join(file).exists(), "{file}: a Codex run writes none");
    }
    assert_eq!(r["accounting"], json!("chatgpt_allowance"));
    // A paid quota gives the allowance error back and charges nothing.
    let (mut app, mut api, requests) = open_paid(&t, FakeSource::failing(GenError::Quota("billing hard limit".into())), "gpt-image-1");
    let e = paid_estimate(&mut api, &mut app, json!({"candidates": 2}));
    let set = generate(&mut api, &mut app, &e, "paid-quota");
    let r = settle(&mut api, &mut app, &set);
    assert_eq!(r["cells"][0]["billing"], json!("released"), "{r}");
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert!(ledger(&t).is_empty());
    assert_eq!(held(&t), 0.0);
}

// ---- The board: views x candidates (docs/apps/studio/concepts.md, "The board") ----

/// The yard's board: the top view and two eye views, square so the fake's
/// square picture registers.
fn board() -> Value {
    json!([
        {"name": "top", "top": true, "width": 64, "height": 64},
        {"name": "front", "eye": [0.64, -6.0, 3.0], "look": [0.64, 0.64, 0.64], "width": 64, "height": 64},
        {"name": "side", "eye": [6.0, 0.64, 3.0], "look": [0.64, 0.64, 0.64], "width": 64, "height": 64},
    ])
}

fn board_estimate(api: &mut Api, app: &mut App, extra: Value) -> Value {
    let mut p = json!({"map": MAP, "views": board(), "unbriefed": true});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    call(api, app, m::CONCEPT_ESTIMATE, p)
}

/// The board estimated with `n` paintings a view, generated and painted.
fn painted(t: &Temp, n: usize) -> (App, Api, String) {
    let (mut app, mut api, _) = open(t, FakeSource::new());
    let e = board_estimate(&mut api, &mut app, json!({"candidates": n}));
    let set = generate(&mut api, &mut app, &e, "board");
    let r = settle(&mut api, &mut app, &set);
    assert_eq!(r["state"], json!("ready"), "{r}");
    (app, api, set)
}

/// The owner's choice on a painted board: key top/s1, front/s2 picked,
/// front/s1 and side/s1 kept.
fn choose_board(app: &mut App, set: &str) {
    for a in [
        ConceptAction::Key { set: set.to_owned(), cell: Some("top/s1".into()) },
        ConceptAction::Pick { set: set.to_owned(), view: "front".into(), cell: Some("front/s2".into()) },
        ConceptAction::Keep { set: set.to_owned(), cell: "front/s1".into(), keep: true },
        ConceptAction::Keep { set: set.to_owned(), cell: "side/s1".into(), keep: true },
    ] {
        app.dispatch(Action::Concept(a));
    }
}

fn json_file(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn board_estimate_counts_cells_across_views_and_is_stable() {
    let t = Temp::new("concept-board");
    let (mut app, mut api, requests) = open(&t, FakeSource::new());
    let e = board_estimate(&mut api, &mut app, json!({}));
    // Three paintings a view by default: 3 x 3.
    assert_eq!((e["images"].clone(), e["candidates"].clone(), e["calls"].clone()), (json!(9), json!(3), json!(9)), "{e}");
    let views = e["views"].as_array().unwrap();
    let names: Vec<&str> = views.iter().map(|v| v["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["top", "front", "side"]);
    assert_eq!(views[0]["camera"]["projection"], json!("ortho"));
    assert_eq!(views[1]["camera"]["projection"], json!("perspective"));
    assert_eq!(views[0]["cells"], json!(["top/s1", "top/s2", "top/s3"]));
    assert_eq!(views[2]["cells"], json!(["side/s1", "side/s2", "side/s3"]));
    assert!(views[0]["prompt"].as_str().unwrap().ends_with(TOP_FRAMING));
    assert!(!views[1]["prompt"].as_str().unwrap().contains(TOP_FRAMING));
    // Each view draws its own passes.
    let clays: BTreeSet<&str> = views.iter().map(|v| v["passes"]["clay"]["sha256"].as_str().unwrap()).collect();
    let ids: BTreeSet<&str> = views.iter().map(|v| v["passes"]["id"]["sha256"].as_str().unwrap()).collect();
    assert_eq!((clays.len(), ids.len()), (3, 3));
    // The same board again: the same digest and the same pass bytes.
    let again = board_estimate(&mut api, &mut app, json!({}));
    assert_eq!(again["estimate"], e["estimate"]);
    for (a, b) in views.iter().zip(again["views"].as_array().unwrap()) {
        assert_eq!(a["passes"], b["passes"]);
        for pass in ["clay", "id", "legend", "mask"] {
            let path = PathBuf::from(b["passes"][pass]["path"].as_str().unwrap());
            assert_eq!(sha(&path), a["passes"][pass]["sha256"].as_str().unwrap(), "{pass}");
        }
    }
    // Cells count across views: 3 x 4 is more than nine and needs confirm.
    let (why, data) = refusal(&mut api, &mut app, m::CONCEPT_ESTIMATE, json!({"map": MAP, "views": board(), "unbriefed": true, "candidates": 4}));
    assert_eq!(data["error"], json!("concept.confirm"), "{why}");
    assert_eq!((data["images"].clone(), data["views"].clone(), data["candidates"].clone()), (json!(12), json!(3), json!(4)));
    assert_eq!(board_estimate(&mut api, &mut app, json!({"candidates": 4, "confirm": true}))["images"], json!(12));
    // 24 at most: 3 x 9 is over, confirmed or not.
    let over = json!({"map": MAP, "views": board(), "unbriefed": true, "candidates": 9, "confirm": true});
    assert_eq!(code_of(api.call(&mut app, m::CONCEPT_ESTIMATE, over)), code::INVALID_PARAMS);
    // Seven views, a name twice, a name with a slash, views with view, a
    // view with two cameras, no view at all: bad params.
    let seven: Vec<Value> = (0..7).map(|i| json!({"name": format!("v{i}"), "top": true})).collect();
    for bad in [
        json!({"map": MAP, "unbriefed": true, "candidates": 1, "views": seven}),
        json!({"map": MAP, "unbriefed": true, "views": [{"name": "a", "top": true}, {"name": "a", "top": true}]}),
        json!({"map": MAP, "unbriefed": true, "views": [{"name": "a/b", "top": true}]}),
        json!({"map": MAP, "unbriefed": true, "views": board(), "view": view()}),
        json!({"map": MAP, "unbriefed": true, "views": [{"name": "a", "top": true, "world": true}]}),
        json!({"map": MAP, "unbriefed": true, "views": []}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::CONCEPT_ESTIMATE, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    assert!(requests.lock().unwrap().is_empty(), "an estimate sends nothing");

    // Generated, every cell is sent its own view's clay and prompt.
    let set = generate(&mut api, &mut app, &e, "board");
    let r = settle(&mut api, &mut app, &set);
    assert_eq!(r["state"], json!("ready"), "{r}");
    let cells: Vec<&str> = r["cells"].as_array().unwrap().iter().map(|c| c["cell"].as_str().unwrap()).collect();
    assert_eq!(cells, ["top/s1", "top/s2", "top/s3", "front/s1", "front/s2", "front/s3", "side/s1", "side/s2", "side/s3"]);
    let sent = requests.lock().unwrap().clone();
    assert_eq!(sent.len(), 9);
    for (i, req) in sent.iter().enumerate() {
        let v = &views[i / 3];
        let edit = req.edit.as_ref().unwrap();
        assert_eq!(sha(&edit.image), v["passes"]["clay"]["sha256"].as_str().unwrap(), "cell {i}");
        assert_eq!(req.prompt, v["prompt"].as_str().unwrap());
        assert!(req.references.is_empty());
    }
}

#[test]
fn one_key_per_set_and_a_pick_needs_a_key_in_another_view() {
    let t = Temp::new("concept-picks");
    let (mut app, mut api, set) = painted(&t, 2);
    let r = call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set}));
    assert_eq!(r["cells"].as_array().unwrap().len(), 6);
    assert_eq!(r["cells"][2]["cell"], json!("front/s1"));
    // No key yet: a pick is refused.
    let why = app.concept_pick(&set, "front", Some("front/s1")).unwrap_err();
    assert!(why.contains("no key"), "{why}");
    // One key a set: a second Key replaces the first.
    app.dispatch(Action::Concept(ConceptAction::Key { set: set.clone(), cell: Some("top/s1".into()) }));
    app.dispatch(Action::Concept(ConceptAction::Key { set: set.clone(), cell: Some("top/s2".into()) }));
    let r = call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set}));
    assert_eq!(r["key"], json!("top/s2"));
    let keys: Vec<&str> = r["cells"].as_array().unwrap().iter().filter(|c| c["key"] == json!(true)).map(|c| c["cell"].as_str().unwrap()).collect();
    assert_eq!(keys, ["top/s2"]);
    // A pick in another view; none in the key's view, none of another
    // view's painting, none of a view the set lacks.
    app.concept_pick(&set, "front", Some("front/s1")).unwrap();
    assert!(app.concept_pick(&set, "top", Some("top/s1")).unwrap_err().contains("holds the key"));
    assert!(app.concept_pick(&set, "side", Some("front/s2")).unwrap_err().contains("not a painting of view"));
    assert!(app.concept_pick(&set, "nope", Some("front/s2")).is_err());
    // A second pick for a view replaces the first: one a view.
    app.dispatch(Action::Concept(ConceptAction::Pick { set: set.clone(), view: "front".into(), cell: Some("front/s2".into()) }));
    let r = call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set}));
    assert_eq!(r["picks"], json!({"front": "front/s2"}));
    let picked: Vec<&str> = r["cells"].as_array().unwrap().iter().filter(|c| c["pick"] == json!(true)).map(|c| c["cell"].as_str().unwrap()).collect();
    assert_eq!(picked, ["front/s2"]);
    // The key and a pick are dropped only once cleared; the key is cleared
    // only with no pick left.
    assert!(app.concept_keep(&set, "top/s2", false).unwrap_err().contains("is the key"));
    assert!(app.concept_keep(&set, "front/s2", false).unwrap_err().contains("pick"));
    assert!(app.concept_key(&set, None).unwrap_err().contains("picks for front"));
    // The key moved into the picked view takes that view's pick over.
    app.concept_key(&set, Some("front/s1")).unwrap();
    let r = call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set}));
    assert_eq!((r["key"].clone(), r["picks"].clone()), (json!("front/s1"), json!({})));
    app.concept_key(&set, None).unwrap();
    assert_eq!(call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set}))["key"], Value::Null);
    // Choosing writes nothing to the package.
    assert!(!t.path("data").join("maps").join(MAP).join("sources").join(MAP).join("concepts").exists());
}

#[test]
fn accept_writes_every_kept_painting_and_the_choice_as_one_undo_step() {
    let t = Temp::new("concept-board-accept");
    let (mut app, mut api, set) = painted(&t, 2);
    let pkg = t.path("data").join("maps").join(MAP);
    let sources = pkg.join("sources").join(MAP);
    let chosen_file = sources.join("concepts").join("chosen.yaml");
    // What the package held before: attributes of its own and an earlier
    // set's choice.
    let attributes_before = b"*.wav filter=lfs diff=lfs merge=lfs -text\n".to_vec();
    let chosen_before = b"{\"set\": \"older\", \"key\": \"eye/s1\", \"overrides\": []}\n".to_vec();
    std::fs::write(pkg.join(".gitattributes"), &attributes_before).unwrap();
    std::fs::create_dir_all(sources.join("concepts")).unwrap();
    std::fs::write(&chosen_file, &chosen_before).unwrap();
    let blockout = std::fs::read(sources.join("blockout.yaml")).unwrap();

    choose_board(&mut app, &set);
    let receipt = app.concept_accept(&set).expect("the owner's Accept");
    assert_eq!(receipt["key"], json!("top/s1"));
    assert_eq!(receipt["picks"], json!({"front": "front/s2"}));
    assert_eq!(receipt["kept"], json!(["top/s1", "front/s1", "front/s2", "side/s1"]));
    let dir = sources.join("concepts").join(&set);
    let written = [
        "set.yaml",
        "top/clay.png",
        "top/id.png",
        "top/legend.json",
        "top/s1.png",
        "top/s1.prov.json",
        "front/clay.png",
        "front/id.png",
        "front/legend.json",
        "front/s1.png",
        "front/s1.prov.json",
        "front/s2.png",
        "front/s2.prov.json",
        "side/clay.png",
        "side/id.png",
        "side/legend.json",
        "side/s1.png",
        "side/s1.prov.json",
    ];
    for f in written {
        assert!(dir.join(f).is_file(), "{f}");
    }
    assert!(!dir.join("top/s2.png").exists() && !dir.join("side/s2.png").exists(), "an unkept painting stays in the cache");
    // The set's files, chosen.yaml and the attributes: all in the receipt.
    assert_eq!(receipt["written"].as_array().unwrap().len(), written.len() + 2, "{receipt}");
    assert_eq!(json_file(&chosen_file), json!({"set": set, "key": "top/s1", "overrides": ["front/s2"]}));
    let record = json_file(&dir.join("set.yaml"));
    assert_eq!(record["choice"], json!({"key": "top/s1", "overrides": ["front/s2"]}));
    let names: Vec<&str> = record["views"].as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["top", "front", "side"]);
    assert_eq!(record["views"][0]["camera"]["projection"], json!("ortho"));
    assert_eq!(record["samples"].as_array().unwrap().len(), 4);
    assert_eq!(json_file(&dir.join("top/s1.prov.json"))["role"], json!("key"));
    assert_eq!(json_file(&dir.join("front/s2.prov.json"))["role"], json!("pick"));
    assert_eq!(json_file(&dir.join("side/s1.prov.json"))["role"], json!("kept"));
    assert_eq!(json_file(&dir.join("front/s1.prov.json"))["inputs"]["clay"], json!(sha(&dir.join("front/clay.png"))));
    let attributes = std::fs::read_to_string(pkg.join(".gitattributes")).unwrap();
    assert!(attributes.starts_with("*.wav filter=lfs") && attributes.lines().any(|l| l == LFS_RULE), "{attributes}");
    // Every byte as Accept wrote it, for redo.
    let after: Vec<(PathBuf, Vec<u8>)> = written
        .iter()
        .map(|f| dir.join(f))
        .chain([chosen_file.clone(), pkg.join(".gitattributes")])
        .map(|p| {
            let b = std::fs::read(&p).unwrap();
            (p, b)
        })
        .collect();

    // One undo step: the set is gone and the earlier files hold their
    // bytes again; the block-out document is untouched.
    app.dispatch(Action::Undo);
    assert!(!dir.exists(), "undo removes the set");
    assert_eq!(std::fs::read(&chosen_file).unwrap(), chosen_before);
    assert_eq!(std::fs::read(pkg.join(".gitattributes")).unwrap(), attributes_before);
    assert_eq!(std::fs::read(sources.join("blockout.yaml")).unwrap(), blockout);
    assert_eq!(call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set}))["state"], json!("ready"));
    // Redo puts back every file as Accept wrote it.
    app.dispatch(Action::Redo);
    for (p, b) in &after {
        assert_eq!(&std::fs::read(p).unwrap(), b, "{}", p.display());
    }
    assert_eq!(call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set}))["state"], json!("accepted"));
}

#[test]
fn a_board_reads_back_from_its_accepted_files() {
    let t = Temp::new("concept-board-reopen");
    let (mut app, mut api, set) = painted(&t, 2);
    choose_board(&mut app, &set);
    app.concept_accept(&set).expect("the owner's Accept");
    // A new session: nothing of the set in memory.
    app.concepts = Default::default();
    let r = call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set, "map": MAP}));
    assert_eq!((r["state"].clone(), r["from"].clone()), (json!("accepted"), json!("package")));
    assert_eq!(r["key"], json!("top/s1"));
    assert_eq!(r["picks"], json!({"front": "front/s2"}));
    assert_eq!(r["chosen"], json!(true));
    let views = r["views"].as_array().unwrap();
    assert_eq!(views.len(), 3);
    for v in views {
        for pass in ["clay", "id", "legend"] {
            assert_eq!(v["passes"][pass]["verified"], json!(true), "{v}");
        }
    }
    let cells: Vec<(&str, bool, bool, bool)> = r["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let flag = |k: &str| c[k].as_bool().unwrap();
            (c["cell"].as_str().unwrap(), flag("key"), flag("pick"), flag("verified"))
        })
        .collect();
    assert_eq!(
        cells,
        [("top/s1", true, false, true), ("front/s1", false, false, true), ("front/s2", false, true, true), ("side/s1", false, false, true)]
    );
}

#[test]
fn settle_is_the_owners_and_ends_an_unknown_hold_as_charged_or_released() {
    let t = Temp::new("concept-settle");
    let source = FakeSource::failing(GenError::Failed("OpenAI Images connection failed".into()));
    let (mut app, mut api, _) = open_paid(&t, source, "gpt-image-1");
    let e = paid_estimate(&mut api, &mut app, json!({"candidates": 2}));
    let set = generate(&mut api, &mut app, &e, "lost");
    let r = settle(&mut api, &mut app, &set);
    assert_eq!(r["cells"][0]["billing"], json!("unknown"), "{r}");
    let dispatch = r["cells"][0]["dispatch"].as_str().unwrap().to_owned();
    assert_eq!(dispatch, format!("{set}/eye/s1"));
    // The agent cannot settle money: refused, the hold kept.
    let (why, data) = refusal(&mut api, &mut app, m::CONCEPT_SETTLE, json!({"dispatch": dispatch, "outcome": "released"}));
    assert_eq!(data["error"], json!("concept.owner_only"), "{why}");
    let bad = json!({"dispatch": dispatch, "outcome": "maybe"});
    assert_eq!(code_of(api.call(&mut app, m::CONCEPT_SETTLE, bad)), code::INVALID_PARAMS);
    assert!(close(held(&t), MEDIUM));
    assert!(ledger(&t).is_empty());
    // The owner says it was billed: one ledger line at the quote, no hold.
    app.dispatch(Action::Concept(ConceptAction::Settle { dispatch: dispatch.clone(), outcome: Outcome::Charged }));
    let lines = ledger(&t);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(close(lines[0]["usd"].as_f64().unwrap(), MEDIUM));
    assert_eq!(held(&t), 0.0);
    assert!(budget::pending(&t.path("ai")).is_empty());
    let r = call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set}));
    assert_eq!(r["cells"][0]["billing"], json!("charged"));
    assert!(close(r["usd_charged"].as_f64().unwrap(), MEDIUM));
    // Settled once: there is no hold to settle again.
    assert_eq!(app.concept_settle(&dispatch, Outcome::Released, true).unwrap_err().code, code::INVALID_PARAMS);

    // Another unknown call, settled as not billed: the hold ends, nothing charged.
    let set2 = generate(&mut api, &mut app, &e, "lost2");
    let r2 = settle(&mut api, &mut app, &set2);
    let d2 = r2["cells"][0]["dispatch"].as_str().unwrap().to_owned();
    let out = app.concept_settle(&d2, Outcome::Released, true).unwrap();
    assert_eq!((out["outcome"].clone(), out["usd"].clone()), (json!("released"), Value::Null));
    assert_eq!(ledger(&t).len(), 1);
    assert_eq!(held(&t), 0.0);
    assert_eq!(call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set2}))["cells"][0]["billing"], json!("released"));

    // A hold of a call in flight in this run settles itself: refused.
    let today = budget::today();
    budget::reserve_many(&t.path("ai"), "openai", &[("inflight/eye/s1".to_owned(), MEDIUM)], true, &today).unwrap();
    let busy = app.concept_settle("inflight/eye/s1", Outcome::Released, true).unwrap_err();
    assert_eq!(busy.code, code::REFUSED, "{}", busy.message);
    assert!(close(held(&t), MEDIUM));
}
