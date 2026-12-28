//! One World and the Engine bench as socket calls (docs/apps/studio/frame.md,
//! "One World", "The game") over the invented tree of `bench_tests`, with a
//! stubbed game session: what the link published and the passes and capture
//! the game answered.

use super::bench_tests::ready;
use super::*;
use crate::play::engine::{self, Ask, tests_stub};

const PLACE: &str = "place:example/weapons/0";

fn game_on(app: &mut App, map: &str) {
    app.pairing.published = Some(json!({"map": map}));
}

#[test]
fn the_world_source_follows_where_the_game_is() {
    let t = Temp::new("world-source");
    let (mut app, mut api) = ready(&t);

    // An open map asks for the game; with none here yet the pane is empty.
    let v = call(&mut api, &mut app, m::WORLD_GET, json!({}));
    assert_eq!((v["asked"].as_str(), v["source"].as_str()), (Some("game"), Some("draft")), "{v}");
    assert!(v["game"].is_null());

    // The live view asked for with no game shows the empty pane and says
    // why (`world::shown`).
    let v = call(&mut api, &mut app, m::WORLD_SOURCE, json!({"source": "game"}));
    assert_eq!((v["source"].as_str(), v["why"].as_str()), (Some("draft"), Some(crate::app::world::NO_GAME)), "{v}");

    game_on(&mut app, "example");
    let v = call(&mut api, &mut app, m::WORLD_GET, json!({}));
    assert_eq!((v["source"].as_str(), v["why"].is_null()), (Some("game"), true), "{v}");
    assert_eq!(v["game"]["on_here"], true);

    game_on(&mut app, "other");
    let v = call(&mut api, &mut app, m::WORLD_GET, json!({}));
    assert_eq!(v["source"], "draft", "another level's picture is never shown here");
    assert_eq!(v["why"], "The live view is on other");
    // The game here was not started by this editor, so it is not brought.
    assert_eq!(v["bring"], false);

    // Draft asked for: the Draft, with nothing to explain, on any level.
    game_on(&mut app, "example");
    let v = call(&mut api, &mut app, m::WORLD_SOURCE, json!({"source": "draft"}));
    assert_eq!((v["asked"].as_str(), v["source"].as_str()), (Some("draft"), Some("draft")));
    assert!(v["why"].is_null());
    let v = call(&mut api, &mut app, m::WORLD_SOURCE, json!({"source": "game"}));
    assert_eq!(v["source"], "game");
    assert_eq!(code_of(api.call(&mut app, m::WORLD_SOURCE, json!({"source": "both"}))), code::INVALID_PARAMS);
}

#[test]
fn a_move_is_one_undo_step_of_the_level_and_writes_no_patch() {
    let t = Temp::new("world-move");
    let (mut app, mut api) = ready(&t);

    app.session.select(Some((scenario_edit::BlockKind::Weapons, 0)));
    let at = |app: &App| app.session.selected_transform().expect("a placed weapon").position;
    let was = at(&app);

    let v = call(&mut api, &mut app, m::WORLD_MOVE, json!({"address": PLACE, "to": [12.4, -3.1, 0.85]}));
    assert_eq!(v["scope"], json!({"kind": "level", "map": "example"}));
    assert_eq!((v["list"].as_str(), v["index"].as_u64()), (Some("weapons"), Some(0)), "{v}");
    assert_eq!(at(&app), [12.4, -3.1, 0.85]);
    call(&mut api, &mut app, m::WORLD_MOVE, json!({"address": PLACE, "to": [1.0, 2.0, 3.0]}));
    assert_eq!(at(&app), [1.0, 2.0, 3.0]);
    let list = call(&mut api, &mut app, m::PATCHES_LIST, json!({}));
    let of_level = |p: &Value| p["tag"].as_str().is_some_and(|t| t.starts_with("scnr:"));
    assert!(!list["patches"].as_array().unwrap().iter().any(of_level), "the level holds the move: {list}");
    assert!(app.session.undo());
    assert_eq!(at(&app), [12.4, -3.1, 0.85]);
    assert!(app.session.undo());
    assert_eq!(at(&app), was);

    // A placement of another level is not moved from this one.
    let other = api.call(&mut app, m::WORLD_MOVE, json!({"address": "place:other/weapons/0", "to": [0, 0, 0]}));
    assert!(other.is_err());
    let not_place = api.call(&mut app, m::WORLD_MOVE, json!({"address": "map:example", "to": [0, 0, 0]}));
    assert_eq!(code_of(not_place), code::INVALID_PARAMS);
}


