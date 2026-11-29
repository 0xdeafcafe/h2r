//! Editing in the Game panel's picture (docs/editor/game-view.md,
//! "Editing in the panel"): a click there selects what the same click in
//! the viewport would, a gizmo drag is the viewport's document edit, and
//! each viewport tool acts on a picture ray as on the viewport's.

use std::collections::BTreeSet;

use scenario_edit::geometry::{self, Marker, Tri, Vec3};
use scenario_edit::BlockKind;

use super::*;
use crate::app::Action;
use crate::play::camera::Pose;
use crate::play::testing::Temp;
use crate::viewport::{GizmoOp, GizmoSurface, Pointer, Press, ViewportView, gizmo_action, gizmo_operation};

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
    press_picture(app, &mut ViewportView::new(), &camera, uv, ASPECT, Press::click(false));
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
    press_picture(&mut app, &mut ViewportView::new(), &camera, uv, ASPECT, Press::click(true));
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

/// A flat floor at height `z` under the whole map: the invented map has
/// no BSP for the place and draw tools to meet.
fn floor(app: &mut App, z: f32) {
    let c = |x: f32, y: f32| [x, y, z];
    let n = [0.0, 0.0, 1.0];
    app.session.set_world_for_tests(vec![
        Tri { p: [c(-1e3, -1e3), c(1e3, -1e3), c(1e3, 1e3)], n },
        Tri { p: [c(-1e3, -1e3), c(1e3, 1e3), c(-1e3, 1e3)], n },
    ]);
}

/// The actions `presses` (each at its uv) make with the tool `arm` arms,
/// once through the viewport (its pointer from the session's camera, as
/// `ViewportView::draw` builds it) and once through the picture drawn by
/// the same camera. Nothing is dispatched.
fn both_surfaces(
    app: &mut App,
    camera: &geometry::Camera,
    arm: impl Fn(&mut ViewportView),
    presses: &[([f32; 2], Press)],
) -> (Vec<Action>, Vec<Action>) {
    *app.session.camera_mut() = *camera;
    let mut run = |surface: GizmoSurface| {
        let mut viewport = ViewportView::new();
        arm(&mut viewport);
        let mut actions = Vec::new();
        for (uv, press) in presses {
            let pointer = match surface {
                GizmoSurface::Viewport => Pointer::at(*app.session.camera(), *uv, ASPECT),
                GizmoSurface::Picture => Pointer::at(*camera, *uv, ASPECT),
            };
            viewport.tool_input(app, surface, &pointer, *press, &BTreeSet::new(), &mut actions);
        }
        actions
    };
    let viewport = run(GizmoSurface::Viewport);
    let picture = run(GizmoSurface::Picture);
    (viewport, picture)
}

fn pressed() -> Press {
    Press { pressed: true, ..Press::default() }
}

fn released() -> Press {
    Press { released: true, ..Press::default() }
}

#[test]
fn placing_from_the_picture_places_what_the_viewport_places() {
    let (_t, mut app) = open("game-view-place");
    let target = a_placement(&app).position;
    floor(&mut app, target[2] - 0.1);
    let camera = looking_at(target).camera(ASPECT);
    let arm = |v: &mut ViewportView| v.arm_place(BlockKind::Weapons, None);
    let (viewport, picture) =
        both_surfaces(&mut app, &camera, arm, &[([0.4, 0.6], Press::click(false))]);
    assert_eq!(viewport, picture);
    assert!(
        matches!(picture.as_slice(), [Action::PlaceAt(BlockKind::Weapons, None, at)]
            if (at[2] - (target[2] - 0.1)).abs() < 1e-3),
        "{picture:?}"
    );
}

