//! `fog.*` over the invented map (docs/apps/studio/design/fog.md, "Calls"):
//! the calls change what the Fog pane does, a call is one step of Undo, and
//! what cannot be kept or drawn is refused.

use super::*;

pub(super) fn setup(app: &mut App) {
    // Fog is kept in a package.
    app.edits_to_target();
}

fn open(name: &str) -> (Temp, Api, App) {
    let t = Temp::new(name);
    let mut app = app(&t);
    setup(&mut app);
    (t, Api::new(), app)
}

fn close(v: &Value, to: f64) -> bool {
    v.as_f64().is_some_and(|v| (v - to).abs() < 1e-2)
}

#[test]
fn every_fog_method_has_a_short_one_line_help() {
    let brief = call(&mut Api::new(), &mut App::new(), m::METHODS, json!({"prefix": "fog.", "brief": true}));
    let brief = brief.as_array().unwrap();
    assert_eq!(brief.len(), 4, "{brief:?}");
    for d in brief {
        let help = d["help"].as_str().unwrap();
        assert!(!help.is_empty() && !help.ends_with('\u{2026}') && help.chars().count() <= 100, "{d}");
    }
}

#[test]
fn a_preset_and_its_changes_are_each_a_step() {
    let (_t, mut api, mut app) = open("fog-calls");
    let came = call(&mut api, &mut app, m::FOG_STATE, json!({}));
    assert_eq!((&came["air"]["whose"], &came["mist"]), (&json!("level"), &Value::Null));
    assert_eq!(came["mist_refused"], Value::Null);

    let laid = call(&mut api, &mut app, m::FOG_PRESET, json!({"name": "graveyard"}));
    assert_eq!(laid["air"]["whose"], json!("document"));
    assert!(close(&laid["air"]["near"]["full"], 190.0) && laid["mist"]["height"].is_number(), "{laid}");

    let seen = call(&mut api, &mut app, m::FOG_AIR, json!({"sight": 60.0}));
    assert!(close(&seen["air"]["sight"]["far"], 60.0), "{seen}");
    let two = call(
        &mut api,
        &mut app,
        m::FOG_AIR,
        json!({"beyond": {"starts": 100, "full": 500, "colour": [0.5, 0.25, 0.75]}}),
    );
    assert_eq!(two["air"]["near"], seen["air"]["near"], "the other one stays");
    assert!(close(&two["air"]["beyond"]["colour"][1], 0.25));
    let low = call(&mut api, &mut app, m::FOG_MIST, json!({"height": 0.5, "deep": 1.0}));
    assert_eq!(low["mist"]["height"], json!(0.5));
    assert_eq!(low["mist"]["colour"], laid["mist"]["colour"], "what is not given stays");

    for was in [&two, &seen, &laid, &came] {
        app.dispatch(crate::app::Action::Undo);
        let now = call(&mut api, &mut app, m::FOG_STATE, json!({}));
        assert_eq!((&now["air"], &now["mist"]), (&was["air"], &was["mist"]));
    }
}

#[test]
fn mist_goes_by_the_hour_and_can_be_hidden() {
    let (_t, mut api, mut app) = open("fog-hours");
    let laid = call(&mut api, &mut app, m::FOG_MIST, json!({"height": 1.0, "sight": 8.0}));
    assert_eq!(laid["mist"]["height"], json!(1.0));
    let one = call(&mut api, &mut app, m::FOG_MIST, json!({"at": 6.0, "height": 2.0, "amount": 1.0}));
    assert_eq!(one["mist"]["height"]["keys"].as_array().unwrap().len(), 1, "{one}");
    assert_eq!(one["mist"]["sight"], json!(8.0), "what is not given stays");
    let two = call(&mut api, &mut app, m::FOG_MIST, json!({"at": 12.0, "height": 4.0, "amount": 0.25}));
    let keys = two["mist"]["height"]["keys"].as_array().unwrap();
    assert_eq!(keys.iter().map(|k| (&k["at"], &k["value"])).collect::<Vec<_>>(), [(&json!(6.0), &json!(2.0)), (&json!(12.0), &json!(4.0))]);
    assert_eq!(two["mist_hour"], json!(6.0), "the hour there is most of it");
    let all_day = call(&mut api, &mut app, m::FOG_MIST, json!({"height": 3.0, "hidden": true}));
    assert_eq!((&all_day["mist"]["height"], &all_day["mist"]["hidden"]), (&json!(3.0), &json!(true)));
    for bad in [json!({"at": 25, "height": 1}), json!({"at": 6, "height": "high"}), json!({"height": {"keys": []}})] {
        assert_eq!(code_of(api.call(&mut app, m::FOG_MIST, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

#[test]
fn what_is_taken_away_is_gone_and_the_level_can_have_its_own_again() {
    let (_t, mut api, mut app) = open("fog-off");
    let came = call(&mut api, &mut app, m::FOG_STATE, json!({}));
    call(&mut api, &mut app, m::FOG_PRESET, json!({"name": "deep blue"}));
    let clear = call(&mut api, &mut app, m::FOG_AIR, json!({"near": false, "beyond": false}));
    assert_eq!(
        (&clear["air"]["whose"], &clear["air"]["sight"]),
        (&json!("document"), &Value::Null),
        "clear air is the document's too"
    );
    assert_eq!(code_of(api.call(&mut app, m::FOG_AIR, json!({"sight": 40}))), code::REFUSED);
    let own = call(&mut api, &mut app, m::FOG_AIR, json!({"as_it_came": true}));
    assert_eq!(own["air"], came["air"]);
    let none = call(&mut api, &mut app, m::FOG_MIST, json!({"off": true}));
    assert_eq!(none["mist"], Value::Null);
}

#[test]
fn what_cannot_be_kept_or_drawn_is_refused() {
    let (_t, mut api, mut app) = open("fog-refused");
    for (method, bad) in [
        (m::FOG_PRESET, json!({"name": "soup"})),
        (m::FOG_AIR, json!({})),
        (m::FOG_AIR, json!({"near": {"starts": 9, "full": 3}})),
        (m::FOG_MIST, json!({"off": true, "height": 2})),
        (m::FOG_MIST, json!({"colour": "green"})),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, bad.clone())), code::INVALID_PARAMS, "{method} {bad}");
    }
    let glow = api.call(&mut app, m::FOG_MIST, json!({"body": {"glow": 1.0}}));
    assert_eq!(code_of(glow), code::REFUSED, "nothing draws it");
    let sheets = api.call(&mut app, m::FOG_MIST, json!({"sheets": {"amount": 0.5}}));
    assert_eq!(code_of(sheets), code::REFUSED, "the level came with no drifting fog");

    // With no package to go to, a level's fog has nowhere to be.
    let t = Temp::new("fog-nowhere");
    let mut app = super::app(&t);
    let state = call(&mut api, &mut app, m::FOG_STATE, json!({}));
    assert!(state["mist_refused"].as_str().unwrap().contains("package"));
    assert_eq!(code_of(api.call(&mut app, m::FOG_PRESET, json!({"name": "marsh"}))), code::REFUSED);
}