#[test]
fn the_engine_bench_reads_the_games_rows_and_leaves_switches_for_the_game() {
    let t = Temp::new("world-engine");
    let (mut app, mut api) = ready(&t);

    let v = call(&mut api, &mut app, m::BENCH_ENGINE, json!({}));
    assert_eq!((v["paired"].as_bool(), v["offered"].as_bool()), (Some(false), Some(false)));
    assert!(v["perf"].is_null() && v["passes"].as_array().unwrap().is_empty());
    assert_eq!(code_of(api.call(&mut app, m::BENCH_ENGINE, json!({"reset": true}))), code::REFUSED);

    game_on(&mut app, "example");
    app.pairing.engine.passes = Some(tests_stub::passes());
    app.pairing.engine.capture = Some(tests_stub::capture());
    let v = call(&mut api, &mut app, m::BENCH_ENGINE, json!({}));
    assert_eq!(v["offered"], true);
    let passes: Vec<(&str, bool)> = v["passes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["label"].as_str().unwrap(), p["on"].as_bool().unwrap()))
        .collect();
    assert_eq!(passes, [("post", true), ("fog", false)]);
    assert_eq!(v["overrides"][0]["id"], "pass.fog");
    let rows: Vec<&str> = v["perf"]["rows"].as_array().unwrap().iter().map(|r| r["label"].as_str().unwrap()).collect();
    assert_eq!(rows, ["frame", "busy", "cpu", "render"]);
    assert_eq!(v["perf"]["rows"][0]["mean_ms"], 6.1);
    assert_eq!(v["perf"]["frames"], 30);
    assert!(app.pairing.engine.wanted, "a read asks the game for fresh rows");

    // A switch is left for the game, which the link sends once a frame.
    call(&mut api, &mut app, m::BENCH_ENGINE, json!({"pass": {"id": "pass.post", "mode": "off"}}));
    call(&mut api, &mut app, m::BENCH_ENGINE, json!({"reset": true}));
    assert_eq!(
        app.pairing.engine.asks,
        [Ask::Set { id: "pass.post".into(), mode: "off".into() }, Ask::Reset]
    );
    let bad = api.call(&mut app, m::BENCH_ENGINE, json!({"pass": {"id": "pass.post", "mode": "dim"}}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
}

/// The clouds panel lists the renderer's own cloud parameters, with no
/// game, and a set writes the renderer's state.
#[test]
fn the_clouds_panel_has_the_renderers_cloud_parameters_and_no_others() {
    let t = Temp::new("world-clouds");
    let (mut app, mut api) = ready(&t);

    let v = call(&mut api, &mut app, m::CLOUDS_PARAMS, json!({}));
    let names: Vec<&str> = v["params"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"clouds.coverage") && names.iter().all(|n| n.starts_with("clouds.")), "{v}");

    call(&mut api, &mut app, m::CLOUDS_SET, json!({"name": "coverage", "value": 0.75}));
    assert_eq!(hot_render::global().param("clouds.coverage"), Some(0.75), "the renderer's state has it");
    call(&mut api, &mut app, m::CLOUDS_SET, json!({"name": "clouds.coverage", "value": null}));
    assert!(hot_render::global().param("clouds.coverage").is_some_and(f32::is_nan), "null is the map's again");
    for bad in [json!({"name": "sun.yaw", "value": 1.0}), json!({"name": "tint", "value": 1.0}), json!({"name": "coverage"})] {
        assert_eq!(code_of(api.call(&mut app, m::CLOUDS_SET, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

/// The Sky tool's dials are the renderer's parameters and no
/// others, each in its group; a dial moved is the state at once.
#[test]
fn the_light_lens_has_exactly_the_renderers_parameters_and_a_move_is_the_state() {
    let t = Temp::new("world-light");
    let (mut app, mut api) = ready(&t);

    let v = call(&mut api, &mut app, m::LIGHT_PARAMS, json!({}));
    let mut listed: Vec<String> = v["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["params"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()))
        .collect();
    let mut state: Vec<String> = hot_render::global().params().iter().map(|p| p.name.clone()).collect();
    listed.sort();
    state.sort();
    assert_eq!(listed, state, "{v}");
    let group = |id: &str| v["groups"].as_array().unwrap().iter().find(|g| g["id"] == id).unwrap()["params"].clone();
    assert_eq!(group("lightmaps")[0]["name"], "lightmap.scale");

    for x in [1.25, 1.5, 1.75] {
        call(&mut api, &mut app, m::LIGHT_SET, json!({"name": "lightmap.scale", "value": x}));
    }
    assert_eq!(hot_render::global().param("lightmap.scale"), Some(1.75), "the last write is the state");
    let v = call(&mut api, &mut app, m::LIGHT_PARAMS, json!({}));
    let lm = &v["groups"].as_array().unwrap().iter().find(|g| g["id"] == "lightmaps").unwrap()["params"][0];
    assert_eq!((lm["value"].as_f64(), lm["set"].as_bool()), (Some(1.75), Some(true)), "the dial shows the value at once");
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_SET, json!({"name": "glow.nope", "value": 1.0}))), code::INVALID_PARAMS);
}

/// `clouds.save` saves the map's `clds` tag into its source: with no item
/// for the map it is refused and names Add clouds; `add` plans the map's
/// own item and writes nothing until `write`.
#[test]
fn clouds_save_plans_the_maps_clds_source() {
    let t = Temp::new("world-clouds-save");
    let (mut app, mut api) = ready(&t);
    let sky = t.0.join("sky");
    std::fs::create_dir_all(&sky).unwrap();
    std::fs::write(sky.join("package.toml"), "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n").unwrap();
    app.pairing.engine.sky_package = Some(sky.clone());
    let refused = api.call(&mut app, m::CLOUDS_SAVE, json!({"write": true}));
    assert_eq!(code_of(refused), code::REFUSED, "no clds tag");
    let plan = call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true}));
    assert_eq!((plan["written"].as_bool(), plan["new_item"].as_bool()), (Some(false), Some(true)), "{plan}");
    assert_eq!(plan["file"].as_str(), sky.join("tags/example.clds.yaml").to_str());
    assert!(!sky.join("tags/example.clds.yaml").exists(), "a plan writes nothing");
    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true, "write": true}));
    let manifest = std::fs::read_to_string(sky.join("package.toml")).unwrap();
    assert!(manifest.ends_with("[[item]]\nkind = \"tag\"\nsource = \"tags/example.clds.yaml\"\ntag = 'sky\\clouds'\nmaps = [\"example\"]\n"), "{manifest}");
    assert_eq!(code_of(api.call(&mut app, m::CLOUDS_SAVE, json!({"add": true}))), code::REFUSED, "an item already");
    assert_eq!(code_of(api.call(&mut app, m::CLOUDS_SAVE, json!({}))), code::REFUSED, "nothing changed");
}

