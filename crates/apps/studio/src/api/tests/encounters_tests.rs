//! `encounters.*` over the invented campaign encounter
//! (`scenario_edit::fixture::fixture_with_encounters`, no game data): the
//! list, a selection with its fields, edits as the map's undo steps,
//! growth behind its switch, and fill.

use super::*;

#[test]
fn add_character_resolves_only_character_paths_and_reuses_the_slot() {
    let t = Temp::new("encounters-character");
    let mut app = app(&t);
    let mut api = Api::new();
    let map = t.path("character.map");
    std::fs::write(&map, fixture::fixture_with_spare_character()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    app.session.set_allow_growth(true);
    let add = |path: &str| json!({"op":"add", "kind":"character", "tag":path});
    for path in [r"objects\test\blaster", "missing"] {
        assert_eq!(code_of(api.call(&mut app, m::ENCOUNTERS_EDIT, add(path))), code::INVALID_PARAMS);
    }
    let path = r"objects\test\kit";
    for _ in 0..2 {
        let reply = call(&mut api, &mut app, m::ENCOUNTERS_EDIT, add(path));
        assert_eq!(reply["character"], 2);
    }
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    assert_eq!(v["characters"][2]["tag"], path);
    assert_eq!(v["characters"].as_array().unwrap().len(), 3);
}

fn open(t: &Temp, at_end: bool) -> (Api, App) {
    let bytes = if at_end { fixture::fixture_with_encounters_at_end() } else { fixture::fixture_with_encounters() };
    open_from(t, bytes)
}

fn open_from(t: &Temp, bytes: Vec<u8>) -> (Api, App) {
    let mut app = app(t);
    let mut api = Api::new();
    let map = t.path("encounters.map");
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

/// What the disc's own level has is no problem: the list has what an edit
/// brought, and the check itself still says all of it.
#[test]
fn the_problems_list_has_only_what_an_edit_of_a_disc_level_brought() {
    let t = Temp::new("encounters-problems");
    let (mut api, mut app) = open(&t, false);
    let rows = |api: &mut Api, app: &mut App| -> Vec<Value> {
        let v = call(api, app, m::PROBLEMS_LIST, json!({"source": "check"}));
        v["problems"].as_array().unwrap().iter().filter(|p| p["area"] == "encounters").cloned().collect()
    };
    let all = call(&mut api, &mut app, m::ENCOUNTERS_CHECK, json!({}));
    assert!(!all["findings"].as_array().unwrap().is_empty(), "{all}");
    assert_eq!(rows(&mut api, &mut app), Vec::<Value>::new());
    app.session.set_allow_growth(true);
    call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "add", "kind": "squad", "name": "empty"}));
    let new = rows(&mut api, &mut app);
    assert!(!new.is_empty() && new.iter().all(|p| p["message"].as_str().unwrap().contains("empty")), "{new:?}");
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
    assert_eq!(app.desk().encounter_selected(), Some(scenario_edit::encounters::Target::Start(0, 1)));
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

