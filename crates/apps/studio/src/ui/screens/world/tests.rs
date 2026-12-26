//! The World as a person works it: what a press of each part does, and
//! what is shown in each state.

use dear_imgui_rs::Key;
use scenario_edit::BlockKind;
use scenario_edit::layers::LayerId;

use super::*;
use crate::app::world_tool;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
    frames(h, app, 3);
}

/// `app`'s window with `tool` in hand, for the tools' own tests. Hold
/// `ONE_CONTEXT`.
pub(super) fn window(app: &mut App, tool: WorldTool) -> Headless {
    let mut h = Headless::new([1600.0, 1000.0], 1.0).unwrap();
    frames(&mut h, app, 2);
    app.take_world_tool(tool).unwrap();
    frames(&mut h, app, 4);
    h
}

/// `test` in a window with the invented level open.
fn world(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.dispatch(Action::OpenSource(dir.map("example")));
    app.dispatch(Action::Select(None));
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

#[test]
fn a_level_opens_with_its_tools_its_options_and_its_panes() {
    world("world-parts", |h, _app| {
        for part in [
            "win:screen-world",
            "strip-world>##select",
            "strip-world>##place",
            "strip-world>##light",
            "tools-world>##world-snap",
            "tools-world>###world-view",
            "tools-world>###world-lighting",
            "pane-world-level>##find-in-level",
            "pane-world-level>###scenery",
            "win:pane-world-properties",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(h.scene.find("win:side-rail").is_err(), "the old rail is gone from the World");
    });
}

#[test]
fn a_tool_pressed_is_in_hand_with_its_handles_and_escape_puts_place_away() {
    world("world-tools", |h, app| {
        press(h, app, "strip-world>##rotate");
        assert_eq!(app.world_tool(), WorldTool::Rotate);
        assert_eq!(h.studio.viewport.op, GizmoOp::Rotate);
        app.world.piece = Some(world_tool::block_piece(BlockKind::Weapons));
        press(h, app, "strip-world>##place");
        assert_eq!(h.studio.viewport.placing, Some((BlockKind::Weapons, None)));
        assert!(h.scene.find("tools-world>##place-drop").is_ok(), "the bar is Place's");
        h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        frames(h, app, 2);
        assert_eq!(app.world_tool(), WorldTool::Select);
        assert!(!h.studio.viewport.tool_armed());
        assert_eq!(h.studio.viewport.op, GizmoOp::Translate);
    });
}

#[test]
fn what_a_menu_arms_takes_its_tool_and_keeps_what_it_armed() {
    world("world-adopts", |h, app| {
        h.studio.viewport.arm_place(BlockKind::Scenery, Some(0));
        frames(h, app, 2);
        assert_eq!(app.world_tool(), WorldTool::Place);
        assert_eq!(h.studio.viewport.placing, Some((BlockKind::Scenery, Some(0))), "a copy of that one");
        h.studio.viewport.arm_volume();
        frames(h, app, 2);
        assert_eq!(app.world_tool(), WorldTool::Volume);
        assert!(h.studio.viewport.drawing_volume);
        app.take_world_tool(WorldTool::Move).unwrap();
        frames(h, app, 2);
        assert!(!h.studio.viewport.tool_armed(), "put away, it is not armed");
        h.studio.viewport.op = GizmoOp::Scale;
        frames(h, app, 2);
        assert_eq!(app.world_tool(), WorldTool::Scale);
    });
}

#[test]
fn a_tool_brings_its_pane_and_the_old_tools_bring_theirs() {
    world("world-panes", |h, app| {
        press(h, app, "strip-world>##sky");
        assert!(h.scene.find("win:pane-world-sky").is_ok());
        assert_eq!(app.level_tab(), Some(LevelTab::Environment));
        press(h, app, "strip-world>##move");
        assert!(h.scene.find("win:pane-world-properties").is_ok());
        assert_eq!(app.level_tab(), Some(LevelTab::Outliner));
        press(h, app, "strip-world>##place");
        assert!(h.scene.find("pane-world-library>##library-pieces-find").is_ok(), "Place brings the pieces");
        assert!(!app.world.pieces_asked, "once");
        press(h, app, "strip-world>##move");
        app.choose_level_tab(LevelTab::Lighting);
        frames(h, app, 3);
        assert_eq!(app.world_tool(), WorldTool::Light);
        app.choose_level_tab(LevelTab::Playtest);
        frames(h, app, 3);
        assert!(h.scene.find("win:pane-world-tools").is_ok());
    });
}

#[test]
fn a_row_of_the_level_selects_hides_and_folds() {
    world("world-level", |h, app| {
        let row = "pane-world-level>###place:scenery:0";
        press(h, app, row);
        assert_eq!(app.session.selected(), Some((BlockKind::Scenery, 0)));
        press(h, app, "pane-world-level>##scenery-trail");
        assert!(!app.layers.placement(BlockKind::Scenery));
        press(h, app, "pane-world-level>##scenery-trail");
        assert!(app.layers.placement(BlockKind::Scenery));
        press(h, app, "pane-world-level>###scenery");
        assert!(h.scene.find(row).is_err(), "a press on the group folds it");
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        frames(h, app, 2);
        app.dispatch(Action::Select(Some((BlockKind::Scenery, 0))));
        frames(h, app, 3);
        assert!(h.scene.find(row).is_ok(), "what is selected elsewhere is shown here");
    });
}

#[test]
fn a_search_leaves_what_fits_and_says_when_nothing_does() {
    world("world-search", |h, app| {
        app.filter = "no such thing".into();
        frames(h, app, 2);
        assert!(h.scene.find("pane-world-level>###scenery").is_err());
        press(h, app, "pane-world-level>###level-none");
        assert_eq!(app.filter, "", "Clear empties it");
        assert!(h.scene.find("pane-world-level>###scenery").is_ok());
    });
}

#[test]
fn the_bar_changes_the_snap_the_light_and_what_is_shown() {
    world("world-bar", |h, app| {
        press(h, app, "tools-world>##world-snap");
        let snap = h.studio.viewport.snap;
        assert!(snap.grid && snap.angle);
        press(h, app, "tools-world>###world-grid");
        press(h, app, "###world-grid-3");
        assert_eq!(h.studio.viewport.snap.grid_step, 1.0);
        let lit = app.lighting;
        press(h, app, "tools-world>##world-light");
        assert_ne!(app.lighting, lit);
        press(h, app, "tools-world>###world-show");
        press(h, app, "###show-often-0");
        assert!(app.layers.marked(LayerId::SpawnPoints), "Player starts");
    });
}

#[test]
fn a_tag_and_a_row_of_the_level_can_be_carried_onto_the_picture() {
    let tag = Cargo::Tag { path: "objects\\rock".into(), class: "scen".into() };
    assert!(matches!(load(&tag), Some(Load::Tag(Payload::Tag(asset))) if asset == "tag:scen:objects\\rock"));
    assert!(matches!(load(&Cargo::Thing("place:weapons:2".into())), Some(Load::Copy(BlockKind::Weapons, 2))));
    assert!(matches!(load(&Cargo::Structure("tower".into())), Some(Load::Structure(key)) if key == "tower"));
    assert!(load(&Cargo::Colour([0.0; 3])).is_none());
}

#[test]
fn every_tool_says_what_the_next_press_does() {
    let app = App::new();
    for hand in hand::all() {
        assert!(hand.status(&app).hint.ends_with('.'), "{}", hand.name());
        assert!(!hand.does().is_empty() && !hand.does().ends_with('.'), "{}", hand.name());
    }
}

/// A thing the game says is under the pointer, with no tag behind it that
/// the invented level holds.
fn drawn(kind: &str, more: serde_json::Value) -> agent_proto_render::PickRecord {
    let mut v = serde_json::json!({
        "id": [1, 2], "key": format!("{kind}:1:2"), "kind": kind, "label": kind, "distance": 3.0, "point": [1.0, 2.0, 0.5],
    });
    v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    serde_json::from_value(v).unwrap()
}

#[test]
fn properties_is_the_level_until_something_is_picked() {
    world("world-properties-level", |h, app| {
        for part in ["###level-itself", "###level-size", "###level-faces", "###level-game-types", "###level-file"] {
            assert!(h.scene.find(&format!("pane-world-properties>{part}")).is_ok(), "{part}");
        }
        press(h, app, "pane-world-properties>###level-file");
        assert!(h.scene.find("pane-world-properties>###level-scenario").is_ok(), "the file opens");
        app.dispatch(Action::Select(Some((BlockKind::Scenery, 0))));
        frames(h, app, 3);
        assert!(h.scene.find("pane-world-properties>###level-itself").is_err());
    });
}

#[test]
fn a_picked_piece_says_what_it_is_its_material_and_what_is_under_it() {
    world("world-properties-piece", |h, app| {
        let light = drawn("light", serde_json::json!({"definition": "objects\\lamp", "source": "effect"}));
        let decal = drawn("decal", serde_json::json!({"definition": "decals\\scorch"}));
        app.select_world_pick(decal, vec![light]);
        frames(h, app, 3);
        for part in ["###piece", "###piece-kind", "###piece-tag", "###piece-go"] {
            assert!(h.scene.find(&format!("pane-world-properties>{part}")).is_ok(), "{part}");
        }
        assert!(h.scene.find("pane-world-properties>###piece-geometry").is_err(), "a decal has no shape to change");
        press(h, app, "pane-world-properties>###piece-under-0");
        let picked = app.world_picked().expect("the one under it is picked");
        assert_eq!(picked.record.kind, "light");
        assert_eq!(picked.under.len(), 1, "and the first is under it");
        assert!(h.scene.find("pane-world-properties>###piece-made-by").is_ok());
        press(h, app, "pane-world-properties>###piece-go");
        assert_eq!(app.session.camera().target, [1.0, 2.0, 0.5]);
    });
}

#[test]
fn the_structure_is_worked_on_from_its_row_and_left_from_the_status_bar() {
    world("world-structure", |h, app| {
        press(h, app, "pane-world-level>###level-structure");
        assert!(app.world.structure);
        press(h, app, "##status-row>###world-structure");
        assert!(!app.world.structure);
        assert!(h.scene.find("##status-row>###world-structure").is_err());
    });
}

#[test]
fn water_and_a_path_have_a_pane_and_no_window_over_the_picture() {
    world("world-water", |h, app| {
        press(h, app, "strip-world>##water");
        assert!(h.scene.find("win:pane-world-water").is_ok());
        assert!(h.scene.find("tools-world>###water-new-style").is_ok());
        assert!(h.scene.find("pane-world-water>###water-look").is_ok(), "the next sheet's look");
        app.desk_mut().water_add(None, [0.0, 0.0, 4.0, 2.0], 1.5, None, None).unwrap();
        frames(h, app, 2);
        press(h, app, "pane-world-water>###waters-water-1");
        assert_eq!(app.water.selected.as_deref(), Some("water-1"));
        for part in ["###water-height", "###water-go", "###water-remove"] {
            assert!(h.scene.find(&format!("pane-world-water>{part}")).is_ok(), "{part}");
        }
        press(h, app, "pane-world-water>###water-remove");
        assert!(app.water.doc().surfaces.is_empty());
        press(h, app, "strip-world>##path");
        assert!(h.scene.find("win:pane-world-path").is_ok());
        assert!(h.scene.find("win:pane-world-water").is_err(), "the pane goes with its tool");
    });
}

const PROPERTIES: &str = "pane-world-properties";

/// A map that New map made is open, with a tower in it.
fn with_a_tower(h: &mut Headless, app: &mut App) {
    let dir = app.structure_package_dir("yard").unwrap();
    let sources = dir.join("sources/yard");
    std::fs::create_dir_all(&sources).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"kind":"multiplayer"}"#).unwrap();
    let placed = "format = 1\n\n[[placed]]\nid = 1\nkey = \"tower\"\nat = [10.0, 2.0, 0.5]\nturn = 90.0\n\n\
        [[structure]]\nkey = \"tower\"\nname = \"Tower\"\nlevel = \"invented\"\nstyle = \"human\"\nkind = \"tower\"\n\
        ground = 0.0\ncut = [{ rooms = [3] }]\n";
    std::fs::write(sources.join("placed.toml"), placed).unwrap();
    app.open_package_for_test("yard");
    frames(h, app, 3);
}

#[test]
fn a_structure_is_picked_by_its_row_and_worked_on_in_the_same_pane() {
    world("world-structures", |h, app| {
        with_a_tower(h, app);
        press(h, app, "pane-world-level>###structure-1");
        assert_eq!(app.session.selected_stood().map(|s| s.id), Some(1));
        for part in ["###structure", "###structure-at", "###structure-turn", "###structure-go", "###structure-build"] {
            assert!(h.scene.find(&format!("{PROPERTIES}>{part}")).is_ok(), "{part}");
        }
        let stands = |app: &App| app.session.stood().iter().map(|s| (s.id, s.position)).collect::<Vec<_>>();
        type_in(h, app, "##structure-at-0", "12");
        assert_eq!(stands(app), [(1, [12.0, 2.0, 0.5])]);
        assert!(!app.structure_dragged(), "it is let go");
        app.dispatch(Action::Undo);
        assert_eq!(stands(app), [(1, [10.0, 2.0, 0.5])], "one step of Undo");
        press(h, app, &format!("{PROPERTIES}>###structure-delete"));
        assert!(stands(app).is_empty());
        assert!(h.scene.find("pane-world-level>###structure-1").is_err());
    });
}

#[test]
fn a_map_with_edits_is_asked_to_be_saved_over_the_picture() {
    world("world-structures-save", |h, app| {
        with_a_tower(h, app);
        let (kind, index) = (BlockKind::Weapons, 0);
        app.session.apply(scenario_edit::Command::set(kind, index, "position", scenario_edit::Value::Vec3([1.0, 2.0, 3.0]))).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find("screen-world>###world-structures-act").is_err(), "no structure waits");
        app.dispatch(Action::SelectStructure(Some(1)));
        app.dispatch(Action::Duplicate);
        frames(h, app, 3);
        assert!(h.scene.find("screen-world>###world-structures-act").is_ok());
        assert!(h.scene.find(&format!("{PROPERTIES}>###structure-save")).is_ok());
        press(h, app, "screen-world>##world-structures-close");
        assert!(h.scene.find("screen-world>###world-structures-act").is_err());
    });
}