/// `clouds.save {remove}` takes the map out of the item that gives it its
/// `clds` tag (a plan first, written with `write`); `add` then takes the
/// source the remove left back as it was. `env.set {world_tag}` does the
/// same for the `wrld` tag.
#[test]
fn clouds_and_world_are_removed_and_added_back() {
    let t = Temp::new("world-clouds-remove");
    let (mut app, mut api) = ready(&t);
    let sky = t.0.join("sky");
    std::fs::create_dir_all(&sky).unwrap();
    std::fs::write(sky.join("package.toml"), "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n").unwrap();
    app.pairing.engine.sky_package = Some(sky.clone());
    assert_eq!(code_of(api.call(&mut app, m::CLOUDS_SAVE, json!({"remove": true}))), code::REFUSED, "no item to remove");
    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true, "write": true}));
    let source = std::fs::read_to_string(sky.join("tags/example.clds.yaml")).unwrap();
    assert_eq!(code_of(api.call(&mut app, m::CLOUDS_SAVE, json!({"add": true, "remove": true}))), code::REFUSED);
    let plan = call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"remove": true}));
    assert_eq!(plan["written"].as_bool(), Some(false));
    assert!(std::fs::read_to_string(sky.join("package.toml")).unwrap().contains("example"), "a plan writes nothing");
    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"remove": true, "write": true}));
    let manifest = std::fs::read_to_string(sky.join("package.toml")).unwrap();
    assert!(!manifest.contains("example.clds"), "{manifest}");
    assert!(sky.join("tags/example.clds.yaml").is_file(), "the source stays for Add");
    call(&mut api, &mut app, m::CLOUDS_SAVE, json!({"add": true, "write": true}));
    assert!(std::fs::read_to_string(sky.join("package.toml")).unwrap().contains("source = \"tags/example.clds.yaml\""));
    assert_eq!(std::fs::read_to_string(sky.join("tags/example.clds.yaml")).unwrap(), source, "taken back as it was");

    let v = call(&mut api, &mut app, m::ENV_SET, json!({"world_tag": "add"}));
    assert!(v["world_tag_said"].as_str().unwrap().contains("Added"), "{v}");
    assert!(std::fs::read_to_string(sky.join("package.toml")).unwrap().contains("tags/example.wrld.yaml"));
    let v = call(&mut api, &mut app, m::ENV_SET, json!({"world_tag": "remove"}));
    assert!(v["world_tag_said"].as_str().unwrap().starts_with("Removed"), "{v}");
    assert!(!std::fs::read_to_string(sky.join("package.toml")).unwrap().contains("wrld"));
    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, json!({"world_tag": "remove"}))), code::REFUSED, "nothing left to remove");
    assert_eq!(code_of(api.call(&mut app, m::ENV_SET, json!({"world_tag": "drop"}))), code::INVALID_PARAMS);
}

