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
