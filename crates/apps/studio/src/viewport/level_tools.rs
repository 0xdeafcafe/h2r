//! The tools with documents of their own, as the viewport runs them: the
//! block-out, the ground, water, paths, the level's geometry, encounters,
//! cinematics, the sky and what the game answers under the pointer.
//! [`super::ViewportView`] calls each of these at one place of its frame,
//! so a build without the tools (`viewport/no_tools.rs`) leaves this file
//! out and nothing else (docs/apps/studio-web/viewport-desk.md, "The
//! tools").
use std::collections::BTreeSet;

use dear_imgui_rs::{MouseButton, Ui};
use scenario_edit::{BlockKind, geometry};

use super::desk::Desk;
use super::geometry_tool::{editing_mesh, objects};
use super::stage::Stage;
use super::tools::{Pointer, Press};
use super::world_marks::{Marks, physics_trail};
use super::{
    GizmoSurface, Gpu, Over, StageAction, ViewportView, apart_marks, blockout, bsp_area, bsp_whole, building_tool,
    camera_tool, camera_track, cinematics, creatures, daylight, decals, edges_tool, encounters, event_tool, fog_tool, game_setup, ghost, join_tool, light_tool, measure_tool, mesh_tool, mist_tool, open_sky, path_tool,
    picture_marks, place_tools, pool_tool, readiness, round_marks, sculpt, sky_tool, slice_tool, spots_overlay, structures, terrain_tool, water_tool, world_pick,
};
use crate::app::environment::SkyPick;
use crate::app::interact::{Payload, Target};
use crate::app::sky_pick;

/// What the tools keep between frames.
#[derive(Default)]
pub(crate) struct ToolView {
    /// The Plan bench draft's sketch, for the Plan layer.
    underlay: blockout::UnderlayTexture,
    /// The sculpt brush over the target in edit mode.
    sculpt: sculpt::SculptBrush,
    /// The whole BSP's pointer, keys and overlay (viewport/bsp_whole.rs).
    pub(crate) whole: bsp_whole::WholeInput,
    /// Edit mode's pointer, hover and gizmo drag.
    pub(super) mesh: mesh_tool::MeshInput,
    pub(super) area_outlines: bsp_area::AreaOutlines,
    world_pick_outlines: bsp_area::AreaOutlines,
    structure_outlines: bsp_area::Outlines,
    pub(super) structure_hover: Option<u32>,
    /// The open sky under the pointer (the sky, or the clouds high up), as
    /// a click there would pick it ([`open_sky`], `app::sky_pick`).
    sky_hover: Option<SkyPick>,
    /// The sun and moon handles.
    daylight: daylight::Daylight,
    /// Leave the sun and moon handles out: the Cinematics
    /// stage, where the script lights the scene and the picture sits on the
    /// transport (docs/apps/studio/cinematics.md, "The screen").
    pub(crate) no_daylight: bool,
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
    /// The Building tool's press ([`building_tool`]).
    pub(crate) building: building_tool::BuildingInput,
    /// The Squad tool's press ([`encounters`]).
    pub(crate) squad: encounters::SquadInput,
    /// The Creature tool's press ([`creatures`]).
    pub(crate) creature: creatures::CreatureInput,
    /// The Sky tool's press ([`sky_tool`]).
    pub(super) sky: sky_tool::SkyInput,
    /// What is not placed yet ([`ghost`]).
    pub(crate) ghost: ghost::Ghosts,
}

impl ToolView {
    /// A tool's handle took this frame's right click.
    pub(super) fn ate_right(&self) -> bool {
        self.whole.ate_right() || camera_track::ate_right() || cinematics::ate_right()
    }

