//! BSP surgery as the window dispatches it, on the invented textured map
//! with a level (`fixture::fixture_with_textured_level`). The
//! `bsp.mesh.*` tests (`api/tests/bsp_mesh_tests.rs`) cover the snips,
//! the refusals and the seal through the API.

use geometry_edit::mesh_edit::seal::Seal;
use scenario_edit::fixture;

use super::*;
use crate::app::Action;
use crate::app::bsp_edit::BspAction;

fn opened(tag: &str) -> (App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("h2s-bsp-surgery-{tag}-{}", std::process::id()));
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

fn act(a: SurgeryAction) -> Action {
    Action::Bsp(BspAction::Surgery(a))
}

#[test]
fn the_sealed_line_says_sealed_or_counts_the_edges() {
    let sealed = SealStatus::default();
    assert_eq!(sealed.line(), "Sealed");
    let open = SealStatus { seal: Seal { open: vec![[[0.0; 3], [1.0, 0.0, 0.0]]; 4], non_manifold: Vec::new() }, refused: None };
    assert_eq!(open.line(), "Sealed: 4 open, 0 non-manifold edges (as the file has them)");
}

#[test]
fn turning_about_the_middle_keeps_the_middle_at_the_requested_offset() {
    let foot = [1., 2., 3.];
    let middle = [2., 4., 4.];
    let by = [2.5, 0.5, 0.];
    let matrix = geometry_edit::move_matrix(by, 90.);
    let rows = turn_about(matrix, foot, middle);
    let around = Affine { rows }.about(foot);
    assert!(math::length(math::sub(around.apply(middle), math::add(middle, by))) < 0.0001);
    assert_eq!(turn_about(matrix, foot, foot), matrix);
}

#[test]
fn surgery_needs_an_open_area_and_the_floor_grows_to_its_piece() {
    let (mut app, dir) = opened("area");
    assert!(app.modeling.seal_status().is_none());
    let before = app.log().len();
    app.dispatch(act(SurgeryAction::SelectConnected));
    assert!(app.log()[before..].iter().any(|l| l.status.is_error() && l.status.text().contains(OPEN_FIRST)));

    app.dispatch(Action::Bsp(BspAction::Pick { origin: [1.0, 1.0, 5.0], dir: [0.0, 0.0, -1.0], extend: false, mode: None }));
    let seal = app.modeling.seal_status().expect("the floor is open");
    assert_eq!((seal.seal.open.len(), seal.seal.non_manifold.len()), (4, 0));
    // One triangle of the floor grows to both: one plane, one material.
    app.dispatch(act(SurgeryAction::SelectConnected));
    assert_eq!(app.bsp_status().unwrap().selected, 2);

    app.dispatch(act(SurgeryAction::PickInstance(Some((0, 0)))));
    assert_eq!(app.surgery.instance, Some((0, 0)));
    let _ = std::fs::remove_dir_all(dir);
}
