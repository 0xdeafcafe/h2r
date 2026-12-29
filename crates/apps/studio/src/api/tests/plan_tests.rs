//! `plan.*` (docs/apps/studio/blockout.md, slice 6): the Boarding Lock plan
//! set, generated and accepted over the socket. Nothing but the plan is
//! written before Accept; Accept is one undo step; a proposal made before
//! an edit is refused; a brush edited by hand survives the next generation.
//! No game, no disc.

use blockout_build::Document;
use plan_gen::fixtures::{BOARDING_LOCK_PLAN, BOARDING_LOCK_PROPOSAL, BOARDING_LOCK_SOURCE};

use super::*;

pub(super) const MAP: &str = "boarding-lock";

/// A package holding the study's block-out; its file.
fn boarding_lock(t: &Temp) -> PathBuf {
    let dir = t.path("data").join("maps").join(MAP).join("sources").join(MAP);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("blockout.yaml");
    std::fs::write(&file, Document::parse(BOARDING_LOCK_SOURCE).unwrap().to_yaml().unwrap()).unwrap();
    file
}

pub(super) fn on_disk(file: &Path) -> Document {
    Document::parse(&std::fs::read_to_string(file).unwrap()).unwrap()
}

pub(super) fn open(t: &Temp) -> (App, Api, PathBuf) {
    let mut app = app(t);
    let mut api = Api::new();
    let file = boarding_lock(t);
    api.call(&mut app, m::BLOCKOUT_MODE, json!({"on": true, "map": MAP})).expect("mode on");
    (app, api, file)
}

#[test]
fn a_plan_set_generated_and_accepted_over_the_socket_is_one_undo_step() {
    let t = Temp::new("plan-round-trip");
    let (mut app, mut api, file) = open(&t);
    let source = on_disk(&file);

    let set = api.call(&mut app, m::PLAN_SET, json!({"map": MAP, "plan": BOARDING_LOCK_PLAN})).expect("plan.set");
    assert_eq!(set["marks"], json!(7));
    assert_eq!(set["makes"], json!(["cargo-west", "cargo-east", "south-overlook", "west-approach", "east-approach"]));
    assert_eq!(set["unsupported"], json!(["service-way"]));
    assert_eq!(set["unread"], json!(["boarding-beat"]));
    let plan_file = file.with_file_name("plan.yaml");
    assert!(plan_file.is_file(), "plan.set writes the plan");
    assert_eq!(on_disk(&file), source, "and nothing else");
    let get = api.call(&mut app, m::PLAN_GET, json!({"map": MAP})).unwrap();
    assert_eq!(get["plan"]["map"], json!(MAP));
    let check = api.call(&mut app, m::PLAN_CHECK, json!({})).unwrap();
    assert_eq!((check["ok"].clone(), check["changed"].clone()), (json!(true), json!(["cargo-cover-b"])));

    let g = api.call(&mut app, m::PLAN_GENERATE, json!({})).expect("plan.generate");
    assert_eq!(g["state"], json!("ready"));
    let id = g["id"].as_u64().unwrap();
    let r = api.call(&mut app, m::PLAN_RESULT, json!({"id": id})).expect("plan.result");
    assert_eq!(r["state"], json!("ready"));
    let shown = app.plan_bench(MAP).proposal.expect("the pane offers it, though nobody drew a draft");
    assert_eq!((shown.id, shown.ready), (id, true));
    assert_eq!(r["changed"], json!(["cargo-cover-b"]));
    assert_eq!(r["brushes"][0]["at"], json!([3.0, 0.6, 0.0]));
    assert_eq!(r["unsupported"], json!(["service-way"]));
    assert_eq!(r["unread"], json!(["boarding-beat"]));
    assert_eq!(r["counts"]["brushes"], json!(12));
    assert_eq!(r["check"]["ok"], json!(true), "{}", r["check"]);
    assert_eq!(r["receipt"]["source_revision"], json!(plan_gen::revision(&source)));
    let receipt = file.with_file_name("plan.receipt.json");
    assert_eq!(r["will_write"], json!([file.display().to_string(), receipt.display().to_string()]));
    assert!(!receipt.exists());
    assert_eq!(on_disk(&file), source, "nothing is written before Accept");

    let a = api.call(&mut app, m::PLAN_ACCEPT, json!({"id": id})).expect("plan.accept");
    assert_eq!(a["changed"], json!(["cargo-cover-b"]));
    assert_eq!(a["waits"], json!(["blockout.build"]));
    assert_eq!(on_disk(&file), Document::parse(BOARDING_LOCK_PROPOSAL).unwrap());
    assert_eq!(app.plan.result(Some(id)).unwrap().state, crate::app::blockout_plan::State::Accepted);
    assert_eq!(app.plan_bench(MAP).proposal, None, "taken, it is offered no more");
    let again = api.call(&mut app, m::PLAN_ACCEPT, json!({"id": id})).unwrap_err();
    assert_eq!(again.code, code::REFUSED);

    assert!(receipt.is_file(), "the receipt is written with the block-out");
    assert_eq!(app.plan.accepted(MAP).map(|r| r.changed.clone()), Some(vec!["cargo-cover-b".to_owned()]));

    // One step: Undo gives the source back and takes the receipt away, Redo the proposal.
    app.dispatch(Action::Undo);
    assert_eq!(on_disk(&file), source);
    assert!(!receipt.exists());
    assert!(app.plan.accepted(MAP).is_none());
    app.dispatch(Action::Redo);
    assert_eq!(on_disk(&file), Document::parse(BOARDING_LOCK_PROPOSAL).unwrap());
    assert!(receipt.is_file());
    assert!(app.plan.accepted(MAP).is_some());

    // A proposal made before an edit is refused at Accept.
    let late = api.call(&mut app, m::PLAN_GENERATE, json!({})).unwrap()["id"].as_u64().unwrap();
    api.call(&mut app, m::BLOCKOUT_SET, json!({"id": "deck", "at": [-10.0, -6.5, -0.6]})).unwrap();
    let before = on_disk(&file);
    let e = api.call(&mut app, m::PLAN_ACCEPT, json!({"id": late})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("changed after"), "{}", e.message);
    assert_eq!(on_disk(&file), before);
    let d = api.call(&mut app, m::PLAN_DISCARD, json!({"id": late})).unwrap();
    assert_eq!(d["state"], json!("discarded"));
}

