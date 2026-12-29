//! `building.*` (docs/apps/studio/building-tool.md, "In Studio") on invented
//! halls: what each call answers and refuses. Making the buildings is
//! `building-chunks`'s tests, and the tool's own steps are `app::building`'s.

use super::*;
use crate::app::building::tests::with_halls;

/// `building.get` until no work goes on.
fn settled(api: &mut Api, app: &mut App) -> Value {
    app.wait_building(std::time::Duration::from_secs(120));
    let state = call(api, app, m::BUILDING_GET, json!({}));
    assert_eq!(state["working"], Value::Null);
    state
}

#[test]
fn a_building_is_offered_opened_and_changed() {
    let mut app = App::new();
    let mut api = Api::new();
    with_halls(&mut app);
    let r = call(&mut api, &mut app, m::BUILDING_STYLES, json!({}));
    assert_eq!(r["styles"], json!([{"key": "invented", "name": "Invented", "levels": ["invented"]}]));

    call(&mut api, &mut app, m::BUILDING_OFFER, json!({"count": 3}));
    let state = settled(&mut api, &mut app);
    let card = &state["offer"]["cards"][0];
    assert!(card["triangles"].as_u64().unwrap() > 0 && !card["did"].as_array().unwrap().is_empty(), "{card}");

    call(&mut api, &mut app, m::BUILDING_OPEN, json!({"card": card["id"]}));
    let state = settled(&mut api, &mut app);
    assert_eq!((&state["hand"]["name"], &state["hand"]["stands"]), (&json!("invented-1"), &Value::Null));
    assert_eq!(state["hand"]["at"], Value::Null, "no picture has had it yet");
    app.building.set_ghost(Some(structure_pack::Stand { at: [4.0, -2.0, 1.0], turn: 0.0 }));
    let state = call(&mut api, &mut app, m::BUILDING_GET, json!({}));
    assert_eq!(state["hand"]["at"], json!([4.0, -2.0, 1.0]));
    let r = call(&mut api, &mut app, m::BUILDING_CHECKS, json!({}));
    assert_eq!(r["ok"], true, "{r}");
    let r = call(&mut api, &mut app, m::BUILDING_HANDLES, json!({}));
    let handles = r["handles"].as_array().unwrap();
    let adds = handles.iter().find(|h| h["adds"] == true).unwrap();
    let r = call(&mut api, &mut app, m::BUILDING_PARTS, json!({}));
    let storey = r["parts"].as_array().unwrap().iter().find(|p| p["id"] == "storey-1").unwrap();
    assert!(storey["height"].as_f64().unwrap() > 0.0 && storey["heights"].as_array().unwrap().len() == 2, "{storey}");
    call(&mut api, &mut app, m::BUILDING_STEP, json!({"handle": adds["id"], "times": 1}));
    let more = settled(&mut api, &mut app);
    assert!(more["hand"]["did"].as_array().unwrap().len() > state["hand"]["did"].as_array().unwrap().len());
    call(&mut api, &mut app, m::BUILDING_STEP, json!({"undo": true}));
    let back = settled(&mut api, &mut app);
    assert_eq!((&back["hand"], &back["can_redo"]), (&state["hand"], &json!(true)));
}

#[test]
fn a_building_call_names_what_is_wrong() {
    let mut app = App::new();
    let mut api = Api::new();
    for (method, params, want) in [
        // No disc.
        (m::BUILDING_STYLES, json!({}), code::NO_DOCUMENT),
        (m::BUILDING_OFFER, json!({}), code::NO_DOCUMENT),
        (m::BUILDING_OPEN, json!({}), code::INVALID_PARAMS),
        (m::BUILDING_OPEN, json!({"card": 7}), code::INVALID_PARAMS),
        (m::BUILDING_OPEN, json!({"file": "hall"}), code::NO_DOCUMENT),
        // Nothing is in hand.
        (m::BUILDING_HANDLES, json!({}), code::REFUSED),
        (m::BUILDING_PARTS, json!({}), code::REFUSED),
        (m::BUILDING_CHECKS, json!({}), code::REFUSED),
        (m::BUILDING_BEGIN, json!({}), code::NO_DOCUMENT),
        (m::BUILDING_PICK, json!({"room": 1}), code::REFUSED),
        (m::BUILDING_PICK, json!({"room": 1, "piece": 2}), code::INVALID_PARAMS),
        (m::BUILDING_PICK, json!({"edge": "north"}), code::INVALID_PARAMS),
        (m::BUILDING_PIECES, json!({}), code::REFUSED),
        (m::BUILDING_KEEP, json!({}), code::REFUSED),
        (m::BUILDING_REMOVE, json!({}), code::INVALID_PARAMS),
        (m::BUILDING_CHANGE, json!({"floors": 2}), code::REFUSED),
        (m::BUILDING_CHANGE, json!({}), code::INVALID_PARAMS),
        (m::BUILDING_CHANGE, json!({"floors": 2, "seed": 1}), code::INVALID_PARAMS),
        (m::BUILDING_CHANGE, json!({"name": "hall"}), code::INVALID_PARAMS),
        (m::BUILDING_FILL, json!({}), code::REFUSED),
        (m::BUILDING_FILL, json!({"more": true, "stop": true}), code::INVALID_PARAMS),
        (m::BUILDING_STEP, json!({"handle": "up", "times": 1}), code::REFUSED),
        (m::BUILDING_STEP, json!({"handle": "up"}), code::INVALID_PARAMS),
        (m::BUILDING_STEP, json!({"handle": "storey-1", "height": 0}), code::INVALID_PARAMS),
        (m::BUILDING_STEP, json!({"handle": "opening-1", "close": true, "times": 1}), code::INVALID_PARAMS),
        (m::BUILDING_FITS, json!({}), code::INVALID_PARAMS),
        (m::BUILDING_FITS, json!({"at": [0, 0, 1], "adds": "box"}), code::INVALID_PARAMS),
        (m::BUILDING_FITS, json!({"at": [0, 0, 1], "adds": "stairs"}), code::REFUSED),
        (m::BUILDING_OFFER, json!({"like": "shape"}), code::REFUSED),
        (m::BUILDING_STEP, json!({"undo": true}), code::REFUSED),
        (m::BUILDING_FITS, json!({"handle": "up"}), code::REFUSED),
        (m::BUILDING_SAVE, json!({}), code::REFUSED),
        (m::BUILDING_PLACE, json!({"at": [1]}), code::INVALID_PARAMS),
        (m::BUILDING_PLACE, json!({"at": [0, 0]}), code::REFUSED),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, params.clone())), want, "{method} {params}");
    }
    with_halls(&mut app);
    for params in [json!({"style": "boxes"}), json!({"count": 0}), json!({"wish": 3}), json!({"like": 9})] {
        assert_eq!(code_of(api.call(&mut app, m::BUILDING_OFFER, params.clone())), code::INVALID_PARAMS, "{params}");
    }
}