/// Save to map for the sky light: the plan names the map's `sky-light`
/// item; written, the set atmosphere dials are in its file; a dial sent
/// and not yet answered holds the save back; a map with no item gets one.
#[test]
fn sky_light_save_writes_the_tuned_atmosphere_into_the_maps_item() {
    let t = Temp::new("world-sky-light-save");
    let (mut app, mut api) = ready(&t);
    let sky = t.0.join("sky");
    std::fs::create_dir_all(&sky).unwrap();
    std::fs::write(
        sky.join("package.toml"),
        "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n\n[[item]]\nkind = \"sky-light\"\nsource = \"delta.light.yaml\"\nmaps = [\"05a_deltaapproach\"]\n",
    )
    .unwrap();
    std::fs::write(sky.join("delta.light.yaml"), "# Delta air\nformat: 1\nmie: 1.0 # haze\n").unwrap();

    game_on(&mut app, "05a_deltaapproach");
    app.pairing.engine.params = Some(engine::params_of(&tests_stub::params()));
    let mut layer = tests_stub::clouds();
    layer["sky_light"] = json!({
        "map": "05a_deltaapproach",
        "package": sky,
        "in_force": {"format": 1, "mie": 2.5, "rayleigh": 1.0},
        "overrides": {"atmo.mie": 2.5},
        "yaml": "format: 1\nmie: 1.0\nrayleigh: 1.0\n",
    });
    app.pairing.engine.cloud_layer = Some(layer.clone());

    let plan = call(&mut api, &mut app, m::SKY_LIGHT_SAVE, json!({}));
    assert_eq!((plan["written"].as_bool(), plan["new_item"].as_bool()), (Some(false), Some(false)), "{plan}");
    assert_eq!(plan["changes"], json!(["mie: 1.0 -> 2.5"]));
    assert_eq!(std::fs::read_to_string(sky.join("delta.light.yaml")).unwrap(), "# Delta air\nformat: 1\nmie: 1.0 # haze\n", "a plan writes nothing");
    call(&mut api, &mut app, m::SKY_LIGHT_SAVE, json!({"write": true}));
    assert_eq!(std::fs::read_to_string(sky.join("delta.light.yaml")).unwrap(), "# Delta air\nformat: 1\nmie: 2.5 # haze\n");

    // A map no item takes gets its own file from the item in force.
    layer["sky_light"]["map"] = json!("headlong");
    layer["sky_light"]["overrides"] = json!({"atmo.rayleigh": 1.0});
    app.pairing.engine.cloud_layer = Some(layer);
    let plan = call(&mut api, &mut app, m::SKY_LIGHT_SAVE, json!({"write": true}));
    assert_eq!((plan["new_item"].as_bool(), plan["file"].as_str()), (Some(true), sky.join("headlong.light.yaml").to_str()), "{plan}");
    let manifest = std::fs::read_to_string(sky.join("package.toml")).unwrap();
    assert!(manifest.ends_with("[[item]]\nkind = \"sky-light\"\nsource = \"headlong.light.yaml\"\nmaps = [\"headlong\"]\n"), "{manifest}");
}

