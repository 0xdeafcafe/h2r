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

    let v = call(&mut api, &mut app, m::WORLD_GET, json!({}));
    assert_eq!((v["asked"].as_str(), v["source"].as_str()), (Some("game"), Some("draft")));
    assert!(v["why"].as_str().unwrap().contains("No game"), "{v}");
    assert!(v["game"].is_null());

    game_on(&mut app, "example");
    let v = call(&mut api, &mut app, m::WORLD_GET, json!({}));
    assert_eq!((v["source"].as_str(), v["why"].is_null()), (Some("game"), true), "{v}");
    assert_eq!(v["game"]["on_here"], true);

    game_on(&mut app, "other");
    let v = call(&mut api, &mut app, m::WORLD_GET, json!({}));
    assert_eq!(v["source"], "draft");
    assert_eq!(v["why"], "Game is on other");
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
fn a_gizmo_move_is_a_level_scoped_patch() {
    let t = Temp::new("world-move");
    let (mut app, mut api) = ready(&t);

    let v = call(&mut api, &mut app, m::WORLD_MOVE, json!({"address": PLACE, "to": [12.4, -3.1, 0.85]}));
    assert_eq!(v["scope"], json!({"kind": "level", "map": "example"}));
    assert_eq!(v["path"], "weapons[0].placement.position");
    assert!(v["tag"].as_str().unwrap().starts_with("scnr:"), "{v}");
    assert_eq!(v["patch"]["maps"], json!(["example"]), "the patch reaches this level only: {v}");
    let id = v["patch"]["id"].as_str().unwrap().to_owned();

    // The same placement moved again updates its patch.
    let again = call(&mut api, &mut app, m::WORLD_MOVE, json!({"address": PLACE, "to": [1.0, 2.0, 3.0]}));
    assert_eq!(again["patch"]["id"], id.as_str());
    let list = call(&mut api, &mut app, m::PATCHES_LIST, json!({}));
    let own: Vec<&Value> = list["patches"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["tag"] == v["tag"])
        .collect();
    assert_eq!(own.len(), 1, "{list}");

    // A placement of another level is not moved from this one.
    let other = api.call(&mut app, m::WORLD_MOVE, json!({"address": "place:other/weapons/0", "to": [0, 0, 0]}));
    assert!(other.is_err());
    let not_place = api.call(&mut app, m::WORLD_MOVE, json!({"address": "map:example", "to": [0, 0, 0]}));
    assert_eq!(code_of(not_place), code::INVALID_PARAMS);
}

/// The World's drag ends in `App::world_drag_ended`, which calls the same
/// write `world.move` does for the selected placement.
#[test]
fn a_gizmo_drag_that_ends_writes_the_selected_placements_patch() {
    let t = Temp::new("world-drag");
    let (mut app, mut api) = ready(&t);
    app.session.select(Some((scenario_edit::BlockKind::Weapons, 0)));
    let at = app.session.selected_transform().expect("a placed weapon").position;

    app.world_drag_ended();

    let list = call(&mut api, &mut app, m::PATCHES_LIST, json!({}));
    let patches = list["patches"].as_array().unwrap();
    assert!(
        patches.iter().any(|p| p["maps"] == json!(["example"]) && p["tag"].as_str().is_some_and(|t| t.starts_with("scnr:"))),
        "a level patch for the moved placement at {at:?}: {list}",
    );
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

/// G5's proof (docs/apps/studio/benches.md): on a fake game the clouds
/// panel has the game's cloud parameters and no others, and a set is left
/// for the game as one `render.param`.
#[test]
fn the_clouds_panel_has_the_games_parameters_and_no_others() {
    let t = Temp::new("world-clouds");
    let (mut app, mut api) = ready(&t);

    let v = call(&mut api, &mut app, m::CLOUDS_PARAMS, json!({}));
    assert_eq!((v["paired"].as_bool(), v["params"].as_array().map(Vec::len)), (Some(false), Some(0)));
    assert_eq!(code_of(api.call(&mut app, m::CLOUDS_SET, json!({"name": "coverage", "value": 0.7}))), code::REFUSED);

    game_on(&mut app, "example");
    app.pairing.engine.clouds = Some(engine::clouds_of(&tests_stub::params()));
    app.pairing.engine.cloud_layer = Some(tests_stub::clouds());
    let v = call(&mut api, &mut app, m::CLOUDS_PARAMS, json!({}));
    let names: Vec<&str> = v["params"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["clouds.coverage", "clouds.wind.x", "clouds.sun_tint.g"], "{v}");
    assert_eq!(v["params"][1]["value"], 4.0);
    assert!(app.pairing.engine.clouds_wanted, "a read asks the game again");

    call(&mut api, &mut app, m::CLOUDS_SET, json!({"name": "coverage", "value": 0.7}));
    call(&mut api, &mut app, m::CLOUDS_SET, json!({"name": "clouds.wind.x", "value": null}));
    assert_eq!(
        app.pairing.engine.asks,
        [
            Ask::Clouds { name: "clouds.coverage".into(), value: json!(0.7) },
            Ask::Clouds { name: "clouds.wind.x".into(), value: Value::Null },
        ]
    );
    for bad in [json!({"name": "sun.yaw", "value": 1.0}), json!({"name": "tint", "value": 1.0}), json!({"name": "coverage"})] {
        assert_eq!(code_of(api.call(&mut app, m::CLOUDS_SET, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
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

    let v = call(&mut api, &mut app, m::WORLD_SUN, json!({}));
    assert_eq!((v["shown"].as_bool(), v["scale"].as_f64(), v["sweeping"].as_bool()), (Some(false), Some(1.0), Some(false)));
    assert!(v["tag"].is_null(), "no game has said the tag yet: {v}");

    // The strip shows under Dynamic only.
    call(&mut api, &mut app, m::WORLD_LIGHTING, json!({"mode": "dynamic"}));
    assert_eq!(app.pairing.engine.lighting, Some(Lighting::Dynamic));
    let v = call(&mut api, &mut app, m::WORLD_SUN, json!({"yaw": 45, "pitch": 30, "scale": 1.5}));
    assert_eq!(v["shown"], true);
    assert_eq!((v["yaw"].as_f64(), v["pitch"].as_f64(), v["scale"].as_f64()), (Some(45.0), Some(30.0), Some(1.5)));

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
    assert!(v["mode"].is_null(), "no choice yet: {v}");
    let names: Vec<&str> = v["modes"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["retail", "vibey", "dynamic"]);

    // With no game the choice is kept for the next start; the pump sends
    // each choice to the game, in order.
    let v = call(&mut api, &mut app, m::WORLD_LIGHTING, json!({"mode": "vibey"}));
    assert_eq!((v["mode"].as_str(), v["paired"].as_bool()), (Some("vibey"), Some(false)));
    game_on(&mut app, "example");
    call(&mut api, &mut app, m::WORLD_LIGHTING, json!({"mode": "Dynamic"}));
    assert_eq!(app.pairing.engine.lighting, Some(Lighting::Dynamic));
    assert_eq!(
        app.pairing.engine.asks,
        [Ask::Lighting(Lighting::Vibey), Ask::Lighting(Lighting::Dynamic)]
    );
    assert_eq!(code_of(api.call(&mut app, m::WORLD_LIGHTING, json!({"mode": "e3"}))), code::INVALID_PARAMS);
}
