//! `forge.mode` and `forge.export` over the invented map
//! (docs/apps/studio/studio-flow.md, "Forge mode"): the mode refuses a
//! call that edits the scenario, an edit lands in the variant, and the
//! variant saves as an item and exports as a file that reads back through
//! `forge_doc`'s validator.

use super::*;

#[test]
fn the_mode_edits_the_variant_never_the_scenario_and_save_and_export_read_back() {
    let t = Temp::new("forge-mode-api");
    let mut app = app(&t);
    let mut api = Api::new();
    super::import_tests::package(&app.data_root().join("packages/mine"), "mine");

    let on = call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    assert_eq!(on["on"], true);
    assert_eq!(on["things"], 0);
    assert!(on["variant"].is_string());
    assert!(on.get("budget").is_none(), "forge.mode answers short; forge.budget has the limits");
    let limits = call(&mut api, &mut app, m::FORGE_BUDGET, json!({}));
    assert_eq!(limits["budget"]["ops"], 0);
    assert!(limits["hidden"].as_array().unwrap().len() >= 5);

    // A call that edits the scenario is refused with its reason.
    for (method, params) in [
        (m::SCENARIO_DELETE, json!({ "block": "starting_locations", "index": 1 })),
        (m::TAG_SET, json!({ "tag": "weap", "path": "speed", "value": 4.0 })),
    ] {
        let e = api.call(&mut app, method, params).unwrap_err();
        assert_eq!(e.code, code::REFUSED, "{method}");
        assert!(e.message.starts_with("Forge mode: "), "{method}: {}", e.message);
    }

    // A placement lands in the variant.
    let placed = call(
        &mut api,
        &mut app,
        m::FORGE_VARIANT_PLACE,
        json!({ "block": "weapons", "item": "weap:objects\\weapons\\rifle", "at": [1, 2, 3] }),
    );
    assert_eq!(placed["things"].as_array().unwrap().len(), 1);
    let state = call(&mut api, &mut app, m::FORGE_BUDGET, json!({}));
    assert_eq!(state["budget"]["adds"], 1);

    // Save writes the item the package checks clean, and it validates.
    let saved = call(&mut api, &mut app, m::FORGE_VARIANT_SAVE, json!({ "package": "mine" }));
    let item = std::fs::read(saved["path"].as_str().unwrap()).unwrap();
    let doc = ::workspace::read_map_variant(&item).unwrap();
    forge_doc::validate(&doc, &forge_doc::Limits::default()).unwrap();
    let loaded = ::workspace::Loaded::from_dir(&app.data_root().join("packages/mine")).unwrap();
    assert_eq!(::workspace::check_package(&loaded), vec![]);

    // Export writes the same document to a path.
    let out = t.path("out/rifle");
    let exported = call(&mut api, &mut app, m::FORGE_EXPORT, json!({ "path": out.display().to_string() }));
    let file = std::path::PathBuf::from(exported["path"].as_str().unwrap());
    assert_eq!(file.extension().and_then(|e| e.to_str()), Some("h2mapvariant"));
    let read = ::workspace::read_map_variant(&std::fs::read(&file).unwrap()).unwrap();
    forge_doc::validate(&read, &forge_doc::Limits::default()).unwrap();
    assert_eq!(read.ops, doc.ops);

    // Off, the scenario is as it was and the calls are offered again.
    let off = call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": false }));
    assert_eq!(off["on"], false);
    assert!(!app.session.is_dirty());
    call(&mut api, &mut app, m::SCENARIO_DELETE, json!({ "block": "starting_locations", "index": 1 }));
    assert!(app.session.is_dirty());
}

fn ops(app: &App) -> Vec<forge_doc::Op> {
    app.forge_variants.open.as_ref().unwrap().doc.ops.clone()
}

#[test]
fn a_drag_of_a_base_entry_is_a_move_with_its_print_and_is_taken_back_with_the_mode() {
    let t = Temp::new("forge-mode-gizmo");
    let mut app = app(&t);
    let mut api = Api::new();
    app.session.select(Some((BlockKind::StartingLocations, 0)));
    let start = app.session.selected_transform().unwrap();
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    let to = [start.position[0] + 5.0, start.position[1], start.position[2]];
    app.dispatch(Action::GestureSet { position: to, ypr: start.ypr() });
    app.dispatch(Action::EndGesture);
    // The variant holds a move of the base entry, with a print the map's own
    // data gave; the drag stays shown over the map.
    let made = ops(&app);
    assert_eq!(made.len(), 1);
    let forge_doc::Edit::Entry(forge_doc::EntryOp::Set { target, write }) = &made[0].edit else {
        panic!("{:?}", made[0].edit)
    };
    assert_eq!(target.identity(), forge_doc::Endpoint::base(BlockKind::StartingLocations, 0));
    assert!(target.print().is_some());
    assert_eq!(write.field, "position");
    assert_eq!(app.session.selected_transform().unwrap().position, to);
    // Undo takes the display back with the variant, and Redo returns both.
    app.dispatch(Action::Undo);
    assert!(ops(&app).is_empty());
    assert_eq!(app.session.selected_transform().unwrap().position, start.position);
    app.dispatch(Action::Redo);
    assert_eq!(ops(&app).len(), 1);
    assert_eq!(app.session.selected_transform().unwrap().position, to);
    // Off, the scenario is as it was; the variant keeps the move.
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": false }));
    assert_eq!(app.session.selected_transform().unwrap().position, start.position);
    assert!(!app.session.is_dirty());
    assert_eq!(ops(&app).len(), 1);
}

