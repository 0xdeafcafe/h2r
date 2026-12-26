//! Editing in the Game panel's picture (docs/apps/studio/game-view.md,
//! "Editing in the panel"): a click there selects what the same click in
//! the viewport would, a gizmo drag is the viewport's document edit, and
//! each viewport tool acts on a picture ray as on the viewport's.

use std::collections::BTreeSet;

use scenario_edit::geometry::{self, Marker, Tri, Vec3};
use scenario_edit::BlockKind;
use scenario_edit::layers::LayerId;

use super::*;
use crate::app::Action;
use crate::play::camera::Pose;
use crate::play::testing::Temp;
use crate::viewport::{GizmoOp, GizmoSurface, Pointer, Press, StageAction, ViewportView, gizmo_action, gizmo_operation};

const ASPECT: f32 = 16.0 / 9.0;

#[test]
fn frame_wait_excludes_the_hold_but_warns_if_play_never_draws() {
    let mut wait = FrameWait::default();
    let t = Instant::now();
    let second = Duration::from_secs(1);
    assert_eq!(wait.observe(1, true, None, t), Some(String::new()));
    assert_eq!(wait.observe(1, false, None, t + second), None);
    assert_eq!(wait.age(60 * second, t + second), second);
    assert_eq!(wait.age(62 * second, t + 3 * second), 3 * second);
    assert_eq!(wait.age(second, t + 3 * second), second);
    wait.observe(2, false, None, t + 3 * second);
    assert_eq!(wait.age(60 * second, t + 3 * second), 60 * second);
}

#[test]
fn frame_wait_requires_fresh_load_updates_even_when_held() {
    let mut wait = FrameWait::default();
    let t = Instant::now();
    let step = Duration::from_secs(3);
    let mut load = agent_proto::LoadState { stage: "sets".into(), fraction: 0.8, elapsed_ms: 1000 };
    let line = Some("Preparing graphics · 80%".to_owned());
    assert_eq!(wait.observe(1, true, Some(&load), t), line);
    load.elapsed_ms += 3000;
    assert_eq!(wait.observe(1, true, Some(&load), t + step), line);
    assert_eq!(wait.observe(1, true, Some(&load), t + 2 * step), None);
    assert_eq!(wait.age(5 * step, t + 2 * step), step);
}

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
        app.stage_dispatch(gizmo_action(GizmoOp::Translate, &before, op, &model));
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
) -> (Vec<StageAction>, Vec<StageAction>) {
    *app.session.camera_mut() = *camera;
    let mut run = |surface: GizmoSurface| {
        let mut viewport = ViewportView::new();
        if surface == GizmoSurface::Viewport {
            viewport.project_marks_for_tests(app, app.session.camera(), [1600, 900]);
        }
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
        matches!(picture.as_slice(), [StageAction::PlaceAt(BlockKind::Weapons, None, at)]
            if (at[2] - (target[2] - 0.1)).abs() < 1e-3),
        "{picture:?}"
    );
}