/// Types `words` into the number `id` of Properties.
fn type_in(h: &mut Headless, app: &mut App, id: &str, words: &str) {
    h.step(app, &Step::Click(format!("{PROPERTIES}>{id}"), Button::Double)).unwrap();
    h.step(app, &Step::Type(words.into())).unwrap();
    h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
    frames(h, app, 3);
}

fn position(app: &App, kind: BlockKind, index: usize) -> [f32; 3] {
    app.session.scenario().unwrap().get(kind, index, "position").unwrap().as_vec3().unwrap()
}

#[test]
fn a_placement_shows_its_own_rows_and_its_mark_puts_a_value_back() {
    world("world-placed", |h, app| {
        app.dispatch(Action::Select(Some((BlockKind::NetgameFlags, 0))));
        frames(h, app, 3);
        for part in ["###placed", "###placed-type", "###placed-team", "###placed-position", "###placed-facing", "###placed-go", "##placed-next"] {
            assert!(h.scene.find(&format!("{PROPERTIES}>{part}")).is_ok(), "{part}");
        }
        assert!(h.scene.find("win:##world-properties").is_err(), "the old inspector is not for a placement");
        let was = position(app, BlockKind::NetgameFlags, 0);
        type_in(h, app, "##placed-position-2", "7.5");
        assert_eq!(position(app, BlockKind::NetgameFlags, 0), [was[0], was[1], 7.5]);
        press(h, app, &format!("{PROPERTIES}>##placed-position-mark"));
        assert_eq!(position(app, BlockKind::NetgameFlags, 0), was);
    });
}

