//! `anim.clip.*` on the invented two-bone graphs: `read_tests::read_map`
//! (no model uses the graph) and `tests::anim_map` (a biped's model rests
//! the arm at x = 1).

use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::{Api, Reply};
use crate::app::{Action, tag_tests};

const GRAPH: &str = r"jmad:invented\stickman";
const IDLE: &str = "combat:idle";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-animclip-{tag}-{}", std::process::id()));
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

fn open(t: &Temp, map: Vec<u8>) -> (App, Api) {
    let (mut app, ..) =
        tag_tests::app_with_registry(&t.0, map, tags::registry::Registry::builtin());
    app.dispatch(Action::SetAllowGrowth(true));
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

/// A new document whose arm is moved to each `(frame, place)`.
fn doc(api: &mut Api, app: &mut App, name: &str, frames: usize, arm: &[(usize, [f32; 3])]) -> u64 {
    let new = json!({"tag": GRAPH, "name": name, "frames": frames});
    let doc = call(api, app, m::ANIM_NEW, new)["doc"].as_u64().unwrap();
    for (frame, place) in arm {
        let key = json!({"doc": doc, "node": "arm", "channel": "translation", "frame": frame, "value": place});
        call(api, app, m::ANIM_KEY, key);
    }
    doc
}

fn arm(app: &App, doc: u64, frame: f32) -> [f32; 3] {
    app.anim_doc(doc).unwrap().sample(frame).nodes[1].translation
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
}

#[test]
fn a_clip_edit_is_one_step_and_brings_its_events_along() {
    let t = Temp::new("edit");
    let (mut app, mut api) = open(&t, super::read_tests::read_map());
    for frame in [1, 4] {
        let event =
            json!([{"do": "add_event", "clip": IDLE, "frame": frame, "event": "left_foot"}]);
        call(
            &mut api,
            &mut app,
            m::ANIM_GRAPH_EDIT,
            json!({"tag": GRAPH, "edits": event}),
        );
    }
    let read = json!({"tag": GRAPH, "animation": IDLE});
    let doc = call(&mut api, &mut app, m::ANIM_READ, read)["doc"]
        .as_u64()
        .unwrap();
    let before = arm(&app, doc, 4.0);

    let edits = json!([{"do": "cut", "from": 0, "to": 1}, {"do": "insert", "at": 3, "frames": 1}]);
    let done = call(
        &mut api,
        &mut app,
        m::ANIM_CLIP_EDIT,
        json!({"doc": doc, "edits": edits}),
    );
    assert_eq!(
        (&done["changed"], &done["frames"]),
        (&json!(true), &json!(5))
    );
    assert_eq!(done["done"].as_array().unwrap().len(), 2);
    assert!(close(arm(&app, doc, 2.0), before));
    assert_eq!(app.anim_doc_info(doc).unwrap().frames, 5);

    // One event was cut out, and the other plays with its pose.
    let follow = done["graph_edits"].clone();
    assert_eq!(follow.as_array().unwrap().len(), 2, "{follow}");
    call(
        &mut api,
        &mut app,
        m::ANIM_GRAPH_EDIT,
        json!({"tag": GRAPH, "edits": follow}),
    );
    let clip = call(
        &mut api,
        &mut app,
        m::ANIM_GRAPH_CLIP,
        json!({"tag": GRAPH, "clip": IDLE}),
    );
    let events = clip["events"].as_array().unwrap();
    assert_eq!(
        (events.len(), &events[0]["frame"]),
        (1, &json!(2)),
        "{clip}"
    );

    let tag = app.anim_doc_tag(doc).unwrap();
    assert!(app.anim_undo_in(tag));
    assert_eq!(
        (
            app.anim_doc(doc).unwrap().frames(),
            app.anim_doc_info(doc).unwrap().frames
        ),
        (6, 6)
    );
}

#[test]
fn a_bad_clip_edit_says_why_and_changes_nothing() {
    let t = Temp::new("bad");
    let (mut app, mut api) = open(&t, super::read_tests::read_map());
    let doc = doc(
        &mut api,
        &mut app,
        "wave",
        10,
        &[(0, [1.0, 0.0, 0.0]), (9, [2.0, 0.0, 0.0])],
    );
    let revision = app.anim_doc(doc).unwrap().revision();
    for (edits, want) in [
        (json!([{"do": "fly"}]), code::INVALID_PARAMS),
        (json!([{"do": "cut", "from": 1}]), code::INVALID_PARAMS),
        (json!([]), code::INVALID_PARAMS),
        (
            json!([{"do": "reverse"}, {"do": "cut", "from": 5, "to": 10}]),
            code::REFUSED,
        ),
        // No model of the map uses the graph.
        (json!([{"do": "mirror"}]), code::REFUSED),
    ] {
        let e = refused(api.call(
            &mut app,
            m::ANIM_CLIP_EDIT,
            json!({"doc": doc, "edits": edits}),
        ));
        assert_eq!(e.code, want, "{edits}: {e}");
    }
    let clip = app.anim_doc(doc).unwrap();
    assert_eq!((clip.revision(), clip.frames()), (revision, 10));
}

#[test]
fn a_mirror_uses_the_rest_of_the_model_that_wears_the_graph() {
    let t = Temp::new("mirror");
    let (mut app, mut api) = open(&t, super::tests::anim_map(true));
    let doc = doc(
        &mut api,
        &mut app,
        "wave",
        10,
        &[(0, [1.0, 0.5, 0.0]), (9, [1.0, 0.0, 0.25])],
    );
    call(
        &mut api,
        &mut app,
        m::ANIM_CLIP_EDIT,
        json!({"doc": doc, "edits": [{"do": "mirror"}]}),
    );
    assert!(
        close(arm(&app, doc, 0.0), [1.0, -0.5, 0.0]),
        "{:?}",
        arm(&app, doc, 0.0)
    );
    assert!(close(arm(&app, doc, 9.0), [1.0, 0.0, 0.25]));
    let lock = json!({"doc": doc, "edits": [{"do": "foot_lock"}]});
    let e = refused(api.call(&mut app, m::ANIM_CLIP_EDIT, lock));
    assert!(e.message.contains("foot"), "{e}");
}

#[test]
fn a_layer_plays_over_the_document_until_it_is_flattened() {
    let t = Temp::new("layers");
    let (mut app, mut api) = open(&t, super::tests::anim_map(true));
    let under = doc(&mut api, &mut app, "under", 10, &[]);
    let over = doc(&mut api, &mut app, "over", 10, &[(0, [2.0, 0.0, 0.0])]);
    let layers =
        |api: &mut Api, app: &mut App, params: Value| call(api, app, m::ANIM_CLIP_LAYERS, params);

    let add = json!({"doc": under, "op": "add", "from_doc": over, "how": "replace", "weight": 0.5});
    let all = layers(&mut api, &mut app, add);
    assert_eq!(
        (&all["changed"], &all["layers"][0]["name"]),
        (&json!(true), &json!("over"))
    );
    // Half of the way from the model's rest, x = 1.
    assert!(close(arm(&app, under, 3.0), [1.5, 0.0, 0.0]));

    let weight = json!({"keys": [{"at": 0, "value": 0}, {"at": 8, "value": 1}]});
    layers(
        &mut api,
        &mut app,
        json!({"doc": under, "op": "set", "layer": "over", "weight": weight}),
    );
    assert!(close(arm(&app, under, 2.0), [1.25, 0.0, 0.0]));
    layers(
        &mut api,
        &mut app,
        json!({"doc": under, "op": "set", "layer": 0, "on": false}),
    );
    assert!(close(arm(&app, under, 8.0), [1.0, 0.0, 0.0]));
    layers(
        &mut api,
        &mut app,
        json!({"doc": under, "op": "set", "layer": 0, "on": true}),
    );

    let flat = layers(&mut api, &mut app, json!({"doc": under, "op": "flatten"}));
    assert_eq!(flat["layers"], json!([]));
    assert!(close(arm(&app, under, 2.0), [1.25, 0.0, 0.0]));
    let tag = app.anim_doc_tag(under).unwrap();
    assert!(app.anim_undo_in(tag));
    assert_eq!(
        layers(&mut api, &mut app, json!({"doc": under}))["layers"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    for (params, want) in [
        (
            json!({"doc": under, "op": "set", "layer": "none"}),
            code::INVALID_PARAMS,
        ),
        (json!({"doc": under, "op": "add"}), code::INVALID_PARAMS),
        (
            json!({"doc": under, "op": "set", "layer": 0, "weight": 2}),
            code::REFUSED,
        ),
    ] {
        let e = refused(api.call(&mut app, m::ANIM_CLIP_LAYERS, params.clone()));
        assert_eq!(e.code, want, "{params}: {e}");
    }
}

/// The timeline runs over the document as it is edited, not the clip it
/// was read from, and the head stays inside it.
#[test]
fn the_timeline_follows_a_trim() {
    use crate::app::anim::Transport;
    let t = Temp::new("timeline");
    let (mut app, mut api) = open(&t, super::read_tests::read_map());
    let tag = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"jmad").unwrap().id;
    let source = app.anim_info(tag).unwrap().animations[0].clone();
    let doc = app.anim_open(tag, 0).unwrap();
    let mut head = Transport { frame: 1000.0, playing: true, ..Transport::default() };
    assert_eq!(app.anim_timeline(None, &source, &mut head), source.frames);
    assert_eq!(head.frame, (source.frames - 1) as f32);
    let trim = json!({"doc": doc, "edits": [{"do": "trim", "from": 0, "to": 1}]});
    call(&mut api, &mut app, m::ANIM_CLIP_EDIT, trim);
    assert_eq!(app.anim_timeline(Some(doc), &source, &mut head), 2);
    assert_eq!((head.frame, head.playing), (1.0, true));
}

/// The arm is brought over the body by turning the body, then the body is
/// limited to less than that.
#[test]
fn a_bone_reaches_and_a_limit_holds_it_back() {
    let t = Temp::new("reach");
    let (mut app, mut api) = open(&t, super::tests::anim_map(true));
    let doc = doc(&mut api, &mut app, "point", 12, &[]);
    let reach = json!({"do": "reach", "bone": "arm", "start": "body", "at": [0, 0, 1], "from": 4, "to": 8, "ease": 0});
    let done = call(&mut api, &mut app, m::ANIM_CLIP_EDIT, json!({"doc": doc, "edits": [reach]}));
    assert_eq!(done["done"], json!(["Reach with arm over frames 4 to 8"]));
    let node = |api: &mut Api, app: &mut App| {
        call(api, app, m::ANIM_NODES, json!({"doc": doc}))["nodes"][0].clone()
    };
    assert_eq!(node(&mut api, &mut app)["limit"], Value::Null);
    let limit = json!({"kind": "hinge", "axis": [0.0, 1.0, 0.0], "range": [-30.0, 30.0]});
    let edits = json!([{"do": "limit", "bone": "body", "limit": limit}, {"do": "keep_limits"}]);
    let done = call(&mut api, &mut app, m::ANIM_CLIP_EDIT, json!({"doc": doc, "edits": edits}));
    assert_eq!(done["done"], json!(["Limit body", "Bring 1 joints inside their limits"]));
    assert_eq!(node(&mut api, &mut app)["limit"], limit);
    // Now the reach comes short, by the distance across 60 degrees.
    let done = call(&mut api, &mut app, m::ANIM_CLIP_EDIT, json!({"doc": doc, "edits": [reach]}));
    assert_eq!(done["done"], json!(["Reach with arm over frames 4 to 8, 1.000 short at most"]));
    let bad = json!({"do": "limit", "bone": "body", "limit": {"kind": "cone", "swing": 400, "twist": [0, 0]}});
    let e = refused(api.call(&mut app, m::ANIM_CLIP_EDIT, json!({"doc": doc, "edits": [bad]})));
    assert_eq!(e.code, code::REFUSED);
    let bad = json!({"do": "limit", "bone": "body", "limit": {"kind": "slide"}});
    let e = refused(api.call(&mut app, m::ANIM_CLIP_EDIT, json!({"doc": doc, "edits": [bad]})));
    assert_eq!(e.code, code::INVALID_PARAMS);
}
