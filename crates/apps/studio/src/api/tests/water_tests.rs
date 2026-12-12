//! `water.*` over the invented map (docs/apps/studio/water.md): water is
//! placed on any open level, written to the package edits go to, and every
//! edit is one step of Undo and asks the game to load the world again.
//! There is no game, so what the game draws is the loader's test
//! (`level_packs::water_authored`, `game_render::water_authored`).

use level_packs::water_authored::Doc;

use super::*;
use crate::app::water::Drag;

/// The scratch package's file for the open level's water, as `water.list` names it.
fn water_file(t: &Temp, listed: &Value) -> PathBuf {
    t.path("data").join("packages").join("scratch").join(listed["file"].as_str().expect("a file"))
}

fn on_disk(path: &Path) -> Doc {
    Doc::parse(&std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))).unwrap()
}

#[test]
fn every_water_method_has_a_short_one_line_help() {
    let mut app = App::new();
    let mut api = Api::new();
    let brief = call(&mut api, &mut app, m::METHODS, json!({"prefix": "water.", "brief": true}));
    let brief = brief.as_array().unwrap();
    assert!(brief.len() >= 7, "{brief:?}");
    for d in brief {
        let help = d["help"].as_str().unwrap();
        assert!(!help.is_empty() && !help.ends_with('\u{2026}') && help.chars().count() <= 100, "{d}");
    }
}

#[test]
fn with_no_level_open_water_says_so_in_the_editors_words() {
    let mut app = App::new();
    let mut api = Api::new();
    let why = app.water_off().expect("no level, no water");
    assert!(why.starts_with("Open a level first"), "{why}");
    for (method, params) in [(m::WATER_LIST, json!({})), (m::WATER_ADD, json!({"rect": [0, 0, 1, 1], "height": 0})), (m::WATER_LOOKS, json!({}))] {
        let e = api.call(&mut app, method, params).unwrap_err();
        assert_eq!(e.code, code::NO_DOCUMENT, "{method}");
        assert_eq!(e.message, why);
    }
    app.dispatch(Action::PlaceWater);
    assert!(!app.water.on, "the row does nothing with no level");
}

#[test]
fn water_is_placed_on_the_open_level_and_written_to_the_package() {
    let t = Temp::new("water-place");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(app.water_off(), None);

    let looks = call(&mut api, &mut app, m::WATER_LOOKS, json!({}));
    assert_eq!(looks["plain"], json!("plain"));
    assert_eq!(looks["looks"].as_array().unwrap().last(), Some(&json!("plain")), "plain is offered on every level");

    let on = call(&mut api, &mut app, m::WATER_TOOL, json!({"on": true}));
    assert_eq!((on["on"].clone(), on["package"].clone(), on["surfaces"].clone()), (json!(true), json!("scratch"), json!([])));
    assert!(app.water.state_outbox, "the game is asked which looks the level has");

    let added = call(&mut api, &mut app, m::WATER_ADD, json!({"rect": [8, 6, 0, 0], "height": 1.5, "look": "plain"}));
    assert_eq!(added["id"], json!("water-1"));
    assert_eq!(added["surface"]["rect"], json!([0.0, 0.0, 8.0, 6.0]), "the corners are ordered");
    assert!(app.water.reload_outbox, "an edit asks the game to load the world again");
    let listed = call(&mut api, &mut app, m::WATER_LIST, json!({}));
    assert_eq!(listed["selected"], json!("water-1"));
    let file = water_file(&t, &listed);
    assert_eq!(on_disk(&file).surfaces.len(), 1, "written before the call answered");
    assert!(file.starts_with(t.path("data")), "{}", file.display());
    let manifest = std::fs::read_to_string(t.path("data/packages/scratch/package.toml")).unwrap();
    assert!(manifest.contains("kind = \"water\""), "{manifest}");

    // Raising it is one call and one step of Undo.
    app.water.reload_outbox = false;
    let set = call(&mut api, &mut app, m::WATER_SET, json!({"id": "water-1", "height": 2.5}));
    assert_eq!(set["surface"]["height"], json!(2.5));
    assert_eq!(on_disk(&file).surfaces[0].height, 2.5);
    assert!(app.water.reload_outbox);
    assert!(app.can_undo());
    assert!(app.water_undo_redo(true));
    assert_eq!(on_disk(&file).surfaces[0].height, 1.5);
    assert!(app.can_redo());
    assert!(app.water_undo_redo(false));
    assert_eq!(on_disk(&file).surfaces[0].height, 2.5);

    // Removing it leaves the item with no surface.
    let gone = call(&mut api, &mut app, m::WATER_REMOVE, json!({"id": "water-1"}));
    assert_eq!((gone["removed"].clone(), gone["surfaces"].clone()), (json!("water-1"), json!(0)));
    assert!(on_disk(&file).surfaces.is_empty());

    // The tool is put away, and nothing else is changed.
    let off = call(&mut api, &mut app, m::WATER_TOOL, json!({"on": false}));
    assert_eq!(off["on"], json!(false));
}

