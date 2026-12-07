//! The Environment tool's power tools as socket calls (docs/apps/studio/light-lens.md,
//! "A/B", "Term views", "Per-light inspector") over the invented tree of
//! `bench_tests`, with a stubbed game: what the link published and the
//! parameters and lights the game answered.

use super::bench_tests::ready;
use super::*;
use crate::play::engine::{self, Ask, Lighting};

fn game_on(app: &mut App, map: &str) {
    app.pairing.published = Some(json!({"map": map}));
}

fn row(name: &str, value: f64, set: bool) -> Value {
    json!({"name": name, "value": value, "default": 0.0, "about": "", "set": set})
}

fn listed(app: &mut App, rows: Vec<Value>) {
    app.pairing.engine.params = Some(engine::params_of(&json!({"params": rows})));
}

/// Saved on one look, applied on another: the set's dials go back, the
/// dials set since go to their defaults, and a dial the game dropped is
/// named. A|B flips between a lighting and the set.
#[test]
fn a_dial_set_saves_applies_and_flips() {
    let t = Temp::new("light-sets");
    let (mut app, mut api) = ready(&t);

    let v = call(&mut api, &mut app, m::LIGHT_SETS, json!({}));
    assert_eq!(v["sets"], json!([]));
    assert_eq!(v["ab"], json!({"a": {"lighting": "retail"}, "b": {"lighting": "dynamic"}, "on": "a"}));
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_SETS, json!({"action": "save", "name": "warm"}))), code::REFUSED);

    game_on(&mut app, "maps/Example.map");
    listed(&mut app, vec![row("gi.sky", 1.6, true), row("vol.g", 0.7, true), row("gi.floor", 0.03, false)]);
    app.pairing.engine.lighting = Some(Lighting::Dynamic);
    let v = call(&mut api, &mut app, m::LIGHT_SETS, json!({"action": "save", "name": "warm"}));
    assert_eq!(v["map"], "example");
    assert_eq!(v["saved"]["values"], json!({"gi.sky": 1.6, "vol.g": 0.7}));
    assert_eq!(v["sets"].as_array().unwrap().len(), 1);
    assert!(v["place"].as_str().unwrap().ends_with("example.json"), "{v}");

    // The game now: the dials moved and vol.g renamed.
    listed(&mut app, vec![row("gi.sky", 1.0, false), row("gi.floor", 0.1, true), row("vol.phase", 0.4, false)]);
    app.pairing.engine.lighting = Some(Lighting::Retail);
    app.pairing.engine.asks.clear();
    let v = call(&mut api, &mut app, m::LIGHT_SETS, json!({"action": "apply", "name": "warm"}));
    assert_eq!(v["applied"]["missing"], json!(["vol.g"]));
    assert_eq!(
        app.pairing.engine.asks,
        [
            Ask::Param { name: "gi.sky".into(), value: json!(1.6) },
            Ask::Param { name: "gi.floor".into(), value: Value::Null },
            Ask::Lighting(Lighting::Dynamic),
        ]
    );

    // A is Retail, B the set: the flip puts B on, then A.
    call(&mut api, &mut app, m::LIGHT_SETS, json!({"action": "slot", "slot": "b", "name": "warm"}));
    app.pairing.engine.asks.clear();
    let v = call(&mut api, &mut app, m::LIGHT_SETS, json!({"action": "flip"}));
    assert_eq!(v["ab"]["on"], "b");
    let v = call(&mut api, &mut app, m::LIGHT_SETS, json!({"action": "flip"}));
    assert_eq!((v["ab"]["on"].as_str(), v["applied"]["lighting"].as_str()), (Some("a"), Some("retail")));
    assert_eq!(app.pairing.engine.lighting, Some(Lighting::Retail));

    for bad in [
        json!({"action": "apply", "name": "nope"}),
        json!({"action": "slot", "slot": "c", "lighting": "retail"}),
        json!({"action": "apply", "lighting": "vibey"}),
        json!({"action": "melt"}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::LIGHT_SETS, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    let v = call(&mut api, &mut app, m::LIGHT_SETS, json!({"action": "delete", "name": "warm"}));
    assert_eq!(v["sets"], json!([]));
    assert_eq!(v["ab"]["b"], json!({"lighting": "dynamic"}), "a slot naming a deleted set falls back");
}

#[test]
fn a_term_view_sets_its_view_dial_and_chooses_dynamic() {
    let t = Temp::new("light-view");
    let (mut app, mut api) = ready(&t);
    // Studio starts under Dynamic; a term view chooses it when the game is not on it.
    app.pairing.engine.lighting = None;
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_VIEW, json!({"term": "sky"}))), code::REFUSED);

    game_on(&mut app, "example");
    listed(&mut app, vec![row("lightmap.view", 0.0, false), row("gi.view", 0.0, false)]);
    let v = call(&mut api, &mut app, m::LIGHT_VIEW, json!({}));
    assert_eq!(v["term"], "dynamic");
    let v = call(&mut api, &mut app, m::LIGHT_VIEW, json!({"term": "ambient"}));
    assert_eq!((v["term"].as_str(), v["lighting"].as_str()), (Some("ambient"), Some("dynamic")));
    assert_eq!(
        app.pairing.engine.asks,
        [
            Ask::Param { name: "lightmap.view".into(), value: json!(5.0) },
            Ask::Param { name: "gi.view".into(), value: Value::Null },
            Ask::Lighting(Lighting::Dynamic),
        ]
    );
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_VIEW, json!({"term": "fog"}))), code::INVALID_PARAMS);
    listed(&mut app, vec![row("lightmap.view", 0.0, false)]);
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_VIEW, json!({"term": "bounce"}))), code::REFUSED);
    let v = call(&mut api, &mut app, m::LIGHT_VIEW, json!({}));
    let off = |name: &str| v["terms"].as_array().unwrap().iter().find(|t| t["name"] == name).unwrap()["off"].clone();
    assert!(off("bounce").is_string() && off("ambient").is_null(), "{v}");
}

