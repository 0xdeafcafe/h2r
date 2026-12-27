//! The tools with documents of their own, as the viewport runs them: the
//! block-out, the ground, water, paths, the level's geometry, encounters,
//! cinematics, the sky and what the game answers under the pointer.
//! [`super::ViewportView`] calls each of these at one place of its frame,
//! so a build without the tools (`viewport/no_tools.rs`) leaves this file
//! out and nothing else (docs/apps/studio-web/viewport-desk.md, "The
//! tools").
use std::collections::BTreeSet;

use dear_imgui_rs::{MouseButton, Ui};
use dear_imguizmo::{GizmoUi, GuizmoExt, Mode, Operation};
use scenario_edit::{BlockKind, geometry};

use super::desk::Desk;
use super::stage::Stage;
use super::tools::{Pointer, Press};
use super::world_marks::{Marks, physics_trail};
use super::{
    GizmoAt, GizmoOp, GizmoSurface, Gpu, Over, Snap, StageAction, ViewportView, blockout, bsp_area, bsp_whole, building_tool,
    camera_track, cinematics, creatures, daylight, decals, encounters, event_tool, fog_tool, game_setup, ghost, gizmo_look, gizmo_snap, light_tool, mesh_tool, mist_tool, open_sky, path_tool,
    picture_marks, place_tools, pool_tool, readiness, round_marks, sculpt, sky_tool, spots_overlay, structures, terrain_tool, volume_gizmo_operation, water_tool, world_pick,
};
use crate::app::bsp_areas::{AreaAction, AreaMode};
use crate::app::bsp_edit::BspAction;
use crate::app::bsp_whole::{WholeAction, WholeShape};
use crate::app::environment::SkyPick;
use crate::app::interact::{Payload, Target};
use crate::app::mesh_tool as app_mesh;
use crate::app::modeling::ModelAction;
use crate::app::sky_pick;

/// The merge key of a component gizmo drag's steps
/// (`ModelAction::Apply`'s `merge`): one drag is one undo step.
const MESH_GIZMO_MERGE: u64 = 0x6d65_7368_6769_7a6d;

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
    /// The open sky under the pointer (the sky, or the clouds high up), as
    /// a click there would pick it ([`open_sky`], `app::sky_pick`).
    sky_hover: Option<SkyPick>,
    /// The time-of-day bar and the sun's handle.
    daylight: daylight::Daylight,
    /// Leave the time-of-day bar and the sun's handle out: the Cinematics
    /// stage, where the script lights the scene and the picture sits on the
    /// transport (docs/apps/studio/cinematics.md, "The screen").
    pub(crate) no_daylight: bool,
    /// The Event tool's press ([`event_tool`]).
    pub(crate) event: event_tool::EventInput,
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
        self.event.drawing() || self.building.dragging() || self.squad.dragging() || self.creature.under_way() || self.sky.dragging() || self.whole.under_way()
    }

    /// The tool in hand works on the trigger volumes: none is left out.
    pub(super) fn on_volumes(&self) -> bool {
        self.event.on
    }

    /// Every tool's marks in world space.
    pub(super) fn world(&self, desk: &Desk<'_>, frame: usize, marks: &mut Marks) {
        cinematics::world(desk, marks);
        camera_track::world(marks);
        decals::world(desk, marks);
        readiness::world(desk, marks);
        round_marks::world(desk, marks);
        spots_overlay::world(desk, marks);
        encounters::world(desk, marks);
        self.creature.world(desk, marks);
        self.event.world(desk, marks);
        game_setup::world(desk, marks);
        place_tools::world(desk, marks);
        self.ghost.world(marks);
        water_tool::world(desk, marks);
        terrain_tool::world(desk, marks);
        self.building.world(desk, marks);
        path_tool::world(desk, marks);
        blockout::world(desk, marks);
        bsp_area::world(desk, frame, marks);
        mesh_tool::world(desk, &self.mesh, marks);
        structures::world(desk, marks);
        physics_trail(desk.physics_lab, desk.session.map_name(), frame, marks);
    }
}

/// The pointer is for the placements, not the level's areas.
pub(super) fn objects(desk: &Desk<'_>) -> bool {
    desk.areas.mode == AreaMode::Objects
}

