//! The viewport's tools in the browser build: every call of
//! `viewport/level_tools.rs`, for the tools it has. A tool that moves here
//! gets its lines in that file's order; with the last of them this file goes
//! (docs/apps/studio-web/viewport-desk.md, "The tools").
use std::collections::BTreeSet;

use dear_imgui_rs::{MouseButton, Ui};
use scenario_edit::{BlockKind, geometry};

use super::desk::Desk;
use super::geometry_tool::{editing_mesh, objects};
use super::stage::Stage;
use super::tools::{Pointer, Press};
use super::world_marks::Marks;
use super::{
    GizmoSurface, Gpu, Over, StageAction, ViewportView, blockout, bsp_area, bsp_whole, building_tool, camera_tool, camera_track, cinematics, creatures, daylight, edges_tool, encounters, event_tool,
    fog_tool, game_setup, ghost, join_tool, light_tool, measure_tool, mesh_tool, mist_tool, open_sky, path_tool, picture_marks, place_tools, pool_tool, sculpt, sky_tool, slice_tool, structures, terrain_tool, water_tool,
};

/// What the tools keep between frames.
#[derive(Default)]
pub(crate) struct ToolView {
    /// The picture under the block-out's plan.
    underlay: blockout::UnderlayTexture,
    /// The whole BSP's pointer, keys and overlay (viewport/bsp_whole.rs).
    pub(crate) whole: bsp_whole::WholeInput,
    /// The sculpt brush over the part opened by itself.
    sculpt: sculpt::SculptBrush,
    /// Edit mode's pointer, hover and gizmo drag.
    pub(super) mesh: mesh_tool::MeshInput,
    pub(super) area_outlines: bsp_area::AreaOutlines,
    /// The ready-made structure under the pointer ([`structures`]).
    pub(super) structure_hover: Option<u32>,
    structure_outlines: bsp_area::Outlines,
    daylight: daylight::Daylight,
    /// The sun and moon handles stay away: the picture's screen has bars of its
    /// own.
    pub(crate) no_daylight: bool,
    /// The Building tool's press ([`building_tool`]).
    pub(crate) building: building_tool::BuildingInput,
    /// The Event tool's press ([`event_tool`]).
    pub(crate) event: event_tool::EventInput,
    /// What is measured ([`measure_tool`]).
    pub(crate) measure: measure_tool::MeasureInput,
    /// The flat cut of the Slice tool ([`slice_tool`]).
    pub(crate) slice: slice_tool::SliceInput,
    /// The two sides of the Join tool ([`join_tool`]).
    pub(crate) join: join_tool::JoinInput,
    /// The open edges of what was sliced ([`edges_tool`]).
    pub(crate) edges: edges_tool::EdgesInput,
    /// The Camera tool's cameras ([`camera_tool`]).
    pub(crate) camera: camera_tool::CameraInput,
    /// The Squad tool's press ([`encounters`]).
    pub(crate) squad: encounters::SquadInput,
    /// The Creature tool's press ([`creatures`]).
    pub(crate) creature: creatures::CreatureInput,
    /// The Sky tool's press ([`sky_tool`]).
    pub(super) sky: sky_tool::SkyInput,
    /// The people of a cinematic ([`ghost`]).
    pub(crate) ghost: ghost::Ghosts,
}

impl ToolView {
    pub(super) fn ate_right(&self) -> bool {
        self.whole.ate_right() || camera_track::ate_right() || cinematics::ate_right()
    }

    pub(super) fn ate_wheel(&self) -> bool {
        self.whole.ate_wheel() || camera_track::ate_wheel()
    }

    /// A tool drags something, which Escape puts back.
    pub(crate) fn under_way(&self) -> bool {
        self.event.drawing() || self.building.dragging() || self.squad.dragging() || self.creature.under_way() || self.sky.dragging() || self.whole.under_way() || self.slice.under_way() || self.join.dragging()
    }

