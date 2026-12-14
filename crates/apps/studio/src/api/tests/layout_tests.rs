//! `layout.get` and `layout.set` (api/layout.rs): where the window's panels
//! sit, moved as a drag of a tab moves them.

use super::*;

fn panel<'a>(layout: &'a Value, id: &str) -> &'a Value {
    layout["panels"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap_or_else(|| panic!("panel {id}"))
}

fn with(layout: &Value, id: &str) -> Vec<String> {
    panel(layout, id)["with"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect()
}

fn set(api: &mut Api, app: &mut App, params: Value) -> Value {
    call(api, app, m::LAYOUT_SET, params)
}

#[test]
fn the_default_layout_lists_every_panel_of_the_workspace_in_front() {
    let t = Temp::new("layout-get");
    let mut app = app(&t);
    let mut api = Api::new();
    let g = call(&mut api, &mut app, m::LAYOUT_GET, json!({}));
    assert_eq!(g["workspace"], "map");
    assert_eq!(g["locked"], false);
    assert_eq!(g["presets"], json!(["default", "mapping", "content"]));
    assert_eq!(g["panels"].as_array().unwrap().len(), crate::app::dock::Panel::ALL.len());
    for p in g["panels"].as_array().unwrap() {
        assert_eq!(p["state"], "docked", "{p}");
    }
    // The drawer's panels start closed.
    assert_eq!(g["closed"], json!(["console", "problems", "jobs", "patches", "imports"]));
    // The Outliner and the scenario's tags share a place at first.
    assert!(with(&g, "outliner").contains(&"tags".to_owned()));
    assert!(g["tree"]["split"].is_string());
}

#[test]
fn imports_opens_from_home_and_refuses_moves_in_both_directions() {
    let t = Temp::new("layout-imports");
    let mut app = app(&t);
    let mut api = Api::new();
    app.frame.home = true;
    let g = set(&mut api, &mut app, json!({"open":"imports"}));
    assert!(!app.frame.home);
    assert!(app.imports_visible());
    assert_eq!(panel(&g, "imports")["open"], true);
    assert!(with(&g, "imports").is_empty());
    for movement in [
        json!({"panel":"imports","tab":"inspector"}),
        json!({"panel":"imports","window":"right"}),
        json!({"panel":"imports","float":true}),
        json!({"panel":"inspector","above":"imports"}),
        json!({"panel":"inspector","tab":"imports"}),
    ] {
        let request = json!({"move":movement, "close":"outliner"});
        assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, request)), code::REFUSED);
        assert_eq!(call(&mut api, &mut app, m::LAYOUT_GET, json!({})), g);
    }
    let g = set(&mut api, &mut app, json!({"open":"problems"}));
    assert_eq!(panel(&g, "imports")["open"], false);
    assert!(!app.imports_visible());
}

#[test]
fn tags_moves_beside_the_outliner_and_back_into_its_dock() {
    let t = Temp::new("layout-tags");
    let mut app = app(&t);
    let mut api = Api::new();
    let g = set(&mut api, &mut app, json!({"move": {"panel": "tags", "right_of": "outliner"}}));
    assert!(with(&g, "tags").is_empty(), "Tags has a place of its own now");
    assert!(!with(&g, "outliner").contains(&"tags".to_owned()));
    // Both still dock in the right sidebar: the Inspector's place holds the Outliner.
    assert!(with(&g, "outliner").contains(&"inspector".to_owned()));
    let g = set(&mut api, &mut app, json!({"move": {"panel": "tags", "tab": "outliner"}}));
    assert!(with(&g, "tags").contains(&"outliner".to_owned()));
    // The move is the dock's: the session keeps it.
    let index = app.dock_index();
    assert!(app.frame.docks[index].neighbours(crate::app::dock::Panel::Outliner).contains(&crate::app::dock::Panel::Tags));
}

