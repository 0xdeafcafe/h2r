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
use crate::app::{tag_api, tag_tests};
use tags::defs::{self, Defs, Record, Val};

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

/// An `hlmt` record of the definitions' blank `path` element with `fields`.
fn element(path: &str, fields: &[(&str, Val)]) -> Record {
    let d = Defs::builtin().group(map::FourCC(*b"hlmt")).unwrap();
    let mut r = defs::default_record(d.child(path).unwrap());
    for (name, value) in fields {
        r.set(name, value.clone()).unwrap();
    }
    r
}

/// Region `one` drawn as `base` three times in four, `torso` when it is
/// destroyed, else as `torso`; a hull that breaks in two steps, and a head
/// that is broken only by the whole object.
pub(super) fn random_and_breakable(r: &mut Record) {
    let states = "variants.regions.permutations.states";
    let base = element(
        "variants.regions.permutations",
        &[
            ("permutation", Val::text("base")),
            ("probability", Val::Float(0.75)),
            (
                "states",
                Val::Block(vec![element(states, &[("permutation_name", Val::text("torso")), ("state", Val::Enum(4))])]),
            ),
        ],
    );
    let torso = element(
        "variants.regions.permutations",
        &[
            ("permutation", Val::text("torso")),
            ("runtime_model_permutation_index", Val::Int(1)),
            ("probability", Val::Float(0.25)),
        ],
    );
    r.set("variants[0].regions[0].permutations", Val::Block(vec![base, torso])).unwrap();
    let section = "new_damage_info.damage_sections";
    let step = |left: f32, state: u32, flags: u32| {
        element(
            "new_damage_info.damage_sections.instant_responses",
            &[
                ("damage_threshold", Val::Float(left)),
                ("region", Val::text("one")),
                ("new_state", Val::Enum(state)),
                ("flags", Val::Flags(flags)),
            ],
        )
    };
    let hull = element(
        section,
        &[
            ("name", Val::text("hull")),
            ("vitality_percentage", Val::Float(0.5)),
            ("instant_responses", Val::Block(vec![step(0.5, 2, 0), step(0.0, 4, 1)])),
        ],
    );
    let head = element(
        section,
        &[("name", Val::text("head")), ("instant_responses", Val::Block(vec![step(0.0, 4, 0)]))],
    );
    let info = element(
        "new_damage_info",
        &[("maximum_vitality", Val::Float(200.0)), ("damage_sections", Val::Block(vec![hull, head]))],
    );
    r.set("new_damage_info", Val::Block(vec![info])).unwrap();
}

fn open_shaped(t: &Temp, shape: &dyn Fn(&mut Record)) -> (crate::App, Api) {
    let map = super::tests::anim_map_shaped(true, true, shape);
    let (app, ..) = tag_tests::app_with_registry(&t.0, map, tags::registry::Registry::builtin());
    (app, Api::new())
}

fn change(api: &mut Api, app: &mut crate::App, what: Value) -> Value {
    let mut params = what;
    params["tag"] = json!(BIPED);
    call(api, app, m::MODEL_SETUP_SET, params)
}

/// Region `one`'s choices in variant `v`: name and probability.
fn choices(setup: &Value, v: usize) -> Vec<(String, f64)> {
    setup["variants"][v]["regions"][0]["permutations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["name"].as_str().unwrap().to_owned(), p["probability"].as_f64().unwrap()))
        .collect()
}

fn pair(name: &str, probability: f64) -> (String, f64) {
    (name.to_owned(), probability)
}

#[test]
fn save_keeps_the_choices_it_does_not_draw_and_their_damage_states() {
    let t = Temp::new("keep-choices");
    let (mut app, mut api) = open_shaped(&t, &random_and_breakable);
    let was = [pair("base", 0.75), pair("torso", 0.25)];
    assert_eq!(choices(&setup(&mut api, &mut app), 0), was);
    change(&mut api, &mut app, json!({"pick": {"region": "one", "permutation": "torso"}}));
    let saved = change(&mut api, &mut app, json!({"save": 0}));
    assert_eq!(choices(&saved["setup"], 0), [pair("base", 0.0), pair("torso", 1.0)]);
    assert_eq!(saved["setup"]["regions"][0]["picked"], "torso");
    assert!(saved["said"].as_str().unwrap().contains("other choice stays"), "{}", saved["said"]);
    let damage = call(&mut api, &mut app, m::MODEL_DAMAGE_READ, json!({"tag": BIPED}));
    let looks = &damage["variant"]["regions"][0]["choices"];
    assert_eq!(looks[0]["states"][0]["permutation"], "torso", "the kept choice still breaks as it did");
    // One undo step gives the chances back.
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "tags"}));
    assert_eq!(choices(&setup(&mut api, &mut app), 0), was);
}

