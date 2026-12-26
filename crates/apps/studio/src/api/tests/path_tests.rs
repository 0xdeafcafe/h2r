//! `path.*` over the invented map: its weapons (two placed, one in the
//! palette, no model, so a piece is 1 world unit long) and, for object ids,
//! the invented scenery of `fixture::fixture_with_launcher`.

use super::*;

const METHODS: [&str; 7] = [m::PATH_TOOL, m::PATH_LIST, m::PATH_PREVIEW, m::PATH_ADD, m::PATH_SET, m::PATH_REMOVE, m::PATH_BAKE];

/// What a `path.*` example needs: room to grow, and `path-1` to change.
pub(super) fn setup(api: &mut Api, app: &mut App, name: &str) {
    app.dispatch(Action::SetAllowGrowth(true));
    if matches!(name, m::PATH_SET | m::PATH_REMOVE | m::PATH_BAKE) {
        call(api, app, m::PATH_ADD, line(6));
    }
}

/// The invented map with room to grow.
fn level(t: &Temp) -> (Api, App) {
    let mut app = app(t);
    app.dispatch(Action::SetAllowGrowth(true));
    (Api::new(), app)
}

/// A straight path `long` world units along x, of the palette's weapon.
fn line(long: u32) -> Value {
    json!({"through": [[0, 0, 0], [long, 0, 0]], "pieces": [{"block": "weapons", "palette": 0}]})
}

/// `line` with other params over it.
fn with(mut base: Value, over: Value) -> Value {
    for (k, v) in over.as_object().unwrap() {
        base[k] = v.clone();
    }
    base
}

/// Where the weapons are, in block order.
fn weapons(app: &App) -> Vec<[f32; 3]> {
    app.session.markers().iter().filter(|m| m.block == BlockKind::Weapons).map(|m| m.position).collect()
}

fn paths(api: &mut Api, app: &mut App) -> Vec<Value> {
    call(api, app, m::PATH_LIST, json!({}))["paths"].as_array().unwrap().clone()
}

fn refused(api: &mut Api, app: &mut App, method: &str, params: Value) -> (i64, String) {
    match api.call(app, method, params.clone()) {
        Ok(v) => panic!("{method} {params} answered {v}"),
        Err(e) => (e.code, e.message),
    }
}

#[test]
fn every_path_method_has_a_short_one_line_help() {
    let brief = call(&mut Api::new(), &mut App::new(), m::METHODS, json!({"prefix": "path.", "brief": true}));
    let brief = brief.as_array().unwrap();
    assert_eq!(brief.len(), METHODS.len(), "{brief:?}");
    for d in brief {
        let help = d["help"].as_str().unwrap();
        assert!(!help.is_empty() && !help.ends_with('\u{2026}') && help.chars().count() <= 100, "{d}");
    }
}

#[test]
fn with_no_level_open_every_path_method_says_so() {
    let (mut api, mut app) = (Api::new(), App::new());
    for method in METHODS {
        let params = match method {
            m::PATH_ADD | m::PATH_PREVIEW => line(6),
            m::PATH_SET | m::PATH_REMOVE | m::PATH_BAKE => json!({"id": "path-1"}),
            _ => json!({}),
        };
        assert_eq!(refused(&mut api, &mut app, method, params).0, code::NO_DOCUMENT, "{method}");
    }
    app.dispatch(Action::PathTool(true));
    assert!(!app.path_tool.on, "the row does nothing with no level");
}

