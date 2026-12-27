//! The viewport's tools in the browser build: every call of
//! `viewport/level_tools.rs`, for the tools it has. A tool that moves here
//! gets its lines in that file's order; with the last of them this file goes
//! (docs/apps/studio-web/viewport-desk.md, "The tools").
use std::collections::BTreeSet;

use dear_imgui_rs::{MouseButton, Ui};
use dear_imguizmo::{GizmoUi, Mode};
use scenario_edit::{BlockKind, geometry};

use super::desk::Desk;
use super::stage::Stage;
use super::tools::{Pointer, Press};
use super::world_marks::Marks;
use super::{GizmoAt, GizmoSurface, Gpu, Over, Snap, StageAction, ViewportView, daylight, encounters, event_tool, fog_tool, light_tool, open_sky, path_tool, picture_marks, pool_tool, sky_tool, terrain_tool, water_tool};

/// What the tools keep between frames.
#[derive(Default)]
pub(crate) struct ToolView {
    daylight: daylight::Daylight,
    /// The Event tool's press ([`event_tool`]).
    pub(crate) event: event_tool::EventInput,
    /// The Squad tool's press ([`encounters`]).
    pub(crate) squad: encounters::SquadInput,
    /// The Sky tool's press ([`sky_tool`]).
    pub(super) sky: sky_tool::SkyInput,
}

impl ToolView {
    pub(super) fn ate_right(&self) -> bool {
        false
    }

    pub(super) fn ate_wheel(&self) -> bool {
        false
    }

    /// A tool drags something, which Escape puts back.
    pub(crate) fn under_way(&self) -> bool {
        self.event.drawing() || self.squad.dragging() || self.sky.dragging()
    }

    /// The tool in hand works on the trigger volumes: none is left out.
    pub(super) fn on_volumes(&self) -> bool {
        self.event.on
    }

    /// Every tool's marks in world space.
    pub(super) fn world(&self, desk: &Desk<'_>, _frame: usize, marks: &mut Marks) {
        water_tool::world(desk, marks);
        terrain_tool::world(desk, marks);
        path_tool::world(desk, marks);
        encounters::world(desk, marks);
        self.event.world(desk, marks);
    }
}

pub(super) fn objects(_desk: &Desk<'_>) -> bool {
    true
}

pub(super) fn editing_mesh(_desk: &Desk<'_>) -> bool {
    false
}

pub(super) fn selection_free(_desk: &Desk<'_>) -> bool {
    true
}

