//! `layout.get` and `layout.set` (api/layout.rs): the panes round the page
//! in front, and the old dock's regions, read and set as the titles, the
//! gaps and View → Layout set them.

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
    assert_eq!(g["drawer"], Value::Null, "the panes at the foot start put away");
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
        "the conversions are on the Games page, not in a pane"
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
fn each_pane_at_the_foot_opens_by_its_id_and_is_put_away() {
    let t = Temp::new("layout-drawer");
    let mut app = app(&t);
    let mut api = Api::new();
    app.show_home();
    for id in crate::app::frame::Drawer::ALL.map(crate::app::frame::Drawer::id) {
        let g = set(&mut api, &mut app, json!({"drawer": id, "drawer_height": 240}));
        assert_eq!(g["drawer"], id);
        assert_eq!(panel(&g, id)["open"], true);
        assert!(app.home_front(), "it opens under Home");
    }
    assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, json!({"drawer": "imports"}))), code::INVALID_PARAMS, "the conversions are on a page");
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
fn a_locked_layout_refuses_moves_but_not_the_panes_at_the_foot() {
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

/// What the last frame had, as `ui::shell::docks` notes it: a pane of the
/// screen at the left, and Problems put away.
fn with_panes(app: &mut App) {
    use crate::app::panes::{Place, Seen};
    let links = Seen { id: "links", words: "Links", place: Place::Left, home: Some(Place::Left), open: true, docked: true, rect: Some([0.0, 80.0, 300.0, 600.0]) };
    let problems = Seen { id: "problems", words: "Problems", place: Place::Foot, home: None, open: true, docked: false, rect: None };
    (app.frame.panes.screen, app.frame.panes.seen) = ("tag", vec![links, problems]);
}

/// The panes round the page in front are docked, closed, sized and put away
/// by their ids, each screen's kept as its own.
#[test]
fn layout_sets_the_panes_of_the_page_in_front() {
    use crate::app::panes::Place;
    let t = Temp::new("layout-panes");
    let mut app = app(&t);
    let mut api = Api::new();
    with_panes(&mut app);
    let g = call(&mut api, &mut app, m::LAYOUT_GET, json!({}));
    assert_eq!(g["screen"], "tag");
    assert_eq!((g["panes"][0]["id"].clone(), g["panes"][0]["place"].clone(), g["panes"][0]["moves"].clone()), (json!("links"), json!("left"), json!(true)));
    assert_eq!((g["panes"][1]["moves"].clone(), g["panes"][1]["shown"].clone()), (json!(false), json!(false)));
    let g = set(&mut api, &mut app, json!({"panes": {"links": "right"}, "pane_sizes": {"right": 340}, "put_away": {"left": true}}));
    assert_eq!(g["pane_sizes"]["right"], 340.0);
    assert_eq!(g["put_away"], json!(["left"]));
    assert_eq!(app.frame.panes.layout("tag").moved.get("links"), Some(&Place::Right));
    assert!(app.frame.panes.layout("world").moved.is_empty(), "another screen's are its own");
    set(&mut api, &mut app, json!({"panes": {"links": "closed"}, "pane_sizes": {"right": null}}));
    let layout = app.frame.panes.layout("tag");
    assert!(layout.shut.contains("links") && layout.sizes.is_empty());

    for params in [json!({"panes": {"nowhere": "left"}}), json!({"panes": {"links": "ceiling"}}), json!({"pane_sizes": {"left": -4}}), json!({"put_away": {"left": "yes"}})] {
        assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, params.clone())), code::INVALID_PARAMS, "{params}");
    }
    assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, json!({"panes": {"problems": "left"}}))), code::REFUSED, "the window's own stay at the foot");
    app.frame.panel.locked = true;
    for params in [json!({"panes": {"links": "left"}}), json!({"pane_sizes": {"left": 300}})] {
        assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, params.clone())), code::REFUSED, "{params}");
    }
    set(&mut api, &mut app, json!({"panes": {"links": "open"}, "put_away": {"left": false}}));
}

/// `layout.get` reports the Library of the page in front, and `layout.set`
/// opens, closes and sizes it: its place's own, as any pane's.
#[test]
fn layout_sets_the_library_pane() {
    let t = Temp::new("layout-library");
    let mut app = app(&t);
    let mut api = Api::new();
    app.frame.panes.screen = "world";
    let g = set(&mut api, &mut app, json!({"library_open": true, "library_width": 330}));
    assert_eq!((g["library"]["open"].clone(), g["library"]["width"].clone()), (json!(true), json!(330.0)));
    assert_eq!(g["pane_sizes"]["left"], 330.0, "one width, however it is asked for");
    let g = set(&mut api, &mut app, json!({"library_width": null}));
    assert_eq!(g["library"]["width"], json!(null), "its usual width");
    let g = set(&mut api, &mut app, json!({"library_open": false}));
    assert_eq!(g["library"]["open"], false);
    assert!(app.frame.panes.layout("world").shut.is_empty(), "it is put away, never closed: its name stays at the edge");
    assert!(["world", "tag"].iter().all(|page| app.frame.panes.layout(page).away.contains(&crate::app::panes::Place::Left)), "the left is away on every page");
    let g = set(&mut api, &mut app, json!({"library_open": true, "put_away": {"left": true}}));
    assert_eq!(g["library"]["open"], true, "opening it brings its place back");
    // Home starts with it folded to its name at the edge.
    app.show_home();
    app.frame.panes.screen = "home";
    let g = set(&mut api, &mut app, json!({"side_open": true}));
    assert_eq!(g["library"]["open"], false);
    assert_eq!(set(&mut api, &mut app, json!({"library_open": true}))["library"]["open"], true);
    let g = set(&mut api, &mut app, json!({"library_open": false}));
    assert_eq!(g["library"]["open"], false);
    assert!(app.frame.panes.layout("home").shut.is_empty());
    let g = set(&mut api, &mut app, json!({"library_open": true}));
    assert_eq!(g["library"]["open"], true);
    for method in [m::SHELL_TABS, m::CHAIN_LAYOUT] {
        assert_eq!(call(&mut api, &mut app, method, json!({}))["library"], g["library"]);
    }
    assert!(g["regions"].as_array().unwrap().iter().any(|r| r["id"] == "library"), "the library is a region");
    assert_eq!(code_of(api.call(&mut app, m::LAYOUT_SET, json!({"library_width": -3}))), code::INVALID_PARAMS);
}
