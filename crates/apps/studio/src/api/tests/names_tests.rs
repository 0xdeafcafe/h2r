//! `names.*` over the invented map: its object names all read `nm` until
//! one is given.

use super::*;

fn names(api: &mut Api, app: &mut App, params: Value) -> Value {
    call(api, app, m::NAMES_LIST, params)["names"].clone()
}

#[test]
fn objects_volumes_and_squads_are_named_and_looked_up() {
    let t = Temp::new("names-set");
    let mut app = app(&t);
    let mut api = Api::new();
    let map = t.path("named.map");
    std::fs::write(&map, fixture::fixture_with_named_volumes()).unwrap();
    call(
        &mut api,
        &mut app,
        m::SOURCE_OPEN,
        json!({"path": map.display().to_string()}),
    );
    let gun = json!({"kind": "object", "block": "weapons", "index": 0, "name": "big_gun"});
    let row = json!({
        "kind": "object", "index": 2, "name": "big_gun",
        "of": {"block": "weapons", "index": 0}, "script_value": "0xffff0002",
    });
    assert_eq!(call(&mut api, &mut app, m::NAMES_SET, gun)["name"], row);
    assert_eq!(
        names(&mut api, &mut app, json!({"query": "BIG"})),
        json!([row])
    );
    call(
        &mut api,
        &mut app,
        m::NAMES_SET,
        json!({"kind": "volume", "index": 1, "name": "cellar"}),
    );
    let volumes = names(&mut api, &mut app, json!({"kind": "volume"}));
    assert_eq!(volumes[0]["name"], "yard");
    assert_eq!(
        (
            volumes[1]["name"].clone(),
            volumes[1]["script_value"].clone()
        ),
        (json!("cellar"), json!("0x00000001"))
    );

    // One name each, and taking one off is said, not left out.
    let taken = json!({"kind": "volume", "index": 1, "name": "yard"});
    assert_eq!(
        code_of(api.call(&mut app, m::NAMES_SET, taken)),
        code::REFUSED
    );
    let silent = json!({"kind": "volume", "index": 1});
    assert_eq!(
        code_of(api.call(&mut app, m::NAMES_SET, silent)),
        code::INVALID_PARAMS
    );
    let off = json!({"kind": "volume", "index": 1, "name": null});
    assert_eq!(
        call(&mut api, &mut app, m::NAMES_SET, off)["name"],
        Value::Null
    );
    // Each is one undo step of the map.
    for _ in 0..3 {
        call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "map"}));
    }
    assert!(!app.session.is_dirty());
}

#[test]
fn a_squad_keeps_a_name_no_other_squad_or_group_has() {
    let t = Temp::new("names-squad");
    let mut app = app(&t);
    let mut api = Api::new();
    let map = t.path("encounters.map");
    std::fs::write(&map, fixture::fixture_with_encounters()).unwrap();
    call(
        &mut api,
        &mut app,
        m::SOURCE_OPEN,
        json!({"path": map.display().to_string()}),
    );
    let set = |name: Value| json!({"kind": "squad", "index": 0, "name": name});
    let made = call(&mut api, &mut app, m::NAMES_SET, set(json!("vanguard")));
    assert_eq!(made["name"]["name"], "vanguard");
    assert_eq!(
        code_of(api.call(&mut app, m::NAMES_SET, set(json!("Assault")))),
        code::REFUSED
    );
    assert_eq!(
        code_of(api.call(&mut app, m::NAMES_SET, set(Value::Null))),
        code::INVALID_PARAMS
    );
    let groups = names(&mut api, &mut app, json!({"kind": "squad_group"}));
    assert_eq!(groups[1]["script_value"], "0x40000001");
}

