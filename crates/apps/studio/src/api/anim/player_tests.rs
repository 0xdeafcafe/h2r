//! The Model tab's methods (`model.setup.*`, `anim.play`, `anim.sample`,
//! `anim.port`) over `anim.*`'s invented stickman with the setup fixture
//! (`tests::anim_map_with`): region `one` draws `base` (both boxes, four
//! triangles) or `torso` (the body box, two), and the `hlmt` has one
//! variant, `default`, drawing `one` as `base`. Every byte is invented.

use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::api::{Api, Reply};
use crate::app::model_view::Shading;
use crate::app::tag_tests;

const BIPED: &str = r"bipd:invented\stickman";
const GRAPH: &str = r"jmad:invented\stickman";
const IDLE: &str = "combat:idle";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-player-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    fn out(&self, name: &str) -> String {
        self.0.join("out").join(name).display().to_string()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(t: &Temp) -> (crate::App, Api) {
    let map = super::tests::anim_map_with(true, true);
    let (app, ..) = tag_tests::app_with_registry(&t.0, map, tags::registry::Registry::builtin());
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut crate::App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn code_of(r: Reply) -> i64 {
    match r {
        Ok(v) => panic!("expected an error, got {v}"),
        Err(e) => e.code,
    }
}

fn setup(api: &mut Api, app: &mut crate::App) -> Value {
    call(api, app, m::MODEL_SETUP_READ, json!({"tag": BIPED}))
}

fn first_permutation(setup: &Value) -> &Value {
    &setup["variants"][0]["regions"][0]["permutations"][0]["name"]
}

#[test]
fn the_setup_names_the_variants_and_each_regions_permutations() {
    let t = Temp::new("read");
    let (mut app, mut api) = open(&t);
    let s = setup(&mut api, &mut app);
    assert_eq!(s["tag"], BIPED);
    assert_eq!(s["graph"], GRAPH);
    assert_eq!(s["variants"][0]["name"], "default");
    assert_eq!(first_permutation(&s), "base");
    assert_eq!(s["variant"], 0);
    let one = &s["regions"][0];
    assert_eq!(one["name"], "one");
    assert_eq!(one["permutations"], json!(["base", "torso"]));
    assert_eq!(one["picked"], "base");
    assert_eq!(one["visible"], true);
    assert_eq!(one["overridden"], false);
    assert_eq!(s["nodes"], 2);
}

#[test]
fn a_hidden_choice_survives_show_and_reset_without_an_extra_armour_piece() {
    let t = Temp::new("hidden");
    let (mut app, mut api) = open(&t);
    let choice = "variants[0].regions[0].permutations[0]";
    let set = |app: &mut crate::App, api: &mut Api, field: &str, value: Value| {
        call(api, app, m::TAG_SET, json!({
            "tag": "hlmt", "path": format!("{choice}.{field}"), "value": value
        }));
    };
    set(&mut app, &mut api, "runtime_model_permutation_index", json!(-1));
    assert_eq!(setup(&mut api, &mut app)["regions"][0]["picked"], "base");
    set(&mut app, &mut api, "permutation", json!(""));
    let base = setup(&mut api, &mut app);
    assert_eq!(base["variants"][0]["regions"][0]["permutations"][0]["hidden"], true);
    assert_eq!(base["regions"][0]["visible"], false);
    assert!(base["regions"][0]["picked"].is_null());
    assert!(base["regions"][0]["variant"].is_null());
    let shown = call(
        &mut api, &mut app, m::MODEL_SETUP_SET,
        json!({"tag": BIPED, "show": {"region": "one", "visible": true}}),
    );
    assert_eq!(shown["setup"]["regions"][0]["picked"], "base");
    let reset = call(&mut api, &mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "reset": true}));
    assert_eq!(reset["setup"]["regions"], base["regions"]);
    // An empty name alone does not opt out of rendering.
    set(&mut app, &mut api, "runtime_model_permutation_index", json!(0));
    assert_eq!(setup(&mut api, &mut app)["regions"][0]["picked"], "base");
}

