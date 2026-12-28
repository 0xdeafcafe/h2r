//! The World gizmo both camera editors drag one key with
//! (docs/apps/studio/camera-tracks.md, "Camera keys"): the open camera
//! track's selected point ([`super::camera_track`]) and the Cinematics
//! panel's picked camera point ([`super::cinematics`]). The gizmo snaps as
//! a placement's does. Each frame it moves is one frame of the key's drag;
//! letting go closes the drag as one undo step and makes the editor's live
//! write ([`CameraKeys::end`]).
use dear_imgui_rs::Ui;
use dear_imguizmo::{GuizmoExt, Mode, Operation};

use super::stage::Stage;
use super::{GizmoAt, GizmoOp, GizmoSurface, ViewportView, gizmo_look, gizmo_snap, teach};
use crate::app::camera_keys::CameraKeys;

impl ViewportView {
    /// The gizmo on `key`, turning it with `op` Rotate and else moving
    /// it, over the picture at `origin` and `size`. Returns whether the
    /// mouse is over it and whether it is being dragged.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn camera_key_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        key: &dyn CameraKeys,
        op: GizmoOp,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> (bool, bool) {
        let op = if op == GizmoOp::Rotate { GizmoOp::Rotate } else { GizmoOp::Translate };
        let operation = if op == GizmoOp::Rotate { Operation::ROTATE } else { Operation::TRANSLATE };
        self.teaching = true;
        self.game_draws_gizmo = false;
        let mut model = key.model();
        let start = model;
        let gizmo = ui.guizmo();
        gizmo.set_drawlist_window();
        gizmo.set_rect(origin[0], origin[1], size[0], size[1]);
        gizmo.set_orthographic(false);
        let slot = GizmoSurface::Viewport.index();
        gizmo_look::begin(&gizmo, size, self.handle[slot]);
        gizmo_look::hide(&gizmo);
        let mode = if self.local { Mode::Local } else { Mode::World };
        let snap = self.snap_now(ui);
        let mut config = gizmo.manipulate_config(view, proj, &mut model).operation(operation).mode(mode);
        if let Some(snap) = gizmo_snap(op, &snap) {
            config = config.snap(snap);
        }
        let changed = config.build();
        let mut r = (gizmo.is_over(), gizmo.is_using());
        let at = GizmoAt {
            surface: GizmoSurface::Viewport,
            camera: *stage.desk().session.camera(),
            origin,
            size,
            aspect: size[0] / size[1].max(1.0),
        };
        // The readout reads the tool's operation: this drag's, whatever the
        // toolbar's is.
        let tool_op = std::mem::replace(&mut self.op, op);
        self.decorate(ui, &gizmo, &at, &start, &model, operation, &snap);
        if self.puts_back(ui, r.1) {
            // A drag that ends where it began is no step.
            if let Some(drag) = self.drag[slot].filter(|_| key.dragging(stage)) {
                key.drag(stage, &drag.start);
            }
            r.1 = false;
        } else if changed {
            key.drag(stage, &model);
        }
        let subject = teach::Subject { model, ypr: [0.0; 3], what: teach::What::Point, run: teach::run_by(operation), turns: [true; 3] };
        self.teach(ui, stage, &at, r.1, &subject, &snap);
        self.op = tool_op;
        if !r.1 {
            self.drag[slot] = None;
        }
        if !r.1 && key.dragging(stage) {
            key.end(stage);
        }
        r
    }
}
