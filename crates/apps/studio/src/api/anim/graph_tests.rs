//! `anim.graph.*` on the invented two-bone graph of `read_tests`: its two
//! clips are states of `combat:any:any`, whose lists are full.

use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::read_tests::read_map;
use crate::App;
use crate::api::{Api, Reply};
use crate::app::{Action, tag_tests};

const GRAPH: &str = r"jmad:invented\stickman";
const IDLE: &str = "combat:idle";
const ARM_OVER: &str = "combat:arm_over";
const SET: &str = "combat:any:any";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-animgraph-{tag}-{}", std::process::id()));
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
    let (mut app, ..) =
        tag_tests::app_with_registry(&t.0, read_map(), tags::registry::Registry::builtin());
    app.dispatch(Action::SetAllowGrowth(false));
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn refused(r: Reply) -> agent_proto::RpcError {
    match r {
        Ok(v) => panic!("expected an error, got {v}"),
        Err(e) => e,
    }
}

fn edit(edits: Value) -> Value {
    json!({"tag": GRAPH, "edits": edits})
}

/// The clip each state of [`SET`] plays, by name.
fn states(api: &mut Api, app: &mut App) -> Vec<(String, String)> {
    let set = call(api, app, m::ANIM_GRAPH, json!({"tag": GRAPH, "set": SET}));
    let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    set["states"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (word(&s["name"]), word(&s["clip"]["name"])))
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

#[test]
fn a_graph_is_read_as_its_sets_and_what_each_plays() {
    let t = Temp::new("graph-read");
    let (mut app, mut api) = open(&t);
    let all = call(
        &mut api,
        &mut app,
        m::ANIM_GRAPH,
        json!({"tag": GRAPH, "clips": true}),
    );
    let set = all["sets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["set"] == SET)
        .unwrap();
    assert_eq!(set["states"], 2, "{all}");
    assert_eq!(
        (&all["clip_count"], &all["clips"][0]["name"]),
        (&json!(2), &json!(IDLE))
    );
    assert_eq!((&all["problems"], &all["unused"]), (&json!([]), &json!([])));
    assert_eq!(
        states(&mut api, &mut app),
        pairs(&[("idle", IDLE), ("arm_over", ARM_OVER)])
    );
    let e = refused(api.call(
        &mut app,
        m::ANIM_GRAPH,
        json!({"tag": GRAPH, "set": "combat:rifle:br"}),
    ));
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(
        e.message.contains(SET),
        "it says which there are: {}",
        e.message
    );

    let found = json!({"tag": GRAPH, "set": "combat:rifle:br", "state": "idle"});
    let found = call(&mut api, &mut app, m::ANIM_GRAPH_FIND, found);
    assert_eq!(
        (&found["found"]["set"], &found["found"]["clip"]["name"]),
        (&json!(SET), &json!(IDLE))
    );
    assert_eq!(found["tried"].as_array().unwrap().len(), 8);
    let none = json!({"tag": GRAPH, "set": "combat:rifle:br", "overlay": "idle"});
    assert_eq!(
        call(&mut api, &mut app, m::ANIM_GRAPH_FIND, none)["found"],
        Value::Null
    );

    let clip = call(
        &mut api,
        &mut app,
        m::ANIM_GRAPH_CLIP,
        json!({"tag": GRAPH, "clip": IDLE}),
    );
    assert_eq!(
        (&clip["index"], &clip["frames"], &clip["type"]),
        (&json!(0), &json!(6), &json!("base"))
    );
    assert_eq!(clip["uses"][0]["words"], "combat:any:any idle");
}

#[test]
fn an_edit_is_one_undo_step_of_the_tag() {
    let t = Temp::new("graph-edit");
    let (mut app, mut api) = open(&t);
    let done = call(
        &mut api,
        &mut app,
        m::ANIM_GRAPH_EDIT,
        edit(json!([
            {"do": "play", "at": {"set": SET, "state": "idle"}, "clip": ARM_OVER},
            {"do": "rename", "at": {"set": SET, "state": "arm_over"}, "name": "go"},
            {"do": "loop_from", "clip": IDLE, "frame": 2},
        ])),
    );
    assert_eq!(done["done"].as_array().unwrap().len(), 3);
    assert_eq!(done["done"][0], "combat:any:any idle plays combat:arm_over");
    // The game searches states by name, and a shorter one comes first.
    assert_eq!(
        states(&mut api, &mut app),
        pairs(&[("go", ARM_OVER), ("idle", ARM_OVER)])
    );
    let clip = |api: &mut Api, app: &mut App| {
        call(
            api,
            app,
            m::ANIM_GRAPH_CLIP,
            json!({"tag": GRAPH, "clip": IDLE}),
        )
    };
    assert_eq!(clip(&mut api, &mut app)["loop_from"], 2);
    app.dispatch(Action::Undo);
    assert_eq!(
        states(&mut api, &mut app),
        pairs(&[("idle", IDLE), ("arm_over", ARM_OVER)])
    );
    assert_eq!(clip(&mut api, &mut app)["loop_from"], 0);
}

#[test]
fn a_batch_with_a_bad_edit_changes_nothing() {
    let t = Temp::new("graph-batch");
    let (mut app, mut api) = open(&t);
    let bad = refused(api.call(
        &mut app,
        m::ANIM_GRAPH_EDIT,
        edit(json!([
            {"do": "play", "at": {"set": SET, "state": "idle"}, "clip": ARM_OVER},
            {"do": "add_event", "clip": IDLE, "frame": 6, "event": "left_foot"},
        ])),
    ));
    assert_eq!(
        (bad.code, bad.message.as_str()),
        (
            code::REFUSED,
            "edit 1: combat:idle has frames 0 to 5, not 6"
        )
    );
    assert_eq!(
        states(&mut api, &mut app),
        pairs(&[("idle", IDLE), ("arm_over", ARM_OVER)])
    );
    for edits in [
        json!([{"do": "fly"}]),
        json!([{"do": "remove", "at": {"set": SET, "stat": "idle"}}]),
        json!(3),
    ] {
        assert_eq!(
            refused(api.call(&mut app, m::ANIM_GRAPH_EDIT, edit(edits))).code,
            code::INVALID_PARAMS
        );
    }
    let other = json!({"tag": "scnr", "edits": [{"do": "remove", "at": {"set": SET}}]});
    assert!(
        refused(api.call(&mut app, m::ANIM_GRAPH_EDIT, other))
            .message
            .contains("not an animation graph")
    );
}

/// A state is added in the room a removed one leaves; past it the list
/// grows only with map growth on.
#[test]
fn a_state_is_added_where_there_is_room() {
    let t = Temp::new("graph-add");
    let (mut app, mut api) = open(&t);
    let swim = json!({"do": "add_state", "set": SET, "name": "swim", "clip": IDLE});
    refused(api.call(&mut app, m::ANIM_GRAPH_EDIT, edit(json!([swim]))));
    let swap = json!([{"do": "remove", "at": {"set": SET, "state": "arm_over"}}, swim]);
    call(&mut api, &mut app, m::ANIM_GRAPH_EDIT, edit(swap));
    let mut now = states(&mut api, &mut app);
    now.sort();
    assert_eq!(now, pairs(&[("idle", IDLE), ("swim", IDLE)]));
    app.dispatch(Action::SetAllowGrowth(true));
    let more = json!([{"do": "add_state", "set": SET, "name": "crawl", "clip": 1}]);
    call(&mut api, &mut app, m::ANIM_GRAPH_EDIT, edit(more));
    assert_eq!(states(&mut api, &mut app).len(), 3);
    // A new set's lists grow inside the ones that grew for it.
    let new = json!([{"do": "add_state", "set": "sprint:any:any", "name": "idle", "clip": 0}]);
    call(&mut api, &mut app, m::ANIM_GRAPH_EDIT, edit(new));
    let sets = |api: &mut Api, app: &mut App| {
        call(api, app, m::ANIM_GRAPH, json!({"tag": GRAPH}))["sets"].to_string()
    };
    assert!(sets(&mut api, &mut app).contains("sprint"));
    assert_eq!(app.shown_tags().grown_trees().len(), 1, "saved in one piece");
    app.dispatch(Action::Undo);
    assert!(!sets(&mut api, &mut app).contains("sprint"));
}

/// A set with a transition, whose arrivals are a list in a list, is copied
/// beside itself and into a mode the graph did not have. The copies are
/// their own.
#[test]
fn a_set_is_copied_with_its_transitions() {
    let t = Temp::new("graph-copy-set");
    let (mut app, mut api) = open(&t);
    app.dispatch(Action::SetAllowGrowth(true));
    let steps = json!([
        {"do": "add_transition", "set": SET, "from": "idle", "to": "combat:arm_over", "clip": ARM_OVER},
        {"do": "copy_set", "set": SET, "to": "combat:any:br"},
        {"do": "copy_set", "set": SET, "to": "crouch:any:br"},
    ]);
    call(&mut api, &mut app, m::ANIM_GRAPH_EDIT, edit(steps));
    let tag = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"jmad").unwrap().id;
    let set = |app: &App, name: &str| {
        let g = app.anim_graph(tag).unwrap();
        let mut set = g.set(&name.parse().unwrap()).unwrap_or_else(|| panic!("no {name}")).1.clone();
        set.name = String::new();
        set
    };
    let source = set(&app, SET);
    assert_eq!(source.transitions[0].to.len(), 1);
    assert_eq!(set(&app, "combat:any:br"), source);
    assert_eq!(set(&app, "crouch:any:br"), source);
    let away = json!([{"do": "remove", "at": {"set": "combat:any:br", "state": "idle", "to": "combat:arm_over"}}]);
    call(&mut api, &mut app, m::ANIM_GRAPH_EDIT, edit(away));
    assert_ne!(set(&app, "combat:any:br"), source);
    assert_eq!(set(&app, SET), source, "the set it was copied from keeps its own");
}

/// `anim.read` and the window behind it show the draft, not the map as it
/// was opened, and follow an undo back.
#[test]
fn the_animation_view_reads_the_edited_graph() {
    let t = Temp::new("graph-view");
    let (mut app, mut api) = open(&t);
    app.dispatch(Action::SetAllowGrowth(true));
    let events = |api: &mut Api, app: &mut App| {
        call(api, app, m::ANIM_LIST, json!({"tag": GRAPH}));
        call(api, app, m::ANIM_READ, json!({"tag": GRAPH, "animation": IDLE}))["events"]["frame"].clone()
    };
    assert_eq!(events(&mut api, &mut app), 0);
    let tag = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"jmad").unwrap().id;
    let first = app.anim_graph_key(tag);
    let step = json!([{"do": "add_event", "clip": IDLE, "frame": 3, "event": "left_foot"}]);
    call(&mut api, &mut app, m::ANIM_GRAPH_EDIT, edit(step));
    assert_ne!(app.anim_graph_key(tag), first, "the window reads it again");
    assert_eq!(events(&mut api, &mut app), 1);
    // A document of the graph is still its document.
    let doc = app.anim_opened(tag, 0).expect("reading a clip opened it");
    assert_eq!(app.anim_doc_tag(doc).unwrap(), tag);
    app.dispatch(Action::Undo);
    assert_eq!(events(&mut api, &mut app), 0);
}