#[test]
fn save_with_nothing_picked_leaves_the_random_choices_alone() {
    let t = Temp::new("save-nothing");
    let (mut app, mut api) = open_shaped(&t, &random_and_breakable);
    let saved = change(&mut api, &mut app, json!({"save": 0}));
    assert!(saved["said"].as_str().unwrap().contains("nothing is picked"), "{}", saved["said"]);
    assert_eq!(choices(&saved["setup"], 0), [pair("base", 0.75), pair("torso", 0.25)]);
    let hlmt = tag_api::lookup(&app.tags, &json!("hlmt")).unwrap();
    assert!(!app.tags.is_changed(hlmt));
}

#[test]
fn a_saved_pick_is_the_place_the_game_draws_by() {
    let t = Temp::new("pick-place");
    let (mut app, mut api) = open(&t);
    let place = |app: &crate::App| {
        let hlmt = tag_api::lookup(&app.tags, &json!("hlmt")).unwrap();
        let tag = tag_api::read_tag(&app.tags, hlmt).unwrap();
        tag["fields"]["variants"][0]["regions"][0]["permutations"][0]["runtime_model_permutation_index"].clone()
    };
    assert_eq!(place(&app), 0);
    change(&mut api, &mut app, json!({"pick": {"region": "one", "permutation": "torso"}}));
    change(&mut api, &mut app, json!({"save": 0}));
    assert_eq!(place(&app), 1, "torso is the region's second permutation");
}

#[test]
fn a_chance_changes_beside_the_others() {
    let t = Temp::new("chance");
    let (mut app, mut api) = open_shaped(&t, &random_and_breakable);
    let chance = |permutation: Value, probability: f64| {
        json!({"chance": {"index": 0, "region": "one", "permutation": permutation, "probability": probability}})
    };
    let set = change(&mut api, &mut app, chance(json!("base"), 0.5));
    assert_eq!(choices(&set["setup"], 0), [pair("base", 0.5), pair("torso", 0.25)]);
    let refused = |api: &mut Api, app: &mut crate::App, what: Value| {
        let mut params = what;
        params["tag"] = json!(BIPED);
        code_of(api.call(app, m::MODEL_SETUP_SET, params))
    };
    assert_eq!(refused(&mut api, &mut app, chance(json!("base"), 2.0)), code::REFUSED);
    assert_eq!(refused(&mut api, &mut app, chance(json!("legs"), 0.5)), code::REFUSED);
    // A region keeps at least one choice the game can draw.
    change(&mut api, &mut app, chance(json!("base"), 0.0));
    assert_eq!(refused(&mut api, &mut app, chance(json!("torso"), 0.0)), code::REFUSED);
    assert_eq!(choices(&setup(&mut api, &mut app), 0), [pair("base", 0.0), pair("torso", 0.25)]);
    // Drawing nothing is a choice too, added where the list may grow.
    app.session.set_allow_growth(true);
    app.tags.allow_growth = true;
    let hidden = change(&mut api, &mut app, chance(Value::Null, 0.25));
    let all = &hidden["setup"]["variants"][0]["regions"][0]["permutations"];
    assert_eq!(all[2]["hidden"], true);
    assert_eq!(all[2]["probability"], 0.25);
}

