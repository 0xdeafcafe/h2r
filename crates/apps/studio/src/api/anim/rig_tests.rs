//! `anim.nodes`, `anim.key_pose` and `anim.keys` on the invented two-bone
//! graphs: `read_tests::read_map` (no model uses the graph) and
//! `tests::anim_map` (a biped's model rests the arm at x = 1).

use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::anim_keys::Kind;

use crate::api::{Api, Reply};
use crate::app::tag_tests;

const GRAPH: &str = r"jmad:invented\stickman";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-animrig-{tag}-{}", std::process::id()));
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

fn open(t: &Temp, map: Vec<u8>) -> (crate::App, Api) {
    let (app, ..) = tag_tests::app_with_registry(&t.0, map, tag_tests::registry());
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut crate::App, method: &str, params: Value) -> Value {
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

fn new_doc(api: &mut Api, app: &mut crate::App, frames: usize) -> u64 {
    call(
        api,
        app,
        m::ANIM_NEW,
        json!({"tag": GRAPH, "name": "rig", "frames": frames}),
    )["doc"]
        .as_u64()
        .unwrap()
}

fn key(api: &mut Api, app: &mut crate::App, doc: u64, channel: &str, frame: usize, value: Value) {
    call(
        api,
        app,
        m::ANIM_KEY,
        json!({"doc": doc, "node": "arm", "channel": channel, "frame": frame, "value": value}),
    );
}

fn frames(app: &crate::App, doc: u64, node: usize, kind: Kind) -> Vec<usize> {
    app.anim_doc(doc)
        .unwrap()
        .keys(node, kind)
        .iter()
        .map(|k| k.frame)
        .collect()
}

#[test]
fn the_skeleton_is_a_searchable_tree_with_key_counts() {
    let t = Temp::new("nodes");
    let (mut app, mut api) = open(&t, super::super::read_tests::read_map());
    let doc = new_doc(&mut api, &mut app, 6);
    let all = call(&mut api, &mut app, m::ANIM_NODES, json!({"doc": doc}));
    assert_eq!(all["total"], 2);
    let rows = all["nodes"].as_array().unwrap();
    assert_eq!(rows[0]["label"], "body");
    assert_eq!(rows[0]["children"], true);
    assert_eq!(
        (rows[1]["label"].clone(), rows[1]["depth"].clone()),
        (json!("arm"), json!(1))
    );

    let found = call(
        &mut api,
        &mut app,
        m::ANIM_NODES,
        json!({"doc": doc, "query": "ARM"}),
    );
    let found = found["nodes"].as_array().unwrap();
    assert_eq!(found.len(), 2, "the match and its parent");
    assert_eq!(found[0]["matched"], false);
    assert_eq!(found[1]["matched"], true);

    let moving = json!({"doc": doc, "filter": "moving"});
    assert_eq!(
        call(&mut api, &mut app, m::ANIM_NODES, moving.clone())["nodes"],
        json!([])
    );
    key(&mut api, &mut app, doc, "translation", 0, json!([1, 0, 0]));
    key(&mut api, &mut app, doc, "translation", 5, json!([2, 0, 0]));
    let moving = call(&mut api, &mut app, m::ANIM_NODES, moving);
    assert_eq!(moving["nodes"][1]["keys"]["translation"], 2);

    let bad = refused(api.call(
        &mut app,
        m::ANIM_NODES,
        json!({"doc": doc, "filter": "loud"}),
    ));
    assert_eq!(bad.code, code::INVALID_PARAMS);
}

#[test]
fn key_pose_pins_keyed_values_and_rests_unkeyed_ones_in_one_step() {
    let t = Temp::new("key-pose");
    let (mut app, mut api) = open(&t, super::super::tests::anim_map(true));
    let doc = new_doc(&mut api, &mut app, 6);
    key(&mut api, &mut app, doc, "rotation", 0, json!([0, 0, 0, 1]));
    let half = std::f32::consts::FRAC_PI_4;
    key(
        &mut api,
        &mut app,
        doc,
        "rotation",
        4,
        json!([0, 0, half.sin(), half.cos()]),
    );
    let revision = app.anim_doc(doc).unwrap().revision();

    let keyed = call(
        &mut api,
        &mut app,
        m::ANIM_KEY_POSE,
        json!({"doc": doc, "frame": 2, "nodes": ["arm"]}),
    );
    assert_eq!(keyed["keys"], 3);
    assert_ne!(
        keyed["rest"],
        Value::Null,
        "the biped's model rested the arm"
    );
    let clip = app.anim_doc(doc).unwrap();
    // The interpolated turn at frame 2 is pinned: the curve does not move.
    let pinned = clip.key(1, Kind::Rotation, 2).unwrap().value;
    let expected = (half * 0.5).sin();
    assert!((pinned[2] - expected).abs() < 1e-4, "{pinned:?}");
    // The arm's unkeyed translation takes the model's rest, x = 1.
    let rest = clip.key(1, Kind::Translation, 2).unwrap().value;
    assert!(
        (rest[0] - 1.0).abs() < 1e-6 && rest[1].abs() < 1e-6,
        "{rest:?}"
    );
    assert_eq!(clip.key(1, Kind::Scale, 2).unwrap().value[0], 1.0);
    assert!(
        clip.keys(0, Kind::Rotation).is_empty(),
        "only the listed node"
    );

    let doc_mut = app.anim_doc_mut(doc).unwrap();
    assert!(doc_mut.undo());
    assert!(doc_mut.key(1, Kind::Translation, 2).is_none());
    assert!(doc_mut.key(1, Kind::Rotation, 2).is_none());
    assert!(doc_mut.revision() > revision);

    for params in [
        json!({"doc": doc, "frame": 6}),
        json!({"doc": doc, "frame": 0, "nodes": ["tail"]}),
        json!({"doc": doc, "frame": 0, "channels": ["shear"]}),
        json!({"doc": doc, "frame": 0, "channels": []}),
    ] {
        let error = refused(api.call(&mut app, m::ANIM_KEY_POSE, params.clone()));
        assert!(
            matches!(error.code, code::INVALID_PARAMS | code::REFUSED),
            "{params}: {error}"
        );
    }
}

#[test]
fn range_edits_shift_copy_and_delete_and_refuse_leaving_the_clip() {
    let t = Temp::new("keys");
    let (mut app, mut api) = open(&t, super::super::read_tests::read_map());
    let doc = new_doc(&mut api, &mut app, 10);
    for frame in [0, 2, 4] {
        key(
            &mut api,
            &mut app,
            doc,
            "translation",
            frame,
            json!([frame, 0, 0]),
        );
        key(&mut api, &mut app, doc, "scale", frame, json!([1]));
    }
    let edit =
        |api: &mut Api, app: &mut crate::App, params: Value| call(api, app, m::ANIM_KEYS, params);
    let shifted = edit(
        &mut api,
        &mut app,
        json!({"doc": doc, "op": "shift", "from": 2, "to": 4, "by": 3, "channels": ["translation"]}),
    );
    assert_eq!(shifted["changed"], 2);
    assert_eq!(frames(&app, doc, 1, Kind::Translation), [0, 5, 7]);
    assert_eq!(
        frames(&app, doc, 1, Kind::Scale),
        [0, 2, 4],
        "only the listed channel"
    );

    let copied = edit(
        &mut api,
        &mut app,
        json!({"doc": doc, "op": "copy", "from": 0, "at": 9, "nodes": [1]}),
    );
    assert_eq!(copied["changed"], 2);
    assert_eq!(frames(&app, doc, 1, Kind::Translation), [0, 5, 7, 9]);
    assert_eq!(frames(&app, doc, 1, Kind::Scale), [0, 2, 4, 9]);

    let revision = app.anim_doc(doc).unwrap().revision();
    for params in [
        json!({"doc": doc, "op": "shift", "from": 7, "to": 9, "by": 1}),
        json!({"doc": doc, "op": "shift", "from": 0, "by": -1}),
        json!({"doc": doc, "op": "copy", "from": 0, "to": 4, "at": 8}),
        json!({"doc": doc, "op": "delete", "from": 0, "by": 2}),
        json!({"doc": doc, "op": "squash", "from": 0}),
        json!({"doc": doc, "op": "delete", "from": 4, "to": 2}),
    ] {
        let error = refused(api.call(&mut app, m::ANIM_KEYS, params.clone()));
        assert_eq!(error.code, code::INVALID_PARAMS, "{params}: {error}");
    }
    assert_eq!(app.anim_doc(doc).unwrap().revision(), revision);

    let deleted = edit(
        &mut api,
        &mut app,
        json!({"doc": doc, "op": "delete", "from": 5, "to": 9}),
    );
    assert_eq!(deleted["changed"], 4);
    assert_eq!(frames(&app, doc, 1, Kind::Translation), [0]);
    assert_eq!(frames(&app, doc, 1, Kind::Scale), [0, 2, 4]);
    let doc_mut = app.anim_doc_mut(doc).unwrap();
    assert!(doc_mut.undo(), "the delete is one step across both tracks");
    assert_eq!(doc_mut.keys(1, Kind::Scale).len(), 4);
    assert_eq!(doc_mut.keys(1, Kind::Translation).len(), 4);
}
