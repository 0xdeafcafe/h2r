//! `model.view`, and the Model page coming to a mesh that is opened, over
//! the invented stickman.
use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::Api;
use crate::app::model_view::bench::Bench;
use crate::app::tag_tests;

const BIPED: &str = r"bipd:invented\stickman";
const MODE: &str = r"mode:invented\stickman";
const GRAPH: &str = r"jmad:invented\stickman";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-bench-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(t: &Temp) -> (App, Api) {
    let map = super::tests::anim_map_parts(true, true, &["gun"], &|_, _| ());
    let (app, ..) = tag_tests::app_with_registry(&t.0, map, tags::registry::Registry::builtin());
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

/// What the page does before each frame.
fn frame(app: &mut App) {
    if let Some(action) = app.sync_shape() {
        app.dispatch(action);
    }
}

#[test]
fn a_call_sets_the_bench_and_how_the_wrap_is_looked_at() {
    let t = Temp::new("view");
    let (mut app, mut api) = open(&t);
    let first = call(&mut api, &mut app, m::MODEL_VIEW, json!({ "tag": BIPED }));
    assert_eq!((&first["tag"], &first["bench"], &first["wrap"], &first["brighter"]), (&json!(BIPED), &json!("looks"), &json!("picture"), &Value::Null));
    assert_eq!(first["benches"], json!(["looks", "damage", "shape", "wrap", "bumps"]));
    assert_eq!(app.front_tag_doc().and_then(|id| crate::app::edit_lines::tag_ref(&app.tags, id)).as_deref(), Some(BIPED), "it is brought to the front");
    assert!(app.shows_model(app.front_page()), "on its Model page, not its form");

    let set = call(&mut api, &mut app, m::MODEL_VIEW, json!({ "tag": BIPED, "bench": "damage", "wrap": "stretch", "brighter": 2.5 }));
    assert_eq!((&set["bench"], &set["wrap"], &set["brighter"]), (&json!("damage"), &json!("stretch"), &json!(2.5)));
    // What is not said stays, and null goes by the picture again.
    let kept = call(&mut api, &mut app, m::MODEL_VIEW, json!({ "tag": BIPED, "brighter": null }));
    assert_eq!((&kept["bench"], &kept["wrap"], &kept["brighter"]), (&json!("damage"), &json!("stretch"), &Value::Null));
    // How it wears its picture has a bench of its own.
    let there = call(&mut api, &mut app, m::MODEL_VIEW, json!({ "tag": BIPED, "wrap": "squares" }));
    assert_eq!((&there["bench"], &there["wrap"]), (&json!("wrap"), &json!("squares")));
    call(&mut api, &mut app, m::MODEL_VIEW, json!({ "tag": BIPED, "bench": "looks" }));
    let there = call(&mut api, &mut app, m::MODEL_VIEW, json!({ "tag": BIPED, "piece": 2 }));
    assert_eq!(there["bench"], "wrap", "a piece is of the wrap");
    assert_eq!(app.model_view.state.piece_request, Some(2));
}

#[test]
fn what_it_does_not_have_is_refused() {
    let t = Temp::new("refused");
    let (mut app, mut api) = open(&t);
    for (name, value) in [("bench", json!("paint")), ("wrap", json!("checker")), ("brighter", json!(0.5)), ("brighter", json!(9)), ("piece", json!(0))] {
        let e = api.call(&mut app, m::MODEL_VIEW, json!({ "tag": BIPED, name: value })).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{name}: {e}");
        assert!(e.message.starts_with(name), "{e}");
    }
    let e = api.call(&mut app, m::MODEL_VIEW, json!({ "tag": MODE, "bench": "damage" })).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(call(&mut api, &mut app, m::MODEL_VIEW, json!({ "tag": MODE }))["benches"], json!(["looks", "shape", "wrap"]));
}

#[test]
fn selecting_a_real_part_and_shape_tool_updates_the_model_page() {
    let t = Temp::new("pick");
    let (mut app, mut api) = open(&t);
    let fail = api.call(&mut app, m::MODEL_VIEW, json!({"tag": BIPED, "selection": {"part": "absent"}})).unwrap_err();
    assert_eq!(fail.code, code::INVALID_PARAMS);
    call(&mut api, &mut app, m::MODEL_VIEW, json!({"tag": BIPED, "selection": {"part": "one"}, "shape_tool": "move"}));
    let state = &app.model_view.state;
    assert_eq!(state.bench(), Bench::Shape);
    assert_eq!(state.selection_request.as_ref().unwrap().part.as_deref(), Some("one"));
    assert_eq!(state.shape_tool_request, Some(crate::app::model_view::ShapeTool::Move));
}

#[test]
fn a_mesh_that_is_open_already_brings_the_page_to_shape_again() {
    let t = Temp::new("again");
    let (mut app, mut api) = open(&t);
    call(&mut api, &mut app, m::MODEL_VIEW, json!({ "tag": BIPED, "bench": "looks" }));
    let biped = app.front_tag_doc().unwrap();
    for _ in 0..2 {
        // The mesh stays open while the page looks at something else.
        call(&mut api, &mut app, m::MESH_OPEN, json!({ "tag": "stickman", "section": 0 }));
        frame(&mut app);
        assert_eq!(app.model_view.state.bench(), Bench::Shape);
        assert_eq!(app.front_tag_doc(), Some(biped), "the thing in front is drawn by this mesh: it stays");
        assert!(app.shows_model(app.front_page()), "and on its Model page");
        assert!(app.sync_shape().is_none(), "once is enough");
        app.model_view.state_for(biped).set_bench(Bench::Looks);
        app.show_tag_tab(biped, "data", None).unwrap();
    }
}

#[test]
fn a_tab_is_marked_while_the_shape_or_a_clip_of_it_is_not_saved() {
    let t = Temp::new("marked");
    let (mut app, mut api) = open(&t);
    call(&mut api, &mut app, m::MODEL_VIEW, json!({ "tag": BIPED }));
    let biped = crate::app::Doc::Tag(app.front_tag_doc().unwrap());
    call(&mut api, &mut app, m::MESH_OPEN, json!({ "tag": "stickman", "section": 0 }));
    call(&mut api, &mut app, m::MESH_SELECT, json!({ "mode": "vert", "ids": [0] }));
    assert!(!app.doc_dirty(biped), "picking a point changes nothing");
    call(&mut api, &mut app, m::MESH_TRANSFORM, json!({ "translate": [0.0, 0.0, 0.1] }));
    assert!(app.doc_dirty(biped), "the thing in front has another shape");
    app.dispatch(crate::app::Action::UndoDoc(crate::app::Doc::Map));
    assert!(!app.doc_dirty(biped), "Undo takes it back");

    call(&mut api, &mut app, m::ANIM_NEW, json!({ "tag": GRAPH, "name": "wave", "frames": 10 }));
    let graph = app.tags.tags().iter().find(|t| t.group.0 == *b"jmad").unwrap().id;
    assert!(app.doc_dirty(crate::app::Doc::Tag(graph)), "a clip of the graph is not saved");
}

#[test]
fn a_clip_picked_is_a_place_back_returns_from() {
    let t = Temp::new("pick");
    let (mut app, mut api) = open(&t);
    call(&mut api, &mut app, m::CLIP_VIEW, json!({ "tag": GRAPH, "clip": 0 }));
    let shown = call(&mut api, &mut app, m::CLIP_VIEW, json!({ "clip": 1 }));
    assert_eq!(shown["clip"]["index"], json!(1));
    assert_eq!(app.nav_location().path.as_deref(), Some("animations[1].name"), "the inspector goes with it");
}

#[test]
fn a_call_is_about_the_graph_just_opened_before_its_page_is_drawn() {
    let t = Temp::new("front");
    let (mut app, mut api) = open(&t);
    let e = api.call(&mut app, m::CLIP_VIEW, json!({ "clip": 0 })).unwrap_err();
    assert!(e.message.contains("no animation graph is shown yet"), "{e}");
    let opened = call(&mut api, &mut app, m::TAG_OPEN, json!({ "tag": GRAPH }));
    assert_eq!(opened["tab"], "animation");
    // No frame was drawn between the two.
    let shown = call(&mut api, &mut app, m::CLIP_VIEW, json!({ "clip": 1 }));
    assert_eq!(shown["clip"]["index"], json!(1));

    let t = Temp::new("front-do");
    let (mut app, mut api) = open(&t);
    call(&mut api, &mut app, m::TAG_OPEN, json!({ "tag": GRAPH }));
    if let Err(e) = api.call(&mut app, m::CLIP_DO, json!({ "do": "key" })) {
        assert!(!e.message.contains("no animation graph is shown yet"), "{e}");
    }
}

#[test]
fn the_graph_and_the_table_come_in_front_when_asked() {
    let t = Temp::new("page");
    let (mut app, mut api) = open(&t);
    assert_eq!(call(&mut api, &mut app, m::CLIP_VIEW, json!({ "tag": GRAPH }))["page"], "clip");
    for page in ["graph", "table"] {
        assert_eq!(call(&mut api, &mut app, m::CLIP_VIEW, json!({ "page": page }))["page"], page);
    }
    assert_eq!(call(&mut api, &mut app, m::CLIP_VIEW, json!({}))["page"], "table", "nothing said leaves it");
    let e = api.call(&mut app, m::CLIP_VIEW, json!({ "page": "curves" })).unwrap_err();
    assert!(e.message.starts_with("page"), "{e}");
}

#[test]
fn a_clip_of_the_same_graph_is_taken_for_the_body_shown() {
    let t = Temp::new("from");
    let (mut app, mut api) = open(&t);
    let doc = call(&mut api, &mut app, m::CLIP_VIEW, json!({ "tag": GRAPH, "clip": 0 }))["doc"].clone();
    let made = call(&mut api, &mut app, m::CLIP_DO, json!({ "do": "from", "doc": doc }));
    assert_ne!(made["doc"], doc, "a clip of its own");
    assert_eq!(call(&mut api, &mut app, m::CLIP_VIEW, json!({}))["new"], json!(true));
}