pub(super) fn focus(_desk: &Desk<'_>, _focus: &mut picture_marks::Focus) {}

pub(super) fn begin(_ui: &Ui, _stage: &dyn Stage, _over: &Over<'_>, _actions: &mut Vec<StageAction>) {}

pub(super) fn under(ui: &Ui, desk: &Desk<'_>, over: &Over<'_>) {
    encounters::overlay(ui, desk, over.camera, over.rect(), over.by_game);
}

pub(super) fn setup_pick(_ui: &Ui, _desk: &Desk<'_>, _over: &Over<'_>, _live: bool, _actions: &mut Vec<StageAction>) -> bool {
    false
}

pub(super) fn area_at(_stage: &mut dyn Stage, _ray: &geometry::Ray) -> Option<StageAction> {
    None
}

pub(super) fn focus_sky(_stage: &mut dyn Stage, _ray: &geometry::Ray) {}

pub(super) fn after_pick(_stage: &mut dyn Stage, _pointer: &Pointer, _skip: usize, _actions: &mut Vec<StageAction>, _before: usize) {}

impl ViewportView {
    pub(super) fn run_tools(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        _gpu: &mut Gpu<'_>,
        over: &Over<'_>,
        _free: bool,
    ) -> (bool, bool) {
        // The Water tool's outlines and handles.
        water_tool::overlay(ui, &mut stage.desk_mut(), over.camera, over.origin, over.size, over.by_game);
        pool_tool::overlay(ui, stage, over.camera, over.origin, over.size);
        // The Fog tool's ring and arrow.
        fog_tool::overlay(ui, stage, over.camera, over.origin, over.size);
        // The Light tool's dots, and how far the picked light reaches.
        light_tool::overlay(ui, &*stage, over.camera, over.origin, over.size);
        // Ground's and Paint's ring, and the last hill's arrow.
        terrain_tool::overlay(ui, &stage.desk(), over.camera, over.origin, over.size, over.by_game);
        // The Path tool's curves and points.
        path_tool::overlay(ui, &mut stage.desk_mut(), over.camera, over.origin, over.size, over.by_game);
        // The time-of-day bar along the foot and the sun's handle in the sky.
        self.tools.daylight.run(ui, stage, over.origin, over.size, over.camera)
    }

    pub(super) fn hover_rest(
        &mut self,
        _stage: &mut dyn Stage,
        _ray: &geometry::Ray,
        _linked: &BTreeSet<(BlockKind, usize)>,
        _uv: [f32; 2],
        _free: bool,
    ) {
    }

    pub(super) fn hover_marks(&self, _ui: &Ui, _stage: &mut dyn Stage, _over: &Over<'_>, _uv: [f32; 2], _live: bool) {}

    pub(super) fn tool_takes(&mut self, ui: &Ui, stage: &mut dyn Stage, pointer: &Pointer, press: Press, free: bool, size: [f32; 2]) -> bool {
        // The Path tool, except from a tool armed for one click
        // (viewport/path_tool.rs).
        if !self.tool_armed() && path_tool::input(ui, &mut stage.desk_mut(), pointer, press, free, size) {
            return true;
        }
        // (viewport/water_tool.rs)
        if water_tool::input(ui, &mut stage.desk_mut(), pointer, press, free, size) {
            return true;
        }
        // (viewport/pool_tool.rs)
        let double = ui.is_mouse_double_clicked(MouseButton::Left);
        if pool_tool::input(ui, stage, pointer, Press { double, ..press }, free, size) {
            return true;
        }
        // (viewport/fog_tool.rs)
        if fog_tool::input(ui, stage, pointer, press, free, size) {
            return true;
        }
        // (viewport/light_tool.rs)
        if self.light_input(ui, stage, pointer, press, free, size) {
            return true;
        }
        // (viewport/sky_tool.rs)
        let open = press.pressed && free && open_sky(&stage.desk(), None, &pointer.ray, &BTreeSet::new(), Some(self.picture_marks.projected()));
        if !self.tool_armed() && self.tools.sky_input(ui, stage, pointer, press, open, size) {
            return true;
        }
        // Ground and Paint draw on the level's height sheet
        // (viewport/terrain_tool.rs).
        if terrain_tool::input(ui, &mut stage.desk_mut(), pointer, press, free, size) {
            return true;
        }
        // (viewport/event_tool.rs)
        if self.event_input(stage, pointer, Press { double, ..press }, free, size) {
            return true;
        }
        // The Squad tool (viewport/encounters.rs).
        let on = !self.tool_armed() && stage.desk().encounters_open();
        if !on {
            self.tools.squad.put_away();
            return false;
        }
        encounters::input(&mut self.tools.squad, stage, pointer, Press { double, ..press }, free, size)
    }

    pub(super) fn geometry_takes(
        &mut self,
        _stage: &mut dyn Stage,
        _surface: GizmoSurface,
        _pointer: &Pointer,
        _press: Press,
        _actions: &mut Vec<StageAction>,
    ) -> bool {
        false
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn tool_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        _camera: &geometry::Camera,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        // The Light tool's placement.
        if let Some(used) = self.lighting_gizmo(ui, stage, origin, size, view, proj) {
            return Some(used);
        }
        self.encounter_gizmo(ui, stage, origin, size, view, proj)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn geometry_gizmo(
        &mut self,
        _ui: &Ui,
        _stage: &mut dyn Stage,
        _gizmo: &GizmoUi<'_>,
        _at: &GizmoAt,
        _view: &[f32; 16],
        _proj: &[f32; 16],
        _mode: Mode,
        _snap: &Snap,
    ) -> Option<(bool, bool)> {
        None
    }
}
