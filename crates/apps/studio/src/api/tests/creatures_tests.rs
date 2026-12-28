//! `creature.*` over the invented level with one creature
//! (`scenario_edit::fixture::fixture_with_spare`, no game data): the lists,
//! a flock put down and changed as the map's undo steps, its places, what
//! is refused, and the check.

use super::*;

/// The invented level's one creature.
const DEER: &str = r"crea:objects\test\kit";

/// Opens the level with a creature, whose edits go to a package.
pub(super) fn level(api: &mut Api, app: &mut App, t: &Temp) {
    let map = t.path("creatures.map");
    std::fs::write(&map, fixture::fixture_with_spare(*b"crea")).unwrap();
    app.edits_to_target();
    call(api, app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    app.session.set_allow_growth(true);
    app.sync_tags();
}

fn open(name: &str) -> (Temp, Api, App) {
    let t = Temp::new(name);
    let (mut api, mut app) = (Api::new(), app(&t));
    level(&mut api, &mut app, &t);
    (t, api, app)
}

fn herd() -> Value {
    json!({"op": "add", "name": "herd", "manner": "herd", "box": {"at": [4.0, 2.0, 0.0], "size": [12.0, 10.0, 4.0]}})
}

fn close(a: &Value, b: f64) -> bool {
    a.as_f64().is_some_and(|a| (a - b).abs() < 1e-3)
}

#[test]
fn the_kinds_are_the_levels_creatures_and_what_a_flock_is_made_of() {
    let (_t, mut api, mut app) = open("creature-kinds");
    let v = call(&mut api, &mut app, m::CREATURE_KINDS, json!({}));
    assert_eq!((&v["creatures"][0]["id"], &v["creatures"][0]["here"]), (&json!(DEER), &json!(true)));
    let ids = |k: &str| v[k].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(ids("manners"), ["birds", "fish", "herd", "swarm", "passing"]);
    let numbers = ids("numbers");
    for rule in v["rules"].as_array().unwrap() {
        assert!(rule["numbers"].as_array().unwrap().iter().all(|n| numbers.iter().any(|id| n == id)), "{rule}");
    }
}

#[test]
fn a_flock_is_put_down_listed_and_undone() {
    let (_t, mut api, mut app) = open("creature-add");
    let v = call(&mut api, &mut app, m::CREATURE_EDIT, herd());
    assert_eq!(v["selected"], json!({"flock": 0}));
    assert_eq!((&v["flock"]["name"], &v["flock"]["creature"], &v["flock"]["manner"]), (&json!("herd"), &json!(DEER), &json!("herd")));
    let place = &v["flock"]["area"]["box"];
    assert!(close(&place["at"][0], 4.0) && close(&place["at"][1], 2.0) && close(&place["size"][0], 12.0), "{place}");
    assert_eq!(v["flock"]["sources"].as_array().unwrap().len(), 1);
    assert_eq!(v["flock"]["problems"], json!([]));
    assert_eq!(app.creatures.manner, None, "the tool holds what it held");

    let v = call(&mut api, &mut app, m::CREATURE_LIST, json!({}));
    assert_eq!((v["flocks"].as_array().unwrap().len(), &v["selected"]), (1, &json!({"flock": 0})));
    app.dispatch(Action::Undo);
    let v = call(&mut api, &mut app, m::CREATURE_LIST, json!({}));
    assert_eq!((&v["flocks"], &v["selected"]), (&json!([]), &Value::Null));
}

#[test]
fn what_is_set_together_is_one_step() {
    let (_t, mut api, mut app) = open("creature-set");
    call(&mut api, &mut app, m::CREATURE_EDIT, herd());
    let was = app.session.flocks().to_vec();
    let set = json!({"op": "set", "flock": 0, "name": "deer", "count": [2, 9], "rules": {"danger": false}, "numbers": {"wander": 0.7, "angle": 90.0},
        "held": true, "waits": true, "box": {"at": [0.0, 0.0, 0.0], "size": [20.0, 8.0, 3.0], "yaw": 0.5}});
    let f = call(&mut api, &mut app, m::CREATURE_EDIT, set)["flock"].clone();
    assert_eq!((&f["name"], &f["count"], &f["held"], &f["waits"], &f["manner"]), (&json!("deer"), &json!([2, 9]), &json!(true), &json!(true), &Value::Null));
    assert!(!f["rules"].as_array().unwrap().contains(&json!("danger")));
    assert!(close(&f["numbers"]["wander"], 0.7) && close(&f["numbers"]["angle"], 90.0), "{f}");
    assert!((app.session.flocks()[0].numbers[::content::creatures_doc::N::Angle] - 90f32.to_radians()).abs() < 1e-5, "the document has radians");
    assert!(close(&f["area"]["box"]["yaw"], 0.5) && close(&f["area"]["box"]["at"][0], 0.0), "{f}");
    app.dispatch(Action::Undo);
    assert_eq!(app.session.flocks(), was, "one step");

    // One that is refused leaves nothing of the rest.
    let bad = json!({"op": "set", "flock": 0, "name": "kept_out", "count": [9, 2]});
    assert!(api.call(&mut app, m::CREATURE_EDIT, bad).is_err());
    assert_eq!(app.session.flocks(), was);

    // Nor of the box it would have had, where it stays in none.
    call(&mut api, &mut app, m::CREATURE_EDIT, json!({"op": "set", "flock": 0, "volume": -1}));
    let volumes = |app: &App| app.session.volumes().unwrap().triggers.len();
    let (was, had) = (app.session.flocks().to_vec(), volumes(&app));
    let place = json!({"at": [0.0, 0.0, 0.0], "size": [9.0, 9.0, 3.0]});
    assert!(api.call(&mut app, m::CREATURE_EDIT, json!({"op": "set", "flock": 0, "box": place, "count": [9, 2]})).is_err());
    assert_eq!((app.session.flocks(), volumes(&app)), (&was[..], had));
    let v = call(&mut api, &mut app, m::CREATURE_EDIT, json!({"op": "set", "flock": 0, "box": place, "count": [2, 5]}));
    assert_eq!((&v["flock"]["area"]["volume"], &v["flock"]["count"]), (&json!(had), &json!([2, 5])));
}

#[test]
fn places_are_added_changed_and_taken_out() {
    let (_t, mut api, mut app) = open("creature-places");
    call(&mut api, &mut app, m::CREATURE_EDIT, herd());
    let v = call(&mut api, &mut app, m::CREATURE_EDIT, json!({"op": "source", "flock": 0, "at": [1.0, 2.0, 0.0], "yaw": 1.0}));
    assert_eq!(v["selected"], json!({"flock": 0, "source": 1}));
    let v = call(&mut api, &mut app, m::CREATURE_EDIT, json!({"op": "source", "flock": 0, "index": 1, "radius": 2.5}));
    let s = &v["flock"]["sources"][1];
    assert!(s["at"] == json!([1.0, 2.0, 0.0]) && close(&s["yaw"], 1.0) && close(&s["radius"], 2.5), "{s}");
    let v = call(&mut api, &mut app, m::CREATURE_EDIT, json!({"op": "sink", "flock": 0, "at": [8.0, 2.0, 0.0]}));
    assert!(v["flock"]["rules"].as_array().unwrap().contains(&json!("sink")), "an end is made for");
    call(&mut api, &mut app, m::CREATURE_EDIT, json!({"op": "remove", "flock": 0, "sink": 0}));
    let v = call(&mut api, &mut app, m::CREATURE_EDIT, json!({"op": "copy", "flock": 0}));
    assert_eq!((&v["selected"], &v["flock"]["sinks"]), (&json!({"flock": 1}), &json!([])));
    let v = call(&mut api, &mut app, m::CREATURE_EDIT, json!({"op": "remove", "flock": 1}));
    assert_eq!((&v["selected"], &v["flock"]), (&Value::Null, &Value::Null));
}

#[test]
fn wrong_calls_say_so_and_change_nothing() {
    let (_t, mut api, mut app) = open("creature-bad");
    call(&mut api, &mut app, m::CREATURE_EDIT, herd());
    let was = app.session.flocks().to_vec();
    for params in [
        json!({"op": "fly"}),
        json!({"op": "add"}),
        json!({"op": "add", "box": {"at": [0, 0, 0], "size": [0, 1, 1]}}),
        json!({"op": "add", "manner": "stampede", "box": {"at": [0, 0, 0], "size": [9, 9, 9]}}),
        json!({"op": "add", "creature": "weap:a", "box": {"at": [0, 0, 0], "size": [9, 9, 9]}}),
        json!({"op": "set", "flock": 0}),
        json!({"op": "set", "flock": 7, "name": "a"}),
        json!({"op": "set", "flock": 0, "rules": {"perch": true}}),
        json!({"op": "set", "flock": 0, "numbers": {"wander": "much"}}),
        json!({"op": "set", "flock": 0, "volume": 99}),
        json!({"op": "source", "flock": 0}),
        json!({"op": "source", "flock": 0, "index": 5, "at": [0, 0, 0]}),
        json!({"op": "remove", "sink": 0}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::CREATURE_EDIT, params.clone())), code::INVALID_PARAMS, "{params}");
    }
    assert_eq!(app.session.flocks(), was);
    assert_eq!(code_of(api.call(&mut app, m::CREATURE_SELECT, json!({"flock": 3}))), code::INVALID_PARAMS);
}