#[test]
fn spawns_and_goals_are_entries_of_the_variant_and_a_property_is_checked_by_its_block() {
    use crate::app::forge_variants::{ForgeAction, props};
    use forge_doc::{Endpoint, OpId, Property, SpawnWeight};
    let t = Temp::new("forge-mode-markers");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    let goals = call(&mut api, &mut app, m::FORGE_PALETTE, json!({ "category": "goals" }));
    let keys: Vec<&str> = goals["rows"].as_array().unwrap().iter().filter_map(|r| r["marker"].as_str()).collect();
    for want in ["flag-spawn", "bomb-spawn", "hill", "territory", "oddball-spawn"] {
        assert!(keys.contains(&want), "{want} in {keys:?}");
    }
    let spawns = call(&mut api, &mut app, m::FORGE_PALETTE, json!({ "category": "spawns" }));
    assert_eq!(spawns["rows"][0]["marker"], "spawn");
    for (marker, at) in [("spawn", [1, 2, 3]), ("oddball-spawn", [4, 5, 6]), ("territory", [7, 8, 9])] {
        call(&mut api, &mut app, m::FORGE_VARIANT_PLACE, json!({ "marker": marker, "at": at }));
    }
    let state = call(&mut api, &mut app, m::FORGE_BUDGET, json!({}));
    assert_eq!((state["budget"]["spawns"].as_u64(), state["budget"]["goals"].as_u64()), (Some(1), Some(2)));
    let read = call(&mut api, &mut app, m::FORGE_VARIANT_READ, json!({}));
    assert_eq!(read["things"][1]["block"], "netgame_flags");
    let kind = read["things"][1]["fields"].as_array().unwrap().iter().find(|f| f["field"] == "type").unwrap();
    assert_eq!(kind["value"], 4, "the oddball spawn's flag type");
    // A weight is a starting point's: the spawn takes it, a goal refuses it.
    let set = |app: &mut App, target: &str, property| {
        app.perform(Action::Forge(ForgeAction::SetProperty { target: target.into(), property }), true)
    };
    let high = Property::Weight(Some(SpawnWeight::High));
    set(&mut app, "added:1", high).unwrap();
    let doc = app.forge_variants.open.as_ref().unwrap().doc.clone();
    assert_eq!(props(&doc, Endpoint::Added(OpId(1))).weight, Some(SpawnWeight::High));
    assert!(set(&mut app, "added:2", high).is_err(), "a goal has no spawn weight");
    assert_eq!(ops(&app).len(), doc.ops.len(), "a refused property adds no op");
    // A base entry's property needs the print the map's own data gives.
    set(&mut app, "base:starting_locations:0", Property::Weight(Some(SpawnWeight::Low))).unwrap();
    assert!(matches!(
        &ops(&app).last().unwrap().edit,
        forge_doc::Edit::Entry(forge_doc::EntryOp::Property { target, .. }) if target.print().is_some()
    ));
}

#[test]
fn the_budget_is_the_games_per_block_count_over_the_maps_own_blocks() {
    let t = Temp::new("forge-mode-budget");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    let on = call(&mut api, &mut app, m::FORGE_BUDGET, json!({}));
    let before = on["blocks"].as_array().unwrap().iter().find(|b| b["block"] == "netgame_equipment").cloned().unwrap();
    assert_eq!(before["limit"], 255, "the engine's count, as Session::budget_for has it");
    let base = app.session.scenario().unwrap().block(BlockKind::NetgameEquipment).len() as u64;
    assert_eq!(before["left"].as_u64(), Some(255 - base));
    // The same function answers for the document the game's session holds,
    // and a pool smaller than the block's room binds.
    let open = app.forge_variants.open.as_ref().unwrap();
    let mut limits = forge_doc::Limits::default();
    limits.base_counts.insert(BlockKind::NetgameEquipment, base as u32);
    let left = forge::budget_of(&open.doc, &limits, BlockKind::NetgameEquipment, None).unwrap();
    assert_eq!(u64::from(left.left), before["left"].as_u64().unwrap());
    let pooled = forge::budget_of(&open.doc, &limits, BlockKind::NetgameEquipment, Some((4, 0))).unwrap();
    assert_eq!(pooled.limit, 255, "an item spawner has no object palette, so no pool binds it");
    let crates = forge::budget_of(&open.doc, &limits, BlockKind::Crates, Some((4, 0))).unwrap();
    assert_eq!((crates.left, crates.binds), (4, forge::Binds::Session));
    // With no game paired the pool is said to be unknown.
    assert_eq!(on["pool"]["known"], false);
}