#[test]
fn a_path_places_its_pieces_in_the_level_and_each_change_is_one_undo_step() {
    let t = Temp::new("path-steps");
    let (mut api, mut app) = level(&t);
    let own = weapons(&app);
    let preview = call(&mut api, &mut app, m::PATH_PREVIEW, line(6));
    assert_eq!((&preview["count"], &preview["off"]), (&json!(6), &Value::Null));
    assert_eq!(preview["budget"][0]["now"], own.len());
    assert_eq!(preview["budget"][0]["after"], own.len() + 6);
    assert_eq!(weapons(&app), own, "a preview places nothing");

    // Placed: end to end, a piece a world unit, on the palette's item.
    let made = call(&mut api, &mut app, m::PATH_ADD, line(6));
    assert_eq!((&made["id"], &made["missing"]), (&json!("path-1"), &json!(0)));
    let now = weapons(&app);
    assert_eq!(now[..own.len()], own[..], "the level's own stay");
    for (k, at) in now[own.len()..].iter().enumerate() {
        assert!((at[0] - (k as f32 + 0.5)).abs() < 1e-3 && at[1].abs() < 1e-3 && at[2].abs() < 1e-3, "{k}: {at:?}");
    }
    let entries = made["placed"].as_array().unwrap();
    assert_eq!(entries.len(), 6);
    let s = app.session.scenario().unwrap();
    for (k, e) in entries.iter().enumerate() {
        assert_eq!((&e["block"], &e["index"]), (&json!("weapons"), &json!(own.len() + k)));
        assert_eq!(s.get(BlockKind::Weapons, own.len() + k, "palette index").unwrap().as_int(), Some(0));
        assert_eq!(s.get(BlockKind::Weapons, own.len() + k, "name index").unwrap().as_int(), Some(-1));
    }

    // Changed: the old pieces out and the new in, and the rest of the recipe stays.
    let set = call(&mut api, &mut app, m::PATH_SET, json!({"id": "path-1", "recipe": {"spacing": {"mode": "count", "count": 4}}}));
    assert_eq!(set["placed"].as_array().unwrap().len(), 4);
    assert_eq!(set["recipe"]["points"], made["recipe"]["points"]);
    assert_eq!(weapons(&app).len(), own.len() + 4);
    assert_eq!(weapons(&app)[..own.len()], own[..]);

    // Each step back is one undo, and the recipe goes with its pieces.
    app.dispatch(Action::Undo);
    assert_eq!(weapons(&app), now);
    assert_eq!(paths(&mut api, &mut app)[0]["recipe"], made["recipe"]);
    app.dispatch(Action::Undo);
    assert_eq!(weapons(&app), own);
    assert!(paths(&mut api, &mut app).is_empty());
    app.dispatch(Action::Redo);
    app.dispatch(Action::Redo);
    assert_eq!(paths(&mut api, &mut app)[0]["recipe"]["spacing"], json!({"mode": "count", "count": 4}));

    // Removed, and brought back by one undo as a path.
    assert_eq!(call(&mut api, &mut app, m::PATH_REMOVE, json!({"id": "path-1"})), json!({"removed": 4}));
    assert_eq!(weapons(&app), own);
    app.dispatch(Action::Undo);
    let back = paths(&mut api, &mut app);
    assert_eq!((back.len(), &back[0]["missing"]), (1, &json!(0)));
    assert_eq!(weapons(&app).len(), own.len() + 4);
}

#[test]
fn pieces_face_along_the_curve_and_take_its_scale() {
    let t = Temp::new("path-turn");
    let (mut api, mut app) = level(&t);
    let own = weapons(&app).len();
    call(
        &mut api,
        &mut app,
        m::PATH_ADD,
        json!({
            "recipe": {
                "points": [{"position": [0, 0, 1], "handle_out": [0, 1, 0], "scale": 2}, {"position": [0, 3, 1], "handle_in": [0, -1, 0], "scale": 2}],
                "offset": [0, 0.5, 0],
            },
            "pieces": [{"block": "weapons"}],
        }),
    );
    let placed: Vec<_> = app.session.markers().iter().filter(|m| m.block == BlockKind::Weapons).skip(own).copied().collect();
    assert_eq!(placed.len(), 3);
    for (k, m) in placed.iter().enumerate() {
        let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3);
        assert!(near(m.axes[0], [0.0, 1.0, 0.0]) && near(m.axes[2], [0.0, 0.0, 1.0]), "{:?}", m.axes);
        assert!(near(m.position, [0.0, k as f32 + 0.5, 1.5]), "{:?}", m.position);
        assert_eq!(m.scale, 2.0);
    }
}

#[test]
fn a_piece_deleted_by_hand_is_missing_until_the_path_is_written_again() {
    let t = Temp::new("path-missing");
    let (mut api, mut app) = level(&t);
    let own = weapons(&app);
    call(&mut api, &mut app, m::PATH_ADD, line(5));
    app.dispatch(Action::DeleteEntry(BlockKind::Weapons, own.len() + 1));
    let listed = paths(&mut api, &mut app);
    assert_eq!((listed[0]["placed"].as_array().unwrap().len(), &listed[0]["missing"]), (4, &json!(1)));
    let set = call(&mut api, &mut app, m::PATH_SET, json!({"id": "path-1"}));
    assert_eq!((set["placed"].as_array().unwrap().len(), &set["missing"]), (5, &json!(0)));
    assert_eq!(weapons(&app).len(), own.len() + 5);
    assert_eq!(weapons(&app)[..own.len()], own[..]);
}

