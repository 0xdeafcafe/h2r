//! The Lighting tool's move gizmo (docs/apps/studio/lighting-editor.md,
//! "Placements"): with Move on, the selected light placement gets a
//! translate gizmo in the World. A drag moves the row the list shows;
//! letting go moves the light in the open level (`app::lighting::edit`).
use dear_imgui_rs::Ui;
use dear_imguizmo::{GuizmoExt, Mode, Operation};

use super::desk::Desk;
use super::stage::Stage;
use super::{GizmoOp, GizmoSurface, ViewportView, gizmo_look, gizmo_snap};
use crate::app::level_tab::LevelTab;
use crate::app::light_hand::Grab;

/// The placement the gizmo is on, and where a drag has it.
fn picked(desk: &Desk<'_>) -> Option<(String, usize, Option<[f32; 3]>)> {
    let tool = desk.lighting_tool;
    if !tool.moving || desk.level_tab != Some(LevelTab::Lighting) {
        return None;
    }
    let id = tool.selected.clone()?;
    let i: usize = id.strip_prefix("placed:")?.parse().ok()?;
    Some((id, i, tool.drag.filter(|(d, _)| *d == i).map(|(_, p)| p)))
}

impl ViewportView {
    /// Returns whether the mouse is over the gizmo and whether it is being
    /// dragged; `None` when the tool shows none.
    pub(super) fn lighting_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        let (id, i, held) = picked(&stage.desk())?;
        let at = match held {
            Some(at) => at,
            None => stage.light_position(&id)?,
        };
        let mut model = crate::app::mesh_tool::gizmo_model(at);
        let gizmo = ui.guizmo();
        gizmo.set_drawlist_window();
        gizmo.set_rect(origin[0], origin[1], size[0], size[1]);
        gizmo.set_orthographic(false);
        let slot = GizmoSurface::Viewport.index();
        gizmo_look::begin(&gizmo, size, self.handle[slot]);
        let snap = self.snap_now(ui);
        let mut config = gizmo.manipulate_config(view, proj, &mut model).operation(Operation::TRANSLATE).mode(Mode::World);
        if let Some(s) = gizmo_snap(GizmoOp::Translate, &snap) {
            config = config.snap(s);
        }
        let changed = config.build();
        let r = (gizmo.is_over(), gizmo.is_using());
        if changed {
            stage.desk_mut().lighting_tool.drag = Some((i, [model[12], model[13], model[14]]));
        }
        // A dot dragged by hand is `light_tool`'s to let go of.
        let by_hand = matches!(stage.desk().lighting_tool.grab, Some(Grab::Light { .. }));
        if !r.1
            && !by_hand
            && let Some((d, p)) = stage.desk().lighting_tool.drag
            && d == i
        {
            // Let go: the light moves once, one undo step.
            let moved = stage.move_light(&id, p);
            let desk = stage.desk_mut();
            match moved {
                Ok(()) => desk.lighting_tool.said = None,
                Err(why) => {
                    desk.lighting_tool.drag = None;
                    desk.lighting_tool.said = Some(why);
                }
            }
        }
        Some(r)
    }
}