#[test]
fn a_spawn_point_placed_from_the_picture_is_the_viewports() {
    let (_t, mut app) = open("game-view-spawn");
    let target = a_placement(&app).position;
    floor(&mut app, target[2] - 0.1);
    let camera = looking_at(target).camera(ASPECT);
    let arm = |v: &mut ViewportView| {
        v.arm_place(BlockKind::StartingLocations, None);
        v.snap.grid = true;
    };
    let (viewport, picture) =
        both_surfaces(&mut app, &camera, arm, &[([0.55, 0.5], Press::click(false))]);
    assert_eq!(viewport, picture);
    let [Action::PlaceAt(BlockKind::StartingLocations, None, at)] = picture.as_slice() else {
        panic!("{picture:?}");
    };
    // On the grid, as the viewport's snapping puts it.
    let step = ViewportView::new().snap.grid_step;
    assert!((at[0] / step - (at[0] / step).round()).abs() < 1e-3, "{at:?}");
}

#[test]
fn a_trigger_volume_drawn_on_the_picture_is_the_viewports() {
    let (_t, mut app) = open("game-view-volume");
    let target = a_placement(&app).position;
    floor(&mut app, target[2] - 0.1);
    let camera = looking_at(target).camera(ASPECT);
    let drag = [([0.35, 0.55], pressed()), ([0.65, 0.7], released())];
    let (viewport, picture) = both_surfaces(&mut app, &camera, ViewportView::arm_volume, &drag);
    assert_eq!(viewport, picture);
    let [Action::AddVolume { frame: Some(frame), kill: false }] = picture.as_slice() else {
        panic!("{picture:?}");
    };
    assert!(frame.size[0] > 0.25 && frame.size[1] > 0.25, "{frame:?}");
    assert!((frame.origin[2] - (target[2] - 0.1)).abs() < 1e-3, "{frame:?}");

    // Added to the document and selected, so the gizmo's Scale resizes it.
    let triggers = |app: &App| app.session.volumes().map_or(0, |v| v.triggers.len());
    let before = triggers(&app);
    app.dispatch(Action::SetAllowGrowth(true));
    super::super::dispatch_actions(&mut app, picture);
    assert_eq!(triggers(&app), before + 1);
    assert_eq!(app.session.selected_volume(), Some(before));
}

#[test]
fn a_release_on_the_other_surface_draws_no_volume() {
    let (_t, mut app) = open("game-view-volume-other");
    let target = a_placement(&app).position;
    floor(&mut app, target[2] - 0.1);
    let camera = looking_at(target).camera(ASPECT);
    *app.session.camera_mut() = camera;
    let mut viewport = ViewportView::new();
    viewport.arm_volume();
    let mut actions = Vec::new();
    let at = Pointer::at(camera, [0.4, 0.6], ASPECT);
    viewport.tool_input(&mut app, GizmoSurface::Picture, &at, pressed(), &BTreeSet::new(), &mut actions);
    viewport.tool_input(&mut app, GizmoSurface::Viewport, &at, released(), &BTreeSet::new(), &mut actions);
    assert!(actions.is_empty(), "{actions:?}");
    assert!(viewport.tool_armed());
}

#[test]
fn deleting_what_the_picture_selected_deletes_the_viewports_pick() {
    let (_t, mut app) = open("game-view-delete");
    let marker = *app
        .session
        .markers()
        .iter()
        .find(|m| m.block == BlockKind::Weapons)
        .expect("the example map has weapons");
    let camera = looking_at(marker.position).camera(ASPECT);
    let uv = camera.project(marker.position, ASPECT).unwrap();
    let (viewport, picture) =
        both_surfaces(&mut app, &camera, |_| {}, &[(uv, Press::click(false))]);
    assert_eq!(viewport, picture);
    let count = |app: &App| app.session.scenario().unwrap().block(marker.block).len();
    let n = count(&app);
    super::super::dispatch_actions(&mut app, picture);
    assert_eq!(app.session.selected(), Some((marker.block, marker.index)));
    // The toolbar's Delete over the picture is the viewport's.
    app.dispatch(Action::Delete);
    assert_eq!(count(&app), n - 1);
}

#[test]
fn the_pictures_tools_act_only_while_the_game_does_not_hold_the_input() {
    assert!(editable(false, true));
    assert!(!editable(true, true), "captured play keeps the mouse");
    assert!(!editable(false, false), "Player has no pose to aim with");
}
