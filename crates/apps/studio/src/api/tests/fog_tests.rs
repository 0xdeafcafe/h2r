//! `fog.*` over the invented map (docs/apps/studio/design/fog.md, "Calls"):
//! the calls change what the Fog pane does, a call is one step of Undo, and
//! what cannot be kept or drawn is refused.

use super::*;

pub(super) fn setup(app: &mut App) {
    // Fog is kept in a package.
    app.edits_to_target();
    // A hollow to fill, and mist in one place that is drawn.
    crate::app::mist_places::tests::pit(app);
}

fn open(name: &str) -> (Temp, Api, App) {
    let t = Temp::new(name);
    let mut app = app(&t);
    app.edits_to_target();
    app.pairing.engine.lighting = Some(crate::play::engine::Lighting::Retail);
    (t, Api::new(), app)
}

fn close(v: &Value, to: f64) -> bool {
    v.as_f64().is_some_and(|v| (v - to).abs() < 1e-2)
}

#[test]
fn every_fog_method_has_a_short_one_line_help() {
    let brief = call(&mut Api::new(), &mut App::new(), m::METHODS, json!({"prefix": "fog.", "brief": true}));
    let brief = brief.as_array().unwrap();
    assert_eq!(brief.len(), 9, "{brief:?}");
    for d in brief {
        let help = d["help"].as_str().unwrap();
        assert!(!help.is_empty() && !help.ends_with('\u{2026}') && help.chars().count() <= 100, "{d}");
    }
}

#[test]
fn fog_view_selects_the_toolbar_way_and_refuses_an_unknown_way() {
    let (_t, mut api, mut app) = open("fog-view-way");
    let state = call(&mut api, &mut app, m::FOG_VIEW, json!({"way": "box"}));
    assert_eq!(state["way"], "box");
    let bad = api.call(&mut app, m::FOG_VIEW, json!({"view": "off", "way": "sweep"}));
    assert_eq!(bad.unwrap_err().code, code::INVALID_PARAMS);
    let after = call(&mut api, &mut app, m::FOG_STATE, json!({}));
    assert_eq!(after["way"], state["way"]);
    assert_eq!(after["view"], state["view"]);
}