#[test]
fn a_device_group_is_added_named_and_given_to_a_machine() {
    let t = Temp::new("names-device-group");
    let mut app = app(&t);
    let mut api = Api::new();
    let map = t.path("devices.map");
    std::fs::write(&map, fixture::fixture_at_end()).unwrap();
    call(
        &mut api,
        &mut app,
        m::SOURCE_OPEN,
        json!({"path": map.display().to_string()}),
    );
    app.session.set_allow_growth(true);
    for block in ["device_groups", "machines"] {
        call(&mut api, &mut app, m::SCENARIO_ADD, json!({"block": block}));
    }
    let name = |index: usize| json!({"kind": "device_group", "index": index, "name": "gate"});
    let named = call(&mut api, &mut app, m::NAMES_SET, name(0));
    let row = json!({
        "kind": "device_group", "index": 0, "name": "gate", "of": null, "script_value": "0xe5640000",
    });
    assert_eq!(named["name"], row);
    assert_eq!(
        names(&mut api, &mut app, json!({"kind": "device_group"})),
        json!([row])
    );
    assert_eq!(
        code_of(api.call(&mut app, m::NAMES_SET, name(1))),
        code::INVALID_PARAMS
    );

    let mut power = |api: &mut Api, group: i64| {
        api.call(
            &mut app,
            m::SCENARIO_SET,
            json!({"block": "machines", "index": 0, "field": "power group", "value": group}),
        )
    };
    assert_eq!(power(&mut api, 0).unwrap()["value"], 0);
    assert!(power(&mut api, 1).is_err(), "the level has one group");
    let used = json!({"block": "device_groups", "index": 0});
    assert_eq!(
        code_of(api.call(&mut app, m::SCENARIO_DELETE, used)),
        code::REFUSED,
        "a machine names it"
    );
}

#[test]
fn volume_and_script_references_step_together() {
    use crate::app::scripts::tests::{exe, tables};

    let t = Temp::new("names-script-rename");
    let mut app = app(&t);
    let mut api = Api::new();
    let map = t.path("example.map");
    let mut bytes = fixture::fixture_with_named_volumes();
    let payload = &mut bytes[fixture::sfile(0)..fixture::sfile(fixture::SCNR_SIZE)];
    tables().write(payload, fixture::META + fixture::SCNR as u32, 0xa00);
    std::fs::write(&map, bytes).unwrap();
    std::fs::write(t.path("default.xbe"), exe().xbe()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    app.session.set_allow_growth(true);
    let rules = "rules \"Example\" 1\ntype slayer\n\nlabel yard: zone\n";
    app.rules.opened = true;
    app.rules.set_text(rules.to_owned());

    let edit = |preview| json!({
        "kind": "volume", "index": 0, "name": "cellar",
        "preview": preview, "update_scripts": true,
    });
    let before = call(&mut api, &mut app, m::NAMES_SET, edit(true));
    assert_eq!(before["name"]["name"], "yard");
    assert_eq!(before["references"], json!({"compiled": 1, "drafts": 0, "game_type": 1}));
    let compiled = |app: &App, name: &str| {
        assert!(app.scripts_loaded().unwrap().entry(hs::Item::Script(1)).unwrap().source.source.contains(name));
    };
    compiled(&app, "(invented_watch zone)");
    let after = call(&mut api, &mut app, m::NAMES_SET, edit(false));
    assert_eq!(after["name"]["name"], "cellar");
    compiled(&app, "(invented_watch cellar)");
    assert!(app.rules.text.contains("= \"cellar\""));

    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "map"}));
    assert_eq!(app.session.volumes().unwrap().triggers[0].name.as_deref(), Some("yard"));
    compiled(&app, "(invented_watch zone)");
    assert_eq!(app.rules.text, rules);
    call(&mut api, &mut app, m::DOC_REDO, json!({"doc": "map"}));
    assert_eq!(app.session.volumes().unwrap().triggers[0].name.as_deref(), Some("cellar"));
    compiled(&app, "(invented_watch cellar)");
    assert!(app.rules.text.contains("= \"cellar\""));
}