#[test]
fn a_surface_that_cannot_be_placed_is_refused_by_name() {
    let t = Temp::new("water-refuse");
    let mut app = app(&t);
    let mut api = Api::new();
    let small = api.call(&mut app, m::WATER_ADD, json!({"rect": [0, 0, 0, 5], "height": 0})).unwrap_err();
    assert_eq!(small.code, code::INVALID_PARAMS);
    assert!(small.message.contains("water-1"), "{}", small.message);
    let look = api.call(&mut app, m::WATER_ADD, json!({"rect": [0, 0, 1, 1], "height": 0, "look": "ocean"})).unwrap_err();
    assert_eq!(look.code, code::INVALID_PARAMS);
    assert!(look.message.contains("ocean") && look.message.contains("plain"), "{}", look.message);
    let rect = api.call(&mut app, m::WATER_ADD, json!({"rect": [0, 0, 1], "height": 0})).unwrap_err();
    assert_eq!(rect.code, code::INVALID_PARAMS);
    let id = api.call(&mut app, m::WATER_SET, json!({"id": "nope", "height": 1})).unwrap_err();
    assert_eq!(id.code, code::INVALID_PARAMS);
    assert_eq!(api.call(&mut app, m::WATER_LIST, json!({})).unwrap()["surfaces"], json!([]), "nothing was written");
}

#[test]
fn the_pointers_gestures_are_the_same_edits() {
    let t = Temp::new("water-gestures");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::WATER_TOOL, json!({"on": true}));
    // A rectangle dragged out on the ground at height 1.
    app.water_finish(Drag::Rect { from: [0.0, 0.0, 1.0], to: [4.0, 2.0, 1.0] });
    let listed = call(&mut api, &mut app, m::WATER_LIST, json!({}));
    assert_eq!(listed["surfaces"][0]["rect"], json!([0.0, 0.0, 4.0, 2.0]));
    assert_eq!(listed["surfaces"][0]["height"], json!(1.0));
    // The handle dragged up, a corner dragged out, the body carried over.
    app.water_finish(Drag::Height { id: "water-1".into(), height: 3.0 });
    app.water_finish(Drag::Corner { id: "water-1".into(), corner: 2, at: [6.0, 4.0] });
    app.water_finish(Drag::Move { id: "water-1".into(), grab: [1.0, 1.0], at: [2.0, 0.0] });
    let s = &call(&mut api, &mut app, m::WATER_LIST, json!({}))["surfaces"][0];
    assert_eq!((s["height"].clone(), s["rect"].clone()), (json!(3.0), json!([1.0, -1.0, 7.0, 3.0])));
    // Each was one step.
    for _ in 0..4 {
        assert!(app.can_undo());
        app.water_undo_redo(true);
    }
    assert!(!app.can_undo());
    assert!(call(&mut api, &mut app, m::WATER_LIST, json!({}))["surfaces"].as_array().unwrap().is_empty());
    // The look dialog opens and closes through the same call.
    assert_eq!(call(&mut api, &mut app, m::WATER_TOOL, json!({"picker": true}))["picker"], json!(true));
    assert_eq!(call(&mut api, &mut app, m::WATER_TOOL, json!({"picker": false}))["picker"], json!(false));
}

