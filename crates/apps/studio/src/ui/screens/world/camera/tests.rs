//! The Camera tool's pane and bar in the World, over the invented level
//! with cutscenes.

use dear_imgui_rs::Key;

use super::*;
use crate::app::cinematics::tests::{cutscene_source, own_camera_source};
use crate::app::shell::Page;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button as Press, Step};
use crate::ui::screens::world::tests::window;

/// `test` with the tool in hand on the level `source` writes.
fn with(name: &str, source: impl FnOnce(&std::path::Path) -> std::path::PathBuf, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.dispatch(Action::OpenSource(source(&dir.0)));
    let mut h = window(&mut app, WorldTool::Camera);
    test(&mut h, &mut app);
}

fn click(h: &mut Headless, app: &mut App, target: &str, button: Press) {
    h.step(app, &Step::Click(target.into(), button)).unwrap_or_else(|e| panic!("{target}: {e}"));
    h.step(app, &Step::Wait(3)).unwrap();
}

#[test]
fn a_camera_picked_in_the_list_has_its_fields_and_a_cinematics_is_not_listed() {
    with("camera-hand-list", own_camera_source, |h, app| {
        assert!(h.scene.find("pane-world-cameras>###camera-0").is_ok());
        assert!(h.scene.find("pane-world-cameras>###camera-1").is_err(), "it is a cinematic's");
        assert!(h.scene.find("pane-world-cameras>###camera-look").is_err(), "none is picked");
        click(h, app, "pane-world-cameras>###camera-0", Press::Left);
        assert_eq!((app.cinematics.point, app.world.through), (Some(0), false));
        for part in ["camera-look", "camera-here"] {
            assert!(h.scene.find(&format!("pane-world-cameras>###{part}")).is_ok(), "{part}");
        }
        click(h, app, "pane-world-cameras>###cameras-cinematic", Press::Left);
        assert_eq!(app.front_page(), Page::Cinematics);
    });
}

#[test]
fn looking_through_a_camera_is_its_view_and_escape_gives_back_the_one_there_was() {
    with("camera-hand-through", own_camera_source, |h, app| {
        let was = *app.session.camera();
        let to = [4.0, 5.0, 6.0];
        app.dispatch(Action::Cinematic(CinematicAction::PointSet { index: 0, position: Some(to), orientation: None }));
        click(h, app, "pane-world-cameras>###camera-0", Press::Double);
        assert!(app.world.through, "a double click looks through it");
        assert_eq!(app.session.camera().eye(), to);
        assert_eq!(app.level_camera().unwrap().1.position, to, "looking moves nothing");
        // Over the World, Escape goes to the tool instead of leaving the pane.
        h.step(app, &Step::Move("win:screen-world".into())).unwrap();
        h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        h.step(app, &Step::Wait(3)).unwrap();
        assert!(!app.world.through);
        assert!(!went(&was, app.session.camera()), "{was:?} {:?}", app.session.camera());
        assert_eq!(app.cinematics.point, Some(0), "it stays picked");
    });
}

#[test]
fn a_camera_goes_to_where_the_level_is_seen_from() {
    with("camera-hand-here", own_camera_source, |h, app| {
        click(h, app, "pane-world-cameras>###camera-0", Press::Left);
        let view = *app.session.camera();
        click(h, app, "tools-world>##camera-to-view", Press::Left);
        let (_, point) = app.level_camera().unwrap();
        let from = camera_at(point.position, point.orientation).unwrap();
        assert!(!went(&view, &from), "{view:?} {from:?}");
        app.dispatch(Action::Undo);
        assert_eq!(app.level_camera().unwrap().1.position, [0.0; 3], "one step");
    });
}

#[test]
fn another_tool_lets_go_of_the_camera_and_of_its_view() {
    with("camera-hand-away", own_camera_source, |h, app| {
        let was = *app.session.camera();
        app.dispatch(Action::Cinematic(CinematicAction::PointSet { index: 0, position: Some([4.0, 5.0, 6.0]), orientation: None }));
        click(h, app, "pane-world-cameras>###camera-0", Press::Double);
        app.take_world_tool(WorldTool::Select).unwrap();
        h.step(app, &Step::Wait(3)).unwrap();
        assert_eq!((app.cinematics.point, app.world.through), (None, false));
        assert!(!went(&was, app.session.camera()));
        assert!(!h.studio.viewport.tools.camera.on);
    });
}

#[test]
fn a_level_whose_scripts_do_not_read_says_what_may_be_among_its_cameras() {
    with(
        "camera-hand-unread",
        |dir| cutscene_source(dir, false),
        |h, app| {
            for part in ["camera-0", "camera-1"] {
                assert!(h.scene.find(&format!("pane-world-cameras>###{part}")).is_ok(), "{part}");
            }
            assert!(app.follow_level_cameras().unsure.is_some());
        },
    );
}

#[test]
fn a_level_with_no_camera_says_so() {
    let example = |dir: &std::path::Path| {
        let map = dir.join("example.map");
        std::fs::write(&map, scenario_edit::fixture::fixture_at_end()).unwrap();
        map
    };
    with("camera-hand-none", example, |h, app| {
        assert!(h.scene.find("pane-world-cameras>###camera-0").is_err());
        assert_eq!(app.follow_level_cameras(), LevelCameras { unsure: app.follow_level_cameras().unsure, ..LevelCameras::default() });
    });
}
