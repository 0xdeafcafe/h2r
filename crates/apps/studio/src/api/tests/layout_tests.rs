//! `layout.get` and `layout.set` (api/layout.rs): the window's four fixed
//! regions, read and set as View → Layout and the dividers set them.

use super::*;

fn panel<'a>(layout: &'a Value, id: &str) -> &'a Value {
    layout["panels"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap_or_else(|| panic!("panel {id}"))
}

fn set(api: &mut Api, app: &mut App, params: Value) -> Value {
    call(api, app, m::LAYOUT_SET, params)
}

#[test]
fn the_default_layout_names_the_regions_and_every_panel() {
    let t = Temp::new("layout-get");
    let mut app = app(&t);
    let mut api = Api::new();
    let g = call(&mut api, &mut app, m::LAYOUT_GET, json!({}));
    assert_eq!(g["workspace"], "map");
    assert_eq!(g["locked"], false);
    assert_eq!(g["side"], "right");
    assert_eq!(g["side_open"], true);
    assert_eq!(g["side_width"], Value::Null, "the side panel follows the window");
    assert_eq!(g["drawer"], Value::Null, "the drawer starts closed");
    assert_eq!(g["drawer_height"], Value::Null);
    assert_eq!(g["world_beside"], Value::Null);
    assert!(g["world_mode"].is_string(), "a level is open: {}", g["world_mode"]);
    let regions: Vec<&str> = g["regions"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(regions, ["library", "main", "side", "drawer"]);
    assert_eq!(g["panels"].as_array().unwrap().len(), crate::app::dock::Panel::ALL.len());
    assert_eq!(panel(&g, "world")["region"], "main");
    assert_eq!(panel(&g, "inspector")["region"], "side");
    assert_eq!(panel(&g, "library")["region"], "library");
    assert!(
        g["panels"].as_array().unwrap().iter().all(|p| p["id"] != "imports"),
        "Imports is a page of the strip, not a drawer panel"
    );
    for p in g["panels"].as_array().unwrap() {
        assert!(p.get("state").is_none() && p.get("with").is_none(), "nothing floats or tabs: {p}");
    }
    for gone in ["tree", "floating", "closed", "presets"] {
        assert!(g.get(gone).is_none(), "{gone}");
    }
}

#[test]
fn the_side_panel_moves_hides_and_comes_back() {
    let t = Temp::new("layout-side");
    let mut app = app(&t);
    let mut api = Api::new();
    let g = set(&mut api, &mut app, json!({"side": "left", "side_width": 420}));
    assert_eq!(g["side"], "left");
    assert_eq!(g["side_width"], 420.0);
    assert_eq!(app.frame.dock.side, crate::app::dock::Side::Left);

    let g = set(&mut api, &mut app, json!({"side_open": false}));
    assert_eq!(g["side_open"], false);
    assert_eq!(panel(&g, "inspector")["open"], false);
    assert_eq!(panel(&g, "world")["open"], true, "the main region never hides");

    // Choosing a World tool shows the side panel it lives in.
    let g = set(&mut api, &mut app, json!({"world_mode": "environment"}));
    assert_eq!(g["world_mode"], "environment");
    assert_eq!(g["side_open"], true);

    let g = set(&mut api, &mut app, json!({"side_width": null}));
    assert_eq!(g["side_width"], Value::Null, "null follows the window again");
}

#[test]
fn the_drawer_opens_on_each_of_its_five_and_closes() {
    let t = Temp::new("layout-drawer");
    let mut app = app(&t);
    let mut api = Api::new();
    app.show_home();
    for id in ["console", "problems", "jobs", "patches", "review"] {
        let g = set(&mut api, &mut app, json!({"drawer": id, "drawer_height": 240}));
        assert_eq!(g["drawer"], id);
        assert_eq!(panel(&g, id)["open"], true);
        assert!(!app.home_front(), "a drawer opened from Home leaves it");
    }
    assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, json!({"drawer": "imports"}))), code::INVALID_PARAMS, "Imports is a page");
    let g = set(&mut api, &mut app, json!({"drawer": null, "drawer_height": null}));
    assert_eq!(g["drawer"], Value::Null);
    assert_eq!(g["drawer_height"], Value::Null);
}

#[test]
fn the_old_keys_and_bad_values_change_nothing() {
    let t = Temp::new("layout-refused");
    let mut app = app(&t);
    let mut api = Api::new();
    let before = call(&mut api, &mut app, m::LAYOUT_GET, json!({}));
    for params in [
        json!({}),
        json!({"preset": "default"}),
        json!({"move": {"panel": "tags", "float": true}}),
        json!({"open": "outliner"}),
        json!({"close": "outliner"}),
        json!({"side": "top"}),
        json!({"side_width": -3}),
        json!({"side_open": "yes"}),
        json!({"drawer": "nowhere"}),
        json!({"world_mode": "nowhere"}),
        json!({"world_beside": 1}),
        // A request that fails after a good part changes none of it.
        json!({"side": "left", "drawer": "nowhere"}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, params.clone())), code::INVALID_PARAMS, "{params}");
    }
    assert_eq!(call(&mut api, &mut app, m::LAYOUT_GET, json!({})), before);
}

#[test]
fn a_locked_layout_refuses_moves_but_not_the_drawer() {
    let t = Temp::new("layout-locked");
    let mut app = app(&t);
    let mut api = Api::new();
    app.frame.panel.locked = true;
    for params in [json!({"side": "left"}), json!({"side_open": false}), json!({"side_width": 300}), json!({"drawer_height": 200}), json!({"library_width": 300})] {
        assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, params.clone())), code::REFUSED, "{params}");
    }
    let g = set(&mut api, &mut app, json!({"drawer": "jobs"}));
    assert_eq!(g["locked"], true);
    assert_eq!(g["drawer"], "jobs");
}

/// `layout.get` reports the tag library sidebar, and `layout.set` shows,
/// folds and sizes it (kept between 220 and 420 points; null gives 280).
#[test]
fn layout_sets_the_tag_library_sidebar() {
    let t = Temp::new("layout-library");
    let mut app = app(&t);
    let mut api = Api::new();
    app.frame.library.window = 1440.0;
    let g = set(&mut api, &mut app, json!({"library_open": true, "library_width": 330}));
    assert_eq!((g["library"]["open"].clone(), g["library"]["width"].clone()), (json!(true), json!(330.0)));
    let g = set(&mut api, &mut app, json!({"library_width": 9999}));
    assert_eq!(g["library"]["width"], 420.0);
    let g = set(&mut api, &mut app, json!({"library_width": null}));
    assert_eq!(g["library"]["width"], 280.0);
    let g = set(&mut api, &mut app, json!({"library_open": false}));
    assert_eq!(g["library"]["open"], false);
    app.frame.library.window = 1100.0;
    let g = set(&mut api, &mut app, json!({"library_open": true}));
    assert_eq!(g["library"]["overlay"], true);
    for method in [m::SHELL_TABS, m::CHAIN_LAYOUT] {
        assert_eq!(call(&mut api, &mut app, method, json!({}))["library"], g["library"]);
    }
    assert!(g["regions"].as_array().unwrap().iter().any(|r| r["id"] == "library"), "the library is a region");
    assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, json!({"library_width": -3}))), code::INVALID_PARAMS);
}
