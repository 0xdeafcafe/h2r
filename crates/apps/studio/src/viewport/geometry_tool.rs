//! The level's own geometry under the pointer and on the gizmo: which area a
//! click takes, and the drag of a mesh's elements or of the whole BSP's
//! selection. Both builds' tools call it (`viewport/level_tools.rs`,
//! `viewport/no_tools.rs`); the picking, the keys and the overlays are
//! `viewport/{bsp_area,bsp_whole,mesh_tool}.rs`.

use dear_imgui_rs::Ui;
use dear_imguizmo::{GizmoUi, Mode};
use scenario_edit::geometry;

use super::desk::Desk;
use super::stage::Stage;
use super::tools::{Pointer, Press};
use super::{GizmoAt, GizmoSurface, Snap, StageAction, ViewportView, bsp_area, gizmo_snap, mesh_tool, volume_gizmo_operation};
use crate::app::bsp_areas::{AreaAction, AreaMode};
use crate::app::bsp_edit::BspAction;
use crate::app::bsp_whole::{WholeAction, WholeShape};
use crate::app::mesh_tool as app_mesh;
use crate::app::modeling::ModelAction;

/// The merge key of a component gizmo drag's steps
/// (`ModelAction::Apply`'s `merge`): one drag is one undo step.
const MESH_GIZMO_MERGE: u64 = 0x6d65_7368_6769_7a6d;

/// The pointer is for the placements, not the level's areas.
pub(super) fn objects(desk: &Desk<'_>) -> bool {
    desk.areas.mode == AreaMode::Objects
}

/// A mesh is in edit mode: the pointer is for its elements.
pub(super) fn editing_mesh(desk: &Desk<'_>) -> bool {
    mesh_tool::mesh_target(desk.modeling).is_some()
}

/// What edits the level's area under `ray`, where there is one.
pub(super) fn area_at(stage: &mut dyn Stage, ray: &geometry::Ray) -> Option<StageAction> {
    let target = stage.desk_mut().area_at(ray)?;
    Some(StageAction::Area(AreaAction::Edit(target)))
}

impl ViewportView {
    /// The pointer on the level's geometry, not its placements: an open
    /// mesh's elements in edit mode; on the viewport the BSP area under it,
    /// in the geometry mode or the level editor's BSP tab
    /// (viewport/bsp_area.rs).
    pub(super) fn geometry_takes(
        &mut self,
        stage: &mut dyn Stage,
        surface: GizmoSurface,
        pointer: &Pointer,
        press: Press,
        actions: &mut Vec<StageAction>,
    ) -> bool {
        if self.tool_armed() {
            return false;
        }
        // WholeInput already handled this gesture against the edited
        // meshes. The area picker sees the original level and would draw
        // a second hover label (or pick through the edited surface).
        if surface == GizmoSurface::Viewport && stage.desk().bsp.whole.is_some() {
            return true;
        }
        if let Some(target) = mesh_tool::mesh_target(stage.desk().modeling) {
            self.mesh_input(&stage.desk(), target, surface, pointer, press, actions);
            return true;
        }
        if surface == GizmoSurface::Viewport
            && (stage.desk().areas.mode == AreaMode::Geometry || bsp_area::bsp_tab(&stage.desk()))
        {
            self.area_input(&mut stage.desk_mut(), pointer, press, actions);
            return true;
        }
        false
    }