#[test]
fn a_pick_swaps_the_regions_permutation_in_the_picture() {
    let t = Temp::new("pick");
    let (mut app, mut api) = open(&t);
    let shot = |api: &mut Api, app: &mut crate::App, name: &str| {
        call(api, app, m::ANIM_SAMPLE, json!({"tag": BIPED, "shading": "shaded", "out": t.out(name)}))
    };
    let base = shot(&mut api, &mut app, "base.png");
    assert_eq!(base["triangles"], 4);
    assert_eq!(base["picks"], json!([{"region": "one", "permutation": "base"}]));
    let set = call(
        &mut api,
        &mut app,
        m::MODEL_SETUP_SET,
        json!({"tag": BIPED, "pick": {"region": "one", "permutation": "torso"}}),
    );
    assert_eq!(set["setup"]["regions"][0]["picked"], "torso");
    assert_eq!(set["setup"]["regions"][0]["overridden"], true);
    // A pick is the preview's: the variant is not written.
    assert_eq!(first_permutation(&set["setup"]), "base");
    let torso = shot(&mut api, &mut app, "torso.png");
    assert_eq!(torso["triangles"], 2);
    // The camera fits each model's bounds, so the lone body fills more of the picture than both boxes.
    assert_ne!(torso["covered"], base["covered"], "the picture shows the other permutation");
    assert!(PathBuf::from(torso["png"].as_str().unwrap()).is_file());
    // A permutation the region lacks is refused.
    assert_eq!(
        code_of(api.call(&mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "pick": {"region": "one", "permutation": "legs"}}))),
        code::REFUSED
    );
    // Reset is the variant's picks again.
    let reset = call(&mut api, &mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "reset": true}));
    assert_eq!(reset["setup"]["regions"][0]["picked"], "base");
}

#[test]
fn save_writes_the_picks_into_the_variant_as_one_undo_step() {
    let t = Temp::new("save");
    let (mut app, mut api) = open(&t);
    call(&mut api, &mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "pick": {"region": "one", "permutation": "torso"}}));
    let saved = call(&mut api, &mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "save": 0}));
    assert_eq!(first_permutation(&saved["setup"]), "torso");
    assert_eq!(saved["setup"]["regions"][0]["picked"], "torso");
    assert_eq!(saved["setup"]["regions"][0]["overridden"], false, "the pick is the variant's now");
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "tags"}));
    assert_eq!(first_permutation(&setup(&mut api, &mut app)), "base");
}

#[test]
fn rename_and_delete_change_the_variants_block_and_undo() {
    let t = Temp::new("rename");
    let (mut app, mut api) = open(&t);
    let renamed = call(&mut api, &mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "rename": {"index": 0, "name": "chief"}}));
    assert_eq!(renamed["setup"]["variants"][0]["name"], "chief");
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "tags"}));
    assert_eq!(setup(&mut api, &mut app)["variants"][0]["name"], "default");

    let deleted = call(&mut api, &mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "delete": 0}));
    assert_eq!(deleted["setup"]["variants"], json!([]));
    // With no variant, each region draws its first permutation.
    assert_eq!(deleted["setup"]["regions"][0]["picked"], "base");
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "tags"}));
    assert_eq!(setup(&mut api, &mut app)["variants"][0]["name"], "default");
}

#[test]
fn new_refuses_a_name_the_model_has_and_one_change_is_asked_at_a_time() {
    let t = Temp::new("new");
    let (mut app, mut api) = open(&t);
    assert_eq!(
        code_of(api.call(&mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "new": "default"}))),
        code::REFUSED
    );
    assert_eq!(
        code_of(api.call(&mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "reset": true, "save": 0}))),
        code::INVALID_PARAMS
    );
    assert_eq!(
        code_of(api.call(&mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED}))),
        code::INVALID_PARAMS
    );
}

#[test]
fn new_adds_a_variant_when_the_block_may_grow() {
    let t = Temp::new("new-grow");
    let (mut app, mut api) = open(&t);
    app.session.set_allow_growth(true);
    app.tags.allow_growth = true;
    let made = call(&mut api, &mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "new": "torso only"}));
    let names: Vec<&str> = made["setup"]["variants"].as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["default", "torso only"]);
    assert_eq!(made["setup"]["variant"], 1, "the new variant is shown");
    // Its picks are written, or the answer says why not (a grown
    // element's own blocks cannot grow until the map is saved).
    let said = made["said"].as_str().unwrap();
    assert!(said.contains("with the picks") || said.contains("not written"), "{said}");
}