#[test]
fn a_brush_edited_by_hand_survives_the_next_generation() {
    let t = Temp::new("plan-hand-edit");
    let (mut app, mut api, file) = open(&t);
    api.call(&mut app, m::PLAN_SET, json!({"map": MAP, "plan": BOARDING_LOCK_PLAN})).unwrap();
    let id = api.call(&mut app, m::PLAN_GENERATE, json!({})).unwrap()["id"].as_u64().unwrap();
    api.call(&mut app, m::PLAN_ACCEPT, json!({"id": id})).unwrap();
    api.call(&mut app, m::BLOCKOUT_SET, json!({"id": "overlook", "size": [500, 200, 160]})).unwrap();

    let id = api.call(&mut app, m::PLAN_GENERATE, json!({})).unwrap()["id"].as_u64().unwrap();
    let r = api.call(&mut app, m::PLAN_RESULT, json!({})).unwrap();
    assert_eq!(r["id"], json!(id), "the latest by default");
    assert_eq!(r["conflicts"][0]["mark"], json!("south-overlook"));
    assert_eq!(r["changed"], json!([]));
    api.call(&mut app, m::PLAN_ACCEPT, json!({"id": id})).unwrap();
    assert_eq!(on_disk(&file).brush("overlook").unwrap().size, [500, 200, 160]);
}

#[test]
fn a_refused_plan_is_a_refused_proposal_and_bad_params_are_named() {
    let t = Temp::new("plan-refused");
    let (mut app, mut api, file) = open(&t);
    let mut plan = plan_gen::Plan::parse(BOARDING_LOCK_PLAN).unwrap();
    plan.regions[1].id = "cargo-west".into();
    api.call(&mut app, m::PLAN_SET, json!({"map": MAP, "plan": plan})).unwrap();
    let check = api.call(&mut app, m::PLAN_CHECK, json!({})).unwrap();
    assert_eq!(check["ok"], json!(false));
    let g = api.call(&mut app, m::PLAN_GENERATE, json!({})).unwrap();
    assert_eq!(g["state"], json!("refused"));
    let r = api.call(&mut app, m::PLAN_RESULT, json!({})).unwrap();
    assert!(r["refused"].as_str().unwrap().contains("two marks"), "{r}");
    let before = on_disk(&file);
    let e = api.call(&mut app, m::PLAN_ACCEPT, json!({"id": g["id"]})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(on_disk(&file), before);

    for (method, params, want) in [
        (m::PLAN_SET, json!({"plan": "size: nope"}), code::INVALID_PARAMS),
        (m::PLAN_ACCEPT, json!({"id": 99}), code::INVALID_PARAMS),
        (m::PLAN_RESULT, json!({"id": 99}), code::INVALID_PARAMS),
        (m::PLAN_GENERATE, json!({"only": ["nope"]}), code::INVALID_PARAMS),
    ] {
        match api.call(&mut app, method, params.clone()) {
            Err(e) => assert_eq!(e.code, want, "{method} {params}: {}", e.message),
            // An unknown mark in `only` is a refused proposal.
            Ok(v) => assert_eq!((method, v["state"].clone()), (m::PLAN_GENERATE, json!("refused"))),
        }
    }
}