#[test]
fn two_paths_keep_their_own_pieces() {
    let t = Temp::new("path-two");
    let (mut api, mut app) = level(&t);
    let own = weapons(&app);
    call(&mut api, &mut app, m::PATH_ADD, line(4));
    let far = json!({"through": [[0, 9, 0], [3, 9, 0]], "id": "far"});
    call(&mut api, &mut app, m::PATH_ADD, with(line(0), far));
    // Removing the first moves the block's last entries into its gaps.
    call(&mut api, &mut app, m::PATH_REMOVE, json!({"id": "path-1"}));
    let left = paths(&mut api, &mut app);
    assert_eq!((left.len(), &left[0]["id"], &left[0]["missing"]), (1, &json!("far"), &json!(0)));
    let mut at: Vec<f32> = Vec::new();
    for e in left[0]["placed"].as_array().unwrap() {
        let p = weapons(&app)[e["index"].as_u64().unwrap() as usize];
        assert_eq!(p[1], 9.0);
        at.push(p[0]);
    }
    assert_eq!(at, [0.5, 1.5, 2.5], "in order along the curve");
    assert_eq!(weapons(&app).len(), own.len() + 3);
}

#[test]
fn forge_mode_in_the_middle_of_a_drag_puts_the_point_back() {
    use crate::app::path_tool::{Drag, Grip};
    let t = Temp::new("path-drag-forge");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::PATH_ADD, line(3));
    app.desk_mut().path_set_tool(true).unwrap();
    app.desk_mut().path_select(Some("path-1")).unwrap();
    let before = app.path_tool.doc.clone();
    // As the viewport moves a point.
    app.path_tool.drag = Some(Drag { grip: Grip::Point(1), before: before.clone(), from: [0.0; 2], moving: true });
    app.path_tool.doc.recipe.points[1].position = [9.0, 0.0, 0.0];
    app.path_tool.touch();

    app.forge_mode_begin("fixture", forge_doc::Sha256::of(b"an invented map")).unwrap();
    app.desk_mut().paths_follow();
    assert!(!app.path_tool.on && app.path_tool.drag.is_none() && !app.path_tool.dirty);
    assert_eq!(app.path_tool.doc, before);
}

#[test]
fn baking_forgets_the_recipe_and_keeps_the_pieces() {
    let t = Temp::new("path-bake");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::PATH_ADD, line(3));
    let placed = weapons(&app);
    assert_eq!(call(&mut api, &mut app, m::PATH_BAKE, json!({"id": "path-1"})), json!({"kept": 3}));
    assert!(paths(&mut api, &mut app).is_empty());
    assert_eq!(weapons(&app), placed);
    assert_eq!(refused(&mut api, &mut app, m::PATH_BAKE, json!({"id": "path-1"})).0, code::INVALID_PARAMS);
}

#[test]
fn a_baked_path_leaves_the_map_unsaved_until_its_file_forgets_it() {
    let t = Temp::new("path-bake-unsaved");
    let mut app = app(&t);
    let mut api = Api::new();
    // Two pieces in the room the two placed weapons leave: nothing grows.
    app.dispatch(Action::DeleteEntry(BlockKind::Weapons, 0));
    app.dispatch(Action::DeleteEntry(BlockKind::Weapons, 0));
    let two = json!({"recipe": {"spacing": {"mode": "count", "count": 2}}, "id": "fence"});
    call(&mut api, &mut app, m::PATH_ADD, with(line(3), two));
    let saved = t.path("saved.map");
    app.dispatch(Action::SaveMapAs(saved.clone()));
    let file = crate::app::path_tool::paths_file_beside(&saved);
    assert!(std::fs::read_to_string(&file).unwrap().contains("fence"));
    assert!(!app.tool_dirty(crate::app::ToolKind::Scenario));

    call(&mut api, &mut app, m::PATH_BAKE, json!({"id": "fence"}));
    assert!(!app.session.is_dirty(), "the scenario is as it was saved");
    assert!(app.tool_dirty(crate::app::ToolKind::Scenario), "the file still has the path");
    app.dispatch(Action::Quit);
    assert!(app.pending().is_some() && !app.should_quit());
    app.resolve(crate::app::Answer::Cancel);

    app.dispatch(Action::Save);
    assert!(!std::fs::read_to_string(&file).unwrap().contains("fence"));
    assert!(!app.tool_dirty(crate::app::ToolKind::Scenario), "{:?}", app.log().last());
}