#[test]
fn a_copy_keeps_every_choice_or_nothing_changes() {
    // A variant that lists no region copies into a grown list.
    let t = Temp::new("copy-plain");
    let (mut app, mut api) = open_shaped(&t, &|r| {
        r.set("variants[0].regions", Val::Block(Vec::new())).unwrap();
        r.set("variants[0].region_map", Val::List(vec![Val::Int(-1); 16])).unwrap();
    });
    app.session.set_allow_growth(true);
    app.tags.allow_growth = true;
    let made = change(&mut api, &mut app, json!({"copy": {"index": 0, "name": "twin"}}));
    let names: Vec<&str> = made["setup"]["variants"].as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["default", "twin"]);
    assert_eq!(made["setup"]["variant"], 1, "the copy is shown");
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "tags"}));
    assert_eq!(setup(&mut api, &mut app)["variants"].as_array().unwrap().len(), 1, "one undo step");

    // One whose copy has no room for its choices is refused with the
    // reason, and no half of it is left.
    let t = Temp::new("copy-random");
    let (mut app, mut api) = open_shaped(&t, &random_and_breakable);
    app.session.set_allow_growth(true);
    app.tags.allow_growth = true;
    match api.call(&mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "copy": {"index": 0, "name": "twin"}})) {
        Ok(made) => assert_eq!(choices(&made["setup"], 1), choices(&made["setup"], 0)),
        Err(e) => {
            assert_eq!(e.code, code::REFUSED);
            assert!(e.message.contains("is not copied"), "{}", e.message);
            let now = setup(&mut api, &mut app);
            assert_eq!(now["variants"].as_array().unwrap().len(), 1);
            assert_eq!(choices(&now, 0), [pair("base", 0.75), pair("torso", 0.25)]);
        }
    }
    assert_eq!(
        code_of(api.call(&mut app, m::MODEL_SETUP_SET, json!({"tag": BIPED, "copy": {"index": 0, "name": "default"}}))),
        code::REFUSED,
        "a name the model has"
    );
}

#[test]
fn damage_reads_as_what_breaks_when() {
    let t = Temp::new("damage");
    let (mut app, mut api) = open_shaped(&t, &random_and_breakable);
    let d = call(&mut api, &mut app, m::MODEL_DAMAGE_READ, json!({"tag": BIPED}));
    assert_eq!(d["health"]["maximum"], 200.0);
    assert_eq!(d["shields"], Value::Null);
    let hull = &d["sections"][0];
    assert_eq!(hull["name"], "hull");
    assert_eq!(hull["vitality"], 100.0);
    assert_eq!(hull["responses"][0]["damage"], 50.0);
    assert_eq!(hull["responses"][0]["state"], "medium_damage");
    assert_eq!(hull["responses"][1]["words"], "at 0% left (100 damage): one becomes destroyed, kills object");
    assert_eq!(d["words"][0], "health 200");
    let looks = &d["variant"]["regions"][0]["choices"];
    assert_eq!(looks[0]["share"], 75.0);
    assert_eq!(looks[0]["states"][0]["state"], "destroyed");
    let notes = d["notes"].as_array().unwrap();
    let says = |what: &str| notes.iter().any(|n| n.as_str().unwrap().contains(what));
    assert!(says("head takes no damage of its own"), "{notes:?}");
    assert!(says("hull puts one in medium damage"), "{notes:?}");
    // Its paths are tag.set's.
    let path = format!("{}.damage_threshold", hull["responses"][0]["path"].as_str().unwrap());
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": "hlmt", "path": path, "value": 0.25}));
    let d = call(&mut api, &mut app, m::MODEL_DAMAGE_READ, json!({"tag": BIPED}));
    assert_eq!(d["sections"][0]["responses"][0]["damage"], 75.0, "an unsaved edit shows");
    // The invented model without the block takes no damage.
    let t = Temp::new("no-damage");
    let (mut app, mut api) = open(&t);
    let d = call(&mut api, &mut app, m::MODEL_DAMAGE_READ, json!({"tag": BIPED}));
    assert_eq!(d["health"], Value::Null);
    assert_eq!(d["sections"], json!([]));
}

