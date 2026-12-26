//! Edit mode's tools on the invented textured map's floor cluster (four
//! verts, two triangles, from the origin to `(4, 4, 0)`): a key is one
//! undo step of the session the agent API reads, the redo panel applies
//! the last op again, and the pointer selects the open mesh on the
//! viewport and on the Game panel's picture alike.

use geometry_edit::mesh_edit::{MeshOp, SelectMode};
use scenario_edit::geometry::Ray;

use super::*;
use crate::app::mesh_tool::ToolKey;
use crate::app::modeling::ModelAction;
use crate::viewport::{GizmoOp, GizmoSurface, Pointer, Press, ViewportView};

/// One command of edit mode, as its key runs it.
fn key(app: &mut App, view: &mut ViewportView, command: ToolKey) {
    let target = app.modeling.session.active.expect("a target in edit mode");
    let mut actions = Vec::new();
    view.mesh_command(&app.desk(), target, command, &mut actions);
    for action in actions {
        app.stage_dispatch(action);
    }
}

/// The open mesh's counts and how far its verts reach from z = 0.
fn shape(app: &App) -> (usize, usize, f32) {
    let target = app.modeling.session.active.expect("a target in edit mode");
    let mesh = app.modeling.session.mesh(target).expect("its mesh");
    let reach = mesh.vert_ids().map(|v| mesh.position(v)[2].abs()).fold(0.0, f32::max);
    (mesh.vert_count(), mesh.face_count(), reach)
}

#[test]
fn a_key_is_one_undo_step_and_the_redo_panel_applies_it_again() {
    let t = Temp::new("mesh-tool-keys");
    let (_api, mut app, _) = textured(&t);
    let mut view = ViewportView::new();
    assert_eq!(shape(&app), (4, 2, 0.0));

    key(&mut app, &mut view, ToolKey::Face);
    key(&mut app, &mut view, ToolKey::All);
    app.modeling.tool.params.extrude = 1.5;
    view.op = GizmoOp::Scale;
    key(&mut app, &mut view, ToolKey::Extrude);
    let (verts, faces, reach) = shape(&app);
    assert!(verts > 4 && faces > 2, "{verts} verts, {faces} faces");
    assert!((reach - 1.5).abs() < 1e-5, "extruded by the panel's distance: {reach}");
    assert_eq!(view.op, GizmoOp::Translate, "the gizmo moves what the extrude made");
    let last = app.modeling.tool.last.clone().expect("the redo panel has the extrude");
    let MeshOp::ExtrudeFaces { offset } = last.ops[0] else {
        panic!("{:?}", last.ops);
    };

    // The panel changes the distance: the same step, applied again.
    let nearer = offset.map(|c| c / 6.0);
    app.dispatch(Action::Model(ModelAction::RedoLast {
        ops: vec![MeshOp::ExtrudeFaces { offset: nearer }],
    }));
    let (verts_again, faces_again, reach) = shape(&app);
    assert_eq!((verts_again, faces_again), (verts, faces));
    assert!((reach - 0.25).abs() < 1e-5, "{reach}");

    // One undo takes the extrude back, and the panel has nothing to redo.
    app.dispatch(Action::Model(ModelAction::Undo));
    assert_eq!(shape(&app), (4, 2, 0.0));
    app.dispatch(Action::Model(ModelAction::RedoLast {
        ops: vec![MeshOp::ExtrudeFaces { offset }],
    }));
    assert_eq!(shape(&app), (4, 2, 0.0), "the mesh has changed since: refused");

    // G, R and S choose the gizmo's operation.
    key(&mut app, &mut view, ToolKey::Rotate);
    assert_eq!(view.op, GizmoOp::Rotate);
    key(&mut app, &mut view, ToolKey::Move);
    assert_eq!(view.op, GizmoOp::Translate);
}