#[test]
fn an_added_entry_is_drawn_in_the_world_and_moved_with_the_gizmo_like_a_base_entry() {
    let t = Temp::new("forge-mode-added");
    let mut app = app(&t);
    let mut api = Api::new();
    // The invented map's blocks are full and the test app turns growing
    // off; showing an added entry needs the room, as a map the editor opens
    // has it (a block with no room is left out of the World, the variant
    // keeps it).
    app.session.set_allow_growth(true);
    app.tags.allow_growth = true;
    let spawns = app.session.scenario().unwrap().block(BlockKind::StartingLocations).len();
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    // A spawn joins the scenario's own list the World draws and picks from,
    // and is selected.
    call(&mut api, &mut app, m::FORGE_VARIANT_PLACE, json!({ "marker": "spawn", "at": [1, 2, 3] }));
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns + 1);
    assert_eq!(app.session.selected(), Some((BlockKind::StartingLocations, spawns)));
    assert!(app.session.markers().iter().any(|m| (m.block, m.index) == (BlockKind::StartingLocations, spawns)));
    // The gizmo moves it: the variant gets a move of `added:1`, no print needed.
    let to = [4.0, 5.0, 6.0];
    let ypr = app.session.selected_transform().unwrap().ypr();
    app.dispatch(Action::GestureSet { position: to, ypr });
    app.dispatch(Action::EndGesture);
    let made = ops(&app);
    assert_eq!(made.len(), 2);
    let forge_doc::Edit::Entry(forge_doc::EntryOp::Set { target, write }) = &made[1].edit else {
        panic!("{:?}", made[1].edit)
    };
    assert_eq!(*target, forge_doc::Endpoint::Added(made[0].id));
    assert_eq!(write.field, "position");
    // Undo takes the drag back, then the entry out of the World.
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert!(ops(&app).is_empty());
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns);
    app.dispatch(Action::Redo);
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns + 1);
    // Off, the scenario has none of it; the variant keeps it.
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": false }));
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns);
    assert!(!app.session.is_dirty());
    assert_eq!(ops(&app).len(), 1);
    // On again, the variant's entry is drawn again.
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns + 1, "the replay shows it once");
    // And again: off takes the replayed entry back, on shows it once.
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": false }));
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns);
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns + 1);
}

#[test]
fn the_moves_and_deletes_a_variant_holds_are_shown_when_the_mode_starts_and_taken_back_with_it() {
    use crate::app::forge_variants::ForgeAction;
    let t = Temp::new("forge-mode-replay");
    let mut app = app(&t);
    let mut api = Api::new();
    let spawns = app.session.scenario().unwrap().block(BlockKind::StartingLocations).len();
    app.session.select(Some((BlockKind::StartingLocations, 1)));
    let second = app.session.selected_transform().unwrap();
    app.session.select(Some((BlockKind::StartingLocations, 0)));
    let first = app.session.selected_transform().unwrap();
    // Make a move of entry 1 and a delete of entry 0 in the variant, then
    // turn the mode off and on: the second start replays them.
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    app.session.select(Some((BlockKind::StartingLocations, 1)));
    let to = [second.position[0] + 7.0, second.position[1], second.position[2]];
    app.dispatch(Action::GestureSet { position: to, ypr: second.ypr() });
    app.dispatch(Action::EndGesture);
    let gone = forge_doc::Endpoint::base(BlockKind::StartingLocations, 0);
    app.perform(Action::Forge(ForgeAction::Delete { target: crate::app::forge_variants::target_text(gone) }), true)
        .expect("delete the first base entry in Forge mode");
    assert_eq!(ops(&app).len(), 2);
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": false }));
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns);
    assert!(!app.session.is_dirty());
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    // Shown: entry 0 is gone, so the moved one is first in the list.
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns - 1);
    app.session.select(Some((BlockKind::StartingLocations, 0)));
    assert_eq!(app.session.selected_transform().unwrap().position, to);
    // Undo takes the delete back, then the move.
    app.dispatch(Action::Undo);
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns);
    app.session.select(Some((BlockKind::StartingLocations, 0)));
    assert_eq!(app.session.selected_transform().unwrap().position, first.position);
    app.dispatch(Action::Redo);
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns - 1);
    // Off, the scenario is as it was.
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": false }));
    assert_eq!(app.session.scenario().unwrap().block(BlockKind::StartingLocations).len(), spawns);
    assert!(!app.session.is_dirty());
}