#[test]
fn the_tool_holds_what_the_next_flock_is() {
    let (_t, mut api, mut app) = open("creature-tool");
    let v = call(&mut api, &mut app, m::CREATURE_TOOL, json!({}));
    assert_eq!((&v["placing"], &v["creature"], &v["moving"], &v["in_hand"]), (&json!("flock"), &json!(DEER), &json!(true), &json!(false)));
    let v = call(&mut api, &mut app, m::CREATURE_TOOL, json!({"placing": null, "manner": "swarm", "moving": false}));
    assert_eq!((&v["placing"], &v["manner"], &v["moving"]), (&Value::Null, &json!("swarm"), &json!(false)));
    let v = call(&mut api, &mut app, m::CREATURE_TOOL, json!({"flight": true, "restart": true, "moving": false}));
    assert_eq!(v["flight"], true);
    assert_eq!(v["moving"], false);
    assert!(app.session.flocks().is_empty());
}

#[test]
fn the_check_names_the_flock_that_does_nothing() {
    let (_t, mut api, mut app) = open("creature-check");
    call(&mut api, &mut app, m::CREATURE_EDIT, herd());
    let run = |api: &mut Api, app: &mut App| call(api, app, m::CHECK_RUN, json!({"what": "creatures"}))["findings"].as_array().unwrap().clone();
    assert!(run(&mut api, &mut app).is_empty());
    call(&mut api, &mut app, m::CREATURE_EDIT, json!({"op": "remove", "flock": 0, "source": 0}));
    let found = run(&mut api, &mut app);
    assert_eq!((found.len(), &found[0]["target"], &found[0]["area"]), (1, &json!("flock:0"), &json!("creatures")));
}
