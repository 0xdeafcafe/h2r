//! `rig.*` on the invented two-bone model: `body` at the origin and `arm`
//! a unit along x. Section 0 is a quad on each, section 1 the body's
//! alone. Its one marker is `turret`, above the body.

use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::Api;
use crate::api::anim::tests::anim_map_parts;
use crate::app::{Action, tag_tests};

const MODEL: &str = r"mode:invented\stickman";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-rig-{tag}-{}", std::process::id()));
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
    let map = anim_map_parts(true, true, &["gun"], &|_, _| ());
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, map, tags::registry::Registry::builtin());
    app.dispatch(Action::SetAllowGrowth(true));
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn section(api: &mut Api, app: &mut App, index: u32) {
    call(api, app, m::MESH_OPEN, json!({"tag": "stickman", "section": index}));
}

/// The bones the open section follows, and how many vertices follow each.
fn follows(api: &mut Api, app: &mut App) -> Vec<(String, u64)> {
    let read = call(api, app, m::RIG_READ, json!({}));
    let bones = read["weights"]["bones"].as_array().unwrap();
    let one = |b: &Value| (b["name"].as_str().unwrap().to_owned(), b["vertices"].as_u64().unwrap());
    bones.iter().map(one).collect()
}

fn pairs(list: &[(&str, u64)]) -> Vec<(String, u64)> {
    list.iter().map(|(n, c)| ((*n).to_owned(), *c)).collect()
}

fn undo(api: &mut Api, app: &mut App) {
    assert_eq!(call(api, app, m::DOC_UNDO, json!({"doc": "map"}))["done"], true);
}

#[test]
fn a_model_reads_as_bones_markers_and_weights() {
    let t = Temp::new("read");
    let (mut app, mut api) = open(&t);
    let read = call(&mut api, &mut app, m::RIG_READ, json!({"tag": MODEL}));
    assert_eq!(read["tag"], MODEL);
    let arm = json!({"index": 1, "name": "arm", "parent": 0, "joint": [1.0, 0.0, 0.0]});
    assert_eq!((&read["bones"][0]["parent"], &read["bones"][1]), (&Value::Null, &arm));
    let turret = &read["markers"][0];
    assert_eq!((&turret["name"], &turret["bone_name"]), (&json!("turret"), &json!("body")));
    assert_eq!((&turret["at"], &turret["region"]), (&json!([0.0, 0.0, 1.0]), &json!(-1)));
    assert_eq!(read["weights"], Value::Null, "no section is open");
    let e = api.call(&mut app, m::RIG_READ, json!({})).unwrap_err();
    assert_eq!(e.code, code::NO_DOCUMENT, "{e}");
    section(&mut api, &mut app, 0);
    assert_eq!(follows(&mut api, &mut app), pairs(&[("body", 4), ("arm", 4)]));
}