    /// A tool took this frame's wheel.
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
        decals::world(desk, marks);
        readiness::world(desk, marks);
        round_marks::world(desk, marks);
        apart_marks::world(desk, marks);
        spots_overlay::world(desk, marks);
        encounters::world(desk, marks);
        game_setup::world(desk, marks);
        place_tools::world(desk, marks);
        water_tool::world(desk, marks);
        terrain_tool::world(desk, marks);
        self.building.world(desk, marks);
        path_tool::world(desk, marks);
        blockout::world(desk, marks);
        bsp_area::world(desk, frame, marks);
        mesh_tool::world(desk, &self.mesh, marks);
        structures::world(desk, marks);
        self.unshown(desk, marks);
        physics_trail(desk.physics_lab, desk.session.map_name(), frame, marks);
    }

    /// The marks of the tools whose `overlay` draws none itself: with no game
    /// to draw them, `picture_marks` does.
    pub(super) fn unshown(&self, desk: &Desk<'_>, marks: &mut Marks) {
        self.creature.world(desk, marks);
        self.event.world(desk, marks);
        self.ghost.world(marks);
        self.slice.world(desk, marks);
        self.edges.world(desk, marks);
        self.join.world(desk, marks);
    }
}

/// No tool has the selection's place: its label may name it.
pub(super) fn selection_free(desk: &Desk<'_>) -> bool {
    objects(desk) && !editing_mesh(desk) && desk.cinematics.point.is_none()
}

/// The marks an armed tool works on.
pub(super) fn focus(desk: &Desk<'_>, focus: &mut picture_marks::Focus) {
    if desk.place_tools.scatter.armed {
        focus.kinds.insert(desk.place_tools.scatter.item.block);
    }
}

/// The picture takes the keys when it is clicked, and what is dropped on
/// it. A tag dragged from the Browser is placed where the cursor meets the
/// level (`app::interact`); off the level it has nowhere to go.
pub(super) fn begin(ui: &Ui, stage: &dyn Stage, over: &Over<'_>, actions: &mut Vec<StageAction>) {
    // A click on the picture gives this window the keys: the placement
    // edits follow the viewport's focus, not only the mouse.
    crate::ui::interact::viewport(ui);
    let (origin, size) = (over.origin, over.size);
    let dropped = crate::ui::interact::dropped(
        ui,
        |p| {
            if !matches!(p, Payload::Tag(_)) {
                return None;
            }
            let m = ui.io().mouse_pos();
            let uv = [(m[0] - origin[0]) / size[0], (m[1] - origin[1]) / size[1]];
            let ray = over.camera.ray(uv[0], uv[1], size[0] / size[1].max(1.0));
            let at = stage
                .desk()
                .session
                .surface_hit_visible(&ray, stage.desk().layers)
                .unwrap_or([f32::NAN; 3]);
            // A shader changes the material of the faces under the
            // pointer (Alt: the flat area only), not a place.
            if p.is_shader() {
                return Some(Target::Surface {
                    origin: ray.origin,
                    dir: ray.dir,
                    narrow: ui.io().key_alt(),
                });
            }
            Some(Target::Viewport { at })
        },
        |p, t| match t {
            Target::Viewport { at } if at[0].is_nan() => {
                Err("the cursor is off the level: drop it on a surface".into())
            }
            _ => stage.drop_check(p, t),
        },
    );
    // Off the level nothing is placed and nothing is logged.
    actions.extend(
        dropped
            .filter(|(_, t)| !matches!(t, Target::Viewport { at } if at[0].is_nan()))
            .map(|(payload, target)| StageAction::Drop { payload, target }),
    );
}

/// The tools' overlays that stand under the placements' captions. The
/// cinematics' are left out while the Camera tool has the level's `cameras`.
pub(super) fn under(ui: &Ui, desk: &Desk<'_>, over: &Over<'_>, cameras: bool) {
    let (camera, rect, by_game) = (over.camera, over.rect(), over.by_game);
    if !cameras {
        cinematics::overlay(ui, desk, camera, rect, by_game);
    }
    camera_track::overlay(ui, camera, rect, by_game);
    decals::overlay(ui, desk, camera, rect, by_game);
    readiness::overlay(ui, desk, camera, rect, by_game);
    round_marks::overlay(ui, desk, camera, rect, by_game);
    apart_marks::overlay(ui, desk, camera, rect, by_game);
    spots_overlay::overlay(ui, desk, camera, rect, by_game);
    encounters::overlay(ui, desk, camera, rect, by_game);
    creatures::overlay(ui, desk, camera, rect);
    game_setup::overlay(ui, desk, camera, rect, by_game);
}