#[test]
fn a_squad_with_a_place_comes_with_its_first_member_as_one_step() {
    let t = Temp::new("encounters-place-squad");
    let (mut api, mut app) = open_from(&t, fixture::fixture_with_encounters_and_room());
    app.session.set_allow_growth(true);
    let collision = app.session.collision().expect("the fixture's collision");
    let encounters = &app.session.encounters().unwrap().now;
    for raw in &encounters.zones[0].positions {
        let point = scenario_edit::encounters::position_at(raw);
        assert_eq!(collision.locate(point, None).map(|hit| hit.bsp), Some(0), "{point:?}");
    }
    let add = |more: Value| {
        let mut p = json!({"op": "add", "kind": "squad", "position": [19.0, 8.0, 0.0], "facing": 0.5});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    // With none selected it is of the map's first character.
    let v = call(&mut api, &mut app, m::ENCOUNTERS_EDIT, add(json!({"name": "hall"})));
    assert_eq!(v["target"], json!({"kind": "start", "squad": 2, "index": 0}));
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    let hall = &v["squads"][2];
    assert_eq!((&hall["name"], &hall["zone"]), (&json!("hall"), &json!(0)), "the zone nearest to it");
    assert_eq!(hall["starts"][0]["position"], json!([19.0, 8.0, 0.0]));
    assert_eq!(hall["character"], v["characters"][0]["tag"]);
    app.dispatch(Action::Undo);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    assert_eq!(v["squads"].as_array().unwrap().len(), 2, "one step");
    // With one selected it is like that one.
    call(&mut api, &mut app, m::ENCOUNTERS_SELECT, json!({"target": {"kind": "squad", "index": 1}}));
    call(&mut api, &mut app, m::ENCOUNTERS_EDIT, add(json!({})));
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    let (like, new) = (&v["squads"][1], &v["squads"][2]);
    for field in ["group", "team", "character", "order"] {
        assert_eq!(new[field], like[field], "{field}");
    }
    assert_eq!(new["name"], "squad_0");
}

#[test]
fn a_squad_that_uses_all_its_members_goes_on_to() {
    let t = Temp::new("encounters-counts");
    let (mut api, mut app) = open(&t, true);
    app.session.set_allow_growth(true);
    let counts = |api: &mut Api, app: &mut App| {
        let v = call(api, app, m::ENCOUNTERS_LIST, json!({}));
        (v["squads"][0]["normal"].clone(), v["squads"][0]["legendary"].clone())
    };
    assert_eq!(counts(&mut api, &mut app), (json!(2), json!(2)));
    call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "set", "target": {"kind": "squad", "index": 0}, "fields": {"normal_count": 1}}));
    call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "add", "kind": "start", "squad": 0, "position": [1.0, 2.0, 3.0]}));
    assert_eq!(counts(&mut api, &mut app), (json!(1), json!(3)), "one that holds some back is left");
    call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "remove", "target": {"kind": "start", "squad": 0, "index": 2}}));
    assert_eq!(counts(&mut api, &mut app), (json!(1), json!(2)));
}

/// One floor sector from -50 to 50 across, at z 0, as the level's AI
/// pathfinding.
fn floor() -> scenario_edit::nav_view::LevelPathfinding {
    use scenario_edit::nav_view::{LevelPathfinding, Sector, ring_normal};
    let ring = vec![[-50.0, -50.0, 0.0], [50.0, -50.0, 0.0], [50.0, 50.0, 0.0], [-50.0, 50.0, 0.0]];
    let mut l = LevelPathfinding::default();
    l.sectors = vec![Sector { bsp: 0, sector: 0, flags: 0, hint: 0xffff, links: vec![], normal: ring_normal(&ring), ring }];
    l
}

fn sector_of(api: &mut Api, app: &mut App, zone: u64, index: u64) -> Value {
    let v = call(api, app, m::ENCOUNTERS_SELECT, json!({"target": {"kind": "position", "zone": zone, "index": index}}));
    v["fields"].as_array().unwrap().iter().find(|f| f["name"] == "sector").unwrap()["value"].clone()
}

#[test]
fn the_check_names_what_is_missing_and_bind_fixes_the_sectors() {
    let t = Temp::new("encounters-check");
    let (mut api, mut app) = open(&t, true);
    // No pathfinding: the check says so first, and bind refuses.
    let v = call(&mut api, &mut app, m::ENCOUNTERS_CHECK, json!({}));
    assert_eq!(v["findings"][0]["code"], "no_pathfinding", "{v}");
    assert_eq!(v["pathfinding"]["sectors"], 0);
    assert_eq!(code_of(api.call(&mut app, m::ENCOUNTERS_EDIT, json!({"op": "bind"}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::ENCOUNTERS_CHECK, json!({"severity": "loud"}))), code::INVALID_PARAMS);
    // Over a floor, unbound positions are bindable, and bind is one step.
    app.session.set_ground_pathfinding(Some(floor()));
    let v = call(&mut api, &mut app, m::ENCOUNTERS_CHECK, json!({}));
    assert!(v["findings"].as_array().unwrap().iter().all(|f| f["code"] != "no_pathfinding"), "{v}");
    let v = call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "bind"}));
    assert!(v["missed"].as_array().unwrap().is_empty(), "{v}");
    assert_eq!(sector_of(&mut api, &mut app, 0, 0), json!(0));
    let v = call(&mut api, &mut app, m::ENCOUNTERS_CHECK, json!({"code": "position_unbound"}));
    assert_eq!(v["findings"], json!([]), "{v}");
    let v = call(&mut api, &mut app, m::ENCOUNTERS_CHECK, json!({"severity": "error"}));
    assert!(v["findings"].as_array().unwrap().iter().all(|f| f["severity"] == "error"));
}