/// What the table gives for `part` in `state`.
fn cell<'a>(damage: &'a Value, part: &str, state: &str) -> &'a Value {
    let row = damage["parts"].as_array().unwrap().iter().find(|p| p["part"] == part);
    &row.unwrap_or_else(|| panic!("no row {part}: {damage}"))["states"][state]
}

fn grows(app: &mut crate::App) {
    app.session.set_allow_growth(true);
    app.tags.allow_growth = true;
}

#[test]
fn a_model_without_damage_gets_it_from_one_step() {
    let t = Temp::new("damage-first");
    let (mut app, mut api) = open(&t);
    grows(&mut app);
    let step = json!({"do": "step", "part": "one", "state": "major", "shows": "torso", "left": 0.3});
    let d = call(&mut api, &mut app, m::MODEL_DAMAGE_SET, json!({"tag": BIPED, "edits": [step]}));
    let major = cell(&d, "one", "major");
    assert_eq!(major["shows"], "torso");
    assert_eq!(major["steps"][0]["when"], "30%");
    assert_eq!(d["parts"][1]["share"], 0.2);
    let read = call(&mut api, &mut app, m::MODEL_DAMAGE_READ, json!({"tag": BIPED}));
    assert_eq!(read["health"]["maximum"], 100.0);
    let raw = &read["sections"][0]["responses"][0];
    assert_eq!(raw["state"], "major_damage");
    let hlmt = tag_api::lookup(&app.tags, &json!("hlmt")).unwrap();
    let fields = tag_api::read_tag(&app.tags, hlmt).unwrap()["fields"].take();
    let info = &fields["new_damage_info"][0];
    assert_eq!(info["damage_sections"][0]["instant_responses"][0]["runtime_region_index"], 0, "the game goes by the number");
    assert_eq!(info["indirect_damage_section_index"], -1);
    let state = &fields["variants"][0]["regions"][0]["permutations"][0]["states"][0];
    assert_eq!(state["runtime_model_permutation_index"], 1);
    // All of it is one undo step.
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "tags"}));
    let read = call(&mut api, &mut app, m::MODEL_DAMAGE_READ, json!({"tag": BIPED}));
    assert_eq!(read["health"], Value::Null);
}