/// A mesh is in edit mode: the pointer is for its elements.
pub(super) fn editing_mesh(desk: &Desk<'_>) -> bool {
    mesh_tool::mesh_target(desk.modeling).is_some()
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

/// The tools' overlays that stand under the placements' captions.
pub(super) fn under(ui: &Ui, desk: &Desk<'_>, over: &Over<'_>) {
    let (camera, rect, by_game) = (over.camera, over.rect(), over.by_game);
    cinematics::overlay(ui, desk, camera, rect, by_game);
    camera_track::overlay(ui, camera, rect, by_game);
    decals::overlay(ui, desk, camera, rect, by_game);
    readiness::overlay(ui, desk, camera, rect, by_game);
    round_marks::overlay(ui, desk, camera, rect, by_game);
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

/// What edits the level's area under `ray`, where there is one.
pub(super) fn area_at(stage: &mut dyn Stage, ray: &geometry::Ray) -> Option<StageAction> {
    let target = stage.desk_mut().area_at(ray)?;
    Some(StageAction::Area(AreaAction::Edit(target)))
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
    // Quietly: no tool, tab or editor changes with it. The Clouds editor
    // opens from Environment > Clouds or a double-click on the clouds.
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
        self.ghosts(ui, &*stage, gpu, over, free);
        // The sculpt brush, while Modeling's brush is on.
        let (over_brush, using_brush) = self.tools.sculpt.run(ui, stage, origin, size, camera);
        // The whole BSP: its selection gestures, drags and paint
        // (viewport/bsp_whole.rs).
        let (over_whole, using_whole) = self.tools.whole.run(ui, stage, origin, size, camera, free);
        // Edit mode's wire, selection and normals over the level.
        self.mesh_overlay(ui, &stage.desk(), GizmoSurface::Viewport, camera, origin, size, by_game);
        // The hovered and the selected BSP area, in the geometry mode.
        self.area_overlay(ui, &stage.desk(), camera, origin, size, by_game);
        // Block-out mode: the grid, the gauges and the Draft preview.
        let underlay = self.tools.underlay.sync(gpu, &stage.desk());
        blockout::overlay(ui, &stage.desk(), camera, origin, size, underlay, by_game);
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
        light_tool::overlay(ui, &*stage, camera, origin, size);
        // Ground's and Paint's ring, and the last hill's arrow.
        terrain_tool::overlay(ui, &stage.desk(), camera, origin, size, by_game);
        // The building in hand, and the arrows it is pulled by.
        self.tools.building.overlay(ui, &stage.desk(), camera, origin, size, by_game);
        // The Path tool's curves and points.
        path_tool::overlay(ui, &mut stage.desk_mut(), camera, origin, size, by_game);
        // The time-of-day bar along the foot and the sun's handle in the sky.
        let (over_day, using_day) =
            if self.tools.no_daylight { (false, false) } else { self.tools.daylight.run(ui, stage, origin, size, camera) };
        (over_brush || over_whole || over_day, using_brush || using_whole || using_day)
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
    pub(super) fn hover_marks(&self, ui: &Ui, stage: &mut dyn Stage, over: &Over<'_>, uv: [f32; 2], live: bool) {
        let (origin, size) = (over.origin, over.size);
        if let Some(pick) = self.tools.sky_hover.filter(|_| live)
            && !stage.live().is_some_and(|live| live.covered_at(uv))
        {
            let paint = crate::theme::paint();
            paint
                .add_rect([origin[0] + 0.5, origin[1] + 0.5], [origin[0] + size[0] - 0.5, origin[1] + size[1] - 0.5], crate::theme::BOX_HOVER)
                .thickness(1.0)
                .build();
            ui.tooltip_text(sky_pick::hover_text(pick));
        }
        world_pick::overlay(ui, stage, over.camera, origin, size, uv, live);
    }

    /// The tool in hand takes the pointer. `free` is a pointer on the
    /// picture and off every handle.
    pub(super) fn tool_takes(&mut self, ui: &Ui, stage: &mut dyn Stage, pointer: &Pointer, press: Press, free: bool, size: [f32; 2]) -> bool {
        // The Path tool, except from a tool armed for one click
        // (viewport/path_tool.rs).
        if !self.tool_armed() && path_tool::input(ui, &mut stage.desk_mut(), pointer, press, free, size) {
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

    /// The gizmo on what is selected with the Creature tool
    /// (docs/apps/studio/creatures.md): it moves, turns and sizes a flock's
    /// area, moves a place, and turns where they come from. A whole drag is
    /// one undo step.
    fn creature_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        use crate::app::CreatureAction;
        let handle = creatures::handle(&stage.desk())?;
        let mut model = handle.matrix()?;
        let start = model;
        let gizmo = ui.guizmo();
        gizmo.set_drawlist_window();
        gizmo.set_rect(origin[0], origin[1], size[0], size[1]);
        gizmo.set_orthographic(false);
        let slot = GizmoSurface::Viewport.index();
        gizmo_look::begin(&gizmo, size, self.handle[slot]);
        let kind = handle.op(self.op);
        let op = match (&handle, kind) {
            (creatures::Handle::Place(..), GizmoOp::Rotate) => Operation::ROTATE_Z,
            _ => volume_gizmo_operation(kind),
        };
        let mode = if self.local || kind == GizmoOp::Scale { Mode::Local } else { Mode::World };
        let snap = self.snap_now(ui);
        let mut config = gizmo.manipulate_config(view, proj, &mut model).operation(op).mode(mode);
        if let Some(snap) = gizmo_snap(kind, &snap) {
            config = config.snap(snap);
        }
        let changed = config.build();
        let r = (gizmo.is_over(), gizmo.is_using());
        let at = GizmoAt {
            surface: GizmoSurface::Viewport,
            camera: *stage.desk().session.camera(),
            origin,
            size,
            aspect: size[0] / size[1].max(1.0),
        };
        self.decorate(ui, &gizmo, &at, &start, &model, op, &snap);
        if !r.1 {
            self.drag[slot] = None;
        }
        if changed {
            let action = handle.dragged(stage.desk().session.flocks(), kind, &model);
            if let Some(action) = action {
                stage.dispatch(action);
                self.tools.creature.handles = true;
            }
        }
        // Its own drag only: the pane and the pointer drag too.
        if !r.1 && std::mem::take(&mut self.tools.creature.handles) {
            stage.dispatch(StageAction::Creature(CreatureAction::EndGesture));
        }
        Some(r)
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

    /// The gizmo on the camera point picked in the Cinematics panel
    /// (docs/apps/studio/cinematics.md, slice 2): the shared camera-keys
    /// gizmo ([`camera_keys`]) moves or turns the point, a whole drag as one
    /// undo step, written to the paired game when the drag ends.
    fn camera_point_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        // A package cinematic's own points take the gizmo ([`Self::authored_gizmo`]).
        if stage.desk().cinematics.shown_authored().is_some() {
            return None;
        }
        let index = stage.desk().cinematics.point?;
        if stage.desk().cinematics.hide_points {
            return None;
        }
        let before = stage.desk().cinematics.level()?.points.get(index)?.clone();
        let key = cinematics::PointKey { index, before, op: self.op };
        Some(self.camera_key_gizmo(ui, stage, &key, self.op, origin, size, view, proj))
    }
    /// The gizmo on the spawn or firing position selected with the Squad
    /// tool (docs/apps/studio/encounters.md): it moves either and turns a
    /// spawn, a whole drag as one undo step.
    fn encounter_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        use crate::app::EncounterAction;
        use scenario_edit::encounters::{self as enc, Target, Val};
        let target = stage.desk().encounter_in_hand()?;
        let raw = stage.desk().session.encounters()?.now.raw(target)?;
        let (position, yaw, turns) = match target {
            Target::Start(..) => (enc::start_position(raw), enc::start_facing(raw)[0], true),
            Target::Position(..) => (enc::position_at(raw), 0.0, false),
            _ => return None,
        };
        let mut model = encounters::matrix(position, yaw);
        let start = model;
        let gizmo = ui.guizmo();
        gizmo.set_drawlist_window();
        gizmo.set_rect(origin[0], origin[1], size[0], size[1]);
        gizmo.set_orthographic(false);
        let slot = GizmoSurface::Viewport.index();
        gizmo_look::begin(&gizmo, size, self.handle[slot]);
        // A firing position has no facing: the gizmo moves it under Rotate too.
        let kind = if self.op == GizmoOp::Rotate && turns { GizmoOp::Rotate } else { GizmoOp::Translate };
        let op = match kind {
            GizmoOp::Rotate => Operation::ROTATE_Z,
            _ => Operation::TRANSLATE,
        };
        let mode = if self.local { Mode::Local } else { Mode::World };
        let snap = self.snap_now(ui);
        let mut config = gizmo.manipulate_config(view, proj, &mut model).operation(op).mode(mode);
        if let Some(snap) = gizmo_snap(kind, &snap) {
            config = config.snap(snap);
        }
        let changed = config.build();
        let r = (gizmo.is_over(), gizmo.is_using());
        let at = GizmoAt {
            surface: GizmoSurface::Viewport,
            camera: *stage.desk().session.camera(),
            origin,
            size,
            aspect: size[0] / size[1].max(1.0),
        };
        self.decorate(ui, &gizmo, &at, &start, &model, op, &snap);
        if !r.1 {
            self.drag[slot] = None;
        }
        if changed {
            let (at, facing) = encounters::moved(kind, position, yaw, &model);
            let fields = if turns && facing != yaw {
                vec![("facing".to_owned(), Val::Float(facing))]
            } else {
                vec![("position".to_owned(), Val::Vec3(at))]
            };
            stage.dispatch(StageAction::Encounter(EncounterAction::Gesture { target, fields }));
            self.tools.squad.handles = true;
        }
        // Its own drag only: the pane and the pointer drag too.
        if !r.1 && std::mem::take(&mut self.tools.squad.handles) {
            stage.dispatch(StageAction::Encounter(EncounterAction::EndGesture));
        }
        Some(r)
    }
}
