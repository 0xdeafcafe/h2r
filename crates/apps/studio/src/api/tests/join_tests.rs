//! `join.*` (docs/apps/studio/whole-levels.md, "Join") between two invented
//! floors. No test here reaches an AI account.

use std::sync::Arc;

use super::*;
use crate::app::join::tests::{plank, yard};
use crate::assistant::once::tests::{Programs, shaped};

/// Rough areas over the ends of the two.
fn between([west, east]: [u32; 2]) -> Value {
    json!({
        "from": {"id": west, "within": [[-1.5, -1.0, -0.5], [0.7, 0.4, 0.5]]},
        "to": {"id": east, "points": [[8.4, 0.1, 0.0], [8.9, 0.6, 0.0]]},
    })
}

/// `base` with the members of `more`.
fn with(base: &Value, more: Value) -> Value {
    let mut out = base.clone();
    out.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    out
}

fn why_not(r: Reply) -> (i64, Value) {
    let e = r.unwrap_err();
    (e.code, e.data.map_or(Value::Null, |d| d["error"].clone()))
}

#[test]
fn a_side_that_is_none_is_refused_by_its_name() {
    let (_t, mut app, [west, _]) = yard("api-join-params");
    let mut api = Api::new();
    for (params, names) in [
        (json!({}), "from"),
        (json!({"from": {"id": west}}), "to"),
        (json!({"from": 1, "to": {"id": west}}), "from"),
        (json!({"from": {"id": "west"}, "to": {"id": west}}), "from.id"),
        (json!({"from": {"id": west, "edge": 3}, "to": {"id": west}}), "from"),
        (json!({"from": {"id": west}, "to": {"id": west, "within": [[90, 90, 90], [91, 91, 91]]}}), "Nothing to join to here"),
        (json!({"from": {"id": west}, "to": {"id": 99}}), "99"),
    ] {
        let e = api.call(&mut app, m::JOIN_LOOK, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{params}: {e}");
        assert!(e.message.contains(names), "{params}: {e}");
    }
}

#[test]
fn a_look_says_what_is_there_and_no_point_of_it() {
    let (_t, mut app, ids) = yard("api-join-look");
    let mut api = Api::new();
    let it = call(&mut api, &mut app, m::JOIN_LOOK, between(ids));
    assert_eq!((it["from"]["name"].as_str(), it["to"]["name"].as_str()), (Some("West"), Some("East")));
    assert!((it["frame"]["length"].as_f64().unwrap() - 8.0).abs() < 0.01, "{it}");
    assert!(it["counts"]["edges"].as_u64().unwrap() > 0, "{it}");
    assert_eq!(it["materials"], json!(["metal_floor"]));
    let mut fields: Vec<&str> = it.as_object().unwrap().keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert_eq!(fields, ["counts", "frame", "from", "materials", "to", "with"], "a number of points, and none of them");

    // All of both things is the same edges.
    let all = call(&mut api, &mut app, m::JOIN_LOOK, json!({"from": {"id": ids[0]}, "to": {"id": ids[1]}}));
    assert_eq!(all["frame"], it["frame"]);
}

#[test]
fn straight_across_and_shapes_of_the_callers_own_are_kept() {
    let (_t, mut app, ids) = yard("api-join-keep");
    let mut api = Api::new();
    let sides = between(ids);
    let straight = call(&mut api, &mut app, m::JOIN_STRAIGHT, sides.clone());
    assert_eq!(straight["option"]["state"], "in");
    assert!(straight["option"]["ends"].as_array().unwrap().iter().all(|e| e["is_met"] == true), "{straight}");
    assert_eq!(app.session.stood().len(), 2, "it stands nothing");

    let answer = with(&sides, json!({"answer": plank("A plank")}));
    assert_eq!(call(&mut api, &mut app, m::JOIN_CHECK, answer.clone())["option"]["name"], "A plank");
    let mut wrong = answer.clone();
    wrong["answer"]["shapes"][0]["to"] = json!([800, 0, 0]);
    assert_eq!(code_of(api.call(&mut app, m::JOIN_CHECK, wrong.clone())), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::JOIN_KEEP, wrong)), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::JOIN_KEEP, sides.clone())), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::JOIN_KEEP, json!({"option": 0}))), code::REFUSED, "none were made");

    assert_eq!(call(&mut api, &mut app, m::JOIN_KEEP, answer)["name"], "A plank");
    let kept = call(&mut api, &mut app, m::JOIN_KEEP, with(&sides, json!({"straight": true})));
    assert_eq!(kept["name"], "Straight across");
    assert_eq!(app.session.stood().len(), 4);
}

#[test]
fn a_call_sends_nothing_of_a_disc() {
    let (_t, mut app, ids) = yard("api-join-make");
    let programs = Programs::install(&mut app, Arc::new(|_, _| shaped(&plank("A plank"))));
    let mut api = Api::new();
    let ask = with(&between(ids), json!({"words": "A plank"}));
    for send in [
        Value::Null,
        json!({"send": {"edges": true, "around": 2.0, "materials": true}}),
        json!({"send": {}}),
        json!({"send": {"picture": true}, "confirm": true}),
    ] {
        let params = if send.is_null() { ask.clone() } else { with(&ask, send) };
        let refused = why_not(api.call(&mut app, m::JOIN_MAKE, params.clone()));
        assert_eq!(refused, (code::REFUSED, json!("ai.disc_upload")), "{params}");
    }
    for more in [json!({"words": 3}), json!({"with": "nobody"}), json!({"send": {"around": "far"}}), json!({"confirm": "yes"})] {
        let params = with(&ask, more);
        assert_eq!(code_of(api.call(&mut app, m::JOIN_MAKE, params.clone())), code::INVALID_PARAMS, "{params}");
    }
    assert!(programs.started().is_empty());
    let none = call(&mut api, &mut app, m::JOIN_RESULT, json!({}));
    assert_eq!(none, json!({"run": null, "working": false, "with": null, "options": []}));
    assert_eq!(call(&mut api, &mut app, m::JOIN_STOP, json!({}))["run"], Value::Null);
}