#[test]
fn what_cannot_be_placed_is_refused_and_changes_nothing() {
    let t = Temp::new("path-refusals");
    let mut app = app(&t);
    let mut api = Api::new();
    let own = weapons(&app);
    // The invented map's blocks are full and growing is off.
    let (at, why) = refused(&mut api, &mut app, m::PATH_ADD, line(3));
    assert_eq!(at, code::REFUSED, "{why}");
    assert_eq!(call(&mut api, &mut app, m::PATH_PREVIEW, line(3))["off"], json!(why));
    app.dispatch(Action::SetAllowGrowth(true));

    for bad in [
        json!({"pieces": []}),
        json!({"pieces": [{"block": "weapons", "palette": 9}]}),
        json!({"pieces": [{"block": "weapons", "like": 0}]}),
        // Spawn points have no palette.
        json!({"pieces": [{"block": "starting_locations"}]}),
        json!({"pieces": [{"block": "weapons", "length": 0}]}),
        json!({"pieces": [{"block": "weapons", "length": "long"}]}),
        json!({"through": [[0, 0, 0]]}),
        json!({"through": [[0, 0, 0], [0, 0, 0]]}),
        json!({"through": [[0, 0], [1, 0]]}),
        json!({"recipe": {"points": []}}),
        json!({"recipe": {"spaceing": {"mode": "piece_length"}}}),
        json!({"recipe": {"spacing": {"mode": "wide"}}}),
        json!({"recipe": {"spacing": {"mode": "gap", "gap": -2}}}),
        json!({"recipe": {"start_offset": -1}}),
        json!({"recipe": {"pieces": [{"length": 1}]}}),
        json!({"id": " "}),
    ] {
        let (at, why) = refused(&mut api, &mut app, m::PATH_ADD, with(line(3), bad.clone()));
        assert_eq!(at, code::INVALID_PARAMS, "{bad}: {why}");
    }
    for point in [json!({"position": [0, 0, 0], "tillt": 5}), json!({"position": [0, 0, 0], "scale": 0})] {
        let bad = json!({"recipe": {"points": [point, {"position": [5, 0, 0]}]}, "pieces": [{"block": "weapons"}]});
        assert_eq!(refused(&mut api, &mut app, m::PATH_ADD, bad.clone()).0, code::INVALID_PARAMS, "{bad}");
    }
    // Shorter than a piece.
    let short = with(line(3), json!({"through": [[0, 0, 0], [0.5, 0, 0]]}));
    assert_eq!(refused(&mut api, &mut app, m::PATH_ADD, short).0, code::REFUSED);
    assert_eq!(weapons(&app), own);
    assert!(!app.session.is_dirty());

    call(&mut api, &mut app, m::PATH_ADD, with(line(3), json!({"id": "fence"})));
    let placed = weapons(&app);
    let taken = with(line(3), json!({"id": "fence"}));
    assert_eq!(refused(&mut api, &mut app, m::PATH_ADD, taken).0, code::INVALID_PARAMS);
    for method in [m::PATH_SET, m::PATH_REMOVE, m::PATH_BAKE] {
        let (at, why) = refused(&mut api, &mut app, method, json!({"id": "wall"}));
        assert_eq!(at, code::INVALID_PARAMS, "{method}");
        assert!(why.contains("fence"), "{method} names the paths there are: {why}");
    }
    let bad = json!({"id": "fence", "recipe": {"end_offset": -1}});
    assert_eq!(refused(&mut api, &mut app, m::PATH_SET, bad).0, code::INVALID_PARAMS);
    let gone = json!({"id": "fence", "recipe": {"start_offset": 99}});
    assert_eq!(refused(&mut api, &mut app, m::PATH_SET, gone).0, code::REFUSED, "no piece is left");
    assert_eq!(refused(&mut api, &mut app, m::PATH_TOOL, json!({"select": "wall"})).0, code::INVALID_PARAMS);
    assert_eq!(refused(&mut api, &mut app, m::PATH_TOOL, json!({"point": 40})).0, code::INVALID_PARAMS);
    assert_eq!(weapons(&app), placed);
}

