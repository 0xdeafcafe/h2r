//! `encounters.*` over the invented campaign encounter
//! (`scenario_edit::fixture::fixture_with_encounters`, no game data): the
//! list, a selection with its fields, edits as the map's undo steps,
//! growth behind its switch, and fill.

use super::*;

fn open(t: &Temp, at_end: bool) -> (Api, App) {
    let mut app = app(t);
    let mut api = Api::new();
    let map = t.path("encounters.map");
    let bytes = if at_end { fixture::fixture_with_encounters_at_end() } else { fixture::fixture_with_encounters() };
    std::fs::write(&map, bytes).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    (api, app)
}

#[test]
fn the_list_has_squads_spawns_zones_areas_and_orders() {
    let t = Temp::new("encounters-list");
    let (mut api, mut app) = open(&t, false);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    assert!(v.get("error").is_none(), "{v}");
    assert_eq!(v["groups"][0]["name"], "assault");
    assert_eq!(v["groups"][1]["squads"], json!([1]));
    let squads = v["squads"].as_array().unwrap();
    assert_eq!(squads.len(), 2);
    assert_eq!(squads[0]["name"], "grunts");
    assert_eq!(squads[0]["weapon"], "objects\\test\\blaster");
    assert_eq!(squads[0]["starts"][1]["position"], json!([12.0, 0.0, 0.0]));
    assert_eq!(squads[0]["starts"][1]["own_character"], true);
    assert_eq!(squads[0]["starts"][0]["weapon"], "objects\\test\\blaster", "the squad's weapon");
    assert_eq!(v["zones"][0]["areas"][1]["name"], "back");
    assert_eq!(v["zones"][0]["areas"][0]["positions"], json!([0, 1]));
    assert_eq!(v["orders"][0]["primary"][0], json!({"kind": 2, "zone": 0, "area": 1}));
    assert_eq!(v["characters"].as_array().unwrap().len(), 2);
    assert_eq!(v["unsaved"], false);
    // Search keeps what has every word.
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({"search": "elite"}));
    assert_eq!(v["squads"].as_array().unwrap().len(), 1);
    assert_eq!(v["zones"].as_array().unwrap().len(), 0);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({"search": "back"}));
    assert_eq!(v["zones"].as_array().unwrap().len(), 1);
}

#[test]
fn a_selection_reads_its_fields_and_an_edit_is_one_undo_step() {
    let t = Temp::new("encounters-edit");
    let (mut api, mut app) = open(&t, false);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_SELECT, json!({"target": {"kind": "start", "squad": 0, "index": 1}}));
    let fields = v["fields"].as_array().unwrap();
    assert_eq!(fields[0]["name"], "position");
    assert_eq!(fields[0]["value"], json!([12.0, 0.0, 0.0]));
    assert!(fields.iter().any(|f| f["name"] == "vehicle" && f["folded"] == true));
    assert_eq!(app.encounter_selected(), Some(scenario_edit::encounters::Target::Start(0, 1)));
    let v = call(
        &mut api,
        &mut app,
        m::ENCOUNTERS_EDIT,
        json!({"op": "set", "target": {"kind": "start", "squad": 0, "index": 1}, "fields": {"position": [5.0, 6.0, 7.0], "facing": 1.0, "character": -1}}),
    );
    assert_eq!(v["unsaved"], true);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    assert_eq!(v["squads"][0]["starts"][1]["position"], json!([5.0, 6.0, 7.0]));
    assert_eq!(v["squads"][0]["starts"][1]["own_character"], false);
    app.dispatch(Action::Undo);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    assert_eq!(v["squads"][0]["starts"][1]["position"], json!([12.0, 0.0, 0.0]), "three fields, one step");
    assert_eq!(v["unsaved"], false);
    // Wrong requests say what is wrong; refusals say why.
    let bad = |api: &mut Api, app: &mut App, p: Value| code_of(api.call(app, m::ENCOUNTERS_EDIT, p));
    assert_eq!(bad(&mut api, &mut app, json!({"op": "set", "target": {"kind": "squad", "index": 9}, "fields": {"normal_count": 1}})), code::INVALID_PARAMS);
    assert_eq!(bad(&mut api, &mut app, json!({"op": "set", "target": {"kind": "squad", "index": 0}, "fields": {"nope": 1}})), code::INVALID_PARAMS);
    assert_eq!(bad(&mut api, &mut app, json!({"op": "set", "target": {"kind": "squad", "index": 0}, "fields": {"character": 7}})), code::INVALID_PARAMS);
    assert_eq!(bad(&mut api, &mut app, json!({"op": "remove", "target": {"kind": "squad", "index": 0}})), code::REFUSED);
    assert_eq!(
        bad(&mut api, &mut app, json!({"op": "add", "kind": "position", "zone": 0, "area": 0, "position": [1.0, 2.0, 3.0]})),
        code::REFUSED,
        "growth is off"
    );
}

#[test]
fn adds_and_fill_grow_the_blocks_once_growth_is_on() {
    let t = Temp::new("encounters-add");
    let (mut api, mut app) = open(&t, true);
    app.session.set_allow_growth(true);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "add", "kind": "squad"}));
    assert_eq!(v["target"], json!({"kind": "squad", "index": 2}));
    let v = call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "add", "kind": "start", "squad": 2, "position": [1.0, 2.0, 3.0], "facing": 0.5}));
    assert_eq!(v["target"], json!({"kind": "start", "squad": 2, "index": 0}));
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    assert_eq!(v["squads"][2]["name"], "squad_0");
    assert_eq!(v["selected"], json!({"kind": "start", "squad": 2, "index": 0}));
    let v = call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "add", "kind": "position", "zone": 0, "area": 1, "position": [21.0, 8.0, 0.0]}));
    assert_eq!(v["target"], json!({"kind": "position", "zone": 0, "index": 3}));
    // The fixture has no level geometry: Fill finds no ground and says so.
    let r = api.call(&mut app, m::ENCOUNTERS_EDIT, json!({"op": "fill", "zone": 0, "area": 0, "count": 4}));
    assert_eq!(code_of(r), code::REFUSED);
    // Over a floor, it adds them to the area in one step.
    app.session.set_world_for_tests(vec![
        scenario_edit::geometry::Tri { p: [[0.0, 0.0, 0.0], [40.0, 0.0, 0.0], [0.0, 40.0, 0.0]], n: [0.0, 0.0, 1.0] },
    ]);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "fill", "zone": 0, "area": 0, "count": 4, "spacing": 1.0}));
    let added = v["added"].as_array().unwrap();
    assert!(!added.is_empty() && added.len() <= 4, "{v}");
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    let front = v["zones"][0]["areas"][0]["positions"].as_array().unwrap().len();
    assert_eq!(front, 2 + added.len());
    app.dispatch(Action::Undo);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    assert_eq!(v["zones"][0]["areas"][0]["positions"].as_array().unwrap().len(), 2, "fill is one step");
}