/// A camera setup's frustum is under the pointer: a click goes to its shot
/// (`cinematics::setup_pick`).
pub(super) fn setup_pick(ui: &Ui, desk: &Desk<'_>, over: &Over<'_>, live: bool, actions: &mut Vec<StageAction>) -> bool {
    cinematics::setup_pick(ui, desk, over.camera, over.rect(), live, actions)
}

/// A double-click on nothing of the level. On the clouds it is the one
/// click that opens their editor.
pub(super) fn focus_sky(stage: &mut dyn Stage, ray: &geometry::Ray) {
    let clouds = stage.sky().is_some_and(|sky| sky.has_clouds());
    if sky_pick::open_sky_pick(ray.dir, clouds) == SkyPick::Clouds
        && let Some(sky) = stage.sky_mut()
    {
        sky.open_clouds();
    }
}

/// What a plain click on the viewport does past Studio's own picks, which
/// put `actions[before..]` there.
pub(super) fn after_pick(stage: &mut dyn Stage, pointer: &Pointer, skip: usize, actions: &mut Vec<StageAction>, before: usize) {
    // Nothing of Studio's own under a plain click: what the game drew
    // there, the paired game's `world.pick` (viewport/world_pick.rs).
    world_pick::click(stage, pointer, skip, actions, before);
    // A plain click that picks nothing and meets no shown surface is on
    // open sky: it picks the sky, or the clouds high up, for the
    // inspector's Sky panels, and clears the selection as a click on empty
    // space does. Any other click lets go of a sky pick
    // (docs/apps/studio/light-lens.md, "Sky, clouds and sun in the
    // viewport").
    let sky = matches!(&actions[before..], [StageAction::Select(None)])
        && stage.desk().session.surface_hit_visible(&pointer.ray, stage.desk().layers).is_none();
    // Quietly: no tool, tab or pane changes with it. The clouds' pane
    // opens from the Sky tool's list or a double-click on the clouds.
    if let Some(state) = stage.sky_mut() {
        let pick = sky.then(|| sky_pick::open_sky_pick(pointer.ray.dir, state.has_clouds()));
        state.pick(pick);
    }
}