#[test]
fn inspect_mode_forwards_the_view_mode_to_the_game_and_reads_it_back() {
    let t = Temp::new("world-inspect-mode");
    let (mut app, mut api) = ready(&t);

    let v = call(&mut api, &mut app, m::INSPECT_MODE, json!({}));
    assert_eq!((v["paired"].as_bool(), v["mode"].as_str(), v["projection"].as_str()), (Some(false), Some("lit"), Some("full")));
    assert_eq!(v["modes"].as_array().unwrap().len(), 9, "the two folds of four, and lit");
    assert_eq!(code_of(api.call(&mut app, m::INSPECT_MODE, json!({"name": "normals"}))), code::REFUSED);

    game_on(&mut app, "example");
    let v = call(&mut api, &mut app, m::INSPECT_MODE, json!({"name": "wireframe"}));
    assert_eq!((v["mode"].as_str(), v["projection"].as_str()), (Some("wireframe"), Some("preview")));
    let v = call(&mut api, &mut app, m::INSPECT_MODE, json!({"name": "lightmap_density"}));
    assert_eq!(v["projection"], "lighting_art");
    // A null name resets; the game is asked for each, in order.
    let v = call(&mut api, &mut app, m::INSPECT_MODE, json!({"name": null}));
    assert_eq!((v["mode"].as_str(), v["projection"].as_str()), (Some("lit"), Some("full")));
    assert_eq!(
        app.pairing.engine.asks,
        [Ask::Mode("wireframe".into()), Ask::Mode("lightmap_density".into()), Ask::Mode("lit".into())]
    );
    assert_eq!(code_of(api.call(&mut app, m::INSPECT_MODE, json!({"name": "sepia"}))), code::INVALID_PARAMS);
}

