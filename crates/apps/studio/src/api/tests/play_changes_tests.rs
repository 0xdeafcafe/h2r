//! `change.during_play`, `change.keep` and `change.put_back`, over the Tags
//! tool's invented weapon.

use super::*;
use crate::app::tag_tests::app as tags_app;
use crate::play::warm::PlayState;

fn speeds(api: &mut Api, app: &mut App, to: f64) {
    call(api, app, m::TAG_SET, json!({"tag": "weap", "path": "speed", "value": to}));
}

fn speed(api: &mut Api, app: &mut App) -> Value {
    call(api, app, m::TAG_READ, json!({"tag": "weap"}))["fields"]["speed"].clone()
}

#[test]
fn a_change_made_during_play_is_listed_put_back_and_kept() {
    let t = Temp::new("api-play-changes");
    let (mut app, ..) = tags_app(&t.0);
    let mut api = Api::new();
    let none = call(&mut api, &mut app, m::CHANGE_DURING_PLAY, json!({}));
    assert_eq!(none, json!({"changes": [], "others": false}));

    app.pairing.play_state = PlayState::Playing;
    call(&mut api, &mut app, m::CHANGE_DURING_PLAY, json!({}));
    speeds(&mut api, &mut app, 4.0);
    app.pairing.play_state = PlayState::Idle;
    let list = call(&mut api, &mut app, m::CHANGE_DURING_PLAY, json!({}));
    let change = &list["changes"][0];
    assert_eq!((list["changes"].as_array().unwrap().len(), change["put_back"].as_bool()), (1, Some(true)), "{list}");
    assert_eq!((&change["in_game"], &change["off"], &change["again_by"]), (&Value::Null, &Value::Null, &json!("undo")), "no game runs");

    let back = call(&mut api, &mut app, m::CHANGE_PUT_BACK, json!({"id": change["id"]}));
    assert_eq!((back["put_back"].as_array().unwrap().len(), back["left"].as_u64()), (1, Some(0)), "{back}");
    assert_eq!(speed(&mut api, &mut app), json!(2.5));
    assert_eq!(code_of(api.call(&mut app, m::CHANGE_PUT_BACK, json!({"id": change["id"]}))), code::INVALID_PARAMS, "it left the list");

    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "map"}));
    assert_eq!(speed(&mut api, &mut app), json!(4.0));
    let kept = call(&mut api, &mut app, m::CHANGE_KEEP, json!({"all": true}));
    assert_eq!(kept, json!({"kept": 1, "left": 0}));
    assert_eq!(speed(&mut api, &mut app), json!(4.0));
}

#[test]
fn one_or_all_has_to_be_said() {
    let t = Temp::new("api-play-changes-which");
    let (mut app, ..) = tags_app(&t.0);
    let mut api = Api::new();
    for method in [m::CHANGE_KEEP, m::CHANGE_PUT_BACK] {
        for params in [json!({}), json!({"id": 1, "all": true}), json!({"id": 1})] {
            assert_eq!(code_of(api.call(&mut app, method, params.clone())), code::INVALID_PARAMS, "{method} {params}");
        }
    }
}