#[test]
fn placing_applies_the_tool_options_the_same_on_both_surfaces() {
    let (_t, mut app) = open("game-view-place-options");
    let target = a_placement(&app).position;
    let z = target[2] - 0.1;
    floor(&mut app, z);
    let camera = looking_at(target).camera(ASPECT);
    *app.session.camera_mut() = camera;
    app.tool_options.gravity = true;
    app.tool_options.random = [true, false, false];
    // The same seed for each surface, so both draw the same yaw.
    let mut place = |surface: GizmoSurface| {
        app.tool_options.set_seed(7);
        let mut viewport = ViewportView::new();
        viewport.arm_place(BlockKind::Weapons, None);
        let pointer = Pointer::at(camera, [0.4, 0.6], ASPECT);
        let mut actions = Vec::new();
        viewport.tool_input(&mut app, surface, &pointer, Press::click(false), &BTreeSet::new(), &mut actions);
        actions
    };
    let viewport = place(GizmoSurface::Viewport);
    let picture = place(GizmoSurface::Picture);
    assert_eq!(viewport, picture);
    let [StageAction::PlaceAt(BlockKind::Weapons, None, at), StageAction::GestureSet { position, ypr }, StageAction::EndGesture] =
        picture.as_slice()
    else {
        panic!("{picture:?}");
    };
    // On the floor (gravity), turned in yaw only.
    assert!((at[2] - z).abs() < 1e-3 && position == at, "{picture:?}");
    assert!(ypr[0].abs() > 1e-6 && ypr[1].abs() < 1e-6 && ypr[2].abs() < 1e-6, "{ypr:?}");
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
    let [StageAction::PlaceAt(BlockKind::StartingLocations, None, at)] = picture.as_slice() else {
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
    // Corners whose world x and y both differ by well over the minimum
    // side: the box is world-aligned, so a drag across the view can cancel
    // in x (the old [0.35, 0.55] to [0.65, 0.7] spanned 0.1 in x).
    let drag = [([0.4, 0.5], pressed()), ([0.6, 0.9], released())];
    let (viewport, picture) = both_surfaces(&mut app, &camera, ViewportView::arm_volume, &drag);
    assert_eq!(viewport, picture);
    let [StageAction::AddVolume { frame: Some(frame), kill: false }] = picture.as_slice() else {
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
    assert!(!app.layers.marked(LayerId::Placement(BlockKind::Weapons)), "a quiet marker is picked");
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

#[test]
fn an_armed_palette_item_placed_from_the_picture_is_the_viewports() {
    use crate::app::forge_variants::{Open, Origin, tests::doc};
    let (_t, mut app) = open("game-view-palette");
    let target = a_placement(&app).position;
    floor(&mut app, target[2] - 0.1);
    let camera = looking_at(target).camera(ASPECT);
    let mut variant = doc("Castle");
    variant.base.map = app.loaded_map().expect("the example map is loaded").into();
    let row = serde_json::json!({
        "name": "rifle", "source": "tag", "group": "weap", "path": "objects\\invented\\rifle",
    });
    // Arm the same row on a fresh copy of the variant before each
    // surface's click, so both start from the same document.
    let arm = |app: &mut App| {
        let open = Open::new("castle", Origin::Store, variant.clone());
        app.forge_variants.armed = Some((open.asset(), row.clone()));
        app.forge_variants.open = Some(open);
        assert!(crate::ui::forge_palette::armed(app));
    };
    let placed = |app: &mut App, surface: GizmoSurface| {
        arm(app);
        let pointer = Pointer::at(camera, [0.4, 0.6], ASPECT);
        let mut actions = Vec::new();
        ViewportView::new().tool_input(app, surface, &pointer, Press::click(false), &BTreeSet::new(), &mut actions);
        assert!(actions.is_empty(), "the palette places straight into the variant: {actions:?}");
        assert!(app.forge_variants.armed.is_none(), "placing disarms the palette");
        let ops = &app.forge_variants.open.as_ref().unwrap().doc.ops;
        assert_eq!(ops.len(), variant.ops.len() + 1, "one placement");
        ops.last().unwrap().clone()
    };
    *app.session.camera_mut() = camera;
    let from_viewport = placed(&mut app, GizmoSurface::Viewport);
    let from_picture = placed(&mut app, GizmoSurface::Picture);
    assert_eq!(from_viewport, from_picture);

    arm(&mut app);
    let mut viewport = ViewportView::new();
    let pointer = Pointer::at(camera, [0.4, 0.6], ASPECT);
    for surface in [GizmoSurface::Viewport, GizmoSurface::Picture] {
        viewport.tool_input(&mut app, surface, &pointer, Press::click(true), &BTreeSet::new(), &mut Vec::new());
        assert!(crate::ui::forge_palette::armed(&app));
    }
    let cancel = Press { cancel: true, ..Default::default() };
    viewport.tool_input(&mut app, GizmoSurface::Picture, &pointer, cancel, &BTreeSet::new(), &mut Vec::new());
    assert!(!crate::ui::forge_palette::armed(&app));
    let ops = &app.forge_variants.open.as_ref().unwrap().doc.ops;
    assert_eq!(ops.len(), variant.ops.len() + 2, "two clicks and no edit on cancel");
}

#[test]
fn overlay_and_pick_use_the_displayed_frame_even_when_input_is_ahead() {
    let requested = looking_at([20.0, 0.0, 0.0]);
    let drawn = agent_proto::picture::PictureCamera {
        position: [1.0, 2.0, 3.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0],
        fov: std::f32::consts::FRAC_PI_2, near: 0.1, far: 500.0,
    };
    let crop = crate::play::pane_size::cover([800., 400.], [800, 800]);
    let camera = picture_camera(requested, Some(drawn), [800, 800], crop);
    assert_eq!(camera.eye(), drawn.position);
    assert_eq!(camera.forward(), drawn.forward);
    assert!((camera.fov_y - 2.0 * 0.5f32.atan()).abs() < 1e-5);
    let full = [0., 0., 1., 1.];
    let old = picture_camera(requested, None, [800, 400], full);
    assert_eq!(old, requested.camera(2.0));
    let invalid = agent_proto::picture::PictureCamera { fov: f32::NAN, ..drawn };
    assert_eq!(picture_camera(requested, Some(invalid), [800, 400], full), old);
}

#[test]
fn world_camera_overscan_keeps_the_editor_lens_and_pick_rays() {
    use crate::play::pane_size::{crop, drawn_scale, in_frame};
    for frame in [[1248, 702], [702, 1248], [1300, 1300]] {
        let aspect = frame[0] as f32 / frame[1] as f32;
        let mut editor = looking_at([3., 2., 1.]).camera(aspect);
        editor.fov_y = crate::camera::vertical_of(70.);
        let wide = Pose::of(&editor, aspect).unwrap().padded(1.3);
        let full = wide.camera(aspect);
        // Even when the next request is already in flight, sample
        // with the lens carried by the frame that's on screen.
        let scale = drawn_scale(full.fov_y, (editor.fov_y * 0.5).tan());
        assert!((scale - 1.3).abs() < 1e-5);
        let rect = crop(frame.map(|s| s as f32), frame, scale);
        let shown = picture_camera(wide, None, frame, rect);
        assert!((shown.fov_y - editor.fov_y).abs() < 1e-5);
        for uv in [[0., 0.], [0.2, 0.9], [0.5, 0.5], [1., 1.]] {
            let [x, y] = in_frame(rect, uv);
            let game = full.ray(x, y, aspect);
            let pick = shown.ray(uv[0], uv[1], aspect);
            for (a, b) in game.dir.into_iter().zip(pick.dir) {
                assert!((a - b).abs() < 1e-5);
            }
        }
    }
}

#[test]
fn world_camera_overscan_supplies_real_pixels_during_turns_and_flight() {
    use crate::play::{pane_size, predict::{View, warp}};
    let frame = [1248, 780];
    let aspect = 1.6;
    let rect = pane_size::crop([960., 600.], frame, 1.30);
    assert_eq!(pane_size::Drawn::cropped([960, 600], frame, rect).shown, [960, 600]);
    let at = |eye, yaw: f32| {
        let half = (crate::camera::vertical_of(70.) * 0.5).tan() * 1.30;
        View::new(eye, [yaw.cos(), yaw.sin(), 0.], [0., 0., 1.], 2. * half.atan()).unwrap()
    };
    let drawn = at([0.; 3], 0.);
    // 100 ms at 200 points/s or at the default 12 wu/s flight speed.
    let turn = 0.10 * 1.2;
    for now in [at([0.; 3], turn), at([0.; 3], -turn), at([0., 1.2, 0.], 0.)] {
        let grid = warp(&drawn, &now, aspect, rect).unwrap();
        assert!(grid.iter().all(|uv| uv.is_some_and(|p| p.into_iter().all(|x| (0.0..=1.0).contains(&x)))));
    }
    // At 170 ms the outer edge is beyond even the widest crop.
    let grid = warp(&drawn, &at([0.; 3], 0.17 * 1.2), aspect, rect).unwrap();
    assert!(grid.iter().flatten().any(|uv| !(0.0..=1.0).contains(&uv[0])));
}
