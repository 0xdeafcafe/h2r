//! The BSP tab's commands as the window dispatches them, on the invented
//! textured map with a level (`fixture::fixture_with_textured_level`).
//! The `bsp.mesh.*` tests (`api/tests/bsp_mesh_tests.rs`) cover the ops,
//! collision and the save through the API.

use scenario_edit::fixture;

use super::*;
use crate::app::Action;

/// The app with the level map open from a file in a fresh directory.
fn opened(tag: &str) -> (App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("h2s-bsp-edit-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let map = dir.join("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_level()).unwrap();
    let mut app = App::new();
    app.set_data_root(dir.join("data"));
    app.dispatch(Action::OpenSource(map));
    assert!(app.session.is_open());
    (app, dir)
}

fn pick(x: f32, y: f32, extend: bool) -> Action {
    Action::Bsp(BspAction::Pick { origin: [x, y, 5.0], dir: [0.0, 0.0, -1.0], extend, mode: None })
}

#[test]
fn mode_names_are_the_apis() {
    assert_eq!(mode_name(SelectMode::Vert), "vert");
    assert_eq!(mode_name(SelectMode::Edge), "edge");
    assert_eq!(mode_name(SelectMode::Face), "face");
}

#[test]
fn a_refusal_is_said_without_the_areas_number() {
    assert_eq!(in_words("cluster:e38c0218:0: The two cut ends do not face each other"), "The two cut ends do not face each other");
    assert_eq!(in_words("open an area first: click one"), "Open an area first: click one");
}

#[test]
fn a_click_opens_the_floor_in_face_mode_and_coplanar_takes_the_rest() {
    let (mut app, dir) = opened("click");
    assert!(app.bsp_status().is_none(), "nothing open");
    app.dispatch(pick(1.0, 1.0, false));
    let s = app.bsp_status().expect("the click opened the floor");
    assert_eq!(s.target, Target::new(TargetKind::Cluster, fixture::id(4), 0));
    assert_eq!((s.mode, s.selected), (SelectMode::Face, 1));
    assert!(s.keep_collision);
    assert_eq!(s.save_refusal.as_deref(), Some(NOTHING_TO_SAVE));
    assert_eq!(app.areas.selected, Some(s.target));

    app.dispatch(Action::Bsp(BspAction::SelectCoplanar));
    assert_eq!(app.bsp_status().unwrap().selected, 2);

    // Letting go of the collision holds for the open structure.
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    assert!(!app.modeling.session.keeps_collision(fixture::id(4)));
    assert!(!app.bsp_status().unwrap().keep_collision);
    let _ = std::fs::remove_dir_all(dir);
}

/// Shapes edited in a level that was closed without saving are no part of the
/// next one's save: it does not say they are missing.
#[test]
fn a_closed_levels_shapes_are_no_part_of_the_next_save() {
    let (mut app, dir) = opened("closed");
    app.dispatch(pick(1.0, 1.0, false));
    let open = app.bsp_status().expect("the click opened the floor").target;
    let lifted = MeshOp::Transform { matrix: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0]], pivot: None };
    app.modeling.session.apply(open, &[lifted], None).unwrap();
    assert!(app.modeling.session.has_changes());

    let map = dir.join("next.map");
    std::fs::write(&map, fixture::fixture_with_textured_level()).unwrap();
    app.run(Action::OpenSource(map));
    let before = app.log().len();
    app.save_to_edit_target("mine");
    assert!(app.log().iter().skip(before).all(|l| !l.status.text().contains("level geometry")));
    assert!(!app.modeling.session.has_changes());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_geometry_map_with_no_changes_reads_and_a_moved_tag_is_refused() {
    let (app, dir) = opened("map");
    let source = app.session.source().unwrap();
    let out = geometry_map(source, &GeometryChanges::default()).unwrap();
    assert!(map::Map::from_reader(Cursor::new(out)).is_ok());
    let moved = GeometryChanges {
        moved: vec![scenario_edit::TagMove { tag: fixture::id(4), bytes: Vec::new(), rebase: Vec::new(), raw: Vec::new() }],
        ..Default::default()
    };
    assert!(geometry_map(source, &moved).is_err());
    let _ = std::fs::remove_dir_all(dir);
}
