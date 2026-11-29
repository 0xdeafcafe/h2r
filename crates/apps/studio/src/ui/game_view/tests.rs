//! Editing in the Game panel's picture (docs/editor/game-view.md,
//! "Editing in the panel"): a click there selects what the same click in
//! the viewport would, and a gizmo drag is the viewport's document edit.

use scenario_edit::geometry::{self, Marker, Vec3};
use scenario_edit::BlockKind;

use super::*;
use crate::app::Action;
use crate::play::camera::Pose;
use crate::play::testing::Temp;
use crate::viewport::{GizmoOp, gizmo_action, gizmo_operation};

const ASPECT: f32 = 16.0 / 9.0;

fn open(name: &str) -> (Temp, App) {
    let temp = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(temp.0.join("data"));
    app.dispatch(Action::OpenSource(temp.map("example")));
    (temp, app)
}

/// The example map's first placement Studio shows.
fn a_placement(app: &App) -> Marker {
    *app.session
        .markers()
        .iter()
        .find(|m| app.layers.placement(m.block))
        .expect("the example map has placements")
}

/// A pose a few units back from `target` and above it, looking at it.
fn looking_at(target: Vec3) -> Pose {
    let eye = geometry::add(target, [-3.0, -1.0, 2.5]);
    let d = geometry::normalize(geometry::sub(target, eye));
    Pose {
        eye,
        yaw: d[1].atan2(d[0]),
        pitch: d[2].asin(),
        fov: 78.0,
    }
}

fn select_by_click(app: &mut App) -> (BlockKind, usize) {
    let marker = a_placement(app);
    let camera = looking_at(marker.position).camera(ASPECT);
    let uv = camera
        .project(marker.position, ASPECT)
        .expect("the placement is in front of the panel's camera");
    assert!((0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1]), "{uv:?}");
    click_picture(app, &camera, uv, ASPECT, false);
    (marker.block, marker.index)
}

#[test]
fn a_click_on_a_placements_pixel_in_the_picture_selects_it() {
    let (_t, mut app) = open("game-view-click");
    let placement = select_by_click(&mut app);
    assert_eq!(app.session.selected(), Some(placement));

    // Ctrl/Cmd on the same pixel takes it out again, as in the viewport.
    let marker = a_placement(&app);
    let camera = looking_at(marker.position).camera(ASPECT);
    let uv = camera.project(marker.position, ASPECT).unwrap();
    click_picture(&mut app, &camera, uv, ASPECT, true);
    assert!(!app.session.selection().contains(&placement));
}

#[test]
fn a_gizmo_drag_in_the_picture_moves_the_placement_in_the_document() {
    let (_t, mut app) = open("game-view-drag");
    let placement = select_by_click(&mut app);
    assert_eq!(app.session.selected(), Some(placement));
    let before = app.session.selected_transform().expect("a placement has a transform");
    assert!(!app.session.is_dirty());

    // The matrix ImGuizmo hands back after a two-unit drag along x and
    // one down y, over two frames: one gesture, one undo step.
    let op = gizmo_operation(GizmoOp::Translate, &before, app.session.selected_scale().is_some());
    for step in [1.0, 2.0] {
        let mut model = before.matrix();
        model[12] += step;
        model[13] -= step * 0.5;
        app.dispatch(gizmo_action(GizmoOp::Translate, &before, op, &model));
    }
    app.dispatch(Action::EndGesture);

    let after = app.session.selected_transform().unwrap();
    assert!((after.position[0] - before.position[0] - 2.0).abs() < 1e-4, "{after:?}");
    assert!((after.position[1] - before.position[1] + 1.0).abs() < 1e-4, "{after:?}");
    assert!((after.position[2] - before.position[2]).abs() < 1e-4);
    // A move never turns it.
    assert_eq!(after.ypr(), before.ypr());
    // The document holds the edit, so the sync's diff carries it to the
    // game; one undo takes the whole drag back.
    assert!(app.session.is_dirty());
    app.dispatch(Action::Undo);
    let undone = app.session.selected_transform().unwrap();
    assert!((undone.position[0] - before.position[0]).abs() < 1e-4, "{undone:?}");
}