/// The Geometry tool's Lasso: a drag round the floor takes its faces, one
/// that crosses a corner takes none, and Escape drops the stroke.
#[test]
fn a_lasso_drawn_on_the_picture_selects_what_it_holds() {
    use crate::app::bsp_edit::BspAction;
    use crate::app::bsp_surgery::SurgeryAction;
    use crate::app::bsp_whole::SelectTool;
    let t = Temp::new("mesh-tool-lasso");
    let (_api, mut app, _) = textured(&t);
    let target = app.modeling.session.active.unwrap();
    // Straight down on the floor's middle.
    let camera = scenario_edit::geometry::Camera {
        target: [2.0, 2.0, 0.0],
        yaw: 0.0,
        pitch: -1.5,
        distance: 20.0,
        fov_y: 0.5,
        exact: None,
        ortho: None,
    };
    let mut view = ViewportView::new();
    key(&mut app, &mut view, ToolKey::Face);
    app.dispatch(Action::Bsp(BspAction::Surgery(SurgeryAction::Drag(SelectTool::Lasso))));
    let stroke = |app: &mut App, view: &mut ViewportView, points: &[[f32; 2]], end: Press| {
        let mut actions = Vec::new();
        for (i, uv) in points.iter().enumerate() {
            let press = match i {
                0 => Press { pressed: true, ..Press::default() },
                i if i + 1 == points.len() => end,
                _ => Press::default(),
            };
            let pointer = Pointer::at(camera, *uv, 1.0);
            view.tool_input(app, GizmoSurface::Picture, &pointer, press, &Default::default(), &mut actions);
        }
        let sent = !actions.is_empty();
        actions.into_iter().for_each(|a| app.stage_dispatch(a));
        (sent, app.modeling.session.mesh(target).unwrap().selection().faces().count())
    };
    let released = Press { released: true, ..Press::default() };
    // Round everything, back to where it began.
    let round = [[0.02, 0.02], [0.98, 0.02], [0.98, 0.98], [0.02, 0.98], [0.02, 0.021]];
    assert_eq!(stroke(&mut app, &mut view, &round, released), (true, 2));
    // A sliver over the middle holds no whole face.
    let sliver = [[0.4, 0.4], [0.6, 0.4], [0.6, 0.6], [0.4, 0.6]];
    assert_eq!(stroke(&mut app, &mut view, &sliver, released), (true, 0));
    let escape = Press { cancel: true, ..Press::default() };
    assert_eq!(stroke(&mut app, &mut view, &round, escape), (false, 0));
}

#[test]
fn the_pointer_selects_the_open_mesh_on_the_viewport_and_the_picture() {
    for surface in [GizmoSurface::Viewport, GizmoSurface::Picture] {
        let t = Temp::new("mesh-tool-pointer");
        let (_api, mut app, _) = textured(&t);
        let target = app.modeling.session.active.unwrap();
        let camera = *app.session.camera();
        let mut view = ViewportView::new();
        let press_at = |app: &mut App, view: &mut ViewportView, x: f32, y: f32, press: Press| {
            let pointer = Pointer {
                camera,
                ray: Ray {
                    origin: [x, y, 5.0],
                    dir: [0.0, 0.0, -1.0],
                },
                uv: [0.5, 0.5],
                aspect: 1.5,
            };
            let mut actions = Vec::new();
            view.tool_input(app, surface, &pointer, press, &std::collections::BTreeSet::new(), &mut actions);
            for action in actions {
                app.stage_dispatch(action);
            }
        };
        let selected = |app: &App| {
            let mesh = app.modeling.session.mesh(target).unwrap();
            let verts: Vec<[f32; 3]> = mesh.selection().verts().map(|v| mesh.position(v)).collect();
            (verts, mesh.selection().edges().count())
        };

        // A click takes the vertex nearest the cursor's point on the mesh.
        press_at(&mut app, &mut view, 3.6, 3.8, Press::click(false));
        assert_eq!(selected(&app).0, vec![[4.0, 4.0, 0.0]], "{surface:?}");
        // Ctrl adds; a click off the mesh clears.
        press_at(&mut app, &mut view, 0.3, 0.2, Press::click(true));
        assert_eq!(selected(&app).0.len(), 2, "{surface:?}");
        press_at(&mut app, &mut view, 40.0, 40.0, Press::click(false));
        assert!(selected(&app).0.is_empty(), "{surface:?}");

        // Edge mode: a double-click selects the loop through the edge
        // under the cursor, here the floor's rim.
        key(&mut app, &mut view, ToolKey::Edge);
        assert_eq!(
            app.modeling.session.mesh(target).unwrap().selection().mode(),
            SelectMode::Edge
        );
        let double = Press {
            pressed: true,
            double: true,
            ..Press::default()
        };
        press_at(&mut app, &mut view, 2.0, 0.1, double);
        assert_eq!(selected(&app).1, 4, "{surface:?}");
    }
}
