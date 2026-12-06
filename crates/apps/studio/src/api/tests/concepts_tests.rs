//! `concept.*` and the owner's Choose and Accept (docs/apps/studio/concepts.md,
//! "Slices and proof", One painting) over an invented block-out: a floor
//! plate and a block. The source is always the fake: no test runs Codex.
//! Nothing is written to the package before the owner's Accept; Accept is
//! one undo step of the block-out; the socket can neither choose nor accept.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::ai::keys::{KeyStore, MemKeys};
use crate::app::concepts::ConceptAction;
use crate::app::review::{ReviewAction, State};
use crate::concepts::{self as concepts, FRAMING, LFS_RULE};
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

fn estimate(api: &mut Api, app: &mut App, extra: Value) -> Value {
    let mut p = json!({"map": MAP, "view": view()});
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
    app.dispatch(Action::Concept(ConceptAction::Choose { set: set.clone(), sample: Some("s1".into()) }));
    let r = app.concept_accept(&set).expect("the owner's Accept");
    assert_eq!(r["key"], json!("s1"));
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
    assert_eq!(e["view"]["renderer"], json!(crate::concepts::passes::RECIPE));
    let clay = PathBuf::from(e["passes"]["clay"]["path"].as_str().unwrap());
    let mask = PathBuf::from(e["passes"]["mask"]["path"].as_str().unwrap());
    assert_eq!(sha(&clay), e["passes"]["clay"]["sha256"].as_str().unwrap());
    let legend: Value = serde_json::from_str(&std::fs::read_to_string(e["passes"]["legend"]["path"].as_str().unwrap()).unwrap()).unwrap();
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
    assert_eq!(sha(&edit.image), e["passes"]["clay"]["sha256"].as_str().unwrap());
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
    app.dispatch(Action::Concept(ConceptAction::Choose { set: set.clone(), sample: Some("s1".into()) }));
    app.dispatch(Action::Review(ReviewAction::Resolve { id: item, verdict: State::Accepted, comment: None }));
    let r = call(&mut api, &mut app, m::CONCEPT_RESULT, json!({"set": set}));
    assert_eq!(r["state"], json!("accepted"), "{r}");
    assert_eq!(r["key"], json!("s1"));
    let got = call(&mut api, &mut app, m::REVIEW_GET, json!({"id": item}));
    assert_eq!(got["state"], json!("accepted"));

    let dir = sources.join("concepts").join(&set);
    for f in ["set.yaml", "eye/clay.png", "eye/id.png", "eye/legend.json", "eye/s1.png", "eye/s1.prov.json"] {
        assert!(dir.join(f).is_file(), "{f}");
    }
    assert_eq!(sha(&dir.join("eye/clay.png")), e["passes"]["clay"]["sha256"].as_str().unwrap());
    let chosen: Value = serde_json::from_str(&std::fs::read_to_string(sources.join("concepts").join("chosen.yaml")).unwrap()).unwrap();
    assert_eq!(chosen, json!({"set": set, "key": "eye/s1", "overrides": []}));
    let prov: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("eye/s1.prov.json")).unwrap()).unwrap();
    assert_eq!(prov["source"], json!("codex"));
    assert_eq!(prov["accounting"], json!({"basis": "chatgpt_allowance", "usd": null}));
    assert_eq!(prov["inputs"]["clay"], e["passes"]["clay"]["sha256"]);
    assert_eq!(prov["unbriefed"], json!(true));
    assert_eq!(prov["output"]["sha256"], json!(sha(&dir.join("eye/s1.png"))));
    let record: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("set.yaml")).unwrap()).unwrap();
    assert_eq!(record["view"]["passes"]["id"]["path"], json!("eye/id.png"));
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
    assert_eq!(r["key"], json!("s1"));
    assert_eq!(r["unbriefed"], json!(true));
    assert_eq!(r["cells"][0]["verified"], json!(true), "{r}");
    assert_eq!(r["passes"]["clay"]["verified"], json!(true), "{r}");
    assert_eq!(r["passes"]["id"]["verified"], json!(true), "{r}");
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
        let mut p = json!({"map": MAP, "view": view()});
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
    // An explicit OpenAI run waits for the spend slice.
    let e = api.call(&mut app, m::CONCEPT_ESTIMATE, json!({"map": MAP, "view": view(), "unbriefed": true, "source": "openai"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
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
    app.dispatch(Action::Concept(ConceptAction::Keep { set: set.clone(), sample: "s1".into(), keep: true }));
    let receipt = app.concept_accept(&set).expect("a partial set accepts its kept painting");
    assert_eq!(receipt["kept"], json!(["s1"]));
    assert_eq!(receipt["key"], Value::Null, "no key: the set is saved alone");
    assert!(!t.path("data").join("maps").join(MAP).join("sources").join(MAP).join("concepts").join("chosen.yaml").exists());
    // A failed painting cannot be kept.
    assert!(app.concept_keep(&set, "s2", true).is_err());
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
    std::fs::remove_file(e["passes"]["clay"]["path"].as_str().unwrap()).unwrap();
    let late = api.call(&mut app, m::CONCEPT_GENERATE, json!({"estimate": e["estimate"], "request_id": "gone"})).unwrap_err();
    assert_eq!(late.code, code::REFUSED);
    assert!(late.message.contains("missing cache"), "{}", late.message);
    assert!(requests.lock().unwrap().is_empty());

    // Estimating again recaptures the clay; then the painting goes missing.
    let e = estimate(&mut api, &mut app, json!({"unbriefed": true}));
    let set = generate(&mut api, &mut app, &e, "cache");
    let r = settle(&mut api, &mut app, &set);
    app.dispatch(Action::Concept(ConceptAction::Choose { set: set.clone(), sample: Some("s1".into()) }));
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
    assert_eq!(c["cancelled"], json!(["s2", "s3"]), "{c}");
    assert_eq!(c["sent"], json!(["s1"]), "{c}");
    drop(go);
    let r = settle(&mut api, &mut app, &set);
    let states: Vec<&str> = r["cells"].as_array().unwrap().iter().map(|c| c["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["ready", "cancelled", "cancelled"], "{r}");
    assert_eq!(r["state"], json!("partial"));
    assert_eq!(requests.lock().unwrap().len(), 1);
}