    /// Escape is a tool's on the picture: it puts back what is dragged, or
    /// clears what is measured.
    pub(crate) fn takes_escape(&self) -> bool {
        self.under_way() || self.edges.is_trying() || self.join.takes_escape() || self.measure.holds()
    }

    /// The tool in hand works on the trigger volumes: none is left out.
    pub(super) fn on_volumes(&self) -> bool {
        self.event.on
    }

    /// The area of the event in hand: the Event tool draws it, alone.
    pub(super) fn event_area(&self) -> Option<usize> {
        self.event.area.filter(|_| self.event.on)
    }

    /// Every tool's marks in world space.
    pub(super) fn world(&self, desk: &Desk<'_>, frame: usize, marks: &mut Marks) {
        if self.camera.on {
            self.camera.world(desk, marks);
        } else {
            cinematics::world(desk, marks);
        }
        camera_track::world(marks);
        water_tool::world(desk, marks);
        terrain_tool::world(desk, marks);
        self.building.world(desk, marks);
        path_tool::world(desk, marks);
        blockout::world(desk, marks);
        bsp_area::world(desk, frame, marks);
        mesh_tool::world(desk, &self.mesh, marks);
        structures::world(desk, marks);
        self.unshown(desk, marks);
        encounters::world(desk, marks);
        game_setup::world(desk, marks);
        place_tools::world(desk, marks);
    }

    /// The marks of the tools whose `overlay` draws none itself.
    pub(super) fn unshown(&self, desk: &Desk<'_>, marks: &mut Marks) {
        self.creature.world(desk, marks);
        self.event.world(desk, marks);
        self.slice.world(desk, marks);
        self.edges.world(desk, marks);
        self.join.world(desk, marks);
    }
}

pub(super) fn selection_free(desk: &Desk<'_>) -> bool {
    objects(desk) && !editing_mesh(desk) && desk.cinematics.point.is_none()
}

/// The marks an armed tool works on.
pub(super) fn focus(desk: &Desk<'_>, focus: &mut picture_marks::Focus) {
    if desk.place_tools.scatter.armed {
        focus.kinds.insert(desk.place_tools.scatter.item.block);
    }
}