#[test]
fn fill_on_sectors_binds_what_it_adds_and_a_placed_position_is_bound() {
    let t = Temp::new("encounters-fill-sectors");
    let (mut api, mut app) = open(&t, true);
    app.session.set_allow_growth(true);
    // No pathfinding: sectors only refuses; a bad source is a bad param.
    let r = api.call(&mut app, m::ENCOUNTERS_EDIT, json!({"op": "fill", "zone": 0, "area": 0, "source": "sectors"}));
    assert_eq!(code_of(r), code::REFUSED);
    let r = api.call(&mut app, m::ENCOUNTERS_EDIT, json!({"op": "fill", "zone": 0, "area": 0, "source": "air"}));
    assert_eq!(code_of(r), code::INVALID_PARAMS);
    app.session.set_ground_pathfinding(Some(floor()));
    let v = call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "fill", "zone": 0, "area": 0, "count": 4, "spacing": 1.0, "source": "auto"}));
    let added = v["added"].as_array().unwrap().clone();
    assert!(!added.is_empty() && added.len() <= 4, "{v}");
    for a in &added {
        assert_eq!(sector_of(&mut api, &mut app, 0, a["index"].as_u64().unwrap()), json!(0), "{a}");
    }
    let v = call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "add", "kind": "position", "zone": 0, "area": 1, "position": [3.0, 3.0, 0.0]}));
    let i = v["target"]["index"].as_u64().unwrap();
    assert_eq!(sector_of(&mut api, &mut app, 0, i), json!(0));
    // Moved off the floor, it loses its sector in the same step.
    call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "set", "target": {"kind": "position", "zone": 0, "index": i}, "fields": {"position": [3.0, 3.0, 9.0]}}));
    assert_eq!(sector_of(&mut api, &mut app, 0, i), json!(u32::MAX));
}

#[test]
fn live_needs_a_paired_game() {
    let t = Temp::new("encounters-live");
    let (mut api, mut app) = open(&t, false);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIVE, json!({}));
    assert_eq!(v["on"], false);
    assert_eq!(v["actors"], json!([]));
    assert_eq!(code_of(api.call(&mut app, m::ENCOUNTERS_LIVE, json!({"on": true}))), code::REFUSED);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIVE, json!({"on": false}));
    assert_eq!(v["on"], false);
}

#[test]
fn an_orders_areas_are_added_and_removed_as_undo_steps() {
    let t = Temp::new("encounters-order");
    let (mut api, mut app) = open(&t, true);
    let bad = |api: &mut Api, app: &mut App, p: Value| code_of(api.call(app, m::ENCOUNTERS_EDIT, p));
    assert_eq!(bad(&mut api, &mut app, json!({"op": "order", "order": 0})), code::INVALID_PARAMS, "add or remove");
    assert_eq!(bad(&mut api, &mut app, json!({"op": "order", "order": 0, "set": "third", "remove": 0})), code::INVALID_PARAMS);
    assert_eq!(bad(&mut api, &mut app, json!({"op": "order", "order": 0, "add": {"zone": 0, "area": 0, "kind": 5}})), code::INVALID_PARAMS);
    let v = call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "order", "order": 0, "remove": 0}));
    assert_eq!(v["target"], json!({"kind": "order", "index": 0}));
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    assert_eq!(v["orders"][0]["primary"], json!([]));
    app.dispatch(Action::Undo);
    app.session.set_allow_growth(true);
    call(&mut api, &mut app, m::ENCOUNTERS_EDIT, json!({"op": "order", "order": 0, "set": "secondary", "add": {"zone": 0, "area": 0, "kind": 1}}));
    let v = call(&mut api, &mut app, m::ENCOUNTERS_LIST, json!({}));
    assert_eq!(v["orders"][0]["primary"], json!([{"kind": 2, "zone": 0, "area": 1}]), "the removal was undone");
    assert_eq!(v["orders"][0]["secondary"], json!([{"kind": 1, "zone": 0, "area": 0}]));
}
