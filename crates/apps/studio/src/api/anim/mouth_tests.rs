//! `anim.mouth.*` on the invented biped (`tests::anim_map`): two bones and
//! no `talk`, so it has no mouth until one is posed. The arm rests at
//! x = 1. Lines are tested beside their sounds (`tests/sound_edit_tests.rs`,
//! `lipsync/tests.rs`).

use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::Api;
use crate::app::{Action, tag_tests};

const GRAPH: &str = r"jmad:invented\stickman";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-animmouth-{tag}-{}", std::process::id()));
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
    let map = super::tests::anim_map(true);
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

/// A one-frame pose with the arm at `place`, kept as `shape`.
fn keep(api: &mut Api, app: &mut App, shape: &str, place: [f32; 3]) -> Value {
    let new = json!({"tag": GRAPH, "name": "pose", "frames": 1});
    let doc = call(api, app, m::ANIM_NEW, new)["doc"].clone();
    let key =
        json!({"doc": doc, "node": "arm", "channel": "translation", "frame": 0, "value": place});
    call(api, app, m::ANIM_KEY, key);
    let set = json!({"shape": shape, "doc": doc});
    call(
        api,
        app,
        m::ANIM_MOUTH_SHAPES,
        json!({"tag": GRAPH, "set": set}),
    )
}

/// The character's mouth opened by raising the arm.
pub(crate) fn open_shape(api: &mut Api, app: &mut App) {
    keep(api, app, "open", [1.0, 0.0, 1.0]);
}

fn row(answer: &Value, shape: &str) -> Value {
    let rows = answer["shapes"].as_array().unwrap();
    rows.iter().find(|r| r["shape"] == shape).unwrap().clone()
}

fn arm(app: &App, doc: &Value, frame: f32) -> [f32; 3] {
    let doc = app.anim_doc(doc.as_u64().unwrap()).unwrap();
    doc.sample(frame).nodes[1].translation
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
}

#[test]
fn a_pose_is_kept_as_a_shape_and_changed_in_one_step() {
    let t = Temp::new("shape");
    let (mut app, mut api) = open(&t);
    let none = call(
        &mut api,
        &mut app,
        m::ANIM_MOUTH_SHAPES,
        json!({"tag": GRAPH}),
    );
    assert_eq!(none["shapes"].as_array().unwrap().len(), 5);
    assert_eq!(row(&none, "open")["from"], "none");
    assert_eq!(row(&none, "wide")["jaw"], 0.3);

    let made = keep(&mut api, &mut app, "wide", [1.0, 0.5, 0.0]);
    let wide = row(&made, "wide");
    assert_eq!(wide["from"], "draft");
    assert_eq!(wide["doc"], made["set"]);
    assert_eq!(wide["action"], "mouth_wide");
    assert_eq!(wide["bones"], json!(["arm"]));
    // What is kept is the change from rest.
    assert!(close(arm(&app, &made["set"], 0.0), [0.0, 0.5, 0.0]));

    // The same clip takes the next pose, and gives it back.
    let again = keep(&mut api, &mut app, "wide", [1.0, 0.0, 0.25]);
    assert_eq!(again["set"], made["set"]);
    assert!(close(arm(&app, &made["set"], 0.0), [0.0, 0.0, 0.25]));
    let doc = made["set"].as_u64().unwrap();
    assert!(app.anim_doc_mut(doc).unwrap().undo());
    assert!(close(arm(&app, &made["set"], 0.0), [0.0, 0.5, 0.0]));
    assert!(!app.anim_doc(doc).unwrap().can_undo());
}

#[test]
fn a_face_at_rest_or_a_wrong_shape_is_refused() {
    let t = Temp::new("refuse");
    let (mut app, mut api) = open(&t);
    let new = json!({"tag": GRAPH, "name": "pose", "frames": 1});
    let doc = call(&mut api, &mut app, m::ANIM_NEW, new)["doc"].clone();
    let mut said = |set: Value| {
        let params = json!({"tag": GRAPH, "set": set});
        api.call(&mut app, m::ANIM_MOUTH_SHAPES, params)
            .unwrap_err()
            .code
    };
    assert_eq!(said(json!({"shape": "open", "doc": doc})), code::REFUSED);
    assert_eq!(
        said(json!({"shape": "shout", "doc": doc})),
        code::INVALID_PARAMS
    );
    // No shapes, no clip.
    let clip = json!({"tag": GRAPH, "name": "hello", "mouth": {"open": 1}});
    let e = api.call(&mut app, m::ANIM_MOUTH_CLIP, clip).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
}

#[test]
fn a_line_becomes_an_overlay_clip_of_the_characters_shapes() {
    let t = Temp::new("clip");
    let (mut app, mut api) = open(&t);
    open_shape(&mut api, &mut app);
    let mouth = json!({
        "open": {"keys": [{"at": 0, "value": 0}, {"at": 10, "value": 1}]},
        "round": {"keys": [{"at": 10, "value": 0}, {"at": 11, "value": 0}, {"at": 20, "value": 1}]},
    });
    let clip = json!({"tag": GRAPH, "name": "hello", "mouth": mouth});
    let made = call(&mut api, &mut app, m::ANIM_MOUTH_CLIP, clip.clone());
    assert_eq!(made["frames"], 21, "to the last key");
    let doc = &made["doc"];
    assert!(app.anim_doc_overlay(doc.as_u64().unwrap()).unwrap());
    assert!(close(arm(&app, doc, 0.0), [0.0; 3]));
    assert!(close(arm(&app, doc, 5.0), [0.0, 0.0, 0.5]));
    assert!(close(arm(&app, doc, 10.0), [0.0, 0.0, 1.0]));
    // Nobody posed `round`: half of it opens the jaw by 0.4 of that.
    assert!(close(arm(&app, doc, 20.0), [0.0, 0.0, 0.7]));
    let mut bad = clip;
    bad["mouth"] = json!({"open": 2});
    let e = api.call(&mut app, m::ANIM_MOUTH_CLIP, bad).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}