#[test]
fn play_chooses_the_animation_and_holds_the_head_in_the_clip() {
    let t = Temp::new("play");
    let (mut app, mut api) = open(&t);
    let p = call(
        &mut api,
        &mut app,
        m::ANIM_PLAY,
        json!({"tag": BIPED, "animation": IDLE, "frame": 9, "speed": 2, "list": true}),
    );
    assert_eq!(p["animation"]["name"], IDLE);
    assert_eq!(p["animation"]["kind"], "base");
    assert_eq!(p["animation"]["inherited"], false);
    assert_eq!(p["frames"], 3);
    assert_eq!(p["frame"], 2.0, "held at the last frame");
    assert_eq!(p["speed"], 2.0);
    assert_eq!(p["count"], 2);
    let names: Vec<&str> = p["animations"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect();
    assert_eq!(names, [IDLE, "combat:arm_over"]);
    assert_eq!(p["animations"][0]["mode"], "combat");
    // The window's state is the same state.
    assert_eq!(app.model_view.state.animation.as_deref(), Some(IDLE));
    let paused = call(&mut api, &mut app, m::ANIM_PLAY, json!({"tag": BIPED, "playing": true, "root_motion": false}));
    assert_eq!(paused["playing"], true);
    assert_eq!(paused["root_motion"], false);
    assert!(paused.get("animations").is_none(), "no list unless asked");
    let rest = call(&mut api, &mut app, m::ANIM_PLAY, json!({"tag": BIPED, "animation": null}));
    assert_eq!(rest["animation"], Value::Null);
    assert_eq!(rest["playing"], false, "the rest pose does not play");
    for bad in [json!({"animation": "combat:wave"}), json!({"speed": 3}), json!({"overlay": {"animation": IDLE, "weight": 2}})] {
        let mut params = bad.clone();
        params["tag"] = json!(BIPED);
        assert_eq!(code_of(api.call(&mut app, m::ANIM_PLAY, params)), code::INVALID_PARAMS, "{bad}");
    }
}

#[test]
fn sample_draws_the_frame_and_leaves_the_shared_state_alone() {
    let t = Temp::new("sample");
    let (mut app, mut api) = open(&t);
    call(&mut api, &mut app, m::ANIM_PLAY, json!({"tag": BIPED, "animation": IDLE}));
    let at = |api: &mut Api, app: &mut crate::App, frame: u32| {
        call(
            api,
            app,
            m::ANIM_SAMPLE,
            json!({"tag": BIPED, "frame": frame, "shading": "wireframe", "bones": true, "camera": "top", "out": t.out(&format!("f{frame}.png"))}),
        )
    };
    let first = at(&mut api, &mut app, 0);
    let last = at(&mut api, &mut app, 2);
    assert_eq!(first["animation"]["name"], IDLE);
    assert_eq!(last["frame"], 2.0);
    assert_eq!(last["shading"], "wireframe");
    // The arm turns a quarter about z: seen from the top it moves.
    let a = std::fs::read(first["png"].as_str().unwrap()).unwrap();
    let b = std::fs::read(last["png"].as_str().unwrap()).unwrap();
    assert_ne!(a, b);
    assert!(last["covered"].as_u64().unwrap() > 0);
    let state = &app.model_view.state;
    assert_eq!(state.shading, Shading::Textured);
    assert!(!state.bones);
    assert_eq!(state.transport.frame, 0.0);
    // Textured with no renderer is drawn shaded, and says so; with one it
    // is the native renderer's.
    let textured = call(&mut api, &mut app, m::ANIM_SAMPLE, json!({"tag": BIPED, "out": t.out("textured.png")}));
    assert_eq!(textured["shading"], "textured");
    assert!(textured["covered"].as_u64().unwrap() > 0);
}

#[test]
fn port_maps_nodes_by_name_and_makes_a_clip_the_player_lists() {
    let t = Temp::new("port");
    let (mut app, mut api) = open(&t);
    let preview = call(
        &mut api,
        &mut app,
        m::ANIM_PORT,
        json!({"from": GRAPH, "to": BIPED, "animations": [IDLE], "preview": true}),
    );
    let pairs: Vec<(&str, &str)> = preview["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (n["source_name"].as_str().unwrap(), n["target_name"].as_str().unwrap()))
        .collect();
    assert_eq!(pairs, [("body", "body"), ("arm", "arm")]);
    assert_eq!(preview["clips"][0]["doc"], Value::Null);
    assert_eq!(preview["clips"][0]["replaces"], true, "the target has the name");
    assert_eq!(preview["png"], Value::Null);

    let ported = call(
        &mut api,
        &mut app,
        m::ANIM_PORT,
        json!({"from": GRAPH, "to": GRAPH, "animations": [IDLE], "labels": [{"from": IDLE, "to": "combat:idle_ported"}], "frame": 2, "out": t.out("port.png")}),
    );
    let clip = &ported["clips"][0];
    assert_eq!(clip["name"], "combat:idle_ported");
    assert!(clip["doc"].is_u64());
    assert_eq!(clip["replaces"], false);
    assert_eq!(clip["saved"], Value::Null);
    let list = call(&mut api, &mut app, m::ANIM_PLAY, json!({"tag": BIPED, "list": true}));
    assert_eq!(list["count"], 3, "{list}");
    assert!(
        list["animations"].as_array().unwrap().iter().any(|a| a["name"].as_str().is_some_and(|n| n.contains("idle_ported"))),
        "{list}"
    );
    // No edit target here: a save goes to Unsorted (`scratch`); nothing asks.
    let saved = call(&mut api, &mut app, m::ANIM_PORT, json!({"from": GRAPH, "to": GRAPH, "animations": [IDLE], "save": true}));
    assert_eq!(saved["package"], "scratch", "{saved}");
    assert!(saved["clips"][0]["saved"].is_string(), "{saved}");
    assert!(app.data_root().join("packages/scratch/package.toml").is_file());
    assert_eq!(
        code_of(api.call(&mut app, m::ANIM_PORT, json!({"from": GRAPH, "to": GRAPH, "animations": []}))),
        code::REFUSED
    );
}
