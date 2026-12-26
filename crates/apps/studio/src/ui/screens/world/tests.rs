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