#[test]
fn the_inspector_lists_the_games_lights_and_frames_one() {
    let t = Temp::new("light-inspect");
    let (mut app, mut api) = ready(&t);
    let v = call(&mut api, &mut app, m::LIGHT_INSPECT, json!({}));
    assert_eq!((v["paired"].as_bool(), v["light"].is_null()), (Some(false), true));
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_INSPECT, json!({"index": 0}))), code::REFUSED);

    game_on(&mut app, "example");
    // Asked before the list came: pending, and the list is asked for.
    let v = call(&mut api, &mut app, m::LIGHT_INSPECT, json!({"index": 0}));
    assert_eq!(v["pending"], true);
    app.pairing.light_tools.inspect.asks.clear();
    app.pairing.light_tools.inspect.listed(&json!({"lights": [
        {"handle": "0xe97d0001", "source": "placed", "position": [30.0, 40.0, 5.0], "radius": 4.0, "colour_a": [1.0, 0.5, 0.2]},
    ]}));
    let v = call(&mut api, &mut app, m::LIGHT_INSPECT, json!({"index": 0, "frame": true}));
    assert_eq!(v["light"]["source"], "placed");
    assert_eq!(v["light"]["colour"], json!([1.0, 0.5, 0.2]));
    assert_eq!(app.session.camera().target, [30.0, 40.0, 5.0], "framed");
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_INSPECT, json!({"index": 3}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::LIGHT_INSPECT, json!({"pick": [1.5, 0.5]}))), code::INVALID_PARAMS);
    let v = call(&mut api, &mut app, m::LIGHT_INSPECT, json!({"pick": [0.25, 0.75]}));
    assert_eq!(v["chosen"], json!({"pick": 0}));
    assert_eq!(
        app.pairing.light_tools.inspect.asks,
        [crate::app::light_inspect::Ask::Pick([0.25, 0.75])]
    );
}