impl ViewportView {
    /// The tools' overlays, panels and handles over the captions, each
    /// running its own pointer: whether the pointer is over one, and
    /// whether one is held. `free` is a pointer on the picture and off the
    /// gizmo.
    pub(super) fn run_tools(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        gpu: &mut Gpu<'_>,
        over: &Over<'_>,
        free: bool,
    ) -> (bool, bool) {
        let Over { camera, origin, size, by_game } = *over;
        // What is not placed yet, under every handle.
        let over_actor = self.ghosts(ui, stage, gpu, over, free);
        let creature_hover = free && !over_actor && !self.tool_armed() && !ui.io().key_alt();
        self.tools.creature.outline(ui, &stage.desk(), over, creature_hover, self.picture_marks.depth());
        // The sculpt brush, while Modeling's brush is on.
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

    /// The pointer moved to `uv`, along `ray`. `free` says nothing of the
    /// level's own is under it.
    pub(super) fn hover_rest(
        &mut self,
        stage: &mut dyn Stage,
        ray: &geometry::Ray,
        linked: &BTreeSet<(BlockKind, usize)>,
        uv: [f32; 2],
        free: bool,
    ) {
        // Open sky: what a plain click would pick there, in the objects
        // mode with no tool armed (docs/apps/studio/light-lens.md, "Sky,
        // clouds and sun in the viewport").
        let selects = free
            && objects(&stage.desk())
            && !bsp_area::bsp_tab(&stage.desk())
            && !self.tool_armed()
            && !stage.forge_armed()
            && !editing_mesh(&stage.desk());
        let structure = if selects {
            let mut actions = Vec::new();
            super::pick_click(&stage.desk(), stage.live(), ray, false, 0, linked, Some(self.picture_marks.projected()), &mut actions);
            match actions.as_slice() {
                [StageAction::SelectStructure(id)] => *id,
                _ => None,
            }
        } else {
            None
        };
        if self.tools.structure_hover != structure {
            self.tools.structure_hover = structure;
            crate::perf::keep_drawing("structure hover");
        }
        // With the Slice tool a click is the cut's, and with Join a side's.
        let selects = selects && structure.is_none() && !self.tools.slice.on && !self.tools.join.on;
        let sky = (selects && open_sky(&stage.desk(), stage.live(), ray, linked, Some(self.picture_marks.projected())))
            .then(|| sky_pick::open_sky_pick(ray.dir, stage.sky().is_some_and(|sky| sky.has_clouds())));
        if self.tools.sky_hover != sky {
            self.tools.sky_hover = sky;
            crate::perf::keep_drawing("sky hover");
        }
        // Anything else drawn there: the paired game's `world.pick`
        // (viewport/world_pick.rs).
        if let Some(live) = stage.live_mut() {
            live.hover(selects.then_some(uv));
        }
    }

    /// The open sky's hover, a thin rule along the picture's edge and what
    /// a click there edits; and the game's record under the pointer, with
    /// the World pick. `live` is a pointer that would pick.
    pub(super) fn hover_marks(&mut self, ui: &Ui, stage: &mut dyn Stage, over: &Over<'_>, uv: [f32; 2], live: bool) {
        let (origin, size) = (over.origin, over.size);
        if let Some(pick) = self.tools.sky_hover.filter(|_| live)
            && !stage.live().is_some_and(|live| live.covered_at(uv))
        {
            let paint = crate::theme::paint();
            paint
                .add_rect([origin[0] + 0.5, origin[1] + 0.5], [origin[0] + size[0] - 0.5, origin[1] + size[1] - 0.5], crate::theme::BOX_HOVER)
                .thickness(1.0)
                .build();
            crate::ui::kit::tips::now(ui, sky_pick::hover_text(pick));
        }
        let depth = Some(self.picture_marks.depth());
        let structure = self.tools.structure_hover.filter(|_| live);
        structures::outlines(&mut self.tools.structure_outlines, ui, &stage.desk(), over, structure, self.tools.slice.on, depth);
        world_pick::overlay(&mut self.tools.world_pick_outlines, ui, stage, over, uv, live && structure.is_none(), depth);
    }

    /// The tool in hand takes the pointer. `free` is a pointer on the
    /// picture and off every handle.
    pub(super) fn tool_takes(&mut self, ui: &Ui, stage: &mut dyn Stage, pointer: &Pointer, press: Press, free: bool, size: [f32; 2]) -> bool {
        // The Path tool, except from a tool armed for one click
        // (viewport/path_tool.rs).
        if !self.tool_armed() && path_tool::input(ui, &mut stage.desk_mut(), pointer, press, free, size, &mut self.path_trim) {
            return true;
        }
        // A click that places editor text is no tool's.
        if self.placing_text.is_some() {
            return false;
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
        let open = free && self.tools.sky_hover.is_some();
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

    /// The handles of a tool that has the gizmo's place over the World: a
    /// placement selected under it gets none while the tool shows its own.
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
        if let Some(r) = self.camera_track_gizmo(ui, stage, camera, origin, size, view, proj) {
            return Some(r);
        }
        // A package cinematic's points and flags, when one is shown.
        if let Some(r) = self.authored_gizmo(ui, stage, camera, origin, size, view, proj) {
            return Some(r);
        }
        // The Cinematics panel's picked camera point.
        if let Some(r) = self.camera_point_gizmo(ui, stage, origin, size, view, proj) {
            return Some(r);
        }
        // The Lighting tool's placement, while Move is on.
        if let Some(r) = self.lighting_gizmo(ui, stage, origin, size, view, proj) {
            return Some(r);
        }
        // The Creature tool's selected flock, or a place of one.
        if let Some(r) = self.creature_gizmo(ui, stage, origin, size, view, proj) {
            return Some(r);
        }
        // The Squad tool's selected spawn or firing position.
        self.encounter_gizmo(ui, stage, origin, size, view, proj)
    }
}