#[test]
fn a_section_is_bound_and_painted_a_step_at_a_time() {
    let t = Temp::new("weights");
    let (mut app, mut api) = open(&t);
    section(&mut api, &mut app, 0);
    // All of it on the arm, then bound again: it goes by the nearer bone,
    // and the arm's quad starts before the arm's joint.
    let all = json!({"on": "all", "set": [{"bone": "arm", "weight": 2}]});
    let set = call(&mut api, &mut app, m::RIG_WEIGHTS, all);
    assert_eq!((&set["class"], &set["more"]), (&json!("in_place"), &json!(0)));
    assert_eq!(set["vertices"][0]["weights"], json!([{"bone": 1, "name": "arm", "weight": 1.0}]));
    assert_eq!(follows(&mut api, &mut app), pairs(&[("arm", 8)]));
    let bound = call(&mut api, &mut app, m::RIG_BIND, json!({"bones": ["body", "arm"], "influences": 1}));
    assert_eq!(bound["weights"]["most"], 1, "{bound}");
    assert_eq!(bound["moved"], 0, "no vertex went anywhere");
    let now = follows(&mut api, &mut app);
    assert!(now.len() == 2 && now[0].1 >= 4 && now[0].1 + now[1].1 == 8, "{now:?}");
    undo(&mut api, &mut app);
    assert_eq!(follows(&mut api, &mut app), pairs(&[("arm", 8)]));
    undo(&mut api, &mut app);
    assert_eq!(follows(&mut api, &mut app), pairs(&[("body", 4), ("arm", 4)]));

    let dab = json!({"bone": "arm", "brush": "set", "centre": [0.1, 0.1, 0.1], "radius": 0.05, "strength": 0.5, "falloff": "constant"});
    let painted = call(&mut api, &mut app, m::RIG_PAINT, dab);
    assert_eq!(painted["weights"]["most"], 2);
    assert_eq!((&painted["weighed"], &painted["moved"]), (&json!(1), &json!(0)), "{painted}");
    assert_eq!(painted["class"], "grown_raw", "one bone a vertex is what its stream had");
    assert_eq!(follows(&mut api, &mut app), pairs(&[("body", 4), ("arm", 5)]));

    for (method, params, why) in [
        (m::RIG_BIND, json!({"bones": ["tail"]}), "tail"),
        (m::RIG_PAINT, json!({"bone": 9, "brush": "add", "centre": [0, 0, 0], "radius": 1}), "bone 9"),
        (m::RIG_PAINT, json!({"bone": "arm", "brush": "rub", "centre": [0, 0, 0], "radius": 1}), "rub"),
        (m::RIG_WEIGHTS, json!({"on": [900]}), "900"),
        (m::RIG_WEIGHTS, json!({"on": "some"}), "on"),
    ] {
        let e = api.call(&mut app, method, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{method} {params}: {e}");
        assert!(e.message.contains(why), "{e}");
    }
    let far = json!({"bone": "arm", "brush": "add", "centre": [9, 9, 9], "radius": 1});
    assert_eq!(api.call(&mut app, m::RIG_PAINT, far).unwrap_err().code, code::REFUSED);
    // A level's floor has no bones.
    let e = api.call(&mut app, m::RIG_BIND, json!({"target": "cluster:e1000004:0"})).unwrap_err();
    assert_eq!(e.code, code::NO_DOCUMENT, "{e}");
}

/// The body's own section names only the body. A corner given to the arm
/// needs the arm in its map, and the saved map has it there.
#[test]
fn a_section_that_lacked_a_bone_is_saved_with_it() {
    let t = Temp::new("save");
    let (mut app, mut api) = open(&t);
    section(&mut api, &mut app, 1);
    assert_eq!(follows(&mut api, &mut app), pairs(&[("body", 4)]));
    let dab = json!({"bone": "arm", "brush": "set", "centre": [0.1, 0.1, 0.1], "radius": 0.05, "strength": 0.25, "falloff": "constant"});
    let painted = call(&mut api, &mut app, m::RIG_PAINT, dab);
    assert_eq!(painted["class"], "grown_raw", "{painted}");
    let on = app.modeling.session.active.expect("the open section");
    assert_eq!(app.modeling.session.edited_bones(on), Some(&[0u8, 1][..]), "the Model view poses it by these");
    let corner = |api: &mut Api, app: &mut App| {
        let all = call(api, app, m::RIG_WEIGHTS, json!({"on": "all"}));
        let mut shared: Vec<Value> = all["vertices"].as_array().unwrap().clone();
        shared.retain(|v| v["weights"].as_array().unwrap().len() == 2);
        assert_eq!(shared.len(), 1, "{all}");
        shared.remove(0)["weights"].clone()
    };
    let weights = corner(&mut api, &mut app);
    assert_eq!((&weights[0]["name"], &weights[1]["name"]), (&json!("body"), &json!("arm")));
    assert!((weights[1]["weight"].as_f64().unwrap() - 0.25).abs() < 0.01);

    app.dispatch(Action::SetAllowUnverifiedGeometry(true));
    let out = t.0.join("weighted.map");
    call(&mut api, &mut app, m::DOC_SAVE_AS, json!({"doc": "map", "path": out}));
    app.dispatch(Action::OpenSource(out));
    section(&mut api, &mut app, 1);
    assert_eq!(corner(&mut api, &mut app), weights);
    assert_eq!(follows(&mut api, &mut app), pairs(&[("body", 4), ("arm", 1)]));
}

#[test]
fn markers_are_edited_by_name_as_one_undo_step() {
    let t = Temp::new("markers");
    let (mut app, mut api) = open(&t);
    let was = call(&mut api, &mut app, m::RIG_READ, json!({"tag": MODEL}))["markers"].clone();
    let edits = json!({"tag": MODEL, "edits": [
        {"do": "add", "name": "badge", "bone": "arm", "at": [0.5, 0.0, 0.25], "turn": [0, 0, 2, 0]},
        {"do": "add", "name": "badge", "bone": 0, "region": 0, "permutation": 1, "scale": 0.5},
        {"do": "set", "name": "turret", "bone": "Arm"},
        {"do": "rename", "name": "turret", "to": "muzzle"},
    ]});
    let done = call(&mut api, &mut app, m::RIG_MARKERS, edits);
    assert_eq!(done["done"], json!(["Add badge on arm", "Add badge on body", "Set turret on arm", "Rename turret to muzzle"]));
    let find = |v: &Value, name: &str, index: u64| {
        let list = v["markers"].as_array().unwrap();
        list.iter().find(|x| x["name"] == name && x["index"] == index).unwrap().clone()
    };
    let badge = find(&done, "badge", 0);
    assert_eq!((&badge["at"], &badge["turn"]), (&json!([0.5, 0.0, 0.25]), &json!([0.0, 0.0, 1.0, 0.0])));
    let other = find(&done, "badge", 1);
    assert_eq!((&other["region"], &other["permutation"], &other["scale"]), (&json!(0), &json!(1), &json!(0.5)));
    let muzzle = find(&done, "muzzle", 0);
    assert_eq!((&muzzle["bone"], &muzzle["at"]), (&json!(1), &json!([0.0, 0.0, 1.0])));
    // The Model page has them before the level is saved.
    let model = crate::app::tag_api::find_tag(app.shown_tags(), MODEL).unwrap();
    let drawn = app.model_view_pose(model).unwrap().markers;
    let at: Vec<_> = drawn.iter().filter(|(name, _)| name == "badge").map(|(_, m)| m.position).collect();
    assert_eq!(at, [[1.5, 0.0, 0.25], [0.0, 0.0, 0.0]]);
    assert!(drawn.iter().any(|(name, _)| name == "muzzle") && drawn.iter().all(|(name, _)| name != "turret"));

    let one = json!({"tag": MODEL, "edits": [{"do": "remove", "name": "badge", "index": 0}]});
    let left = call(&mut api, &mut app, m::RIG_MARKERS, one);
    assert_eq!(find(&left, "badge", 0)["scale"], 0.5, "the next moves up");
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    let now = call(&mut api, &mut app, m::RIG_READ, json!({"tag": MODEL}));
    assert_eq!(now["markers"], was);

    for (edit, why) in [
        (json!({"do": "set", "name": "grip", "bone": 0}), "no marker"),
        (json!({"do": "set", "name": "turret", "index": 3}), "1 places"),
        (json!({"do": "add", "name": "", "bone": 0}), "needs a name"),
        (json!({"do": "add", "name": "grip", "bone": "tail"}), "tail"),
        (json!({"do": "add", "name": "grip", "bone": 0, "region": 4, "permutation": 0}), "no region 4"),
        (json!({"do": "add", "name": "grip", "bone": 0, "turn": [0, 0, 0, 0]}), "quaternion"),
        (json!({"do": "rename", "name": "turret", "to": "turret"}), "already"),
    ] {
        let params = json!({"tag": MODEL, "edits": [{"do": "add", "name": "first", "bone": 0}, edit]});
        let e = api.call(&mut app, m::RIG_MARKERS, params).unwrap_err();
        assert_eq!(e.code, code::REFUSED, "{e}");
        assert!(e.message.starts_with("edit 1: ") && e.message.contains(why), "{e}");
    }
    let now = call(&mut api, &mut app, m::RIG_READ, json!({"tag": MODEL}));
    assert_eq!(now["markers"], was, "a refused batch leaves the first edit out too");
}

#[test]
fn a_bone_is_added_and_the_skin_and_the_clips_follow_it() {
    let t = Temp::new("bones");
    let (mut app, mut api) = open(&t);
    section(&mut api, &mut app, 0);
    let hand = json!({"do": "add", "name": "hand", "parent": "arm", "at": [0.5, 0, 0]});
    let made = call(&mut api, &mut app, m::RIG_BONES, json!({"tag": MODEL, "edits": [hand]}));
    assert_eq!(made["done"], json!(["Add hand under arm"]));
    assert_eq!((&made["bones"][2]["parent"], &made["bones"][2]["joint"]), (&json!(1), &json!([1.5, 0.0, 0.0])));
    assert_eq!(made["models"].as_array().unwrap().len(), 2, "the gun shares the body: {made}");

    // The skin takes to it at once, and says why it cannot go.
    let all = json!({"on": "all", "set": [{"bone": "hand", "weight": 1}]});
    call(&mut api, &mut app, m::RIG_WEIGHTS, all);
    assert_eq!(follows(&mut api, &mut app), pairs(&[("hand", 8)]));
    let go = json!({"tag": MODEL, "edits": [{"do": "remove", "bone": "hand"}]});
    let e = api.call(&mut app, m::RIG_BONES, go).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    assert!(e.message.contains("skin"), "{e}");

    let clips = call(&mut api, &mut app, m::ANIM_LIST, json!({"tag": r"jmad:invented\stickman"}));
    assert_eq!(clips["nodes"], 3, "{clips}");
    assert!(clips["animations"].as_array().unwrap().iter().all(|a| a["error"].is_null()), "{clips}");

    let e = api.call(&mut app, m::RIG_BONES, json!({"tag": MODEL, "edits": [{"do": "grow"}]})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
}

#[test]
fn an_open_character_and_clip_have_the_new_bone_and_lose_it_again() {
    const BIPED: &str = r"bipd:invented\stickman";
    let t = Temp::new("bones-pose");
    let (mut app, mut api) = open(&t);
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    let count = |api: &mut Api, app: &mut App| {
        call(api, app, m::POSE_GET, json!({}))["bones"].as_array().unwrap().len()
    };
    assert_eq!(count(&mut api, &mut app), 2);
    let hand = json!({"do": "add", "name": "hand", "parent": "arm", "at": [0.5, 0, 0]});
    // An object goes to the body it is drawn with.
    let made = call(&mut api, &mut app, m::RIG_BONES, json!({"tag": BIPED, "edits": [hand]}));
    assert_eq!(made["tag"], MODEL);
    assert_eq!(count(&mut api, &mut app), 3);
    call(&mut api, &mut app, m::POSE_SET, json!({"node": "hand", "angles": [90.0, 0.0, 0.0], "select": true}));
    undo(&mut api, &mut app);
    let got = call(&mut api, &mut app, m::POSE_GET, json!({}));
    assert_eq!((got["bones"].as_array().unwrap().len(), &got["selected"]), (2, &Value::Null), "{got}");
}

#[test]
fn he_stands_at_rest_as_his_file_draws_him_while_his_bones_are_changed() {
    const BIPED: &str = r"bipd:invented\stickman";
    let t = Temp::new("bones-bench");
    let (mut app, mut api) = open(&t);
    call(&mut api, &mut app, m::POSE_OPEN, json!({"character": BIPED}));
    call(&mut api, &mut app, m::POSE_SET, json!({"node": "arm", "angles": [90.0, 0.0, 0.0]}));
    let panel = call(&mut api, &mut app, m::POSE_PANEL, json!({"bench": "bones"}));
    assert_eq!(panel["bench"], "bones");
    let edits = json!([
        {"do": "add", "name": "hand", "parent": "arm", "at": [0.5, 0, 0]},
        {"do": "move", "bone": "arm", "at": [2, 0, 0]},
    ]);
    call(&mut api, &mut app, m::RIG_BONES, json!({"tag": BIPED, "edits": edits}));
    let drawn = app.pose_drawn().unwrap().pose;
    let at = |n: usize| drawn.nodes[n].world.map(|w| [w[3][0], w[3][1], w[3][2]]);
    assert_eq!((at(1), at(2)), (Some([2.0, 0.0, 0.0]), Some([2.5, 0.0, 0.0])), "at rest, on the new bones");
    let model = drawn.model.unwrap();
    assert_eq!((model.nodes.len(), model.nodes[1].position), (2, [1.0, 0.0, 0.0]), "the picture is the file's");

    // Undo there is the map's, and in Pose the pose's.
    call(&mut api, &mut app, m::DOC_UNDO, json!({}));
    assert_eq!(app.pose_drawn().unwrap().pose.nodes.len(), 2);
    call(&mut api, &mut app, m::POSE_PANEL, json!({"bench": "pose"}));
    let arm = |api: &mut Api, app: &mut App| call(api, app, m::POSE_GET, json!({}))["bones"][1]["posed"]["rotation"].clone();
    assert_eq!(arm(&mut api, &mut app), true);
    call(&mut api, &mut app, m::DOC_UNDO, json!({}));
    assert_eq!(arm(&mut api, &mut app), false);
    let e = api.call(&mut app, m::POSE_PANEL, json!({"bench": "drawer"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
}
