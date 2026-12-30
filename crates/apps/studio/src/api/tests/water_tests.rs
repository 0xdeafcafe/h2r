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
    assert!(app.desk_mut().water_undo_redo(true));
    assert_eq!(on_disk(&file).surfaces[0].height, 1.5);
    assert!(app.can_redo());
    assert!(app.desk_mut().water_undo_redo(false));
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
    app.desk_mut().water_add(None, [0.0, 0.0, 4.0, 2.0], 1.0, None, None).unwrap();
    let listed = call(&mut api, &mut app, m::WATER_LIST, json!({}));
    assert_eq!(listed["surfaces"][0]["rect"], json!([0.0, 0.0, 4.0, 2.0]));
    assert_eq!(listed["surfaces"][0]["height"], json!(1.0));
    // The handle dragged up, a corner dragged out, the body carried over.
    app.desk_mut().water_finish(Drag::Height { id: "water-1".into(), height: 3.0 });
    app.desk_mut().water_finish(Drag::Corner { id: "water-1".into(), corner: 2, at: [6.0, 4.0] });
    app.desk_mut().water_finish(Drag::Move { id: "water-1".into(), grab: [1.0, 1.0], at: [2.0, 0.0] });
    let s = &call(&mut api, &mut app, m::WATER_LIST, json!({}))["surfaces"][0];
    assert_eq!((s["height"].clone(), s["rect"].clone()), (json!(3.0), json!([1.0, -1.0, 7.0, 3.0])));
    // Each was one step.
    for _ in 0..4 {
        assert!(app.can_undo());
        app.desk_mut().water_undo_redo(true);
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

/// Place water puts the tool in hand and brings the World (the game's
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
    let picked = call(&mut api, &mut app, m::WATER_TOOL, json!({"select": BUILTIN}));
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

    assert!(app.desk_mut().water_undo_redo(true));
    assert!(on_disk(&file).styles.is_empty());
    assert!(app.desk_mut().water_undo_redo(false));
    assert_eq!(on_disk(&file).styles.len(), 1);

    // Read again from the package.
    app.water = Default::default();
    let listed = call(&mut api, &mut app, m::WATER_LIST, json!({}));
    app.water_take_state(&game_state(&listed["map"]));
    assert_eq!(call(&mut api, &mut app, m::WATER_LIST, json!({}))["built_in"][0]["style"], json!("halo3"));

    // Original is an entry too: it goes over another package's style.
    call(&mut api, &mut app, m::WATER_TOOL, json!({"select": BUILTIN, "style": "original"}));
    assert_eq!(on_disk(&file).styles.get(BUILTIN).map(String::as_str), Some("original"));
    assert!(app.desk_mut().water_undo_redo(true));
    assert_eq!(on_disk(&file).styles.get(BUILTIN).map(String::as_str), Some("halo3"), "one step");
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
    assert!(on_disk(&file).styles.is_empty(), "the next water-1 starts anew");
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
    app.water.select_placed(added["id"].as_str().map(str::to_owned));
    assert!(app.water.pick_ray.is_none() && app.water.builtin_selected.is_none());
    app.water.pick_ray = Some(ray);
    app.desk_mut().water_set_tool(false).unwrap();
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

#[test]
fn new_water_saves_its_style_and_rectangle_in_one_step() {
    let t = Temp::new("water-new-style");
    let mut app = app(&t);
    let mut api = Api::new();
    let tool = call(&mut api, &mut app, m::WATER_TOOL, json!({"new_style":"halo3"}));
    let file = water_file(&t, &tool);
    assert_eq!(tool["new_style"], "halo3");
    assert!(!file.exists() && !app.water.can_undo() && !app.water.reload_outbox);
    app.desk_mut().water_add(None, [0., 0., 2., 2.], 1., None, None).unwrap();
    let saved = on_disk(&file);
    assert_eq!(saved.styles["placed:water-1"], "halo3");
    assert_eq!(saved.surfaces.len(), 1);
    assert!(app.desk_mut().water_undo_redo(true));
    assert_eq!(on_disk(&file), Doc::default());
    assert!(!app.water.can_undo());
    assert!(app.desk_mut().water_undo_redo(false));
    assert_eq!(on_disk(&file), saved);

    let once = call(&mut api, &mut app, m::WATER_ADD, json!({"rect":[3,0,5,2],"height":1,"style":"original"}));
    assert_eq!(once["surface"]["style"], "original");
    assert_eq!(on_disk(&file).styles["placed:water-2"], "original");
    let next = call(&mut api, &mut app, m::WATER_ADD, json!({"rect":[6,0,8,2],"height":1}));
    assert_eq!(next["surface"]["style"], "halo3");
    let changed = call(&mut api, &mut app, m::WATER_TOOL, json!({"new_style":"halo2"}));
    assert_eq!(changed["style"], "halo3", "the selection keeps its own style");
    app.water = Default::default();
    let reopened = call(&mut api, &mut app, m::WATER_LIST, json!({}));
    assert_eq!(reopened["new_style"], "halo3", "Halo 3 water until another is picked");
    assert_eq!(reopened["surfaces"][2]["style"], "halo3");
}

#[test]
fn all_built_in_water_changes_only_the_loaded_area_in_one_step() {
    let t = Temp::new("water-all-built-in");
    let mut app = app(&t);
    let mut api = Api::new();
    let tool = call(&mut api, &mut app, m::WATER_TOOL, json!({"on":true}));
    let file = water_file(&t, &tool);
    let mut area = game_state(&tool["map"]);
    let other = "bsp:1234abcd:0";
    area["built_in"][0]["id"] = json!(other);
    app.water_take_state(&area);
    call(&mut api, &mut app, m::WATER_TOOL, json!({"select":other,"style":"halo1"}));
    let second = "bsp:000000af:4";
    area["built_in"][0]["id"] = json!(BUILTIN);
    let mut next = area["built_in"][0].clone();
    next["id"] = json!(second);
    next["style"] = json!("halo2");
    area["built_in"].as_array_mut().unwrap().push(next);
    app.water_take_state(&area);
    call(&mut api, &mut app, m::WATER_TOOL, json!({"select":second,"style":"halo2"}));
    call(&mut api, &mut app, m::WATER_ADD, json!({"rect":[0,0,2,2],"height":0,"style":"halo1"}));
    let before = on_disk(&file);
    let lake = call(&mut api, &mut app, m::WATER_TOOL, json!({"built_in_style":"freshwater"}));
    assert_eq!(lake["built_in"][0]["style"], "freshwater");
    assert_eq!(lake["style"], "halo1");
    assert!(app.desk_mut().water_undo_redo(true));
    assert_eq!(on_disk(&file), before);
    app.water.reload_outbox = false;
    let edited = call(&mut api, &mut app, m::WATER_TOOL, json!({"built_in_style":"halo3"}));
    assert!(app.water.reload_outbox);
    assert_eq!(edited["style"], "halo1", "the placed surface is still selected");
    assert_eq!(edited["built_in"][1]["loaded_style"], "halo2", "game state is independent of the edit");
    assert!(edited["built_in"].as_array().unwrap().iter().all(|b| b["style"] == "halo3"));
    let mut expected = before.clone();
    for id in [BUILTIN, second] {
        expected.styles.insert(id.into(), "halo3".into());
    }
    assert_eq!(on_disk(&file), expected);
    app.water.reload_outbox = false;
    call(&mut api, &mut app, m::WATER_TOOL, json!({"built_in_style":"halo3"}));
    assert!(!app.water.reload_outbox);
    assert!(app.desk_mut().water_undo_redo(true));
    assert_eq!(on_disk(&file), before);
    assert!(app.desk_mut().water_undo_redo(false));
    assert_eq!(on_disk(&file), expected);

    app.water = Default::default();
    app.water_take_state(&area);
    let reopened = call(&mut api, &mut app, m::WATER_LIST, json!({}));
    assert_eq!(reopened["built_in"][0]["style"], "halo3");
    call(&mut api, &mut app, m::WATER_TOOL, json!({"built_in_style":"original"}));
    for id in [BUILTIN, second] {
        expected.styles.insert(id.into(), "original".into());
    }
    assert_eq!(on_disk(&file), expected);
}

#[test]
fn unlisted_or_ambiguous_water_style_targets_do_not_write() {
    let t = Temp::new("water-style-invalid");
    let mut app = app(&t);
    let mut api = Api::new();
    let tool = call(&mut api, &mut app, m::WATER_TOOL, json!({"on":true}));
    for params in [
        json!({"built_in_style":"halo3"}),
        json!({"new_style":"halo4"}),
        json!({"new_style":"default"}),
        json!({"built_in_style":"default"}),
        json!({"built_in_style":"halo3","new_style":"halo1"}),
        json!({"built_in_style":"halo3","style":"halo2"}),
        json!({"on":false,"new_style":"halo3"}),
    ] {
        assert_eq!(api.call(&mut app, m::WATER_TOOL, params).unwrap_err().code, code::INVALID_PARAMS);
    }
    let bad = json!({"rect":[0,0,2,2],"height":1,"style":"halo4"});
    assert_eq!(api.call(&mut app, m::WATER_ADD, bad).unwrap_err().code, code::INVALID_PARAMS);
    assert_eq!(app.water_new_style(), "halo3");
    assert!(!water_file(&t, &tool).exists() && !app.water.can_undo() && !app.water.reload_outbox);
}

/// Two lakes over the origin, the second over the first, as a level's tags
/// have them.
fn own_water() -> scenario_edit::water::LevelWater {
    use scenario_edit::water::{Body, LevelWater};
    let lake = |n: usize, z: f32| Body {
        id: format!("bsp:000000af:{n}"),
        look: "scenarios\\shaders\\lake".into(),
        centre: [0.0, 0.0, z],
        tris: vec![scenario_edit::geometry::Tri { p: [[-4.0, -4.0, z], [4.0, -4.0, z], [0.0, 4.0, z]], n: [0.0, 0.0, 1.0] }],
        part: Some(n),
    };
    LevelWater { bodies: vec![lake(0, 1.0), lake(3, 2.0)], ..LevelWater::default() }
}

#[test]
fn a_levels_own_water_is_listed_and_styled_with_no_game() {
    let t = Temp::new("water-own");
    let mut app = app(&t);
    let mut api = Api::new();
    app.session.set_water_for_tests(Ok(own_water()));
    let listed = call(&mut api, &mut app, m::WATER_LIST, json!({}));
    assert_eq!(listed["built_in"].as_array().unwrap().len(), 2);
    assert_eq!((listed["built_in"][1]["id"].clone(), listed["built_in"][1]["centre"].clone()), (json!(BUILTIN), json!([0.0, 0.0, 2.0])));
    assert_eq!(listed["built_in"][1]["loaded_style"], Value::Null, "no game has loaded it");
    assert!(app.water.listed() && app.water.short().is_none());

    let styled = call(&mut api, &mut app, m::WATER_TOOL, json!({"select": BUILTIN, "style": "halo3"}));
    assert_eq!((styled["source"].clone(), styled["style"].clone()), (json!("built_in"), json!("halo3")));
    assert_eq!(on_disk(&water_file(&t, &styled)).styles.get(BUILTIN).map(String::as_str), Some("halo3"));
    let own = app.water.own_doc();
    let sent: Vec<_> = own.styles.iter().map(|(id, style)| (id.as_str(), style.as_str())).collect();
    assert_eq!(sent, [(BUILTIN, "halo3")], "the level view is told");
    assert!(app.desk_mut().water_undo_redo(true));
    assert!(app.water.own_doc().styles.is_empty());
}

#[test]
fn a_running_games_list_is_kept_until_the_game_is_gone() {
    let t = Temp::new("water-own-game");
    let mut app = app(&t);
    let mut api = Api::new();
    app.session.set_water_for_tests(Ok(own_water()));
    let map = call(&mut api, &mut app, m::WATER_LIST, json!({}))["map"].clone();
    app.water_take_state(&game_state(&map));
    app.water_keep_up();
    assert_eq!(app.water.built_in.len(), 1, "the game lists the area it is in");
    assert_eq!(app.water.built_in[0].loaded_style.as_deref(), Some("original"));
    app.water_select_builtin(BUILTIN).unwrap();
    app.water.game_gone(&app.session);
    assert_eq!(app.water.built_in.len(), 2);
    assert_eq!(app.water.builtin_selected.as_deref(), Some(BUILTIN), "the pick stays");
    assert!(!app.water.looks_asked, "the next game is asked");
}

#[test]
fn a_click_picks_the_levels_own_water_with_no_game() {
    let t = Temp::new("water-own-pick");
    let mut app = app(&t);
    app.session.set_water_for_tests(Ok(own_water()));
    app.desk_mut().water_set_tool(true).unwrap();
    let down = scenario_edit::geometry::Ray { origin: [0.0, 0.0, 5.0], dir: [0.0, 0.0, -1.0] };
    app.session.set_world_for_tests(Vec::new());
    app.water.pick_ray = Some(down);
    app.water_keep_up();
    assert_eq!(app.water.builtin_selected.as_deref(), Some(BUILTIN), "the upper lake");
    assert!(app.water.pick_ray.is_none());

    // Ground over both.
    app.water.deselect();
    let roof = scenario_edit::geometry::Tri { p: [[-4.0, -4.0, 4.0], [4.0, -4.0, 4.0], [0.0, 4.0, 4.0]], n: [0.0, 0.0, 1.0] };
    app.session.set_world_for_tests(vec![roof]);
    app.water.pick_ray = Some(down);
    app.water_keep_up();
    assert_eq!(app.water.builtin_selected, None);
}

/// The open sea has no part of the level's own, and is one of its waters all
/// the same.
#[test]
fn a_levels_open_sea_is_listed_picked_styled_and_among_all_of_its_water() {
    use scenario_edit::geometry::{Ray, Tri};
    const SEA: &str = "bsp:000000af:sea";
    let t = Temp::new("water-own-sea");
    let mut app = app(&t);
    let mut api = Api::new();
    let mut own = own_water();
    let far = |p| Tri { p, n: [0.0, 0.0, 1.0] };
    let (a, b, c, d) = ([-900.0, -900.0, -3.0], [900.0, -900.0, -3.0], [900.0, 900.0, -3.0], [-900.0, 900.0, -3.0]);
    own.bodies.push(scenario_edit::water::Body {
        id: SEA.into(),
        look: "scenarios\\shaders\\ocean".into(),
        centre: [30.0, 0.0, -3.0],
        tris: vec![far([a, b, c]), far([a, c, d])],
        part: None,
    });
    app.session.set_water_for_tests(Ok(own));
    let listed = call(&mut api, &mut app, m::WATER_LIST, json!({}));
    assert_eq!((listed["built_in"].as_array().unwrap().len(), listed["built_in"][2]["id"].clone()), (3, json!(SEA)));

    // A click on it, a hair under the strip its beach is blended with.
    app.desk_mut().water_set_tool(true).unwrap();
    app.session.set_world_for_tests(vec![far([[40.0, 0.0, -2.98], [60.0, 0.0, -2.98], [50.0, 20.0, -2.98]])]);
    app.water.pick_ray = Some(Ray { origin: [50.0, 5.0, 5.0], dir: [0.0, 0.0, -1.0] });
    app.water_keep_up();
    assert_eq!(app.water.builtin_selected.as_deref(), Some(SEA));

    let styled = call(&mut api, &mut app, m::WATER_TOOL, json!({"style": "halo3"}));
    assert_eq!((styled["style"].clone(), styled["shore"]["off"].clone()), (json!("halo3"), Value::Null));
    assert_eq!(app.water.own_doc().styles.get(SEA).map(String::as_str), Some("halo3"), "the level view is told");
    assert!(app.desk_mut().water_undo_redo(true));
    assert!(app.water.own_doc().styles.is_empty());

    app.desk_mut().water_set_built_in_style("halo3").unwrap();
    assert_eq!(app.water.own_doc().styles.len(), 3, "the lakes and the sea");
    assert!(app.desk_mut().water_undo_redo(true));
    assert!(app.water.own_doc().styles.is_empty(), "one step");
}

/// An imported level's water is in the pack its import wrote for each of its
/// BSPs, and the game numbers it there.
#[test]
fn a_halo_3_levels_water_is_listed_from_its_packs() {
    use level_packs::water_pack::{self, Look, MAPS, Pack, Surface, Vertex};
    let t = Temp::new("water-own-packed");
    let mut app = app(&t);
    let mut api = Api::new();
    let look = |name: &str| Look { name: name.into(), options: Default::default(), params: [0.0; water_pack::param::COUNT], maps: [Default::default(); MAPS] };
    let sheet = |look: u16, z: f32| Surface {
        look,
        vertices: [[-4.0, -4.0, z], [4.0, -4.0, z], [0.0, 4.0, z]].map(|position| Vertex { position, ..Default::default() }).to_vec(),
        triangles: vec![[0, 1, 2]],
        ..Default::default()
    };
    let pack = Pack { structure_checksum: 0xb0, looks: vec![look("levels\\sea"), look("levels\\pond")], surfaces: vec![sheet(0, 1.0), sheet(1, 2.0)], ..Default::default() };
    pack.write(&water_pack::path_for(&t.path("data"), "example", 1)).unwrap();
    let in_packs = vec![scenario_edit::water::InPack { index: 1, checksum: 0xb0 }];
    app.session.set_water_for_tests(Ok(scenario_edit::water::LevelWater { in_packs, ..Default::default() }));

    let listed = call(&mut api, &mut app, m::WATER_LIST, json!({}));
    let row = |n: usize| (listed["built_in"][n]["id"].clone(), listed["built_in"][n]["look"].clone(), listed["built_in"][n]["centre"].clone());
    assert_eq!(listed["built_in"].as_array().unwrap().len(), 2);
    assert_eq!(row(0), (json!("bsp:000000b0:0"), json!("levels\\sea"), json!([0.0, 0.0, 1.0])));
    assert_eq!(row(1), (json!("bsp:000000b0:1"), json!("levels\\pond"), json!([0.0, 0.0, 2.0])));
    assert!(app.water.listed() && app.water.short().is_none());
    assert_eq!(listed["built_in"][0]["shore"]["off"], json!(null), "a Halo 3 level's water has a shore");

    app.desk_mut().water_set_tool(true).unwrap();
    app.session.set_world_for_tests(Vec::new());
    app.water.pick_ray = Some(scenario_edit::geometry::Ray { origin: [0.0, 0.0, 5.0], dir: [0.0, 0.0, -1.0] });
    app.water_keep_up();
    assert_eq!(app.water.builtin_selected.as_deref(), Some("bsp:000000b0:1"), "the upper of the two");
}

#[test]
fn a_level_whose_water_is_not_all_known_says_why() {
    let t = Temp::new("water-own-short");
    let mut app = app(&t);
    let mut api = Api::new();
    let in_packs = vec![scenario_edit::water::InPack { index: 0, checksum: 0xaf }];
    app.session.set_water_for_tests(Ok(scenario_edit::water::LevelWater { in_packs, ..Default::default() }));
    call(&mut api, &mut app, m::WATER_LIST, json!({}));
    assert!(!app.water.listed());
    assert!(app.water.short().is_some_and(|why| why.contains("not in the data folder")));
    app.session.set_water_for_tests(Err("a block runs past its tag".into()));
    app.water_keep_up();
    assert!(app.water.short().is_some_and(|why| why.contains("could not be read")));
    assert!(app.water.built_in.is_empty());
}

/// A Halo 3 level without water has the packs of its import, and no water
/// pack among them.
#[test]
fn an_imported_level_with_no_water_lists_none_and_is_short_of_none() {
    use level_packs::texture_pack::{self, Pack};
    let t = Temp::new("water-own-dry");
    let mut app = app(&t);
    let mut api = Api::new();
    Pack { structure_checksum: 0xaf, textures: Vec::new() }.write(&texture_pack::path_for(&t.path("data"), "example", 0)).unwrap();
    let in_packs = vec![scenario_edit::water::InPack { index: 0, checksum: 0xaf }];
    app.session.set_water_for_tests(Ok(scenario_edit::water::LevelWater { in_packs, ..Default::default() }));
    call(&mut api, &mut app, m::WATER_LIST, json!({}));
    assert!(app.water.listed() && app.water.short().is_none() && app.water.built_in.is_empty());
}

/// New rectangles are whose water was picked last, on this level or another,
/// and Halo 3's before.
#[test]
fn new_water_is_the_remembered_halo_s() {
    use crate::app::water_of::Halo;
    let t = Temp::new("water-remembered");
    let mut app = app(&t);
    let mut api = Api::new();
    let first = call(&mut api, &mut app, m::WATER_ADD, json!({"rect":[0,0,2,2],"height":1}));
    assert_eq!(first["surface"]["style"], "halo3");
    app.water_next_is(Halo::Halo1).unwrap();
    app.water = Default::default();
    let second = call(&mut api, &mut app, m::WATER_ADD, json!({"rect":[3,0,5,2],"height":1}));
    assert_eq!(second["surface"]["style"], "halo1", "it is remembered for a level opened later");
}

/// Halo 3's water is a choice of the map: the level's own is as it was made
/// under every lighting until somebody picks, and then as picked under all.
#[test]
fn no_lighting_changes_whose_the_levels_own_water_is() {
    use crate::app::water_of::Halo;
    use crate::play::engine::Lighting;
    let t = Temp::new("water-lighting");
    let mut app = app(&t);
    let mut api = Api::new();
    app.session.set_water_for_tests(Ok(own_water()));
    let mut under_each = |app: &mut App| {
        [Lighting::Retail, Lighting::Dynamic].map(|lighting| {
            app.pairing.engine.lighting = Some(lighting);
            let row = call(&mut api, app, m::WATER_LIST, json!({}))["built_in"][1].clone();
            (row["style"].clone(), row["shore"]["off"].is_null())
        })
    };
    assert_eq!(under_each(&mut app), [(json!("original"), false), (json!("original"), false)]);
    app.water_select_builtin(BUILTIN).unwrap();
    assert_eq!(app.water_picked_of(), None);

    // Original with no entry is written: another package may have a style.
    app.desk_mut().water_set_style("original").unwrap();
    assert_eq!(app.water.own_doc().styles.get(BUILTIN).map(String::as_str), Some("original"));
    app.water.reload_outbox = false;
    app.desk_mut().water_set_style("original").unwrap();
    assert!(!app.water.reload_outbox, "a second time writes nothing");
    assert!(app.desk_mut().water_undo_redo(true));
    assert!(app.water.own_doc().styles.is_empty(), "one step");

    app.desk_mut().water_set_style("halo3").unwrap();
    assert_eq!(under_each(&mut app), [(json!("halo3"), true), (json!("halo3"), true)]);
    assert_eq!(app.water_picked_of(), Some(Halo::Halo3));
    assert!(app.desk_mut().water_set_style("default").is_err());
}

#[test]
fn a_shore_is_set_read_undone_and_refused_where_the_water_has_none() {
    let t = Temp::new("water-shore");
    let mut app = app(&t);
    let mut api = Api::new();
    app.session.set_water_for_tests(Ok(own_water()));
    call(&mut api, &mut app, m::WATER_ADD, json!({"rect":[0,0,4,4],"height":1,"look":"plain","id":"pond","style":"halo3"}));
    let set = call(&mut api, &mut app, m::WATER_TOOL, json!({"select":"pond","shore":{"foam":0.25,"clear":3.0}}));
    assert_eq!(set["shore"], json!({"kind":"measured","foam":0.25,"reach":4.0,"clear":3.0,"off":null}));
    assert_eq!(set["surfaces"][0]["shore"], set["shore"]);
    let set = call(&mut api, &mut app, m::WATER_TOOL, json!({"shore":{"kind":"none","clear":null}}));
    assert_eq!((set["shore"]["kind"].clone(), set["shore"]["foam"].clone(), set["shore"]["clear"].clone()), (json!("none"), json!(0.25), Value::Null));
    assert_eq!(on_disk(&water_file(&t, &set)).shores["placed:pond"].foam, 0.25);

    // One step for all of it, the level's own too.
    call(&mut api, &mut app, m::WATER_TOOL, json!({"built_in_style":"halo3"}));
    let all = call(&mut api, &mut app, m::WATER_TOOL, json!({"level_shore":{"kind":"made"}}));
    assert_eq!(app.water.doc().shores.len(), 3);
    assert_eq!(all["built_in"][1]["shore"]["kind"], "made");
    assert!(app.desk_mut().water_undo_redo(true));
    assert_eq!(app.water.doc().shores.len(), 1);

    // Another Halo's water has none, and says so.
    call(&mut api, &mut app, m::WATER_TOOL, json!({"select":"pond","style":"halo2"}));
    let why = api.call(&mut app, m::WATER_TOOL, json!({"shore":{"kind":"made"}})).unwrap_err();
    assert_eq!((why.code, why.message.as_str()), (code::INVALID_PARAMS, "Only water drawn as Halo 3's has a shore"));
    for wrong in [json!({"shore":{"kind":"painted"}}), json!({"shore":{"foam":2.0}}), json!({"shore":"measured"}), json!({"shore":{},"level_shore":{}})] {
        assert_eq!(api.call(&mut app, m::WATER_TOOL, wrong).unwrap_err().code, code::INVALID_PARAMS);
    }
}