#[test]
fn a_preset_sets_both_workspaces_and_a_panel_floats_closes_and_opens() {
    let t = Temp::new("layout-preset");
    let mut app = app(&t);
    let mut api = Api::new();
    let g = set(&mut api, &mut app, json!({"preset": "mapping"}));
    assert!(with(&g, "tags").is_empty());
    assert!(with(&g, "outliner").contains(&"inspector".to_owned()));
    assert_eq!(app.frame.docks[0], app.frame.docks[1]);

    let g = set(&mut api, &mut app, json!({"move": {"panel": "playtest", "float": [40, 60, 300, 400]}}));
    let p = panel(&g, "playtest");
    assert_eq!(p["state"], "floating");
    assert_eq!(p["rect"], json!([40.0, 60.0, 300.0, 400.0]));
    assert!(g["floating"].as_array().unwrap().iter().any(|f| f["panel"] == "playtest"));

    let g = set(&mut api, &mut app, json!({"close": "environment"}));
    assert_eq!(panel(&g, "environment")["open"], false);
    let g = set(&mut api, &mut app, json!({"open": "environment"}));
    assert_eq!(panel(&g, "environment")["open"], true);

    // A drawer's panel opens the drawer the row shows.
    let g = set(&mut api, &mut app, json!({"open": "problems"}));
    assert_eq!(panel(&g, "problems")["open"], true);
    assert_eq!(app.frame.drawer, Some(crate::app::frame::Drawer::Problems));
    let g = set(&mut api, &mut app, json!({"preset": "default"}));
    assert_eq!(panel(&g, "problems")["open"], false);
    assert_eq!(app.frame.drawer, None);
}

#[test]
fn a_move_that_cannot_be_made_changes_nothing() {
    let t = Temp::new("layout-refused");
    let mut app = app(&t);
    let mut api = Api::new();
    let before = call(&mut api, &mut app, m::LAYOUT_GET, json!({}));
    for (params, why) in [
        (json!({}), code::INVALID_PARAMS),
        (json!({"preset": "wide"}), code::INVALID_PARAMS),
        (json!({"move": {"panel": "nowhere", "tab": "outliner"}}), code::INVALID_PARAMS),
        (json!({"move": {"panel": "tags"}}), code::INVALID_PARAMS),
        (json!({"move": {"panel": "tags", "tab": "outliner", "above": "world"}}), code::INVALID_PARAMS),
        (json!({"move": {"panel": "tags", "tab": "tags"}}), code::REFUSED),
        (json!({"move": {"panel": "tags", "window": "middle"}}), code::INVALID_PARAMS),
        (json!({"move": {"panel": "tags", "float": "yes"}}), code::INVALID_PARAMS),
        // A request that fails after a good part changes none of it.
        (json!({"preset": "mapping", "move": {"panel": "tags", "tab": "tags"}}), code::REFUSED),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, params.clone())), why, "{params}");
    }
    assert_eq!(call(&mut api, &mut app, m::LAYOUT_GET, json!({})), before);
}

#[test]
fn a_locked_layout_is_refused() {
    let t = Temp::new("layout-locked");
    let mut app = app(&t);
    let mut api = Api::new();
    let index = app.dock_index();
    app.frame.panels[index].locked = true;
    assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, json!({"preset": "mapping"}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, json!({"move": {"panel": "tags", "window": "right"}}))), code::REFUSED);
    assert_eq!(call(&mut api, &mut app, m::LAYOUT_GET, json!({}))["locked"], true);
}

#[test]
fn the_world_cannot_be_closed() {
    let t = Temp::new("layout-world");
    let mut app = app(&t);
    let mut api = Api::new();
    let refused = code_of(api.call(&mut app, m::LAYOUT_SET, json!({"close": "world"})));
    assert_eq!(refused, code::REFUSED);
    let g = call(&mut api, &mut app, m::LAYOUT_GET, json!({}));
    assert_eq!(panel(&g, "world")["open"], true);
}
