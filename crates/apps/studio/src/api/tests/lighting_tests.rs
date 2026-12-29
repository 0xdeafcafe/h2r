//! The Lighting tool as socket calls (docs/apps/studio/lighting-editor.md)
//! over the invented tree of `bench_tests`, with a stubbed game: the
//! lights the game listed and the pick it answered.

use std::time::{Duration, Instant};

use super::bench_tests::ready;
use super::*;
use crate::app::lighting;

fn game_on(app: &mut App) {
    app.pairing.published = Some(json!({"map": "maps/Example.map"}));
    app.pairing.light_tools.inspect.listed(&json!({
        "lights": [
            {"handle": "0xe97d0001", "source": "placed", "placement": 0, "position": [3.0, 4.0, 1.5], "radius": 4.0, "colour_a": [1.0, 0.9, 0.7]},
        ],
        "glow": [
            {"source": "structure", "position": [10.0, 0.0, 2.0], "radius": 6.0, "colour": [0.2, 0.6, 1.0], "strength": 0.8, "shader": "0xe0010002", "region": 1},
        ],
    }));
}

/// The list has its four groups with no game; the game's glow lights come
/// in as emitters, read-only, and a kind or In view filters the rows.
#[test]
fn the_list_groups_the_levels_lights_and_takes_the_games_emitters() {
    let t = Temp::new("lighting-list");
    let (mut app, mut api) = ready(&t);

    let v = call(&mut api, &mut app, m::LIGHT_LIST, json!({}));
    assert_eq!(v["level"], "example");
    let kinds: Vec<&str> = v["groups"].as_array().unwrap().iter().map(|g| g["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["placed", "tag", "emitter", "sun"]);
    assert_eq!(v["paired"], false);
    app.pairing.published = Some(json!({"state": "off"}));
    assert_eq!(call(&mut api, &mut app, m::LIGHT_LIST, json!({}))["paired"], false, "ick is up with no game");
    assert!(app.pairing.light_tools.inspect.wanted, "a read asks the game for its lights");

    game_on(&mut app);
    let v = call(&mut api, &mut app, m::LIGHT_LIST, json!({"kind": "emitter"}));
    let rows = v["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{v}");
    let e = &rows[0];
    assert_eq!((e["id"].as_str(), e["kind"].as_str(), e["bake"].as_str()), (Some("emitter:1"), Some("emitter"), Some("dynamic")));
    assert_eq!(e["colour"], json!([0.2f32, 0.6f32, 1.0f32]));
    assert!(e["source"].as_str().unwrap().starts_with("Structure glow"), "{e}");
    assert!(e["read_only"].as_str().unwrap().contains("shader"));

    // Its look is its shader's: the edit says so and writes nothing.
    let r = api.call(&mut app, m::LIGHT_EDIT, json!({"id": "emitter:1", "intensity": 2.0}));
    assert_eq!(code_of(r), code::REFUSED);

    assert_eq!(code_of(api.call(&mut app, m::LIGHT_LIST, json!({"kind": "lamp"}))), code::INVALID_PARAMS);
}

/// Each refusal names what is wrong.
#[test]
fn an_edit_or_a_placement_the_level_lacks_is_refused() {
    let t = Temp::new("lighting-refusals");
    let (mut app, mut api) = ready(&t);

    assert_eq!(code_of(api.call(&mut app, m::LIGHT_EDIT, json!({"intensity": 2.0}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_EDIT, json!({"id": "placed:0"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_EDIT, json!({"id": "placed:0", "colour": [2.0, 0.0, 0.0]}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_EDIT, json!({"id": "placed:0", "bake": "sometimes"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_EDIT, json!({"id": "placed:99", "intensity": 2.0}))), code::REFUSED);

    assert_eq!(code_of(api.call(&mut app, m::LIGHT_PLACE, json!({"action": "spin"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_PLACE, json!({"action": "duplicate", "id": "tag:x"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_PLACE, json!({"action": "delete", "id": "placed:5"}))), code::REFUSED);
    let r = api.call(&mut app, m::LIGHT_PLACE, json!({"action": "add", "tag": r"weap:objects\weapons\rifle"}));
    assert_eq!(code_of(r), code::REFUSED, "a placement places a light tag");
}

/// `lighting.at` takes one spot, given one way, and answers `reading` while
/// the light bake's scene is read; a level it cannot read says why, once.
#[test]
fn a_spot_is_asked_about_one_way_and_a_level_that_does_not_read_says_why() {
    let t = Temp::new("lighting-at");
    let (mut app, mut api) = ready(&t);
    for bad in [
        json!({}),
        json!({"at": [0, 0, 0], "uv": [0.5, 0.5]}),
        json!({"uv": [0.5, 2.0]}),
        json!({"uv": [0.5]}),
        json!({"at": [0, 0, 0], "normal": [0, 0, 0]}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::LIGHTING_AT, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    let v = call(&mut api, &mut app, m::LIGHTING_AT, json!({"at": [0, 0, 0]}));
    assert_eq!(v["state"], "reading");
    let r = api.call(&mut app, m::LIGHTING_AT, json!({"at": [0, 0, 0], "wait": true}));
    assert_eq!(code_of(r), code::REFUSED, "the invented level has no BSP the bake reads");
    let v = call(&mut api, &mut app, m::LIGHTING_AT, json!({"at": [0, 0, 0]}));
    assert_eq!(v["state"], "reading", "asking again reads again");
}

/// Solo frames the light, picks at the centre once the game has come
/// round, and turns every other numbered light off; All on turns them back.
#[test]
fn solo_reads_the_lights_number_off_a_pick_and_switches_the_others_off() {
    let t = Temp::new("lighting-solo");
    let (mut app, mut api) = ready(&t);

    let r = api.call(&mut app, m::LIGHT_EDIT, json!({"id": "emitter:1", "switch": "solo"}));
    assert!(r.is_err(), "no game, no emitter and nothing to switch");

    game_on(&mut app);
    let v = call(&mut api, &mut app, m::LIGHT_EDIT, json!({"id": "emitter:1", "switch": "solo", "select": true}));
    assert_eq!(v["tool"]["selected"], "emitter:1");
    assert_eq!(v["tool"]["waiting"]["ask"], "solo");
    let target = app.session.camera().target;
    assert!((target[0] - 10.0).abs() < 1e-3, "framed on the light: {target:?}");

    let now = Instant::now();
    lighting::tick(&mut app, now);
    assert!(!app.pairing.light_tools.inspect.asks.iter().any(|a| matches!(a, crate::app::light_inspect::Ask::Pick(_))), "not before the game came round");
    lighting::tick(&mut app, now + Duration::from_millis(500));
    assert!(app.pairing.light_tools.inspect.asks.contains(&crate::app::light_inspect::Ask::Pick([0.5, 0.5])));

    // The sky behind the lamp has no light of its own: the ground is next.
    app.pairing.light_tools.inspect.picked_answer(&json!({"lights": []}));
    lighting::tick(&mut app, now + Duration::from_millis(550));
    assert!(app.lighting_tool.waiting.is_some() && app.lighting_tool.solo.is_none());
    lighting::tick(&mut app, now + Duration::from_millis(560));
    assert!(app.pairing.light_tools.inspect.asks.contains(&crate::app::light_inspect::Ask::Pick(lighting::PICK_AT[1])));

    app.pairing.light_tools.inspect.picked_answer(&json!({"lights": [
        {"n": 2, "position": [0.0, 0.0, 0.0], "contribution": 0.9},
        {"n": 9, "position": [10.0, 0.0, 2.0], "contribution": 0.4},
    ]}));
    lighting::tick(&mut app, now + Duration::from_millis(600));
    assert_eq!(app.lighting_tool.solo, Some(9));
    let off = app.lighting_tool.toggles.iter().filter(|(_, on)| !on).count() as u32;
    assert_eq!(off, lighting::SOLO_SPAN - 1);
    assert!(!app.lighting_tool.toggles.contains(&(9, false)));

    app.lighting_tool.toggles.clear();
    let v = call(&mut api, &mut app, m::LIGHT_EDIT, json!({"id": "emitter:1", "switch": "all_on"}));
    assert!(v["tool"]["solo"].is_null());
    assert!(app.lighting_tool.toggles.iter().all(|(_, on)| *on));
}

/// `light.presets` lists what `light.new` starts from, in metres; a call that
/// asks for what a light does not have says which param.
#[test]
fn a_new_light_starts_from_a_preset_and_refuses_what_its_kind_lacks() {
    let t = Temp::new("lighting-new");
    let (mut app, mut api) = ready(&t);
    let v = call(&mut api, &mut app, m::LIGHT_PRESETS, json!({}));
    let lamp = v["presets"].as_array().unwrap().iter().find(|p| p["name"] == "street_lamp").unwrap();
    assert_eq!((lamp["kind"].as_str(), lamp["cone"].as_f64()), (Some("frustum"), Some(60.0)));
    assert!(lamp["reach"].as_f64().is_some_and(|m| (m - 6.0 * 3.048).abs() < 1e-3), "{lamp}");
    assert_eq!(v["kinds"], json!(["sphere", "orthogonal", "frustum", "pyramid"]));

    for bad in [
        json!({}),
        json!({"at": [0, 0, 0], "preset": "no such place"}),
        json!({"at": [0, 0, 0], "kind": "lamp"}),
        json!({"at": [0, 0, 0], "kind": "sphere", "cone": 30}),
        json!({"at": [0, 0, 0], "colour": [2, 0, 0]}),
        json!({"at": [0, 0, 0], "flicker": "disco"}),
        json!({"at": [0, 0, 0], "beam": 3}),
        json!({"at": [0, 0, 0], "tag": r"ligh:a\b", "colour": [1, 0, 0]}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::LIGHT_NEW, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    let r = api.call(&mut app, m::LIGHT_NEW, json!({"at": [0, 0, 0], "preset": "street_lamp"}));
    assert_eq!(code_of(r), code::REFUSED, "a cone is aimed");
}