#[test]
fn a_reset_puts_a_displayed_move_and_a_displayed_delete_back_and_is_undone_with_the_variant() {
    use crate::app::forge_variants::{ForgeAction, target_text};
    let t = Temp::new("forge-mode-reset");
    let mut app = app(&t);
    let mut api = Api::new();
    let list = |app: &App| app.session.scenario().unwrap().block(BlockKind::StartingLocations).len();
    let spawns = list(&app);
    app.session.select(Some((BlockKind::StartingLocations, 0)));
    let start = app.session.selected_transform().unwrap();
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    let to = [start.position[0] + 3.0, start.position[1], start.position[2]];
    app.dispatch(Action::GestureSet { position: to, ypr: start.ypr() });
    app.dispatch(Action::EndGesture);
    let first = target_text(forge_doc::Endpoint::base(BlockKind::StartingLocations, 0));
    // A reset of the moved entry puts its position back.
    app.perform(Action::Forge(ForgeAction::Reset { target: first.clone() }), true)
        .expect("reset the moved base entry");
    assert_eq!(ops(&app).len(), 2);
    app.session.select(Some((BlockKind::StartingLocations, 0)));
    assert_eq!(app.session.selected_transform().unwrap().position, start.position);
    // A delete takes it out (the last entry moves into its slot); a reset
    // puts it back at the end of the list, as the map has it.
    app.perform(Action::Forge(ForgeAction::Delete { target: first.clone() }), true)
        .expect("delete the reset base entry");
    assert_eq!(list(&app), spawns - 1);
    app.perform(Action::Forge(ForgeAction::Reset { target: first.clone() }), true)
        .expect("restore the deleted base entry");
    assert_eq!(list(&app), spawns);
    app.session.select(Some((BlockKind::StartingLocations, spawns - 1)));
    assert_eq!(app.session.selected_transform().unwrap().position, start.position);
    // Undo takes the reset back (the delete shows again), then the delete.
    app.dispatch(Action::Undo);
    assert_eq!(list(&app), spawns - 1);
    app.dispatch(Action::Undo);
    assert_eq!(list(&app), spawns);
    app.dispatch(Action::Redo);
    app.dispatch(Action::Redo);
    assert_eq!(list(&app), spawns);
    // Off, the scenario is as it was; on again, the variant replays.
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": false }));
    assert!(!app.session.is_dirty());
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    assert_eq!(list(&app), spawns);
    app.session.select(Some((BlockKind::StartingLocations, spawns - 1)));
    assert_eq!(app.session.selected_transform().unwrap().position, start.position);
}

#[test]
fn turning_the_mode_off_closes_a_clean_forge_tab_and_keeps_one_with_edits() {
    let t = Temp::new("forge-mode-tab");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Forge));
    let off = call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": false }));
    assert_eq!(off["on"], false);
    assert_ne!(app.front_doc(), Some(crate::app::Doc::Forge), "a variant with no edits closes with the mode");
    // With an edit the tab stays, for the edits.
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    call(&mut api, &mut app, m::FORGE_VARIANT_PLACE, json!({ "block": "weapons", "item": "weap:objects\\weapons\\rifle", "at": [1, 2, 3] }));
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": false }));
    assert!(app.tabs().iter().any(|tab| tab.doc == crate::app::Doc::Forge), "the edited variant keeps its tab");
    assert_ne!(app.front_doc(), Some(crate::app::Doc::Forge), "the map comes back to the front");
}

#[test]
fn the_open_variant_dialog_is_a_method_and_needs_a_variant() {
    let t = Temp::new("forge-mode-picker");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(api.call(&mut app, m::FORGE_VARIANT_PICKER, json!({ "open": true })).unwrap_err().code, code::REFUSED);
    call(&mut api, &mut app, m::FORGE_MODE, json!({ "on": true }));
    assert_eq!(call(&mut api, &mut app, m::FORGE_VARIANT_PICKER, json!({ "open": true }))["open"], true);
    assert_eq!(call(&mut api, &mut app, m::FORGE_VARIANT_PICKER, json!({}))["open"], true);
    assert_eq!(call(&mut api, &mut app, m::FORGE_VARIANT_PICKER, json!({ "open": false }))["open"], false);
}