    /// The gizmo on the level's geometry being edited, in the placements'
    /// place.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn geometry_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        gizmo: &GizmoUi<'_>,
        at: &GizmoAt,
        view: &[f32; 16],
        proj: &[f32; 16],
        mode: Mode,
        snap: &Snap,
    ) -> Option<(bool, bool)> {
        // Edit mode: the same gizmo, on the selected vertices' centre. A
        // drag keeps its matrix on its surface, and each frame's change of
        // it is one `MeshOp::Transform` of a merged step, sealed when no
        // surface holds the drag.
        if let Some(target) = mesh_tool::mesh_target(stage.desk().modeling) {
            let centre = stage
                .desk()
                .modeling
                .session
                .mesh(target)
                .and_then(|m| app_mesh::selection_centre(m));
            let slot = at.surface.index();
            let (mut over, mut using) = (false, false);
            if let Some(centre) = centre {
                let before = self.tools.mesh.gizmo[slot].unwrap_or_else(|| app_mesh::gizmo_model(centre));
                let mut model = before;
                let mut config = gizmo
                    .manipulate_config(view, proj, &mut model)
                    .operation(volume_gizmo_operation(self.op))
                    .mode(mode);
                if let Some(snap) = gizmo_snap(self.op, snap) {
                    config = config.snap(snap);
                }
                let changed = config.build();
                (over, using) = (gizmo.is_over(), gizmo.is_using());
                self.decorate(ui, gizmo, at, &before, &model, volume_gizmo_operation(self.op), snap);
                // Alt held as a drag starts in the Geometry tool: BSP
                // surgery's copy. The mesh stays; the release places the
                // copy where the gizmo was left (docs/apps/studio/bsp-surgery.md).
                let starts = changed && !self.tools.mesh.dragging && self.tools.mesh.copy_drag.is_none();
                if starts && ui.io().key_alt() && bsp_area::bsp_tab(&stage.desk()) {
                    self.tools.mesh.copy_drag = Some((before, model));
                } else if changed && let Some((_, to)) = self.tools.mesh.copy_drag.as_mut() {
                    *to = model;
                } else if changed && let Some(delta) = app_mesh::gizmo_delta(&before, &model) {
                    stage.dispatch(StageAction::Model(ModelAction::Apply {
                        target,
                        ops: vec![app_mesh::transform_op(delta)],
                        merge: Some(MESH_GIZMO_MERGE),
                    }));
                    self.tools.mesh.dragging = true;
                }
                self.tools.mesh.gizmo[slot] = using.then_some(model);
            } else {
                self.tools.mesh.gizmo[slot] = None;
            }
            self.holds.set(at.surface, using);
            if !using {
                self.drag[slot] = None;
            }
            if !self.holds.any() && self.tools.mesh.dragging {
                self.tools.mesh.dragging = false;
                stage.dispatch(StageAction::Model(ModelAction::Seal));
            }
            if !self.holds.any()
                && let Some((from, to)) = self.tools.mesh.copy_drag.take()
            {
                let pivot = stage.desk().modeling.session.mesh(target).and_then(|m| m.snip_pivot().ok());
                if let Some(matrix) = pivot.and_then(|c| mesh_tool::about_pivot(&from, &to, c)) {
                    use crate::app::bsp_surgery::SurgeryAction;
                    stage.dispatch(StageAction::Bsp(BspAction::Surgery(SurgeryAction::Snip {
                        to: geometry_edit::SnipKind::Structure { copy: true },
                        matrix,
                        role: None,
                        landmark: false,
                        use_form_pivot: false,
                    })));
                }
            }
            return Some((over, using));
        }
        // The whole BSP: the gizmo on the whole selection's centre. Its
        // drag is a live one (`WholeAction::Drag`): each frame sends the
        // whole change since it began, the surround following by the
        // proportional falloff, and the release keeps it.
        // An operation being tried has the pointer, so there is none then.
        if stage.desk().bsp.whole.is_some() && stage.desk().whole_trying().is_none() && at.surface == GizmoSurface::Viewport {
            let (mut over, mut using) = (false, false);
            let centre = match self.tools.whole.gizmo {
                Some((_, now)) => Some([now[12], now[13], now[14]]),
                None => stage.desk().whole_frame().1,
            };
            if let Some(centre) = centre {
                let before = self.tools.whole.gizmo.map_or_else(|| app_mesh::gizmo_model(centre), |g| g.1);
                let mut model = before;
                let mut config = gizmo
                    .manipulate_config(view, proj, &mut model)
                    .operation(volume_gizmo_operation(self.op))
                    .mode(mode);
                if let Some(snap) = gizmo_snap(self.op, snap) {
                    config = config.snap(snap);
                }
                let changed = config.build();
                (over, using) = (gizmo.is_over(), gizmo.is_using());
                self.decorate(ui, gizmo, at, &before, &model, volume_gizmo_operation(self.op), snap);
                let start = self.tools.whole.gizmo.map_or(before, |g| g.0);
                if using {
                    self.tools.whole.gizmo = Some((start, model));
                }
                if changed && let Some(delta) = app_mesh::gizmo_delta(&start, &model) {
                    let tools = &stage.desk().bsp.whole_tools;
                    let shape = WholeShape::Transform {
                        matrix: delta,
                        pivot: None,
                        radius: tools.drag_radius(),
                        falloff: tools.falloff,
                    };
                    stage.dispatch(StageAction::Bsp(BspAction::Whole(WholeAction::Drag(shape))));
                }
            }
            if !using && self.tools.whole.gizmo.take().is_some() {
                stage.dispatch(StageAction::Bsp(BspAction::Whole(WholeAction::DragEnd { cancel: false })));
            }
            self.holds.set(at.surface, using);
            if !using {
                self.drag[at.surface.index()] = None;
            }
            return Some((over, using));
        }
        None
    }
}