pub(super) fn begin(_ui: &Ui, _stage: &dyn Stage, _over: &Over<'_>, _actions: &mut Vec<StageAction>) {}

pub(super) fn under(ui: &Ui, desk: &Desk<'_>, over: &Over<'_>, cameras: bool) {
    if !cameras {
        cinematics::overlay(ui, desk, over.camera, over.rect(), over.by_game);
    }
    camera_track::overlay(ui, over.camera, over.rect(), over.by_game);
    encounters::overlay(ui, desk, over.camera, over.rect(), over.by_game);
    creatures::overlay(ui, desk, over.camera, over.rect());
    game_setup::overlay(ui, desk, over.camera, over.rect(), over.by_game);
}

pub(super) fn setup_pick(ui: &Ui, desk: &Desk<'_>, over: &Over<'_>, live: bool, actions: &mut Vec<StageAction>) -> bool {
    cinematics::setup_pick(ui, desk, over.camera, over.rect(), live, actions)
}

pub(super) fn focus_sky(_stage: &mut dyn Stage, _ray: &geometry::Ray) {}

pub(super) fn after_pick(_stage: &mut dyn Stage, _pointer: &Pointer, _skip: usize, _actions: &mut Vec<StageAction>, _before: usize) {}

impl ViewportView {
    pub(super) fn run_tools(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        gpu: &mut Gpu<'_>,
        over: &Over<'_>,
        free: bool,
    ) -> (bool, bool) {
        let Over { camera, origin, size, by_game } = *over;
        // The people of a cinematic, under every handle.
        let over_actor = self.ghosts(ui, stage, gpu, over, free);
        let creature_hover = free && !over_actor && !self.tool_armed() && !ui.io().key_alt();
        self.tools.creature.outline(ui, &stage.desk(), over, creature_hover, self.picture_marks.depth());
        // The sculpt brush, while it is on (viewport/sculpt.rs).
        let (over_brush, using_brush) = self.tools.sculpt.run(ui, stage, origin, size, camera);
        // The whole BSP: its selection gestures, drags and paint
        // (viewport/bsp_whole.rs).
        let (over_whole, using_whole) = self.tools.whole.run(ui, stage, origin, size, camera, free, self.picture_marks.depth());
        // Edit mode's wire, selection and normals over the level.
        self.mesh_overlay(ui, &stage.desk(), GizmoSurface::Viewport, camera, origin, size, by_game);
        // The hovered and the selected BSP area, in the geometry mode.
        self.area_overlay(ui, &stage.desk(), camera, origin, size, by_game);
        // Block-out mode: the grid, the gauges and the Draft preview.
        let underlay = self.tools.underlay.sync(gpu, &stage.desk());
        blockout::overlay(ui, &stage.desk(), camera, origin, size, underlay, by_game, self.picture_marks.depth());
        // Scatter's area and points, and the selected launcher's arc.
        place_tools::overlay(ui, &mut stage.desk_mut(), camera, origin, size, by_game);
        // The Water tool's outlines and handles.
        water_tool::overlay(ui, &mut stage.desk_mut(), camera, origin, size, by_game);
        pool_tool::overlay(ui, stage, camera, origin, size);
        // The Fog tool's ring and arrow.
        fog_tool::overlay(ui, stage, camera, origin, size);
        // The mists that stand somewhere, and the picked one's handles.
        mist_tool::overlay(ui, stage, camera, origin, size);
        // The Light tool's dots, and how far the picked light reaches.
        light_tool::overlay(ui, &*stage, camera, origin, size, &mut self.light_ink, self.picture_marks.depth());
        // Ground's and Paint's ring, and the last hill's arrow.
        terrain_tool::overlay(ui, &stage.desk(), camera, origin, size, by_game);
        // The building in hand, and the arrows it is pulled by.
        self.tools.building.overlay(ui, &stage.desk(), camera, origin, size, by_game);
        // The Path tool's curves and points.
        path_tool::overlay(ui, &mut stage.desk_mut(), camera, origin, size, by_game);
        // What is measured, with any tool in hand.
        self.measured(ui, &*stage, over);
        // The Slice tool's cut, and the edges a slice left open.
        let (over_cut, using_cut) = self.slice_run(ui, &*stage, over, free);
        self.edges_run(ui, &*stage, over);
        // The two sides of the Join tool, and what it made between them.
        let (over_join, using_join) = self.join_run(ui, over, free);
        // The level's own cameras, with the Camera tool.
        self.level_cameras(ui, &*stage, over);
        // The sun and moon handles in the sky.
        let (over_day, using_day) =
            if self.tools.no_daylight { (false, false) } else { self.tools.daylight.run(ui, stage, origin, size, camera) };
        (over_actor || over_brush || over_whole || over_cut || over_join || over_day, using_brush || using_whole || using_cut || using_join || using_day)
    }

    /// The ready-made structure a plain click along `ray` would pick, in the
    /// objects mode with no tool armed.
    pub(super) fn hover_rest(
        &mut self,
        stage: &mut dyn Stage,
        ray: &geometry::Ray,
        linked: &BTreeSet<(BlockKind, usize)>,
        _uv: [f32; 2],
        free: bool,
    ) {
        let desk = stage.desk();
        let selects = free
            && !desk.session.stood().is_empty()
            && objects(&desk)
            && !bsp_area::bsp_tab(&desk)
            && !self.tool_armed()
            && !stage.forge_armed()
            && !editing_mesh(&desk);
        let mut actions = Vec::new();
        if selects {
            super::pick_click(&desk, stage.live(), ray, false, 0, linked, Some(self.picture_marks.projected()), &mut actions);
        }
        let structure = match actions.as_slice() {
            [StageAction::SelectStructure(id)] => *id,
            _ => None,
        };
        if self.tools.structure_hover != structure {
            self.tools.structure_hover = structure;
            crate::perf::keep_drawing("structure hover");
        }
    }

    pub(super) fn hover_marks(&mut self, ui: &Ui, stage: &mut dyn Stage, over: &Over<'_>, _uv: [f32; 2], live: bool) {
        let depth = Some(self.picture_marks.depth());
        let structure = self.tools.structure_hover.filter(|_| live);
        structures::outlines(&mut self.tools.structure_outlines, ui, &stage.desk(), over, structure, self.tools.slice.on, depth);
    }

    pub(super) fn tool_takes(&mut self, ui: &Ui, stage: &mut dyn Stage, pointer: &Pointer, press: Press, free: bool, size: [f32; 2]) -> bool {
        // The Path tool, except from a tool armed for one click
        // (viewport/path_tool.rs).
        if !self.tool_armed() && path_tool::input(ui, &mut stage.desk_mut(), pointer, press, free, size, &mut self.path_trim) {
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
        // (viewport/mist_tool.rs)
        if mist_tool::input(ui, stage, pointer, Press { double, ..press }, free, size) {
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
        // (viewport/building_tool.rs)
        if self.building_input(stage, pointer, press, free, size) {
            return true;
        }
        // Block-out's tools place, pick and resize brushes
        // (viewport/blockout.rs).
        if blockout::input(ui, &mut stage.desk_mut(), pointer, press, free, size) {
            return true;
        }
        // (viewport/event_tool.rs)
        if self.event_input(stage, pointer, Press { double, ..press }, free, size) {
            return true;
        }
        // (viewport/measure_tool.rs)
        if self.measure_input(stage, pointer, press, free) {
            return true;
        }
        // (viewport/camera_tool.rs)
        if self.level_camera_input(stage, pointer, press, free, size) {
            return true;
        }
        // The Squad tool (viewport/encounters.rs).
        let on = !self.tool_armed() && stage.desk().encounters_open();
        if !on {
            self.tools.squad.put_away();
        } else if encounters::input(&mut self.tools.squad, stage, pointer, Press { double, ..press }, free, size) {
            return true;
        }
        // (viewport/creatures.rs)
        if self.creature_input(stage, pointer, Press { double, ..press }, free, size) {
            return true;
        }
        // Scatter's area drag and its brush, the launcher's target and its
        // handles (viewport/place_tools.rs).
        let took = place_tools::input(ui, &mut stage.desk_mut(), pointer, press, free, size);
        stage.brush_laid();
        took
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn tool_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        camera: &geometry::Camera,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        // The cut has handles of its own, and Join has none.
        if self.tools.slice.on || self.tools.join.on {
            return Some((false, false));
        }
        // The open camera track's handles, once it rides on a placement.
        if let Some(used) = self.camera_track_gizmo(ui, stage, camera, origin, size, view, proj) {
            return Some(used);
        }
        // A package cinematic's points and flags, when one is shown.
        if let Some(used) = self.authored_gizmo(ui, stage, camera, origin, size, view, proj) {
            return Some(used);
        }
        // The level's own camera point that is picked.
        if let Some(used) = self.camera_point_gizmo(ui, stage, origin, size, view, proj) {
            return Some(used);
        }
        // The Light tool's placement.
        if let Some(used) = self.lighting_gizmo(ui, stage, origin, size, view, proj) {
            return Some(used);
        }
        // The Creature tool's selected flock, or a place of one.
        if let Some(used) = self.creature_gizmo(ui, stage, origin, size, view, proj) {
            return Some(used);
        }
        self.encounter_gizmo(ui, stage, origin, size, view, proj)
    }
}