#[test]
fn steps_go_in_the_order_the_game_takes_them() {
    let t = Temp::new("damage-order");
    let (mut app, mut api) = open_shaped(&t, &random_and_breakable);
    grows(&mut app);
    let edits = json!([
        {"do": "step", "part": "one", "state": "minor", "left": 0.8, "shows": "torso", "waits": 1.5},
        {"do": "part", "part": "one", "points": 50},
    ]);
    let d = call(&mut api, &mut app, m::MODEL_DAMAGE_SET, json!({"tag": BIPED, "edits": edits}));
    assert_eq!(d["done"].as_array().unwrap().len(), 2);
    let read = call(&mut api, &mut app, m::MODEL_DAMAGE_READ, json!({"tag": BIPED}));
    let steps = read["sections"][0]["responses"].as_array().unwrap();
    let states: Vec<&str> = steps.iter().map(|r| r["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["minor_damage", "medium_damage", "destroyed"], "it was added last");
    assert_eq!(read["sections"][0]["share"], 0.25);
    // Medium sooner than minor is marked, and put right by what it offers.
    let set = |api: &mut Api, app: &mut crate::App, edits: Value| {
        call(api, app, m::MODEL_DAMAGE_SET, json!({"tag": BIPED, "edits": edits}))
    };
    let d = set(&mut api, &mut app, json!([{"do": "step", "part": "one", "state": "medium", "left": 0.9}]));
    let fix = &d["warnings"][0]["fix"];
    assert_eq!(fix["name"], "Swap them");
    let d = set(&mut api, &mut app, fix["edits"].clone());
    assert_eq!(cell(&d, "one", "minor")["steps"][0]["when"], "90%");
    assert_eq!(cell(&d, "one", "medium")["steps"][0]["when"], "80%");
    let d = set(&mut api, &mut app, json!([{"do": "remove", "part": "one", "state": "minor"}]));
    assert_eq!(cell(&d, "one", "minor")["steps"], json!([]));
}

#[test]
fn a_damage_edit_that_cannot_be_leaves_nothing_behind() {
    let t = Temp::new("damage-refused");
    let (mut app, mut api) = open_shaped(&t, &random_and_breakable);
    grows(&mut app);
    let good = json!({"do": "step", "part": "one", "state": "medium", "left": 0.4});
    for (bad, says) in [
        (json!({"do": "step", "part": "two", "state": "minor"}), "no part"),
        (json!({"do": "step", "part": "one", "state": "minor", "shows": "legs"}), "no version"),
        (json!({"do": "step", "part": "one", "state": "minor", "left": 4}), "0 to 1"),
        (json!({"do": "step", "part": "one", "state": "new", "left": 0.5}), "starts out new"),
        (json!({"do": "part", "part": "one", "hit_by": ["cheese"]}), "no material"),
        (json!({"do": "remove", "part": "one", "state": "major"}), "no step"),
    ] {
        let params = json!({"tag": BIPED, "edits": [good, bad]});
        let e = api.call(&mut app, m::MODEL_DAMAGE_SET, params).unwrap_err();
        assert_eq!(e.code, code::REFUSED, "{bad}");
        assert!(e.message.starts_with("edit 2: ") && e.message.contains(says), "{}", e.message);
    }
    let hlmt = tag_api::lookup(&app.tags, &json!("hlmt")).unwrap();
    assert!(!app.tags.is_changed(hlmt));
    let unknown = json!({"tag": BIPED, "edits": [{"do": "step", "prat": "one"}]});
    assert_eq!(code_of(api.call(&mut app, m::MODEL_DAMAGE_SET, unknown)), code::INVALID_PARAMS);
}

#[test]
fn a_hit_shows_in_the_picture_and_is_kept_as_a_look() {
    let t = Temp::new("damage-hit");
    let (mut app, mut api) = open_shaped(&t, &random_and_breakable);
    grows(&mut app);
    let hit = |api: &mut Api, app: &mut crate::App, mut what: Value| {
        what["tag"] = json!(BIPED);
        call(api, app, m::MODEL_DAMAGE_HIT, what)
    };
    let now = hit(&mut api, &mut app, json!({}));
    assert_eq!(now["whole"]["points"], 200.0);
    assert_eq!(now["parts"][0]["state"], "new");
    // The hull holds 100: half of it brings medium, which the look has no
    // version for; the rest brings destroyed.
    let now = hit(&mut api, &mut app, json!({"part": "one", "damage": 51}));
    assert_eq!(now["parts"][0]["state"], "medium");
    assert_eq!(now["came"], json!(["one is medium damage"]));
    assert_eq!(setup(&mut api, &mut app)["regions"][0]["picked"], "base");
    let now = hit(&mut api, &mut app, json!({"section": "hull", "damage": 51}));
    assert_eq!(now["parts"][0]["state"], "destroyed");
    assert_eq!(now["whole"]["dead"], true);
    assert_eq!(setup(&mut api, &mut app)["regions"][0]["picked"], "torso");
    let kept = change(&mut api, &mut app, json!({"keep": "wreck"}));
    assert_eq!(kept["setup"]["variant"], 1);
    assert_eq!(choices(&kept["setup"], 1), [pair("base", 0.0), pair("torso", 1.0)]);
    assert_eq!(choices(&kept["setup"], 0), [pair("base", 0.75), pair("torso", 0.25)], "the first is as it was");
    let now = hit(&mut api, &mut app, json!({}));
    assert_eq!(now["whole"]["left"], 1.0, "the wreck is a look of its own, as new");
    hit(&mut api, &mut app, json!({"left": 0.4}));
    let now = hit(&mut api, &mut app, json!({"mend": "one"}));
    assert_eq!(now["parts"][0]["state"], "new");
    let hlmt = json!({"tag": BIPED, "damage": 5, "left": 1});
    assert_eq!(code_of(api.call(&mut app, m::MODEL_DAMAGE_HIT, hlmt)), code::INVALID_PARAMS);
}

#[test]
fn a_look_wears_one_version_or_none() {
    let t = Temp::new("wear");
    let (mut app, mut api) = open(&t);
    grows(&mut app);
    let wear = |permutation: Value| json!({"wear": {"index": 0, "region": "one", "permutation": permutation}});
    let worn = change(&mut api, &mut app, wear(json!("torso")));
    assert_eq!(choices(&worn["setup"], 0), [pair("torso", 1.0)]);
    let off = change(&mut api, &mut app, wear(Value::Null));
    assert_eq!(off["setup"]["regions"][0]["visible"], false);
    let e = api.call(&mut app, m::MODEL_SETUP_SET, {
        let mut p = wear(json!("legs"));
        p["tag"] = json!(BIPED);
        p
    });
    assert_eq!(code_of(e), code::REFUSED);
}

#[test]
fn several_looks_are_dressed_as_one_step() {
    let t = Temp::new("dress");
    let (mut app, mut api) = open(&t);
    grows(&mut app);
    change(&mut api, &mut app, json!({"copy": {"index": 0, "name": "troop"}}));
    let row = |index: u32, permutation: Value| json!({"index": index, "region": "one", "permutation": permutation});
    let dressed = change(&mut api, &mut app, json!({"dress": [row(0, json!("torso")), row(1, Value::Null)]}));
    assert_eq!(choices(&dressed["setup"], 0), [pair("torso", 1.0)]);
    let worn = &dressed["setup"]["variants"][1]["regions"][0]["permutations"][0];
    assert_eq!(worn["hidden"], true);
    let same = change(&mut api, &mut app, json!({"dress": [row(0, json!("torso"))]}));
    assert_eq!(same["said"], "they show that already");
    assert_eq!(call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "map"}))["done"], true);
    let back = setup(&mut api, &mut app);
    assert_eq!((choices(&back, 0), choices(&back, 1)), (vec![pair("base", 1.0)], vec![pair("base", 1.0)]), "one undo for both");
    let bad = json!({"tag": BIPED, "dress": [{"index": 0, "region": "one"}]});
    assert_eq!(code_of(api.call(&mut app, m::MODEL_SETUP_SET, bad)), code::INVALID_PARAMS);
}