#[test]
fn world_sun_keeps_the_values_and_leaves_them_for_the_game() {
    use crate::play::engine::Lighting;
    let t = Temp::new("world-sun");
    let (mut app, mut api) = ready(&t);
    // Studio starts under Dynamic; the strip's rule is shown from a session on another lighting.
    app.pairing.engine.lighting = Some(Lighting::Retail);

    let v = call(&mut api, &mut app, m::WORLD_SUN, json!({}));
    assert_eq!((v["shown"].as_bool(), v["scale"].as_f64(), v["sweeping"].as_bool()), (Some(false), Some(1.0), Some(false)));
    assert!(v["tag"].is_null(), "no game has said the tag yet: {v}");

    // The strip shows under Dynamic only.
    call(&mut api, &mut app, m::WORLD_LIGHTING, json!({"mode": "dynamic"}));
    assert_eq!(app.pairing.engine.lighting, Some(Lighting::Dynamic));
    let v = call(&mut api, &mut app, m::WORLD_SUN, json!({"yaw": 45, "pitch": 30, "scale": 1.5}));
    assert_eq!(v["shown"], true);
    assert_eq!((v["yaw"].as_f64(), v["pitch"].as_f64(), v["scale"].as_f64()), (Some(45.0), Some(30.0), Some(1.5)));

    // A time of day goes to the game as clock hours; an angle stops it.
    let v = call(&mut api, &mut app, m::WORLD_SUN, json!({"time": 0.75}));
    assert_eq!((v["hours"].as_f64(), v["by_time"].as_bool()), (Some(18.0), Some(true)));
    assert_eq!(code_of(api.call(&mut app, m::WORLD_SUN, json!({"time": 2.0}))), code::INVALID_PARAMS);

    // A sweep says how long a day takes and a yaw stops it.
    let v = call(&mut api, &mut app, m::WORLD_SUN, json!({"sweep": 30}));
    assert_eq!((v["sweeping"].as_bool(), v["seconds"].as_f64()), (Some(true), Some(30.0)));
    let v = call(&mut api, &mut app, m::WORLD_SUN, json!({"yaw": 10}));
    assert_eq!(v["sweeping"], false);
    let v = call(&mut api, &mut app, m::WORLD_SUN, json!({"sweep": true}));
    assert_eq!(v["sweeping"], true);
    let v = call(&mut api, &mut app, m::WORLD_SUN, json!({"sweep": false}));
    assert_eq!(v["sweeping"], false);

    // Reset puts the strip back to the tag's sun at strength 1.
    let v = call(&mut api, &mut app, m::WORLD_SUN, json!({"reset": true}));
    assert_eq!((v["scale"].as_f64(), v["sweeping"].as_bool()), (Some(1.0), Some(false)));

    assert_eq!(code_of(api.call(&mut app, m::WORLD_SUN, json!({"scale": -1}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::WORLD_SUN, json!({"sweep": 0}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::WORLD_SUN, json!({"yaw": "east"}))), code::INVALID_PARAMS);
}

#[test]
fn world_lighting_keeps_the_choice_and_leaves_it_for_the_game() {
    use crate::play::engine::Lighting;
    let t = Temp::new("world-lighting");
    let (mut app, mut api) = ready(&t);

    let v = call(&mut api, &mut app, m::WORLD_LIGHTING, json!({}));
    // Nothing chosen: Studio's game starts under the game's own lighting
    // (docs/apps/studio/light-lens.md), which `default` names.
    assert_eq!(v["mode"], Value::Null, "no lighting is chosen yet: {v}");
    assert_eq!(v["default"], Lighting::game_default().name(), "{v}");
    let names: Vec<&str> = v["modes"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["retail", "dynamic"]);

    // With no game the choice is kept for the next start; the pump sends
    // each choice to the game, in order.
    let v = call(&mut api, &mut app, m::WORLD_LIGHTING, json!({"mode": "retail"}));
    assert_eq!((v["mode"].as_str(), v["paired"].as_bool()), (Some("retail"), Some(false)));
    game_on(&mut app, "example");
    call(&mut api, &mut app, m::WORLD_LIGHTING, json!({"mode": "Dynamic"}));
    assert_eq!(app.pairing.engine.lighting, Some(Lighting::Dynamic));
    assert_eq!(
        app.pairing.engine.asks,
        [Ask::Lighting(Lighting::Retail), Ask::Lighting(Lighting::Dynamic)]
    );
    assert_eq!(code_of(api.call(&mut app, m::WORLD_LIGHTING, json!({"mode": "e3"}))), code::INVALID_PARAMS);
    let v = call(&mut api, &mut app, m::WORLD_LIGHTING, json!({"mode": "evolved"}));
    assert_eq!(v["mode"], "dynamic", "the removed Evolved name reads as Dynamic: {v}");
}

#[test]
fn the_camera_tool_lists_and_looks_through_only_the_levels_own_points() {
    let dir = Temp::new("world-cameras-api");
    let (mut app, mut api) = (App::new(), Api::new());
    app.set_data_root(dir.0.join("data"));
    app.dispatch(crate::app::Action::OpenSource(crate::app::cinematics::tests::own_camera_source(&dir.0)));
    let found = call(&mut api, &mut app, m::WORLD_TOOL, json!({"tool":"camera"}));
    assert_eq!(found["cameras"], json!([{"index":0,"name":"opens","opens":true}]));
    let picked = call(&mut api, &mut app, m::WORLD_TOOL, json!({"camera":0,"through":true}));
    assert_eq!(picked["through"], true);
    assert_eq!(code_of(api.call(&mut app, m::WORLD_TOOL, json!({"camera":1}))), code::REFUSED);
    assert_eq!(app.cinematics.point, Some(0));
    assert_eq!(call(&mut api, &mut app, m::WORLD_TOOL, json!({"through":false}))["through"], false);
}

#[test]
fn the_sky_tool_comes_with_the_tab_that_is_asked_for() {
    let t = Temp::new("sky-tab");
    let (mut app, mut api) = (super::app(&t), Api::new());
    assert_eq!(call(&mut api, &mut app, m::WORLD_TOOL, json!({"tool": "sky"}))["tab"], "mood");
    let v = call(&mut api, &mut app, m::WORLD_TOOL, json!({"tool": "sky", "tab": "weather"}));
    assert_eq!((v["tool"].clone(), v["tab"].clone()), (json!("sky"), json!("weather")), "{v}");
    call(&mut api, &mut app, m::WORLD_TOOL, json!({"tool": "select"}));
    let v = call(&mut api, &mut app, m::WORLD_TOOL, json!({"tab": "air"}));
    assert_eq!((v["tool"].clone(), v["tab"].clone()), (json!("sky"), json!("air")), "a tab takes its tool: {v}");
    assert_eq!(code_of(api.call(&mut app, m::WORLD_TOOL, json!({"tab": "soup"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::WORLD_TOOL, json!({"tool": "move", "tab": "sky"}))), code::INVALID_PARAMS);
}

#[test]
fn the_building_preview_requires_a_real_floor_and_keeps_the_building() {
    let t = Temp::new("building-preview");
    let mut app = super::app(&t);
    let mut api = Api::new();
    let cut = json!({"building_view":"cutaway","floor":0});
    assert_eq!(code_of(api.call(&mut app, m::WORLD_TOOL, cut.clone())), code::REFUSED);
    crate::app::building::tests::with_one(&mut app);
    let before = app.building.hand().unwrap().clone();
    assert_eq!(code_of(api.call(&mut app, m::WORLD_TOOL, json!({"building_view":"inside","floor":999}))), code::REFUSED);
    if before.parts.iter().any(|p| p.kind == building_chunks::Kind::Storey) {
        let v = call(&mut api, &mut app, m::WORLD_TOOL, cut);
        assert_eq!(v["building_view"], "cutaway");
        assert_eq!(v["floor"], 0);
    }
    let v = call(&mut api, &mut app, m::WORLD_TOOL, json!({"building_view":"outside"}));
    assert_eq!(v["building_view"], "outside");
    assert!(std::sync::Arc::ptr_eq(&before, app.building.hand().unwrap()));
}

#[test]
fn textures_open_on_the_level_and_preserve_the_sheet_when_switching_views() {
    let t = Temp::new("world-textures");
    let mut app = super::app(&t);
    let mut api = Api::new();
    for bad in [json!({"textures":"side"}), json!({"tool":"camera","textures":"now"})] {
        assert_eq!(code_of(api.call(&mut app, m::WORLD_TOOL, bad)), code::INVALID_PARAMS);
    }
    for view in ["both", "before", "now"] {
        let result = call(&mut api, &mut app, m::WORLD_TOOL, json!({"textures":view}));
        assert_eq!(result["textures"], view);
        assert!(app.level_colours_open());
    }
    crate::ui::kit::colour::many::close();
}

/// Textures opens by its name, as the row in the level's tree opens it, and
/// asking twice keeps the sheet.
#[test]
fn textures_open_by_their_name() {
    let mut app = App::new();
    let mut api = Api::new();
    let e = api.call(&mut app, m::SHELL_OPEN, json!({"page":"textures"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{}", e.message);
    assert!(e.message.contains("open a level first"), "{}", e.message);

    let t = Temp::new("world-textures-page");
    let mut app = super::app(&t);
    for _ in 0..2 {
        let shown = call(&mut api, &mut app, m::SHELL_OPEN, json!({"page":"textures"}));
        assert_eq!(shown["page"], "world");
        assert!(app.level_colours_open() && crate::ui::kit::colour::many::textures_open());
    }
    crate::ui::kit::colour::many::close();
}

#[test]
fn world_tool_takes_a_tool_as_the_strip_does_and_reads_what_is_in_hand() {
    let mut app = App::new();
    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::WORLD_TOOL, json!({}));
    assert_eq!((v["tool"].as_str(), v["piece"].clone(), v["structure"].as_bool()), (Some("select"), Value::Null, Some(false)));
    let tools = v["tools"].as_array().unwrap();
    let off = |id: &str| tools.iter().find(|t| t["id"] == id).unwrap_or_else(|| panic!("{id}"))["off"].clone();
    assert!(off("move").is_null());
    for id in ["place", "path", "volume", "ground", "paint", "water", "sky", "fog", "light"] {
        assert_eq!(off(id), json!("Open a level first"), "{id}");
        assert_eq!(code_of(api.call(&mut app, m::WORLD_TOOL, json!({"tool": id}))), code::REFUSED, "{id}");
    }
    for (name, id) in [("turn", "rotate"), ("size", "scale"), ("move", "move"), ("select", "select")] {
        assert_eq!(call(&mut api, &mut app, m::WORLD_TOOL, json!({"tool": name}))["tool"], id);
    }
    for bad in [json!({"tool": "hammer"}), json!({"tool": 3}), json!({"piece": "rock"}), json!({"structure": "yes"}), json!({"tool":"move", "inspect":"bridge"}), json!({"tool":"move","browse_structures":true})] {
        assert_eq!(code_of(api.call(&mut app, m::WORLD_TOOL, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }

    let t = Temp::new("world-tool");
    let mut app = super::app(&t);
    app.frame.library.focus = true;
    call(&mut api, &mut app, m::WORLD_TOOL, json!({"tool":"place","browse_structures":true}));
    assert!(app.world.browse_structures && app.world.pieces_asked && !app.frame.library.focus);
    let v = call(&mut api, &mut app, m::WORLD_TOOL, json!({"piece": "kind:scenery"}));
    assert!(!app.world.browse_structures);
    assert_eq!((v["tool"].as_str(), v["piece"].as_str()), (Some("place"), Some("kind:scenery")), "a piece takes Place");
    call(&mut api, &mut app, m::WORLD_TOOL, json!({"menu":"show"}));
    assert_eq!(app.world.view_menu, Some(crate::app::world_tool::WorldViewMenu::Show));
    assert_eq!(call(&mut api, &mut app, m::WORLD_TOOL, json!({"tool": "water"}))["tool"], "water");
    assert!(app.water.on);
    let v = call(&mut api, &mut app, m::WORLD_TOOL, json!({"structure": true}));
    assert_eq!((v["tool"].as_str(), v["structure"].as_bool()), (Some("select"), Some(true)), "no tool of its own over it");
    assert!(!app.water.on);
    let v = call(&mut api, &mut app, m::WORLD_TOOL, json!({"tool": "sky"}));
    assert_eq!((v["tool"].as_str(), v["structure"].as_bool()), (Some("sky"), Some(false)));
}