#[test]
fn the_game_says_the_looks_the_level_has_and_they_come_before_plain() {
    let t = Temp::new("water-looks");
    let mut app = app(&t);
    let mut api = Api::new();
    app.water_take_state(&json!({"loaded": true, "looks": ["scenarios\\shaders\\lake", "plain"]}));
    let looks = call(&mut api, &mut app, m::WATER_LOOKS, json!({}));
    assert_eq!(looks["looks"], json!(["scenarios\\shaders\\lake", "plain"]));
    assert_eq!(looks["current"], json!("scenarios\\shaders\\lake"), "the level's own look first");
    call(&mut api, &mut app, m::WATER_ADD, json!({"rect": [0, 0, 2, 2], "height": 0}));
    assert_eq!(call(&mut api, &mut app, m::WATER_LIST, json!({}))["surfaces"][0]["look"], json!("scenarios\\shaders\\lake"));
    // Picking another look changes the picked surface, as one step.
    call(&mut api, &mut app, m::WATER_TOOL, json!({"look": "plain"}));
    assert_eq!(call(&mut api, &mut app, m::WATER_LIST, json!({}))["surfaces"][0]["look"], json!("plain"));
}

/// Content > Water puts the tool in hand and brings the World (the game's
/// picture) forward with it.
#[test]
fn content_water_brings_the_world_forward() {
    let t = Temp::new("water-world");
    let mut app = app(&t);
    app.command_panel = None;
    app.dispatch(Action::PlaceWater);
    assert!(app.water.on);
    assert_eq!(app.command_panel.as_deref(), Some("viewport"));
}

/// A `water.state` answer for `map` listing one water of the level's own.
fn game_state(map: &Value) -> Value {
    json!({"loaded": true, "map": map, "looks": ["scenarios\\shaders\\lake"],
        "built_in": [{"id": BUILTIN, "look": "scenarios\\shaders\\lake", "centre": [1.0, 2.0, 3.0], "style": "original"}]})
}

const BUILTIN: &str = "bsp:000000af:3";

#[test]
fn picking_water_of_a_map_with_none_placed_writes_nothing() {
    let t = Temp::new("water-style-empty");
    let mut app = app(&t);
    let mut api = Api::new();
    let on = call(&mut api, &mut app, m::WATER_TOOL, json!({"on": true}));
    app.water_take_state(&game_state(&on["map"]));
    app.water.reload_outbox = false;
    let picked = call(&mut api, &mut app, m::WATER_TOOL, json!({"select": BUILTIN, "style": "original"}));
    assert_eq!((picked["source"].clone(), picked["style"].clone()), (json!("built_in"), json!("original")));
    assert_eq!(picked["built_in"][0]["centre"], json!([1.0, 2.0, 3.0]));
    assert_eq!(picked["selected"], Value::Null);
    assert!(!app.water.reload_outbox && !app.water.can_undo());
    assert!(!t.path("data/packages/scratch/package.toml").exists(), "nothing was written");
}