/// A graph edit leaves the view on what it showed, an open draft or a clip
/// of the graph; another graph does not take it over.
#[test]
fn a_graph_edit_keeps_the_clip_on_screen() {
    use crate::app::anim::view::{Clip, Shown};
    let t = Temp::new("graph-keep");
    let (mut app, mut api) = open(&t);
    app.dispatch(Action::SetAllowGrowth(true));
    let new = json!({"tag": GRAPH, "name": "draft", "frames": 12});
    let doc = call(&mut api, &mut app, m::ANIM_NEW, new)["doc"].as_u64().unwrap();
    let tag = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"jmad").unwrap().id;
    let (key, info) = (app.anim_graph_key(tag), app.anim_info(tag).unwrap());
    let step = json!([{"do": "add_event", "clip": IDLE, "frame": 3, "event": "left_foot"}]);
    call(&mut api, &mut app, m::ANIM_GRAPH_EDIT, edit(step));
    let (after_key, after) = (app.anim_graph_key(tag), app.anim_info(tag).unwrap());
    assert_ne!(key, after_key);
    for clip in [Clip::Draft(doc), Clip::Retail(0)] {
        let shown = Shown { clip, model: 0, base: None };
        assert_eq!(app.anim_still_shown((&key, &info), (&after_key, &after), shown), Some(shown));
        let other = app.anim_graph_key(map::TagId::NULL);
        assert_eq!(app.anim_still_shown((&key, &info), (&other, &after), shown), None);
    }
    let gone = Shown { clip: Clip::Draft(doc + 50), model: 0, base: None };
    assert_eq!(app.anim_still_shown((&key, &info), (&after_key, &after), gone), None);
}