#[test]
fn the_tool_draws_edits_and_steps_out() {
    let t = Temp::new("path-tool");
    let (mut api, mut app) = level(&t);
    let own = weapons(&app).len();
    call(&mut api, &mut app, m::WATER_TOOL, json!({"on": true}));
    let on = call(&mut api, &mut app, m::PATH_TOOL, json!({"on": true}));
    assert_eq!((&on["on"], &on["selected"], app.water.on), (&json!(true), &Value::Null, false), "one tool has the pointer");

    // Drawn as clicks do, it waits for Place.
    for x in [0.0, 3.0] {
        app.path_tool.push_point([x, 0.0, 0.0]);
    }
    let drawn = call(&mut api, &mut app, m::PATH_TOOL, json!({}));
    assert_eq!((&drawn["count"], &drawn["point"]), (&Value::Null, &json!(1)));
    assert!(drawn["off"].as_str().unwrap().contains("piece"), "{}", drawn["off"]);
    let ready = call(&mut api, &mut app, m::PATH_TOOL, json!({"pieces": [{"block": "weapons"}]}));
    assert_eq!((&ready["count"], &ready["off"]), (&json!(3), &Value::Null));
    assert_eq!(weapons(&app).len(), own);
    let id = app.desk_mut().path_place().unwrap();
    assert_eq!((app.path_tool.id.as_deref(), weapons(&app).len()), (Some(id.as_str()), own + 3));

    // A gesture on the picked path is one step when it ends.
    app.path_tool.push_point([6.0, 0.0, 0.0]);
    app.desk_mut().path_settle();
    assert_eq!(weapons(&app).len(), own + 6);
    app.dispatch(Action::Undo);
    app.desk_mut().paths_follow();
    assert_eq!((app.path_tool.doc.recipe.points.len(), weapons(&app).len()), (2, own + 3));

    // One that cannot be written puts the path in hand back.
    app.path_tool.doc.recipe.start_offset = 50.0;
    app.path_tool.touch();
    app.desk_mut().path_settle();
    assert_eq!((app.path_tool.doc.recipe.start_offset, weapons(&app).len()), (0.0, own + 3));

    // Undoing the Place leaves the drawing; a redo picks the path again.
    app.dispatch(Action::Undo);
    app.desk_mut().paths_follow();
    assert_eq!((app.path_tool.id.as_deref(), app.path_tool.doc.recipe.points.len()), (None, 2));
    app.dispatch(Action::Redo);
    app.desk_mut().paths_follow();
    assert_eq!(app.path_tool.id.as_deref(), Some(id.as_str()));

    // Esc: the point, the path, the tool.
    app.path_tool.point = Some(0);
    app.dispatch(Action::StepOut);
    assert_eq!((app.path_tool.point, app.path_tool.id.is_some()), (None, true));
    app.dispatch(Action::StepOut);
    assert_eq!((app.path_tool.id.is_none(), app.path_tool.on), (true, true));
    app.dispatch(Action::StepOut);
    assert!(!app.path_tool.on);
}

#[test]
fn a_drawing_waits_while_a_placed_path_is_picked() {
    let t = Temp::new("path-draft");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::PATH_ADD, line(3));
    call(&mut api, &mut app, m::PATH_TOOL, json!({"on": true, "through": [[0, 5, 0], [1, 5, 0], [2, 6, 0]]}));
    let picked = call(&mut api, &mut app, m::PATH_TOOL, json!({"select": "path-1"}));
    assert_eq!(picked["recipe"]["points"].as_array().unwrap().len(), 2);
    let back = call(&mut api, &mut app, m::PATH_TOOL, json!({"select": ""}));
    assert_eq!(back["recipe"]["points"].as_array().unwrap().len(), 3);
}