#[test]
fn a_built_in_waters_style_is_saved_undone_and_read_back() {
    let t = Temp::new("water-style-builtin");
    let mut app = app(&t);
    let mut api = Api::new();
    let on = call(&mut api, &mut app, m::WATER_TOOL, json!({"on": true}));
    app.water_take_state(&game_state(&on["map"]));
    let styled = call(&mut api, &mut app, m::WATER_TOOL, json!({"select": BUILTIN, "style": "halo3"}));
    assert_eq!(styled["style"], json!("halo3"));
    assert_eq!(styled["built_in"][0]["look"], json!("scenarios\\shaders\\lake"), "the look stays");
    assert!(app.water.reload_outbox);
    let file = water_file(&t, &styled);
    assert_eq!(on_disk(&file).styles.get(BUILTIN).map(String::as_str), Some("halo3"));

    assert!(app.water_undo_redo(true));
    assert!(on_disk(&file).styles.is_empty());
    assert!(app.water_undo_redo(false));
    assert_eq!(on_disk(&file).styles.len(), 1);

    // Read again from the package.
    app.water = Default::default();
    let listed = call(&mut api, &mut app, m::WATER_LIST, json!({}));
    app.water_take_state(&game_state(&listed["map"]));
    assert_eq!(call(&mut api, &mut app, m::WATER_LIST, json!({}))["built_in"][0]["style"], json!("halo3"));

    // Original is no entry.
    call(&mut api, &mut app, m::WATER_TOOL, json!({"select": BUILTIN, "style": "original"}));
    assert!(on_disk(&file).styles.is_empty());
}

#[test]
fn a_placed_surfaces_style_leaves_its_look_and_goes_with_it() {
    let t = Temp::new("water-style-placed");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::WATER_ADD, json!({"rect": [0, 0, 2, 2], "height": 0, "look": "plain"}));
    let styled = call(&mut api, &mut app, m::WATER_TOOL, json!({"select": "water-1", "style": "halo1"}));
    assert_eq!(styled["source"], json!("placed"));
    assert_eq!((styled["surfaces"][0]["style"].clone(), styled["surfaces"][0]["look"].clone()), (json!("halo1"), json!("plain")));
    let file = water_file(&t, &styled);
    assert_eq!(on_disk(&file).styles.get("placed:water-1").map(String::as_str), Some("halo1"));
    call(&mut api, &mut app, m::WATER_REMOVE, json!({"id": "water-1"}));
    assert!(on_disk(&file).styles.is_empty(), "the next water-1 starts as Original");
}

#[test]
fn one_water_is_picked_and_a_pending_ray_is_dropped_by_a_change() {
    let t = Temp::new("water-style-pick");
    let mut app = app(&t);
    let mut api = Api::new();
    let added = call(&mut api, &mut app, m::WATER_ADD, json!({"rect": [0, 0, 2, 2], "height": 0}));
    let map = call(&mut api, &mut app, m::WATER_LIST, json!({}))["map"].clone();
    app.water_take_state(&game_state(&map));
    let ray = scenario_edit::geometry::Ray { origin: [0.0, 0.0, 1.0], dir: [0.0, 0.0, -1.0] };

    app.water.pick_ray = Some(ray);
    app.water_select_builtin(BUILTIN).unwrap();
    assert!(app.water.pick_ray.is_none() && app.water.selected.is_none());
    app.water.pick_ray = Some(ray);
    app.water_select_placed(added["id"].as_str().map(str::to_owned));
    assert!(app.water.pick_ray.is_none() && app.water.builtin_selected.is_none());
    app.water.pick_ray = Some(ray);
    app.water_set_tool(false).unwrap();
    assert!(app.water.pick_ray.is_none());

    assert!(app.water_select_builtin("bsp:00000000:0").is_err());
    for params in [json!({"select": "bsp:00000000:0"}), json!({"style": "halo4"}), json!({"select": "", "style": "halo2"})] {
        let e = api.call(&mut app, m::WATER_TOOL, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{params}: {}", e.message);
    }
}

#[test]
fn another_maps_water_state_is_dropped() {
    let t = Temp::new("water-style-map");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::WATER_TOOL, json!({"on": true}));
    app.water_take_state(&game_state(&json!("some_other_map")));
    assert!(app.water.built_in.is_empty() && app.water.game_looks.is_empty());
}
