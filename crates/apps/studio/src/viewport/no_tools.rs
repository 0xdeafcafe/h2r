//! The viewport of a build without the tools that have documents of their
//! own: every call of `viewport/level_tools.rs`, answering that no tool is
//! in hand. A tool that moves to the browser build leaves this file
//! (docs/apps/studio-web/viewport-desk.md, "The tools").
use std::collections::BTreeSet;

use dear_imgui_rs::Ui;
use dear_imguizmo::{GizmoUi, Mode};
use scenario_edit::{BlockKind, geometry};

use super::desk::Desk;
use super::stage::Stage;
use super::tools::{Pointer, Press};
use super::world_marks::Marks;
use super::{GizmoAt, GizmoSurface, Gpu, Over, Snap, StageAction, ViewportView, picture_marks};

/// What the tools keep between frames.
#[derive(Default)]
pub(crate) struct ToolView;

impl ToolView {
    pub(super) fn ate_right(&self) -> bool {
        false
    }

    pub(super) fn ate_wheel(&self) -> bool {
        false
    }

    pub(super) fn on_volumes(&self) -> bool {
        false
    }

    pub(super) fn world(&self, _desk: &Desk<'_>, _frame: usize, _marks: &mut Marks) {}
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

pub(super) fn under(_ui: &Ui, _desk: &Desk<'_>, _over: &Over<'_>) {}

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
        _ui: &Ui,
        _stage: &mut dyn Stage,
        _gpu: &mut Gpu<'_>,
        _over: &Over<'_>,
        _free: bool,
        _actions: &mut Vec<StageAction>,
    ) -> (bool, bool) {
        (false, false)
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

    pub(super) fn tool_takes(&mut self, _ui: &Ui, _stage: &mut dyn Stage, _pointer: &Pointer, _press: Press, _free: bool, _size: [f32; 2]) -> bool {
        false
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
        _ui: &Ui,
        _stage: &mut dyn Stage,
        _camera: &geometry::Camera,
        _origin: [f32; 2],
        _size: [f32; 2],
        _view: &[f32; 16],
        _proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        None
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