#[test]
fn a_drawing_set_aside_outlives_undoing_the_path_picked_over_it() {
    let t = Temp::new("path-draft-undo");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::PATH_ADD, line(3));
    call(&mut api, &mut app, m::PATH_ADD, line(4));
    call(&mut api, &mut app, m::PATH_TOOL, json!({"on": true, "through": [[0, 5, 0], [1, 5, 0], [2, 6, 0]]}));
    call(&mut api, &mut app, m::PATH_TOOL, json!({"select": "path-2"}));
    app.session.undo();
    app.desk_mut().paths_follow();
    call(&mut api, &mut app, m::PATH_TOOL, json!({"select": "path-1"}));
    let back = call(&mut api, &mut app, m::PATH_TOOL, json!({"select": ""}));
    assert_eq!(back["recipe"]["points"].as_array().unwrap().len(), 3);
}

#[test]
fn every_scenery_piece_has_its_own_object_id() {
    let t = Temp::new("path-ids");
    let (mut api, mut app) = level(&t);
    let map = t.path("launcher.map");
    std::fs::write(&map, fixture::fixture_with_launcher()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    app.dispatch(Action::SetAllowGrowth(true));
    let pieces = json!({"pieces": [{"block": "scenery", "length": 1}]});
    let made = call(&mut api, &mut app, m::PATH_ADD, with(line(4), pieces));
    let block = app.session.scenario().unwrap().block(BlockKind::Scenery);
    let ids: std::collections::BTreeSet<_> = made["placed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| block.entry(e["index"].as_u64().unwrap() as usize).unwrap()[0x28..0x2c].to_vec())
        .collect();
    assert_eq!(ids.len(), 4);
}

#[test]
fn a_saved_map_keeps_its_recipes_beside_it_and_opens_with_them() {
    let t = Temp::new("path-saved");
    let mut app = app(&t);
    let mut api = Api::new();
    // Two pieces in the room the two placed weapons leave: nothing grows.
    app.dispatch(Action::DeleteEntry(BlockKind::Weapons, 0));
    app.dispatch(Action::DeleteEntry(BlockKind::Weapons, 0));
    let two = json!({"recipe": {"spacing": {"mode": "count", "count": 2}}, "id": "fence"});
    let made = call(&mut api, &mut app, m::PATH_ADD, with(line(3), two));
    let saved = t.path("saved.map");
    app.dispatch(Action::SaveMapAs(saved.clone()));
    assert!(saved.is_file());
    let file = crate::app::path_tool::paths_file_beside(&saved);
    assert_eq!(file, t.path("saved.paths.json"));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("fence"), "{text}");

    let open = |t: &Temp| {
        let mut app = App::new();
        app.set_data_root(t.path("data"));
        app.dispatch(Action::OpenSource(t.path("saved.map")));
        assert!(app.session.is_open());
        app
    };
    let mut again = open(&t);
    let listed = paths(&mut api, &mut again);
    assert_eq!((listed.len(), &listed[0]), (1, &made));
    assert!(!again.session.is_dirty(), "reading the recipes changes nothing");
    // It is a path like any other: changing it takes the same pieces out.
    again.dispatch(Action::SetAllowGrowth(true));
    let set = call(&mut api, &mut again, m::PATH_SET, json!({"id": "fence", "recipe": {"spacing": {"mode": "piece_length"}}}));
    assert_eq!((set["placed"].as_array().unwrap().len(), weapons(&again).len()), (3, 3));

    // Kept as pieces alone, the path is still in the file: a map whose Save
    // goes to an edit target names it, and a whole copy is its save.
    let mut kept = open(&t);
    call(&mut api, &mut kept, m::PATH_BAKE, json!({"id": "fence"}));
    kept.dispatch(Action::Save);
    assert!(kept.log().iter().any(|l| l.status.is_error() && l.status.text().contains("paths")), "{:?}", kept.log().last());
    assert!(kept.tool_dirty(crate::app::ToolKind::Scenario));
    kept.dispatch(Action::ExportMap(t.path("copy.map")));
    assert!(t.path("copy.map").is_file() && !kept.tool_dirty(crate::app::ToolKind::Scenario));

    // A recipe file that does not read is left alone.
    std::fs::write(&file, "{").unwrap();
    let mut broken = open(&t);
    assert!(paths(&mut api, &mut broken).is_empty());
    let recipes = broken.paths_now();
    broken.paths_saved(&file, &recipes);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{");
}