#[test]
fn a_preset_and_its_changes_are_each_a_step() {
    let (_t, mut api, mut app) = open("fog-calls");
    let came = call(&mut api, &mut app, m::FOG_STATE, json!({}));
    assert_eq!((&came["air"]["whose"], &came["mist"]), (&json!("level"), &Value::Null));
    assert_eq!(came["mist_refused"], Value::Null);

    let laid = call(&mut api, &mut app, m::FOG_PRESET, json!({"name": "marsh"}));
    assert_eq!(laid["air"]["whose"], json!("document"));
    assert!(close(&laid["air"]["near"]["full"], 95.0) && laid["mist"]["height"].is_number(), "{laid}");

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
fn mists_are_put_in_order_by_the_row_they_end_up_in() {
    let (_t, mut api, mut app) = open("fog-order");
    setup(&mut app);
    for (name, x) in [("a", 0), ("b", 10), ("c", 20)] {
        let shape = json!({"rectangle": {"at": [x, 0], "size": [4, 4]}});
        call(&mut api, &mut app, m::FOG_PLACE, json!({"name": name, "shape": shape}));
    }
    let names = |state: &Value| -> Vec<String> {
        state["places"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect()
    };
    for (name, row, want) in [("a", 2, ["b", "c", "a"]), ("a", 1, ["b", "a", "c"]), ("c", 0, ["c", "b", "a"]), ("b", 1, ["c", "b", "a"])] {
        let now = call(&mut api, &mut app, m::FOG_ORDER, json!({"name": name, "row": row}));
        assert_eq!(names(&now), want, "{name} to {row}");
    }
    app.dispatch(crate::app::Action::Undo);
    assert_eq!(names(&call(&mut api, &mut app, m::FOG_STATE, json!({}))), ["b", "a", "c"], "a call is one step");
    for bad in [json!({"name": "a", "row": 3}), json!({"name": "nobody", "row": 0}), json!({"name": "a"})] {
        assert_eq!(code_of(api.call(&mut app, m::FOG_ORDER, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

#[test]
fn how_much_of_the_fog_is_shown_is_set_and_told() {
    let (_t, mut api, mut app) = open("fog-view");
    let off = call(&mut api, &mut app, m::FOG_VIEW, json!({"view": "off"}));
    assert_eq!((&off["view"], &off["view_shown"]), (&json!("off"), &json!("all")), "the Fog tool is not in hand");
    app.take_world_tool(crate::app::world_tool::WorldTool::Fog).unwrap();
    let now = call(&mut api, &mut app, m::FOG_STATE, json!({}));
    assert_eq!(now["view_shown"], json!("off"));
    assert!(now["game_view_refused"].is_string(), "Retail's picture is the game's");
    assert_eq!(code_of(api.call(&mut app, m::FOG_VIEW, json!({"view": "game"}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::FOG_VIEW, json!({"view": "none"}))), code::INVALID_PARAMS);
    let all = call(&mut api, &mut app, m::FOG_VIEW, json!({"view": "all"}));
    assert_eq!((&all["view"], &all["view_shown"]), (&json!("all"), &json!("all")));
}

#[test]
fn mist_is_put_in_one_place_changed_filled_and_painted() {
    let (_t, mut api, mut app) = open("fog-places");
    setup(&mut app);
    let laid = call(
        &mut api,
        &mut app,
        m::FOG_PLACE,
        json!({"name": "Over the pit", "shape": {"rectangle": {"at": [0, 0], "size": [4, 4]}}, "sight": 6, "body": {"glow": 0.5}}),
    );
    let one = &laid["places"][0];
    assert_eq!((&one["name"], &one["sight"], &one["on_ground"]), (&json!("Over the pit"), &json!(6.0), &json!(false)));
    assert!(one["floor"].as_f64().unwrap() < -1.9 && close(&one["body"]["glow"], 0.5), "{one}");
    assert_eq!((&laid["picked"], &one["ground"]), (&json!("Over the pit"), &Value::Null));

    let keyed = call(&mut api, &mut app, m::FOG_PLACE, json!({"name": "Over the pit", "at": 6, "amount": 0.25, "edge": 0.5}));
    let one = &keyed["places"][0];
    assert_eq!((one["amount"]["keys"].as_array().unwrap().len(), &one["edge"]), (1, &json!(0.5)));
    assert_eq!(one["sight"], json!(6.0), "what is not given stays");
    let lies = call(&mut api, &mut app, m::FOG_PLACE, json!({"name": "Over the pit", "on_ground": true, "ceiling": 0.5}));
    let one = &lies["places"][0];
    assert_eq!((&one["on_ground"], &one["ceiling"]), (&json!(true), &json!(0.5)));
    assert!(close(&one["floor"], 0.0), "{one}");
    for was in [&keyed, &laid] {
        app.dispatch(crate::app::Action::Undo);
        let now = call(&mut api, &mut app, m::FOG_STATE, json!({}));
        assert_eq!(now["places"], was["places"], "a call is one step");
    }

    let two = call(&mut api, &mut app, m::FOG_FILL, json!({"at": [0.5, 0.5]}));
    assert_eq!((two["places"].as_array().unwrap().len(), &two["picked"]), (2, &json!("mist-1")));
    let three = call(&mut api, &mut app, m::FOG_BRUSH, json!({"dabs": [[20, 0], [21, 0]], "size": 1.5}));
    let painted = &three["places"][2];
    assert_eq!((&painted["painted"], &painted["on_ground"]), (&json!(true), &json!(true)));
    let named = call(&mut api, &mut app, m::FOG_PLACE, json!({"name": "mist-2", "rename": "By the door"}));
    assert_eq!(named["places"][2]["name"], json!("By the door"));
    let gone = call(&mut api, &mut app, m::FOG_PLACE, json!({"name": "By the door", "off": true}));
    assert_eq!(gone["places"].as_array().unwrap().len(), 2);

    for (method, bad) in [
        (m::FOG_PLACE, json!({"name": "new"})),
        (m::FOG_PLACE, json!({"name": "nobody", "off": true})),
        (m::FOG_PLACE, json!({"name": "mist-1", "rename": "a", "sight": 3})),
        (m::FOG_PLACE, json!({"name": "mist-1", "brushed": "00"})),
        (m::FOG_PLACE, json!({"name": "mist-1", "at": 30, "sight": 3})),
        (m::FOG_PLACE, json!({"name": "new", "shape": {"painted": {"at": [0, 0], "size": [1, 1]}}})),
        (m::FOG_FILL, json!({"at": [0]})),
        (m::FOG_BRUSH, json!({"dabs": []})),
        (m::FOG_BRUSH, json!({"dabs": [[0, 0]], "name": "nobody"})),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, bad.clone())), code::INVALID_PARAMS, "{method} {bad}");
    }
    assert_eq!(code_of(api.call(&mut app, m::FOG_FILL, json!({"at": [25, 0]}))), code::REFUSED, "it runs off");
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
    assert_eq!(code_of(glow), code::REFUSED, "Retail draws none");
    let shape = json!({"rectangle": {"at": [0, 0], "size": [4, 4]}});
    let place = api.call(&mut app, m::FOG_PLACE, json!({"name": "new", "shape": shape}));
    assert_eq!(code_of(place), code::REFUSED, "nothing draws that either");
    let sheets = api.call(&mut app, m::FOG_MIST, json!({"sheets": {"amount": 0.5}}));
    assert_eq!(code_of(sheets), code::REFUSED, "the level came with no drifting fog");

    // With no package to go to, a level's fog has nowhere to be.
    let t = Temp::new("fog-nowhere");
    let mut app = super::app(&t);
    let state = call(&mut api, &mut app, m::FOG_STATE, json!({}));
    assert!(state["mist_refused"].as_str().unwrap().contains("package"));
    assert_eq!(code_of(api.call(&mut app, m::FOG_PRESET, json!({"name": "marsh"}))), code::REFUSED);
}