#[test]
fn a_look_is_the_usual_one_until_another_is_and_carries_things() {
    let t = Temp::new("usual");
    let (mut app, mut api) = open(&t);
    grows(&mut app);
    change(&mut api, &mut app, json!({"copy": {"index": 0, "name": "troop"}}));
    let usual = change(&mut api, &mut app, json!({"usual": 1}));
    assert_eq!(usual["setup"]["default_variant"], 1);
    let renamed = change(&mut api, &mut app, json!({"rename": {"index": 1, "name": "guard"}}));
    assert_eq!(renamed["setup"]["default_variant"], 1, "the object goes on naming it");
    let fitted = change(&mut api, &mut app, json!({"fit": {"index": 0, "marker": "turret", "object": BIPED}}));
    assert_eq!(fitted["setup"]["variants"][0]["objects"], json!([{"marker": "turret", "object": BIPED}]));
    assert_eq!(fitted["setup"]["variants"][1]["objects"], json!([]));
    let off = change(&mut api, &mut app, json!({"fit": {"index": 0, "marker": "turret", "object": null}}));
    assert_eq!(off["setup"]["variants"][0]["objects"], json!([]));
    let left = change(&mut api, &mut app, json!({"delete": 1}));
    assert_eq!(left["setup"]["default_variant"], 0, "the first one left takes over");
    let alone = json!({"tag": left["setup"]["hlmt"], "usual": 0});
    assert_eq!(code_of(api.call(&mut app, m::MODEL_SETUP_SET, alone)), code::REFUSED);
}