#[test]
fn several_say_where_they_differ_and_a_typed_value_goes_to_them_all() {
    world("world-placed-many", |h, app| {
        let two = [(BlockKind::Weapons, 0), (BlockKind::Weapons, 1)];
        app.dispatch(Action::SelectMany(two.to_vec()));
        frames(h, app, 3);
        assert!(h.scene.find(&format!("{PROPERTIES}>##placed-next")).is_err(), "several have no next one");
        let before = two.map(|(k, i)| position(app, k, i));
        type_in(h, app, "##placed-position-2", "4");
        let after = two.map(|(k, i)| position(app, k, i));
        for (was, now) in before.iter().zip(&after) {
            assert_eq!(*now, [was[0], was[1], 4.0], "the one axis, of each");
        }
        app.dispatch(Action::Undo);
        assert_eq!(two.map(|(k, i)| position(app, k, i)), before, "one step of Undo");
    });
}

#[test]
fn a_volume_is_worked_on_in_the_same_pane() {
    world("world-volume", |h, app| {
        app.dispatch(Action::SelectVolume(Some(0)));
        frames(h, app, 3);
        assert_eq!(app.session.selected_volume(), Some(0));
        for part in ["###volume", "###volume-middle", "###volume-size", "###volume-go", "###volume-uses"] {
            assert!(h.scene.find(&format!("{PROPERTIES}>{part}")).is_ok(), "{part}");
        }
        let size = |app: &App| app.session.volumes().unwrap().triggers[0].frame.size;
        let was = size(app);
        type_in(h, app, "##volume-size-2", "3");
        let now = size(app);
        assert!((now[2] - 3.0).abs() < 1e-3 && (now[0] - was[0]).abs() < 1e-3, "{now:?}");
    });
}
