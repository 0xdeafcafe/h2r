//! The 3D viewport: the scenario crate's offscreen wgpu renderer
//! ([`scenario_edit::render::Viewport`]: the sky, the textured structure
//! BSP, the placed objects' models and a glyph per placement without one)
//! registered with `dear-imgui-wgpu` as an external texture and drawn as
//! an ImGui image, with picking (Ctrl/Cmd adds to the selection), the
//! game-editor camera of [`crate::camera`], an ImGuizmo move, rotate or
//! scale gizmo on the selection with grid and angle snapping, and placing
//! a new entry where the cursor meets the level.
pub(crate) mod area;
pub(crate) mod cinematics;
pub(crate) mod daylight;
mod decals;
pub(crate) mod encounters;
mod game_setup;
pub(crate) mod gameplay;
pub(crate) mod gizmo_look;
pub(crate) mod blockout;
pub(crate) mod blockout_textured;
pub(crate) mod bsp_area;
pub(crate) mod bsp_whole;
pub(crate) mod menus;
pub(crate) mod mirror;
pub(crate) mod modal;
pub(crate) mod nav;
pub(crate) mod placing;
pub(crate) mod place_tools;
pub(crate) mod scatter;
pub(crate) mod launch;
pub(crate) mod placements;
pub(crate) mod picture_marks;
pub(crate) mod playtest;
pub(crate) mod readiness;
mod spots_overlay;
pub(crate) mod mesh_tool;
pub(crate) mod sculpt;
pub(crate) mod tools;
mod paint;
pub(crate) mod level;
pub(crate) mod status_rows;
pub(crate) mod palette;

pub use tools::{Pointer, Press};

use std::collections::BTreeSet;
use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};
use dear_imgui_wgpu::{ExternalTextureId, WgpuRenderer};
use dear_imguizmo::{GizmoUi, GuizmoExt, Mode, MoveType, Operation};
use scenario_edit::gameplay_view::Projected;
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::render::{self, Viewport};
use scenario_edit::volumes::Frame;
use scenario_edit::{BlockKind, Session, geometry};

use crate::app::{Action, App};
use crate::camera;
use crate::play::select;

/// Draws the Textures tool's painted bitmaps in `vp`'s native level, as the
/// live viewport does (`view.snapshot` builds its own): how many textures
/// were written (docs/apps/studio/realtime-edits.md, R15).
pub(crate) fn follow_paint(vp: &mut Viewport, queue: &wgpu::Queue, app: &App) -> usize {
    paint::Painted::default().sync(vp, queue, app).written
}

/// The gizmo's operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoOp {
    Translate,
    Rotate,
    /// Uniform scale, for placements with a scale (objects); a trigger
    /// volume's box scales along each of its axes.
    Scale,
}

/// Snapping for gizmo drags and placing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    /// Moves go in steps of [`Self::grid_step`]; placing rounds x and y to
    /// the grid.
    pub grid: bool,
    pub grid_step: f32,
    /// Turns go in steps of [`Self::angle_step`] degrees.
    pub angle: bool,
    pub angle_step: f32,
}

impl Default for Snap {
    fn default() -> Self {
        Self {
            grid: false,
            grid_step: 0.5,
            angle: false,
            angle_step: 15.0,
        }
    }
}

/// The grid steps and angle steps the toolbar offers.
pub const GRID_STEPS: [f32; 5] = [0.1, 0.25, 0.5, 1.0, 2.0];
pub const ANGLE_STEPS: [f32; 4] = [5.0, 15.0, 45.0, 90.0];

/// `p` with x and y on the grid (z is left where the surface put it).
pub fn snap_to_grid(p: [f32; 3], step: f32) -> [f32; 3] {
    [gizmo_look::round_to(p[0], step), gizmo_look::round_to(p[1], step), p[2]]
}

/// What the gizmo moves the primary selection by when snapping: ImGuizmo's
/// snap per operation (a step for each axis, or degrees in x).
pub fn gizmo_snap(op: GizmoOp, snap: &Snap) -> Option<[f32; 3]> {
    match op {
        GizmoOp::Translate if snap.grid => Some([snap.grid_step; 3]),
        GizmoOp::Rotate if snap.angle => Some([snap.angle_step, 0.0, 0.0]),
        GizmoOp::Scale if snap.grid => Some([0.1; 3]),
        _ => None,
    }
}

/// The gizmo on a trigger volume: it moves, turns and stretches the box
/// along each axis.
pub fn volume_gizmo_operation(op: GizmoOp) -> Operation {
    match op {
        GizmoOp::Translate => Operation::TRANSLATE,
        GizmoOp::Rotate => Operation::ROTATE,
        GizmoOp::Scale => Operation::SCALE,
    }
}

/// The box the gizmo's matrix gives a volume that was `before`: a move
/// changes only the centre, a turn only the axes (about the centre), a
/// scale only the size (about the centre).
pub fn volume_gizmo_frame(op: GizmoOp, before: &Frame, model: &[f32; 16]) -> Option<Frame> {
    let moved = Frame::from_matrix(model)?;
    let (centre, [forward, _, up]) = (before.center()?, before.axes()?);
    match op {
        GizmoOp::Translate => Frame::around(moved.center()?, forward, up, before.size),
        GizmoOp::Rotate => Frame::around(centre, moved.forward, moved.up, before.size),
        GizmoOp::Scale => Frame::around(centre, forward, up, moved.size),
    }
}

/// What the gizmo operates for a selection: facing-only placements turn
/// about z, placements without a rotation or scale are moved instead.
pub fn gizmo_operation(op: GizmoOp, t: &scenario_edit::Transform, scalable: bool) -> Operation {
    match (op, t.rotation) {
        (GizmoOp::Translate, _) => Operation::TRANSLATE,
        (GizmoOp::Rotate, Some(scenario_edit::RotationField::Facing(_))) => Operation::ROTATE_Z,
        (GizmoOp::Rotate, Some(_)) => Operation::ROTATE,
        (GizmoOp::Rotate, None) => Operation::TRANSLATE,
        (GizmoOp::Scale, _) if scalable => Operation::SCALE_UNIFORM,
        (GizmoOp::Scale, _) => Operation::TRANSLATE,
    }
}

/// The edit a gizmo drag on a placement makes: `model` is the matrix
/// ImGuizmo moved, `operation` what it operated ([`gizmo_operation`]),
/// `t` the placement's transform before. A move never touches the
/// rotation and a turn never the position.
pub fn gizmo_action(op: GizmoOp, t: &scenario_edit::Transform, operation: Operation, model: &[f32; 16]) -> Action {
    if operation == Operation::SCALE_UNIFORM {
        let x = [model[0], model[1], model[2]];
        return Action::GestureScale(geometry::dot(x, x).sqrt());
    }
    let (pos, ypr) = geometry::decompose(model);
    let ypr = match t.rotation {
        _ if op != GizmoOp::Rotate => t.ypr(),
        Some(_) => ypr,
        None => [0.0; 3],
    };
    let position = if op == GizmoOp::Rotate { t.position } else { pos };
    Action::GestureSet { position, ypr }
}

/// The merge key of a component gizmo drag's steps
/// (`ModelAction::Apply`'s `merge`): one drag is one undo step.
const MESH_GIZMO_MERGE: u64 = 0x6d65_7368_6769_7a6d;

/// The pictures a gizmo is drawn over: Studio's viewport, and the Game
/// panel's picture of the game (docs/apps/studio/game-view.md, "Editing in
/// the panel").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoSurface {
    Viewport,
    Picture,
}

impl GizmoSurface {
    /// The surface's ImGuizmo id, so each keeps its own drag.
    fn id(self) -> &'static str {
        match self {
            Self::Viewport => "viewport gizmo",
            Self::Picture => "picture gizmo",
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// Where a gizmo is drawn: the surface, the camera its picture was drawn
/// from, and the picture's place in points.
struct GizmoAt {
    surface: GizmoSurface,
    camera: geometry::Camera,
    origin: [f32; 2],
    size: [f32; 2],
    aspect: f32,
}

/// A slide drag's start: each selected placement's height above its
/// ground, and where on the surface the pointer held the primary.
#[derive(Clone, Debug)]
struct SlideDrag {
    offsets: scenario_edit::session::SlideOffsets,
    grab: [f32; 2],
}

/// Which surfaces hold a gizmo drag, so one surface's frame does not end
/// the gesture another is dragging. A surface not drawn since the last
/// frame holds nothing.
#[derive(Debug, Default)]
struct GizmoHolds {
    held: [bool; 2],
    /// Drawn since the other surface last looked.
    drawn: [bool; 2],
}

impl GizmoHolds {
    fn begin(&mut self, surface: GizmoSurface) {
        let other = 1 - surface.index();
        if !self.drawn[other] {
            self.held[other] = false;
        }
        self.drawn[other] = false;
        self.drawn[surface.index()] = true;
    }

    fn set(&mut self, surface: GizmoSurface, using: bool) {
        self.held[surface.index()] = using;
    }

    fn any(&self) -> bool {
        self.held.iter().any(|h| *h)
    }
}

/// Whether a plain click along `ray` lands on open sky: no live object,
/// placement, volume, navigation pick or collision surface takes it and
/// no shown surface is under it. The viewport's click and hover and
/// `view.pick` ask this (`app::sky_pick` says which of the sky).
pub(crate) fn open_sky(
    app: &App,
    ray: &geometry::Ray,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
) -> bool {
    select::viewport_pick(app, ray).is_none()
        && matches!(pick_action(&app.session, ray, false, &app.layers, linked, projected), Some(Action::Select(None)))
        && app.session.surface_hit_visible(ray, &app.layers).is_none()
}

/// A left click at `ray`, on the viewport or the Game panel's picture:
/// the nearest live object or authored thing under the pointer that the
/// level does not hide; with `extend` (Ctrl/Cmd) it adds to or takes from
/// the selection. `skip` picks the thing that many behind it, wrapping
/// (Alt-click, or a click again on the same spot).
pub(crate) fn pick_click(
    app: &mut App,
    ray: &geometry::Ray,
    extend: bool,
    skip: usize,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
    actions: &mut Vec<Action>,
) {
    if extend || skip == 0 {
        if select_live_at(app, ray, linked, projected, extend, actions).is_some() {
            return;
        }
        if let Some(action) = pick_action(&app.session, ray, extend, &app.layers, linked, projected) {
            actions.push(action);
        }
        return;
    }
    // Cycling: the live object is the first of the things under the pointer.
    let live = clicked_live(app, ray, linked, projected);
    let stack = pick_stack(&app.session, ray, &app.layers, linked, projected);
    let n = usize::from(live.is_some()) + stack.len();
    if n == 0 {
        actions.push(Action::Select(None));
        return;
    }
    let mut at = skip % n;
    if let Some(hit) = live {
        if at == 0 {
            if let Some(action) = select::placement_action(app, hit, false) {
                actions.push(action);
            } else {
                select::apply_loose(app, hit);
            }
            return;
        }
        at -= 1;
    }
    actions.push(stack[at].clone());
}

/// Where the pointer is for [`ViewportView::camera_input`]: over the
/// picture or not, Alt held, a gizmo in use, the mouse in points, the ray
/// under it and the picture's height in points.
#[derive(Clone, Copy)]
pub(crate) struct CameraPointer {
    pub hovered: bool,
    pub alt: bool,
    pub using_gizmo: bool,
    pub mouse: [f32; 2],
    pub ray: scenario_edit::geometry::Ray,
    pub height: f32,
}

/// What the GPU side the viewport needs while the UI is built.
pub struct Gpu<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub renderer: &'a mut WgpuRenderer,
    /// The device's context, for the game's renderer on the same device
    /// (the World viewport's [`level::LevelView`]), the main window's in
    /// the popped-out Game window too. `None` draws no level.
    pub ctx: Option<&'a gfx::GfxContext>,
}

/// The viewport's GPU state and camera interaction.
pub struct ViewportView {
    vp: Option<Viewport>,
    texture: Option<ExternalTextureId>,
    world_rev: Option<u64>,
    /// The session's bake revision the native worlds were uploaded at
    /// (`Session::bake_rev`): a new bake uploads them again.
    bake_rev: Option<u64>,
    /// The tag document's revision the sun and fog last read.
    sky_rev: Option<u64>,
    /// The geometry session revision the native world last redrew.
    modeling_rev: Option<u64>,
    /// The painted bitmaps the native level has drawn (R15).
    painted: paint::Painted,
    native_models: Option<std::sync::Arc<scenario_edit::native_view::NativeModels>>,
    overlay_rev: Option<u64>,
    /// The block-out preview last uploaded: its revision and whether the mode shows it.
    blockout_rev: Option<(u64, bool)>,
    blockout_grid: Option<(u64, i32)>,
    /// The block-out's textured, Quick-lit preview, made off the frame; the
    /// Draft stands until it is ready (docs/apps/studio/blockout.md, "Lighting").
    pub(crate) blockout_textured: blockout_textured::Preview,
    /// The Plan bench draft's sketch, for the Plan layer.
    blockout_underlay: blockout::UnderlayTexture,
    placements: placements::Placements,
    /// The picture through the game's renderer ([`level`]).
    pub(crate) level: level::LevelView,
    level_inputs: level::Inputs,
    live_scene: mirror::SceneCache,
    pub op: GizmoOp,
    /// The editing mode's floating tool palette (`viewport::palette`).
    pub(crate) palette: palette::Palette,
    /// Gizmo axes follow the placement (local) or the world.
    pub local: bool,
    pub snap: Snap,
    /// The camera controls (fly speed, easing, glides).
    pub camera: camera::Controller,
    /// The map the camera controller last saw.
    camera_world: Option<u64>,
    /// Right mouse is held over the viewport: look around and WASD/QE fly.
    flying: bool,
    /// Alt + left drag orbits.
    orbiting: bool,
    panning: bool,
    /// The next left click in the viewport places a new entry of this
    /// block there (a copy of the entry, when given).
    pub placing: Option<(BlockKind, Option<usize>)>,
    /// The next left click places this ground label there, facing the way
    /// the camera looks (the AI and objectives group).
    pub placing_label: Option<scenario_edit::LabelKind>,
    /// The open world revision in which the next click places editor text.
    placing_text: Option<u64>,
    /// The next left drag on the level draws a trigger volume
    /// ([`tools::drawn_volume`]).
    pub drawing_volume: bool,
    /// The drawn volume's first corner, and the surface it was pressed on.
    volume_from: Option<(GizmoSurface, [f32; 3])>,
    hovered: bool,
    /// The ray of the last click that picked, and how many things behind
    /// the first it took: a click again on the same spot takes the next.
    cycle: Option<(geometry::Ray, usize)>,
    /// Alt went down at this point: released in place it cycles the pick.
    alt_press: Option<[f32; 2]>,
    /// The next pick is an Alt-click: it takes the next thing behind.
    cycle_next: bool,
    /// The placement or volume under the pointer, and where the pointer
    /// was when it was found (docs/apps/studio/view-gameplay-objects.md, "The states").
    hover: Option<scenario_edit::gameplay_view::Target>,
    hover_at: Option<[f32; 2]>,
    /// The open sky under the pointer (the sky, or the clouds high up), as
    /// a click there would pick it ([`open_sky`], `app::sky_pick`).
    sky_hover: Option<crate::app::environment::SkyPick>,
    /// A grab, rotate or scale of the selection in progress
    /// ([`modal`]): it has the keyboard and the mouse.
    pub(crate) modal: Option<modal::Modal>,
    /// The add and pie menus and the More lists the keys open
    /// ([`menus`], `ui::viewport_menus`).
    pub(crate) menus: menus::Menus,
    /// The handles on the selected flag's area.
    area: area::AreaHandles,
    /// The sculpt brush over the target in edit mode.
    sculpt: sculpt::SculptBrush,
    /// The whole BSP's pointer, keys and overlay (viewport/bsp_whole.rs).
    pub(crate) whole: bsp_whole::WholeInput,
    /// Edit mode's pointer, hover and gizmo drag.
    mesh: mesh_tool::MeshInput,
    /// Where the last frame showed the image: origin and size in points.
    shown: Option<[f32; 4]>,
    /// Which of the viewport and the Game panel's picture hold a drag.
    holds: GizmoHolds,
    /// Each surface's gizmo drag: where it started, for the readout.
    drag: [Option<gizmo_look::Drag>; 2],
    /// Each surface's slide drag in progress: the heights to keep and
    /// where the object was held ([`Self::slide_step`]).
    slide_drag: [Option<SlideDrag>; 2],
    /// Each surface's handle under the pointer last frame (or dragged):
    /// it draws in its axis colour lifted toward white.
    handle: [MoveType; 2],
    /// The viewport gizmo's screen disc this frame (centre, radius).
    gizmo_disc: Option<([f32; 2], f32)>,
    /// The selection's label this frame (x0, y0, x1, y1) and its text.
    selection_chip: Option<([f32; 4], String)>,
    /// The placements' captions over the game's picture.
    picture_marks: picture_marks::PictureMarks,
    /// The time-of-day bar and the sun's handle.
    daylight: daylight::Daylight,
    /// The time of day the picture previews, as last reckoned by [`Self::draw`].
    day: Option<crate::app::environment::Preview>,
}

impl Default for ViewportView {
    fn default() -> Self {
        Self::new()
    }
}

impl ViewportView {
    pub fn new() -> Self {
        Self {
            vp: None,
            texture: None,
            world_rev: None,
            bake_rev: None,
            sky_rev: None,
            modeling_rev: None,
            painted: Default::default(),
            native_models: None,
            overlay_rev: None,
            blockout_rev: None,
            blockout_grid: None,
            blockout_textured: Default::default(),
            level: Default::default(),
            level_inputs: Default::default(),
            blockout_underlay: Default::default(),
            placements: Default::default(),
            live_scene: Default::default(),
            op: GizmoOp::Translate,
            palette: palette::Palette::default(),
            local: false,
            snap: Snap::default(),
            camera: camera::Controller::new(),
            camera_world: None,
            flying: false,
            orbiting: false,
            panning: false,
            placing: None,
            placing_label: None,
            placing_text: None,
            drawing_volume: false,
            volume_from: None,
            hovered: false,
            cycle: None,
            alt_press: None,
            cycle_next: false,
            hover: None,
            hover_at: None,
            sky_hover: None,
            modal: None,
            menus: Default::default(),
            area: Default::default(),
            sculpt: Default::default(),
            whole: Default::default(),
            mesh: Default::default(),
            shown: None,
            holds: GizmoHolds::default(),
            drag: [None; 2],
            slide_drag: [None, None],
            handle: [MoveType::NONE; 2],
            gizmo_disc: None,
            selection_chip: None,
            picture_marks: Default::default(),
            daylight: Default::default(),
            day: None,
        }
    }

    /// Where the last frame showed the viewport (origin and size in
    /// points), and its render target: the headless tests compare the two.
    pub fn shown(&self) -> Option<([f32; 4], &wgpu::Texture)> {
        Some((self.shown?, self.vp.as_ref()?.color_texture()?))
    }

    pub fn hovered(&self) -> bool {
        self.hovered
    }

    /// Whether the camera has the mouse (keyboard shortcuts then fly).
    pub fn looking(&self) -> bool {
        self.flying
    }

    /// Whether the uploaded map has a sky model.
    pub fn has_sky(&self) -> bool {
        self.vp.as_ref().is_some_and(Viewport::has_sky)
    }

    pub(crate) fn hide_surface(&mut self) {
        self.hovered = false;
        self.flying = false;
        self.orbiting = false;
        self.panning = false;
        self.shown = None;
    }

    /// Render the editor world at a sampled game camera, with no tool input.
    pub(crate) fn comparison_texture(
        &mut self,
        gpu: &mut Gpu<'_>,
        app: &App,
        camera: &geometry::Camera,
        size_px: [u32; 2],
    ) -> Option<TextureId> {
        let (live, changed) = self.live_scene.shown(app);
        self.prepare(gpu, app, &live, changed, camera, size_px)
    }

    /// Render the scene at `size_px` and return the ImGui texture showing it.
    fn prepare(
        &mut self,
        gpu: &mut Gpu<'_>,
        app: &App,
        live: &mirror::Scene,
        live_changed: bool,
        camera: &geometry::Camera,
        size_px: [u32; 2],
    ) -> Option<TextureId> {
        let vp = self.vp.get_or_insert_with(|| Viewport::antialiased(gpu.device, gpu.queue));
        let session = &app.session;
        // The map's textured world and models when it has them (built once
        // per map and kept on the GPU until another map opens), else the
        // grey world and glyphs.
        let world_changed = self.world_rev != Some(session.world_rev());
        if world_changed {
            match session.scene() {
                Some(scene) => vp.set_scene(gpu.device, gpu.queue, scene),
                // No level geometry of the editor's own: the level is the
                // game renderer's (docs/apps/studio/frame.md, "One World").
                None => vp.set_world(gpu.device, &[]),
            }
            // The level itself through the native renderer, when its BSPs
            // loaded (docs/apps/studio/editor.md).
            let native = session.native_world().map_or(&[][..], |n| n.as_slice());
            vp.set_native(gpu.device, gpu.queue, native);
            self.world_rev = Some(session.world_rev());
            self.bake_rev = Some(session.bake_rev());
            self.painted.reset();
        } else if self.bake_rev != Some(session.bake_rev()) {
            // A background bake's bundle and live bounce arrived: the
            // worlds bind them as the game's reload does, and a world that
            // drew the no-bake path fades to the bounce (`nobake::Fade`).
            let native = session.native_world().map_or(&[][..], |n| n.as_slice());
            vp.set_native(gpu.device, gpu.queue, native);
            self.bake_rev = Some(session.bake_rev());
        }
        // The sky tag's sun and fog, as the document has them: a sun
        // direction written in the field panel moves the viewport's sun
        // on this frame (docs/apps/studio/live-editors.md, "Sky and fog").
        if world_changed || self.sky_rev != Some(app.tags.rev()) {
            crate::ui::sky::apply(vp, session.scene().map(|s| &s.atmosphere), &app.tags);
            self.sky_rev = Some(app.tags.rev());
        }
        // The time of day, sun and cloud cover the map's environment draft
        // has (docs/apps/studio/light-lens.md, "Studio's preview").
        vp.set_day(self.day.map(|d| render::DayLight {
            to_light: d.to_light,
            light: d.light,
            tag_to_sun: d.tag,
            ambient: d.ambient,
            sky: d.sky,
        }));
        // The Modeling tool's in-place edits, redrawn over the sections
        // they came from (docs/tools/mesh-edit/modeling.md, "Interfaces").
        if world_changed || self.modeling_rev != Some(app.modeling_rev()) {
            for p in app.modeling_previews() {
                for d in &p.drawn {
                    let owner = match *d {
                        geometry_edit::Drawn::Cluster(i) => render::SectionOwner::Cluster(i),
                        geometry_edit::Drawn::Instance(i) => render::SectionOwner::Instance(i),
                    };
                    vp.set_native_section(gpu.queue, p.bsp, owner, &p.positions, None, Some(&p.uvs));
                }
            }
            self.modeling_rev = Some(app.modeling_rev());
        }
        // The Lighting look: the same upload, drawn in the look's debug
        // mode by the game's renderer (nothing is uploaded again).
        if vp.lighting() != app.lighting {
            vp.set_lighting(app.lighting);
        }
        // Render draws the game's frame alone; Edit the editor's glyphs,
        // brushes and overlays over it.
        vp.set_overlays(app.world_view.overlays());
        // The Textures tool's painted pixels, drawn over the base maps the
        // upload made (docs/apps/studio/realtime-edits.md, R15). Dropped edits
        // upload the level again from the map as saved, on the next frame.
        if self.painted.sync(vp, gpu.queue, app).reload {
            self.world_rev = None;
        }
        // Its placed objects too, again whenever the session reads a new
        // tag's model; the scene draws only those with no native model.
        let models = session.native_models();
        let models_changed = world_changed
            || match (&self.native_models, models) {
                (Some(a), Some(b)) => !std::sync::Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            };
        if models_changed {
            let upload = models.cloned().unwrap_or_default();
            vp.set_native_models(gpu.device, gpu.queue, upload);
            self.native_models = models.cloned();
        }
        if self.placements.sync(
            vp, gpu.device, gpu.queue, app, &live.linked, camera, size_px, self.hover, models_changed,
        ) {
            self.hover_at = None;
        }
        if world_changed || live_changed {
            vp.set_live_instances(gpu.device, gpu.queue, session.source(), &live.instances);
        }
        if self.overlay_rev != Some(app.overlay_rev()) {
            upload_overlays(vp, gpu.device, app);
            self.overlay_rev = Some(app.overlay_rev());
        }
        // Block-out mode's Draft: the built brushes, drawn by this renderer
        // at once; the textured preview with Quick light is made off the
        // frame and takes the Draft's faces when it is ready.
        let blockout_rev = (app.blockout.preview_rev(), app.blockout.on);
        if self.blockout_rev != Some(blockout_rev) {
            blockout::upload(vp, gpu.device, &app.blockout, true);
            vp.set_brushed(gpu.device, gpu.queue, None);
            self.blockout_textured.clear();
            if let Some(built) = app.blockout.preview.built.clone().filter(|_| blockout_rev.1) {
                let base = app
                    .blockout
                    .doc()
                    .map(|d| d.base.clone())
                    .filter(|b| !b.is_empty())
                    .or_else(|| starter_map::Template::builtin().ok().map(|t| t.multiplayer.base))
                    .unwrap_or_default();
                let looks = blockout_textured::Looks::Disc(blockout_textured::Sources::of(app, &base));
                let mood = app.blockout.doc().and_then(|d| d.mood.clone());
                self.blockout_textured.start(blockout_rev.0, built, looks, mood);
            }
            self.blockout_rev = Some(blockout_rev);
        }
        self.blockout_textured.poll();
        if let Some((rev, done)) = self.blockout_textured.take()
            && rev == app.blockout.preview_rev()
        {
            vp.set_brushed(gpu.device, gpu.queue, Some(&done.scene));
            blockout::upload(vp, gpu.device, &app.blockout, false);
            self.blockout_textured.shown = Some(done.report);
        }
        let doc = app.blockout.doc().filter(|_| app.blockout.on);
        let grid = doc.map(|doc| (blockout_rev.0, blockout::grid_stride(doc, camera, size_px[1])));
        if self.blockout_grid != grid {
            let lines = doc.zip(grid).map_or_else(Vec::new, |(doc, (_, stride))| blockout::grid_lines(doc, stride));
            vp.set_construction_grid(gpu.device, &lines);
            self.blockout_grid = grid;
        }
        // The level through the game's renderer on the UI's device; the
        // edit view's glyphs and overlays and the edge smoothing go over it.
        // With no native world (or no device context) no level is drawn.
        let based = gpu
            .ctx
            .filter(|_| level::LevelView::applies(vp))
            .and_then(|ctx| self.level.draw(ctx, session, vp, &app.layers, &self.level_inputs, camera, size_px, session.collision()));
        let resized = match based {
            Some(b) => {
                let base = render::HostedBase { colour: &b.colour, depth: &b.depth, size: [b.size.0, b.size.1] };
                vp.render_over(gpu.device, gpu.queue, camera, size_px, Some(&base))
            }
            None => vp.render(gpu.device, gpu.queue, camera, size_px),
        };
        self.placements.record_frame(app, vp);
        let view = vp.ui_view()?;
        match self.texture {
            Some(id) if resized => {
                if let Err(e) = gpu.renderer.update_external_texture(id, view) {
                    eprintln!("viewport texture: {e}");
                }
            }
            Some(_) => {}
            None => match gpu.renderer.register_external_texture(view) {
                Ok(id) => self.texture = Some(id),
                Err(e) => {
                    eprintln!("viewport texture: {e}");
                    return None;
                }
            },
        }
        self.texture.map(|t| t.texture_id())
    }

    /// Draw the viewport into the current window's remaining space and
    /// handle its input. Returns the actions it asks for.
    pub fn draw(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, cancel: bool, actions: &mut Vec<Action>) {
        app.sync_map_text();
        // The picture is the content region left, exactly: a window that
        // cannot scroll then has no content past its edge. Overlays draw on
        // the window's draw list and add no items.
        let avail = ui.content_region_avail();
        let footer = crate::ui::tool_options::footer_height(app);
        let size = [avail[0].max(1.0), (avail[1] - footer).max(1.0)];
        let scale = ui.io().display_framebuffer_scale();
        let px = target_px(size, scale);
        let origin = ui.cursor_screen_pos();
        self.hovered = false;
        self.shown = None;
        let (live, live_changed) = {
            let _t = crate::perf::span("viewport.live");
            self.live_scene.shown(app)
        };
        self.day = crate::app::environment::preview_now(app, std::time::Instant::now());
        // The cloud state the renderer reads is the open map's layer
        // (edits put theirs there as they are made).
        // Every frame: what the renderer reads is what the Clouds panels
        // say (`clouds::drawn`), whichever route changed either.
        crate::app::clouds::sync(app);
        self.level_inputs = level::Inputs::of(app, std::time::Instant::now());
        let prepared = {
            let _t = crate::perf::span("viewport.render");
            self.prepare(gpu, app, &live, live_changed, app.session.camera(), px)
        };
        app.level_gaps = self.level.drawn.as_ref().map(|d| d.gaps.clone()).unwrap_or_default();
        let Some(texture) = prepared else {
            ui.text_disabled("The viewport could not create its render target.");
            return;
        };
        ui.image(texture, size);
        // A tag dragged from the Browser is placed where the cursor meets
        // the level (`app::interact`); off the level it has nowhere to go.
        let dropped = crate::ui::interact::drop_target(
            ui,
            |p| {
                if !matches!(p, crate::app::interact::Payload::Tag(_)) {
                    return None;
                }
                let m = ui.io().mouse_pos();
                let uv = [(m[0] - origin[0]) / size[0], (m[1] - origin[1]) / size[1]];
                let ray = app.session.camera().ray(uv[0], uv[1], size[0] / size[1].max(1.0));
                let at = app
                    .session
                    .surface_hit_visible(&ray, &app.layers)
                    .unwrap_or([f32::NAN; 3]);
                Some(crate::app::interact::Target::Viewport { at })
            },
            |p, t| match t {
                crate::app::interact::Target::Viewport { at } if at[0].is_nan() => {
                    Err("the cursor is off the level: drop it on a surface".into())
                }
                _ => app.drop_check(p, t),
            },
        );
        // Off the level nothing is placed and nothing is logged.
        actions.extend(dropped.filter(|a| {
            !matches!(
                a,
                Action::Drop { target: crate::app::interact::Target::Viewport { at }, .. }
                    if at[0].is_nan()
            )
        }));
        let rect = [origin[0], origin[1], size[0], size[1]];
        self.shown = Some(rect);
        let labelled = labels_selection(app);
        // Both views draw the editor's overlays (docs/apps/studio/frame.md,
        // "One World"); Render's, over the game's picture, are
        // `picture_overlays`.
        let edit = app.world_view.overlays();
        let captions = {
            let _t = crate::perf::span("viewport.labels");
            let captions = if edit {
                let captions = mirror::draw_labels(ui, app.session.camera(), rect, &self.placements.labels, labelled);
                live.overlay(ui, app.session.camera(), rect);
                cinematics::overlay(ui, app, app.session.camera(), rect);
                decals::overlay(ui, app, app.session.camera(), rect);
                readiness::overlay(ui, app, app.session.camera(), rect);
                encounters::overlay(ui, app, app.session.camera(), rect);
                game_setup::overlay(ui, app, app.session.camera(), rect);
                captions
            } else {
                Vec::new()
            };
            // The gaps banner stacks above the status line when that is drawn.
            let status_row = edit && (app.areas.mode == crate::app::bsp_areas::AreaMode::Geometry
                || bsp_area::bsp_tab(app) || app.blockout.on || self.tool_armed());
            level::gap_overlay(ui, self.level.drawn.as_ref(), rect, usize::from(status_row));
            captions
        };
        let hovered = ui.is_item_hovered();
        self.hovered = hovered;
        let aspect = size[0] / size[1].max(1.0);
        app.frame.picture_aspect = Some(aspect);

        let (over_gizmo, using_gizmo) =
            if edit { self.gizmo(ui, app, origin, size, aspect, &live.linked) } else { (false, false) };
        // The selection's brackets and label, clear of the gizmo and the
        // captions.
        if edit {
            self.selection_widget(ui, app, app.session.camera(), rect, labelled, &captions);
        }
        // The area's handles, on the selected netgame flag.
        let (over_area, using_area) = self.area.run(ui, app, origin, size, aspect);
        // The sculpt brush, while Modeling's brush is on.
        let (over_brush, using_brush) = self.sculpt.run(ui, app, origin, size, aspect);
        // The whole BSP: its selection gestures, drags and paint
        // (viewport/bsp_whole.rs).
        let (over_whole, using_whole) = self.whole.run(ui, app, origin, size, aspect, hovered && !over_gizmo && !using_gizmo);
        let (over_brush, using_brush) = (over_brush || over_whole, using_brush || using_whole);
        let drawn_by = *app.session.camera();
        if edit {
            // Edit mode's wire, selection and normals over the level.
            self.mesh_overlay(ui, app, GizmoSurface::Viewport, &drawn_by, origin, size);
            // The hovered and the selected BSP area, in the geometry mode.
            self.area_overlay(ui, app, &drawn_by, origin, size);
            // Block-out mode: the grid, the gauges and the Draft preview.
            let underlay = self.blockout_underlay.sync(gpu, app);
            blockout::overlay(ui, app, &drawn_by, origin, size, underlay);
            // Scatter's area and points, and the selected launcher's arc.
            place_tools::overlay(ui, app, &drawn_by, origin, size);
        }
        // The time-of-day bar along the foot and the sun's handle in the sky.
        let (over_day, using_day) = self.daylight.run(ui, app, origin, size, aspect);
        // Done and Esc for the World's sub-modes, on the status row.
        let over_done = edit && self.status_done(ui, app, origin, size, actions);
        let (over_day, using_day) = (over_day || over_done, using_day);
        let (over_gizmo, using_gizmo) = (
            over_gizmo || over_area || over_brush || over_day,
            using_gizmo || using_area || using_brush || using_day,
        );

        let io = ui.io();
        let alt = io.key_alt();
        let cmd = io.key_ctrl() || io.key_super();
        let m = io.mouse_pos();
        let uv = [(m[0] - origin[0]) / size[0], (m[1] - origin[1]) / size[1]];
        let ray = app.session.camera().ray(uv[0], uv[1], aspect);
        let hit = (hovered && app.tool_options.readout)
            .then(|| app.session.surface_hit_visible(&ray, &app.layers))
            .flatten();
        // Studio's frame is drawn at the pane's own pixels: its shape.
        let frame = self.vp.as_ref().and_then(|vp| vp.color_texture()).map_or(px, |t| [t.width(), t.height()]);
        app.frame.world.drawn = Some(crate::play::pane_size::Drawn::of(px, frame));
        app.tool_options.shown = Some(placing::ViewportSample {
            pixels: px,
            eye: Some(app.session.camera().eye()),
            hit,
        });
        if hovered && app.tool_options.readout {
            app.tool_options.pointer = hit.map(|p| if self.snap.grid { snap_to_grid(p, self.snap.grid_step) } else { p });
        }
        app.pairing.camera.cursor = hovered.then_some((ray, app.session.world_rev()));
        // What the pointer is over, found again only when it moves: its
        // annotation draws in its hover state from the next frame.
        let pixel = std::array::from_fn(|i| uv[i] * px[i].clamp(1, 8192) as f32);
        let pointer_at = (hovered && !self.flying && !using_gizmo).then_some(pixel);
        let projected = self.placements.projected.as_ref();
        let cluster = projected.and_then(|p| p.clusters.iter().find(|c| c.hit(pixel)))
            .map(|c| c.bounds);
        let dot = projected.and_then(|p| p.dot_at(pixel));
        if pointer_at.is_none() || pointer_at != self.hover_at {
            self.hover_at = pointer_at;
            let target = pointer_at.filter(|_| cluster.is_none()).and_then(|_| {
                dot.or_else(|| gameplay::hover_target(&app.session, &ray, &app.layers, &live.linked, projected))
            });
            if self.hover != target {
                self.hover = target;
                crate::perf::keep_drawing("gameplay hover");
            }
            // Open sky: what a plain click would pick there, in the
            // objects mode with no tool armed (docs/apps/studio/light-lens.md,
            // "Sky, clouds and sun in the viewport").
            let selects = app.areas.mode == crate::app::bsp_areas::AreaMode::Objects
                && !bsp_area::bsp_tab(app)
                && !self.tool_armed()
                && !crate::ui::forge_palette::armed(app)
                && mesh_tool::mesh_target(app).is_none()
                && self.placing_text.is_none();
            let sky = pointer_at
                .filter(|_| selects && target.is_none() && cluster.is_none())
                .filter(|_| open_sky(app, &ray, &live.linked, projected))
                .map(|_| crate::app::sky_pick::open_sky_pick(ray.dir, crate::app::sky_pick::has_clouds(app)));
            if self.sky_hover != sky {
                self.sky_hover = sky;
                crate::perf::keep_drawing("sky hover");
            }
        }
        // The open sky's hover: a thin rule along the picture's edge and
        // what a click there edits.
        if let Some(pick) = self.sky_hover.filter(|_| hovered && !over_gizmo && !alt && !self.flying) {
            let paint = crate::theme::paint();
            paint
                .add_rect([origin[0] + 0.5, origin[1] + 0.5], [origin[0] + size[0] - 0.5, origin[1] + size[1] - 0.5], crate::theme::BOX_HOVER)
                .thickness(1.0)
                .build();
            ui.tooltip_text(crate::app::sky_pick::hover_text(pick));
        }

        // Camera: right button looks and flies, Alt + left orbits, middle
        // pans, the wheel dollies (or sets the fly speed while flying).
        self.camera_input(ui, app, CameraPointer { hovered, alt, using_gizmo, mouse: m, ray, height: size[1] });

        // The ray under the cursor before the camera moved this frame, as
        // the cursor's hover above.
        let pointer = Pointer {
            camera: *app.session.camera(),
            ray,
            uv,
            aspect,
        };
        // A middle click that does not drag opens the pie menu; a drag pans.
        self.menus.pointer = hovered.then_some(pointer);
        if hovered && ui.is_mouse_clicked(MouseButton::Middle) {
            self.menus.middle = Some(m);
        }
        if ui.is_mouse_released(MouseButton::Middle) && self.menus.middle_click(m) && hovered && self.modal.is_none() {
            self.ask_menu(app, menus::Ask::Pie, m);
        }
        // A grab, rotate or scale has the pointer until it is kept or cancelled.
        if self.modal_input(ui, app, &pointer, actions) {
            return;
        }
        let alt_click = ui.is_mouse_released(MouseButton::Left)
            && self.alt_press.take().is_some_and(|at| (m[0] - at[0]).hypot(m[1] - at[1]) < 3.0)
            && hovered
            && !over_gizmo;
        let mut press = Press {
            pressed: hovered
                && !alt
                && !over_gizmo
                && !using_gizmo
                && ui.is_mouse_clicked(MouseButton::Left),
            released: ui.is_mouse_released(MouseButton::Left),
            extend: cmd,
            cancel,
            double: false,
        };
        // Alt-click (Alt and a left click that does not drag, which orbits)
        // takes the next thing behind the one the pointer is on.
        if alt_click {
            press.pressed = true;
            self.cycle_next = true;
        }
        // Block-out mode takes the pointer: its tools place, pick and resize
        // brushes (viewport/blockout.rs).
        if self.placing_text.is_none() && blockout::input(ui, app, &pointer, press, hovered && !over_gizmo, size) {
            return;
        }
        // The Encounters tab's picks and place tools (viewport/encounters.rs).
        if self.placing_text.is_none() && encounters::input(app, &pointer, press, hovered && !over_gizmo, size) {
            return;
        }
        // Scatter's area drag, the launcher's target and its handles
        // (viewport/place_tools.rs).
        if self.placing_text.is_none() && place_tools::input(ui, app, &pointer, press, hovered && !over_gizmo, size) {
            return;
        }
        let double =
            hovered && !alt && !over_gizmo && ui.is_mouse_double_clicked(MouseButton::Left);
        let editing_mesh = mesh_tool::mesh_target(app).is_some();
        // Double-click focuses what is under the cursor: a live object or a
        // placement, else the surface. An armed tool takes the click
        // instead.
        // In edit mode it selects the loop under the cursor.
        let objects = app.areas.mode == crate::app::bsp_areas::AreaMode::Objects;
        if press.pressed && !self.tool_armed() && !crate::ui::forge_palette::armed(app)
            && !editing_mesh && objects
        {
            if let Some(bounds) = cluster {
                let to = gameplay::frame_cluster(&drawn_by, &bounds, aspect);
                self.camera.go_to(app.session.camera_mut(), to);
                crate::perf::keep_drawing("frame marker cluster");
                return;
            }
            if let Some(target) = dot {
                use scenario_edit::gameplay_view::Target;
                let action = match target {
                    Target::Placement(b, i) if cmd => Action::ToggleSelect((b, i)),
                    Target::Placement(b, i) => Action::Select(Some((b, i))),
                    Target::Volume(i) => Action::SelectVolume(Some(i)),
                };
                actions.push(action);
                if double && !cmd {
                    actions.push(Action::FocusSelected);
                }
                return;
            }
        }
        if double && !self.tool_armed() && !editing_mesh && objects {
            self.focus_at(app, &ray, &live.linked, actions);
            return;
        }
        let press = Press { double, ..press };
        // The tools the Game panel's picture shares: place, draw a volume,
        // or pick (Ctrl/Cmd adds to or takes from the selection).
        self.tool_input(app, GizmoSurface::Viewport, &pointer, press, &live.linked, actions);
    }

    /// How many things behind the first a pick along `ray` takes: none for
    /// a first click, one more each time the same spot is clicked again,
    /// and at least one for an Alt-click.
    pub(crate) fn cycle_skip(&mut self, ray: &geometry::Ray) -> usize {
        let forced = std::mem::take(&mut self.cycle_next);
        let skip = match &self.cycle {
            Some((last, n)) if same_spot(last, ray) => n + 1,
            _ => usize::from(forced),
        };
        self.cycle = Some((*ray, skip));
        skip
    }

    /// A double-click at `ray`: select what is under it and bring the
    /// camera round to it.
    fn focus_at(
        &mut self,
        app: &mut App,
        ray: &geometry::Ray,
        linked: &BTreeSet<(BlockKind, usize)>,
        actions: &mut Vec<Action>,
    ) {
        let ray = *ray;
        let projected = self.placements.projected.as_ref();
        if let Some(point) = select_live_at(app, &ray, linked, projected, false, actions) {
            let to = camera::focus_point(app.session.camera(), point, 30.0);
            self.camera.go_to(app.session.camera_mut(), to);
            return;
        }
        match gameplay::pick(&app.session, &ray, &app.layers, linked, projected) {
            Some(hit) => {
                actions.push(Action::Select(Some(hit)));
                actions.push(Action::FocusSelected);
            }
            None => {
                if let Some(volume) = gameplay::pick_volume(&app.session, &ray, &app.layers, projected) {
                    actions.push(Action::SelectVolume(Some(volume)));
                    actions.push(Action::FocusSelected);
                } else if let Some(pick) = app.session.pick_nav(&ray, &app.layers) {
                    actions.push(Action::SelectNav(Some(pick)));
                    actions.push(Action::FocusSelected);
                } else if let Some((target, _)) = app.hover_area(ray.origin, ray.dir) {
                    actions.push(Action::Area(crate::app::bsp_areas::AreaAction::Edit(target)));
                } else if let Some(surface) = app.session.pick_surface(&ray, &app.layers) {
                    actions.push(Action::SelectSurface(Some(surface)));
                    actions.push(Action::FocusSelected);
                } else if let Some(p) = app.session.surface_hit_visible(&ray, &app.layers) {
                    let to = camera::focus_point(app.session.camera(), p, 30.0);
                    self.camera.go_to(app.session.camera_mut(), to);
                } else if crate::app::sky_pick::open_sky_pick(ray.dir, crate::app::sky_pick::has_clouds(app))
                    == crate::app::environment::SkyPick::Clouds
                {
                    // A double-click on the clouds is the one click that
                    // opens their editor.
                    crate::app::clouds::open_editor(app);
                }
            }
        }
    }

    /// The gizmo on the primary selection, over the viewport; the rest of
    /// a multi-selection moves with it. Returns whether the mouse is over
    /// it and whether it is being dragged.
    fn gizmo(
        &mut self,
        ui: &Ui,
        app: &mut App,
        origin: [f32; 2],
        size: [f32; 2],
        aspect: f32,
        linked: &BTreeSet<(BlockKind, usize)>,
    ) -> (bool, bool) {
        let camera = *app.session.camera();
        self.gizmo_disc = None;
        // The Cinematics panel's picked camera point takes the gizmo: a
        // placement selected under it gets none while the point is picked.
        let view = geometry::flat(&camera.view());
        let proj = geometry::flat(&camera.proj(aspect));
        if let Some(r) = self.camera_point_gizmo(ui, app, origin, size, &view, &proj) {
            return r;
        }
        // So does the Encounters tab's selected spawn or firing position.
        if let Some(r) = self.encounter_gizmo(ui, app, origin, size, &view, &proj) {
            return r;
        }
        // The geometry mode has no placement gizmo: only edit mode's own.
        let objects = app.areas.mode == crate::app::bsp_areas::AreaMode::Objects;
        let shown = objects && app.session.selected().is_some_and(|(kind, i)| {
            app.layers.placement(kind) && (app.layers.visible(LayerId::Markers)
                || (app.layers.visible(LayerId::Objects) && !linked.contains(&(kind, i))
                    && app.session.markers().iter().find(|m| (m.block, m.index) == (kind, i))
                        .is_some_and(|m| app.session.scene().and_then(|s| s.model_of(m)).is_some())))
        });
        let at = GizmoAt {
            surface: GizmoSurface::Viewport,
            camera,
            origin,
            size,
            aspect,
        };
        self.gizmo_at(ui, app, &at, shown)
    }

    /// The camera's mouse and keys, over the World's picture whichever
    /// draws it (Studio's Edit view or the game's picture): right button
    /// looks and flies, Alt + left orbits, middle pans, the wheel dollies
    /// (or sets the fly speed while flying). The game's picture follows the
    /// moved camera through `render.view` (`play::camera`).
    pub(crate) fn camera_input(&mut self, ui: &Ui, app: &mut App, at: CameraPointer) {
        let io = ui.io();
        // A modal transform's right click cancels it, not flies.
        if at.hovered && !self.whole.ate_right() && self.modal.is_none() && ui.is_mouse_clicked(MouseButton::Right) {
            self.flying = true;
        }
        if !ui.is_mouse_down(MouseButton::Right) {
            self.flying = false;
        }
        if at.hovered && at.alt && !at.using_gizmo && ui.is_mouse_clicked(MouseButton::Left) {
            self.alt_press = Some(at.mouse);
            let pivot = app
                .session
                .selection_sphere()
                .map(|(c, _)| c)
                .or_else(|| app.session.surface_hit_visible(&at.ray, &app.layers))
                .unwrap_or(app.session.camera().target);
            self.camera.begin_orbit(pivot);
            self.orbiting = true;
        }
        if !ui.is_mouse_down(MouseButton::Left) {
            self.orbiting = false;
        }
        if at.hovered && ui.is_mouse_clicked(MouseButton::Middle) {
            self.panning = true;
        }
        if !ui.is_mouse_down(MouseButton::Middle) {
            self.panning = false;
        }
        let k = |key| if ui.is_key_down(key) { 1.0 } else { 0.0 };
        let keys = if self.flying {
            [
                k(Key::D) - k(Key::A),
                k(Key::E) - k(Key::Q),
                k(Key::W) - k(Key::S),
            ]
        } else {
            [0.0; 3]
        };
        if self.camera_world != Some(app.session.world_rev()) {
            self.camera.reset();
            self.camera_world = Some(app.session.world_rev());
        }
        let input = camera::Input {
            dt: io.delta_time(),
            mouse: io.mouse_delta(),
            wheel: if (at.hovered || self.flying) && !self.whole.ate_wheel() {
                io.mouse_wheel()
            } else {
                0.0
            },
            fly: self.flying,
            orbit: self.orbiting,
            pan: self.panning,
            keys,
            fast: io.key_shift(),
            height: at.height,
        };
        self.camera.speed = app.fly_speed();
        // The flight out of the Spartan's head (`play::fly_out`): any input
        // of the user's own ends it where it is.
        if let Some(flight) = app.pairing.flight.as_mut() {
            let user = input.fly || input.orbit || input.pan || input.wheel != 0.0 || input.keys.iter().any(|&k| k != 0.0);
            if user {
                app.pairing.flight = None;
            } else {
                let arrived = flight.step(input.dt);
                *app.session.camera_mut() = flight.camera();
                if arrived {
                    app.pairing.flight = None;
                }
                // The flight is not a change from outside to glide to.
                self.camera.reset();
                crate::perf::keep_drawing("camera");
            }
        }
        self.camera
            .update_shared(app.session.camera_mut(), &input, app.pairing.camera.mode);
        app.set_fly_speed(self.camera.speed);
        // A glide or a fly easing out moves with no input: keep drawing
        // (crate::perf::Redraw).
        if self.camera.moving() {
            crate::perf::keep_drawing("camera");
        }
    }

    /// The gizmo on the primary selection over the Game panel's picture,
    /// drawn with the camera the picture was drawn from
    /// (docs/apps/studio/game-view.md, "Editing in the panel"): the viewport's
    /// operation, axes and snapping, and the same edits. The game draws
    /// every placement, so the gizmo shows on a selection Studio's own
    /// layers draw nothing for.
    /// The placements' captions over the game's picture at `origin`,
    /// `size`, seen from `camera` (the pose the game drew it from), hidden
    /// behind the level ([`picture_marks`]). Returns their rectangles for
    /// [`Self::picture_selection`].
    pub fn picture_labels(&mut self, ui: &Ui, app: &App, camera: &geometry::Camera, origin: [f32; 2], size: [f32; 2]) -> Vec<[f32; 4]> {
        let rect = [origin[0], origin[1], size[0], size[1]];
        self.picture_marks.draw(ui, app, camera, rect, labels_selection(app))
    }

    /// The Edit view's layer overlays over the game's picture at `origin`,
    /// `size`, seen from `camera`: the live link's players and paths, the
    /// cinematics' camera points, decals, readiness, encounters, the game
    /// setup's marks and the place tools' scatter and arcs. All are drawn
    /// on the CPU through the draw list, with the picture's camera.
    pub fn picture_overlays(&mut self, ui: &Ui, app: &mut App, camera: &geometry::Camera, origin: [f32; 2], size: [f32; 2]) {
        let rect = [origin[0], origin[1], size[0], size[1]];
        let (live, _) = self.live_scene.shown(app);
        live.overlay(ui, camera, rect);
        cinematics::overlay(ui, app, camera, rect);
        decals::overlay(ui, app, camera, rect);
        readiness::overlay(ui, app, camera, rect);
        spots_overlay::overlay(ui, app, camera, rect);
        encounters::overlay(ui, app, camera, rect);
        game_setup::overlay(ui, app, camera, rect);
        place_tools::overlay(ui, app, camera, origin, size);
    }

    /// The Bot superbounce spots layer alone over the Spartan's view, where
    /// the other overlays have no camera of their own to draw from.
    pub fn picture_spots(&mut self, ui: &Ui, app: &App, camera: &geometry::Camera, origin: [f32; 2], size: [f32; 2]) {
        spots_overlay::overlay(ui, app, camera, [origin[0], origin[1], size[0], size[1]]);
    }

    /// The selection's bracket and label over the game's picture, clear
    /// of the gizmo and of `captions` (the Edit view's selection widget,
    /// with the picture's camera).
    pub fn picture_selection(&mut self, ui: &Ui, app: &App, camera: &geometry::Camera, origin: [f32; 2], size: [f32; 2], captions: &[[f32; 4]]) {
        let rect = [origin[0], origin[1], size[0], size[1]];
        self.selection_widget(ui, app, camera, rect, labels_selection(app), captions);
    }

    pub fn picture_gizmo(
        &mut self,
        ui: &Ui,
        app: &mut App,
        camera: &geometry::Camera,
        origin: [f32; 2],
        size: [f32; 2],
    ) -> (bool, bool) {
        let shown = app
            .session
            .selected()
            .is_some_and(|(kind, _)| app.layers.placement(kind));
        let at = GizmoAt {
            surface: GizmoSurface::Picture,
            camera: *camera,
            origin,
            size,
            aspect: size[0] / size[1].max(1.0),
        };
        self.gizmo_at(ui, app, &at, shown)
    }

    /// The selection's gizmo (a shown volume's, and the placement's when
    /// `shown`) at `at`, under the surface's own ImGuizmo id so a drag
    /// over one picture never moves the other's. The gesture ends when no
    /// surface holds a drag.
    fn gizmo_at(&mut self, ui: &Ui, app: &mut App, at: &GizmoAt, shown: bool) -> (bool, bool) {
        self.holds.begin(at.surface);
        let view = geometry::flat(&at.camera.view());
        let proj = geometry::flat(&at.camera.proj(at.aspect));
        let gizmo = ui.guizmo();
        let _id = gizmo.push_id_str(at.surface.id());
        gizmo.set_drawlist_window();
        gizmo.set_rect(at.origin[0], at.origin[1], at.size[0], at.size[1]);
        gizmo.set_orthographic(false);
        gizmo_look::begin(&gizmo, at.size, self.handle[at.surface.index()]);
        let mode = if self.local { Mode::Local } else { Mode::World };
        let snap = self.snap_now(ui);
        // Edit mode: the same gizmo, on the selected vertices' centre. A
        // drag keeps its matrix on its surface, and each frame's change of
        // it is one `MeshOp::Transform` of a merged step, sealed when no
        // surface holds the drag.
        if let Some(target) = mesh_tool::mesh_target(app) {
            let centre = app
                .modeling
                .session
                .mesh(target)
                .and_then(|m| crate::app::mesh_tool::selection_centre(m));
            let slot = at.surface.index();
            let (mut over, mut using) = (false, false);
            if let Some(centre) = centre {
                let before = self.mesh.gizmo[slot].unwrap_or_else(|| crate::app::mesh_tool::gizmo_model(centre));
                let mut model = before;
                let mut config = gizmo
                    .manipulate_config(&view, &proj, &mut model)
                    .operation(volume_gizmo_operation(self.op))
                    .mode(mode);
                if let Some(snap) = gizmo_snap(self.op, &snap) {
                    config = config.snap(snap);
                }
                let changed = config.build();
                (over, using) = (gizmo.is_over(), gizmo.is_using());
                self.decorate(ui, &gizmo, at, &before, &model, volume_gizmo_operation(self.op), &snap);
                // Alt held as a drag starts in the Geometry tool: BSP
                // surgery's copy. The mesh stays; the release places the
                // copy where the gizmo was left (docs/apps/studio/bsp-surgery.md).
                let starts = changed && !self.mesh.dragging && self.mesh.copy_drag.is_none();
                if starts && ui.io().key_alt() && bsp_area::bsp_tab(app) {
                    self.mesh.copy_drag = Some((before, model));
                } else if changed && let Some((_, to)) = self.mesh.copy_drag.as_mut() {
                    *to = model;
                } else if changed && let Some(delta) = crate::app::mesh_tool::gizmo_delta(&before, &model) {
                    app.dispatch(Action::Model(crate::app::modeling::ModelAction::Apply {
                        target,
                        ops: vec![crate::app::mesh_tool::transform_op(delta)],
                        merge: Some(MESH_GIZMO_MERGE),
                    }));
                    self.mesh.dragging = true;
                }
                self.mesh.gizmo[slot] = using.then_some(model);
            } else {
                self.mesh.gizmo[slot] = None;
            }
            self.holds.set(at.surface, using);
            if !using {
                self.drag[slot] = None;
            }
            if !self.holds.any() && self.mesh.dragging {
                self.mesh.dragging = false;
                app.dispatch(Action::Model(crate::app::modeling::ModelAction::Seal));
            }
            if !self.holds.any()
                && let Some((from, to)) = self.mesh.copy_drag.take()
            {
                let pivot = app.modeling.session.mesh(target).and_then(|m| m.snip_pivot().ok());
                if let Some(matrix) = pivot.and_then(|c| mesh_tool::about_pivot(&from, &to, c)) {
                    use crate::app::bsp_surgery::SurgeryAction;
                    app.dispatch(Action::Bsp(crate::app::bsp_edit::BspAction::Surgery(SurgeryAction::Snip {
                        to: geometry_edit::SnipKind::Structure { copy: true },
                        matrix,
                    })));
                }
            }
            return (over, using);
        }
        // The whole BSP: the gizmo on the whole selection's centre. Its
        // drag is a live one (`WholeAction::Drag`): each frame sends the
        // whole change since it began, the surround following by the
        // proportional falloff, and the release keeps it.
        if app.bsp.whole.is_some() && at.surface == GizmoSurface::Viewport {
            let (mut over, mut using) = (false, false);
            let centre = match self.whole.gizmo {
                Some((_, now)) => Some([now[12], now[13], now[14]]),
                None => app.whole_frame().1,
            };
            if let Some(centre) = centre {
                let before = self.whole.gizmo.map_or_else(|| crate::app::mesh_tool::gizmo_model(centre), |g| g.1);
                let mut model = before;
                let mut config = gizmo
                    .manipulate_config(&view, &proj, &mut model)
                    .operation(volume_gizmo_operation(self.op))
                    .mode(mode);
                if let Some(snap) = gizmo_snap(self.op, &snap) {
                    config = config.snap(snap);
                }
                let changed = config.build();
                (over, using) = (gizmo.is_over(), gizmo.is_using());
                self.decorate(ui, &gizmo, at, &before, &model, volume_gizmo_operation(self.op), &snap);
                let start = self.whole.gizmo.map_or(before, |g| g.0);
                if using {
                    self.whole.gizmo = Some((start, model));
                }
                if changed && let Some(delta) = crate::app::mesh_tool::gizmo_delta(&start, &model) {
                    let tools = &app.bsp.whole_tools;
                    let shape = crate::app::bsp_whole::WholeShape::Transform {
                        matrix: delta,
                        pivot: None,
                        radius: tools.drag_radius(),
                        falloff: tools.falloff,
                    };
                    app.dispatch(Action::Bsp(crate::app::bsp_edit::BspAction::Whole(crate::app::bsp_whole::WholeAction::Drag(shape))));
                }
            }
            if !using && self.whole.gizmo.take().is_some() {
                app.dispatch(Action::Bsp(crate::app::bsp_edit::BspAction::Whole(crate::app::bsp_whole::WholeAction::DragEnd { cancel: false })));
            }
            self.holds.set(at.surface, using);
            if !using {
                self.drag[at.surface.index()] = None;
            }
            return (over, using);
        }
        let mut over = false;
        let mut using = false;
        // The selected world-space trigger volume, when one is shown.
        if let Some(index) = app.session.selected_volume()
            && let Some(before) = app.session.selected_volume_frame()
            && app.session.volumes().is_some_and(|v| {
                v.kinds(index)
                    .into_iter()
                    .any(|k| app.layers.visible(LayerId::Volume(k)))
            })
            && let Some(mut model) = before.matrix()
        {
            let start = model;
            let mut config = gizmo
                .manipulate_config(&view, &proj, &mut model)
                .operation(volume_gizmo_operation(self.op))
                .mode(mode);
            if let Some(snap) = gizmo_snap(self.op, &snap) {
                config = config.snap(snap);
            }
            let changed = config.build();
            (over, using) = (gizmo.is_over(), gizmo.is_using());
            self.decorate(ui, &gizmo, at, &start, &model, volume_gizmo_operation(self.op), &snap);
            if changed && let Some(frame) = volume_gizmo_frame(self.op, &before, &model) {
                // Through the command layer, as the agent API's edits.
                app.dispatch(Action::VolumeGesture(frame));
            }
        }
        if shown && let Some(t) = app.session.selected_transform() {
            let scale = app.session.selected_scale();
            let mut model = t.matrix();
            if self.op == GizmoOp::Scale
                && let Some(s) = scale
            {
                for v in &mut model[..12] {
                    *v *= s;
                }
            }
            let op = gizmo_operation(self.op, &t, scale.is_some());
            let start = model;
            let mut config = gizmo
                .manipulate_config(&view, &proj, &mut model)
                .operation(op)
                .mode(mode);
            if let Some(snap) = gizmo_snap(self.op, &snap) {
                config = config.snap(snap);
            }
            let changed = config.build();
            over = gizmo.is_over();
            using = gizmo.is_using();
            self.decorate(ui, &gizmo, at, &start, &model, op, &snap);
            // A move in slide mode (the option, or Shift held) follows the
            // surface under the pointer, not the handle's axes.
            let sliding = using
                && op == Operation::TRANSLATE
                && (app.tool_options.slide || ui.io().key_shift());
            if sliding {
                self.slide_step(ui, app, at, &snap);
            } else {
                self.slide_drag[at.surface.index()] = None;
                if changed {
                    // Through the command layer, as the agent API's edits.
                    app.dispatch(gizmo_action(self.op, &t, op, &model));
                }
            }
        }
        self.holds.set(at.surface, using);
        if !using {
            self.drag[at.surface.index()] = None;
            self.slide_drag[at.surface.index()] = None;
        }
        if !self.holds.any() && app.session.in_gesture() {
            app.dispatch(Action::EndGesture);
            let what = selection_label(app);
            let verb = match self.op {
                GizmoOp::Translate => "moved",
                GizmoOp::Rotate => "turned",
                GizmoOp::Scale => "scaled",
            };
            app.info(format!("{verb} {what}"));
            // The World's drag is a level patch too (`world.move`).
            if self.op == GizmoOp::Translate {
                app.world_drag_ended();
            }
        }
        (over, using)
    }

    /// One frame of a slide drag: the pointer's ray slides the selection
    /// over the surface it meets ([`Action::GestureSlide`]), holding the
    /// object where the drag took it and the toolbar's grid and angle
    /// snaps, tilting to the surface with the ground-align option.
    fn slide_step(&mut self, ui: &Ui, app: &mut App, at: &GizmoAt, snap: &Snap) {
        let m = ui.io().mouse_pos();
        let uv = [(m[0] - at.origin[0]) / at.size[0].max(1.0), (m[1] - at.origin[1]) / at.size[1].max(1.0)];
        let ray = at.camera.ray(uv[0], uv[1], at.aspect);
        let slot = at.surface.index();
        let drag = match self.slide_drag[slot].take() {
            Some(d) => d,
            None => {
                let grab = app
                    .session
                    .slide_hit(&ray, &app.session.selection())
                    .zip(app.session.selected_transform())
                    .map_or([0.0; 2], |(h, t)| [h.point[0] - t.position[0], h.point[1] - t.position[1]]);
                SlideDrag { offsets: app.session.slide_offsets(), grab }
            }
        };
        let opts = scenario_edit::session::SlideOpts {
            align: app.tool_options.ground_align,
            grid: snap.grid.then_some(snap.grid_step),
            angle: snap.angle.then_some(snap.angle_step),
        };
        app.dispatch(Action::GestureSlide { ray, grab: drag.grab, offsets: drag.offsets.clone(), opts });
        self.slide_drag[slot] = Some(drag);
    }

    /// The selection's in-view widget (docs/apps/studio/editor-scenario.md,
    /// "The gizmo"): one 2D bracket round a multi-selection, or round a
    /// lone placement without a model box (a model's box draws its own
    /// corner brackets, `gameplay_view::bracket_edges`), and a label
    /// (type glyph and name, or the count) beside it, clear of the
    /// gizmo's disc and of the captions drawn.
    fn selection_widget(&mut self, ui: &Ui, app: &App, camera: &geometry::Camera, rect: [f32; 4], labelled: bool, captions: &[[f32; 4]]) {
        self.selection_chip = None;
        if !labelled {
            return;
        }
        let selection: Vec<_> = app
            .session
            .selection()
            .into_iter()
            .filter(|(kind, _)| app.layers.placement(*kind))
            .collect();
        let Some(&first) = selection.first() else {
            return;
        };
        let (origin, size) = ([rect[0], rect[1]], [rect[2], rect[3]]);
        let view = [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]];
        let picture = gizmo_look::Picture::new(camera, origin, size);
        let glyph_box = geometry::Bounds { min: [-0.3, -0.3, 0.0], max: [0.3, 0.3, 0.6] };
        let mut union: Option<[f32; 4]> = None;
        let mut boxed = true;
        for &(kind, i) in &selection {
            let Some(m) = app.session.markers().iter().find(|m| (m.block, m.index) == (kind, i)) else {
                continue;
            };
            let bounds = app.session.placement_bounds(m);
            boxed &= bounds.is_some();
            let local = bounds.unwrap_or(glyph_box);
            for corner in scenario_edit::gameplay_view::box_corners(m, &local) {
                if let Some(p) = picture.at(corner) {
                    let r = union.get_or_insert([p[0], p[1], p[0], p[1]]);
                    *r = [r[0].min(p[0]), r[1].min(p[1]), r[2].max(p[0]), r[3].max(p[1])];
                }
            }
        }
        let Some(target) = union.map(|r| gizmo_look::at_least(r, 18.0)) else {
            return;
        };
        if target[2] < view[0] || target[0] > view[2] || target[3] < view[1] || target[1] > view[3] {
            return;
        }
        let many = selection.len() > 1;
        let list = ui.get_window_draw_list();
        let _clip = list.push_clip_rect(origin, [view[2], view[3]], true);
        if many || !boxed {
            gizmo_look::draw_bracket(&list, target, crate::theme::TEXT, 1.5);
        }
        let (kind, i) = app.session.selected().filter(|p| selection.contains(p)).unwrap_or(first);
        let glyph = crate::theme::type_glyph::placement(kind);
        let text = if many {
            format!("{} selected", selection.len())
        } else {
            mirror::selected_caption(&self.placements.labels, kind, i)
                .or_else(|| app.session.scenario().map(|s| s.label(kind, i)))
                .unwrap_or_else(|| format!("{kind:?} {i}"))
        };
        let chip = gizmo_look::chip_size(ui, Some(glyph.0), &text);
        let at = gizmo_look::label_spot(target, chip, self.gizmo_disc, captions, view);
        gizmo_look::chip(ui, &list, at, chip, Some(glyph), &text);
        self.selection_chip = Some(([at[0], at[1], at[0] + chip[0], at[1] + chip[1]], text));
    }

    /// The snapping a drag uses this frame: the toolbar's, each turned
    /// the other way while Ctrl or Cmd is held
    /// ([`gizmo_look::snap_now`]).
    fn snap_now(&self, ui: &Ui) -> Snap {
        let io = ui.io();
        gizmo_look::snap_now(self.snap, io.key_ctrl() || io.key_super())
    }

    /// After one `Manipulate` on `at`: note the drag's start and the
    /// handle under the pointer, and draw the gizmo's own marks round it
    /// ([`gizmo_look::decorate`]): the back rings, the free-move ring, the
    /// hovered handle's name or the readout while dragging.
    #[allow(clippy::too_many_arguments)]
    fn decorate(
        &mut self,
        ui: &Ui,
        gizmo: &GizmoUi<'_>,
        at: &GizmoAt,
        start: &[f32; 16],
        model: &[f32; 16],
        operation: Operation,
        snap: &Snap,
    ) {
        let slot = at.surface.index();
        let using = gizmo.is_using();
        let hovered = if using { gizmo.active_move_type() } else { gizmo.hovered_move_type() };
        self.handle[slot] = hovered;
        let drag = if using {
            Some(*self.drag[slot].get_or_insert(gizmo_look::Drag { start: *start, handle: hovered }))
        } else {
            None
        };
        let readout = drag.map(|d| {
            let delta = gizmo_look::delta(self.op, &d, self.local, model);
            gizmo_look::readout(&delta, gizmo_look::step_for(&delta, snap))
        });
        let picture = gizmo_look::Picture::new(&at.camera, at.origin, at.size);
        let disc = gizmo_look::decorate(
            ui,
            &picture,
            &gizmo_look::Decor { model, operation, local: self.local, hovered, using, readout },
        );
        if at.surface == GizmoSurface::Viewport && disc.is_some() {
            self.gizmo_disc = disc;
        }
    }

    /// The viewport gizmo's screen disc this frame (centre, radius), and
    /// the selection's label (x0, y0, x1, y1, and its text): the headless
    /// tests check the label keeps off the gizmo.
    pub(crate) fn gizmo_widgets(&self) -> (Option<([f32; 2], f32)>, Option<&([f32; 4], String)>) {
        (self.gizmo_disc, self.selection_chip.as_ref())
    }

    /// The gizmo on the camera point picked in the Cinematics panel
    /// (docs/apps/studio/cinematics.md, slice 2): it moves or turns the point,
    /// a whole drag as one undo step, written to the paired game when the
    /// drag ends.
    fn camera_point_gizmo(
        &mut self,
        ui: &Ui,
        app: &mut App,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        use crate::app::CinematicAction;
        let index = app.cinematics.point?;
        if app.cinematics.hide_points {
            return None;
        }
        let before = app.cinematics.level()?.points.get(index)?.clone();
        let mut model = cinematics::matrix(before.position, before.orientation);
        let start = model;
        let gizmo = ui.guizmo();
        gizmo.set_drawlist_window();
        gizmo.set_rect(origin[0], origin[1], size[0], size[1]);
        gizmo.set_orthographic(false);
        let slot = GizmoSurface::Viewport.index();
        gizmo_look::begin(&gizmo, size, self.handle[slot]);
        let op = match self.op {
            GizmoOp::Rotate => Operation::ROTATE,
            GizmoOp::Translate | GizmoOp::Scale => Operation::TRANSLATE,
        };
        let mode = if self.local { Mode::Local } else { Mode::World };
        let snap = self.snap_now(ui);
        let mut config = gizmo.manipulate_config(view, proj, &mut model).operation(op).mode(mode);
        if let Some(snap) = gizmo_snap(self.op, &snap) {
            config = config.snap(snap);
        }
        let changed = config.build();
        let r = (gizmo.is_over(), gizmo.is_using());
        let at = GizmoAt {
            surface: GizmoSurface::Viewport,
            camera: *app.session.camera(),
            origin,
            size,
            aspect: size[0] / size[1].max(1.0),
        };
        self.decorate(ui, &gizmo, &at, &start, &model, op, &snap);
        if !r.1 {
            self.drag[slot] = None;
        }
        if changed {
            let (position, orientation) =
                cinematics::moved(self.op, before.position, before.orientation, &model);
            // Through the command layer, as the agent API's edits.
            app.dispatch(Action::Cinematic(CinematicAction::Gesture { index, position, orientation }));
        }
        if !r.1 && app.cinematic_in_gesture() {
            app.dispatch(Action::Cinematic(CinematicAction::EndGesture));
            let verb = if self.op == GizmoOp::Rotate { "turned" } else { "moved" };
            app.info(format!("{verb} camera point {}", before.name));
        }
        Some(r)
    }
}

impl ViewportView {
    /// The gizmo on the spawn or firing position selected in the
    /// Encounters tab (docs/apps/studio/encounters.md): it moves either and
    /// turns a spawn, a whole drag as one undo step.
    fn encounter_gizmo(
        &mut self,
        ui: &Ui,
        app: &mut App,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        use crate::app::EncounterAction;
        use scenario_edit::encounters::{self as enc, Target, Val};
        if !app.encounters_open() || app.encounters.hide {
            return None;
        }
        let target = app.encounter_selected()?;
        let raw = app.encounters()?.now.raw(target)?;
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
            camera: *app.session.camera(),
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
            app.dispatch(Action::Encounter(EncounterAction::Gesture { target, fields }));
        }
        if !r.1 && app.encounter_in_gesture() {
            app.dispatch(Action::Encounter(EncounterAction::EndGesture));
        }
        Some(r)
    }
}

/// A linked hit uses the same frame action as an authored placement click.
fn select_live_at(
    app: &mut App,
    ray: &geometry::Ray,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
    extend: bool,
    actions: &mut Vec<Action>,
) -> Option<geometry::Vec3> {
    let hit = clicked_live(app, ray, linked, projected)?;
    if let Some(action) = select::placement_action(app, hit, extend) {
        actions.push(action);
    } else {
        select::apply_loose(app, hit);
    }
    Some(hit.point)
}

/// A foreground authoring glyph or static mesh can cover a live object.
fn clicked_live(
    app: &App,
    ray: &geometry::Ray,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
) -> Option<select::Hit> {
    let live = select::viewport_pick(app, ray)?;
    let session = &app.session;
    let Some(entry) = gameplay::pick(session, ray, &app.layers, linked, projected) else {
        return Some(live);
    };
    let Some(marker) = session
        .markers()
        .iter()
        .find(|m| (m.block, m.index) == entry)
    else {
        return Some(live);
    };
    let model = session
        .scene()
        .and_then(|s| s.models.get(s.model_of(marker)?));
    let glyph_drawn = projected.is_none_or(|p| p.glyph_visible(scenario_edit::gameplay_view::Target::Placement(entry.0, entry.1)))
        && app.layers.visible(LayerId::Markers)
        && (model.is_none() || LayerId::gameplay(marker.block).is_some() || linked.contains(&entry) || session.selection().contains(&entry));
    if glyph_drawn && geometry::pick_glyph([marker], ray).is_some_and(|(t, _, _)| t < live.distance)
    {
        return None;
    }
    if app.layers.visible(LayerId::Objects)
        && !linked.contains(&entry)
        && let Some(model) = model
    {
        let scale = marker.scale.max(1e-6);
        let project = |v| marker.axes.map(|a| geometry::dot(v, a));
        let local = geometry::Ray {
            origin: geometry::scale(
                project(geometry::sub(ray.origin, marker.position)),
                scale.recip(),
            ),
            dir: project(ray.dir),
        };
        if model.hit(&local).is_some_and(|t| t * scale < live.distance) {
            return None;
        }
    }
    Some(live)
}

/// What a plain click along `ray` selects: the nearest thing the pointer
/// is on that the level does not hide ([`pick_action_at`] with the first of
/// them); with `extend` (Ctrl/Cmd) a placement toggles.
pub(crate) fn pick_action(
    session: &Session,
    ray: &geometry::Ray,
    extend: bool,
    layers: &Layers,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
) -> Option<Action> {
    if extend {
        return gameplay::pick(session, ray, layers, linked, projected).map(Action::ToggleSelect);
    }
    Some(pick_action_at(session, ray, layers, linked, projected, 0))
}

/// Whether two pointer rays are on the same spot of the picture: the same
/// eye and within a few pixels of each other.
fn same_spot(a: &geometry::Ray, b: &geometry::Ray) -> bool {
    let near = |x: f32, y: f32| (x - y).abs() < 1e-3;
    (0..3).all(|i| near(a.origin[i], b.origin[i])) && geometry::dot(a.dir, b.dir) > 0.99999
}

/// How many things behind one another a click can cycle through.
const CYCLE_DEPTH: usize = 16;

/// The things a plain click along `ray` can pick, the one it picks first
/// and then each one behind it (what Alt-click, or a click again on the
/// same spot, cycles through). Each is the tightest of its kind under the
/// pointer: a placement, else a trigger volume, else a shown navigation
/// thing, else a collision surface (placements sit inside volumes and
/// navigation lies over the collision it was made from). Anything behind
/// the shown structure is left out, unless X-ray is on.
pub(crate) fn pick_stack(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
) -> Vec<Action> {
    let mut stack = Vec::new();
    let mut offset = 0.0_f32;
    while stack.len() < CYCLE_DEPTH {
        let at = geometry::Ray { origin: geometry::add(ray.origin, geometry::scale(ray.dir, offset)), dir: ray.dir };
        let Some((t, action)) = pick_nearest(session, &at, layers, linked, projected) else { break };
        stack.push(action);
        offset += t.max(0.0) + 0.05;
    }
    stack
}

/// The thing [`pick_stack`] puts first along `ray`, and how far along it is.
fn pick_nearest(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
) -> Option<(f32, Action)> {
    if let Some((t, row)) = gameplay::pick_t(session, ray, layers, linked, projected) {
        return Some((t, Action::Select(Some(row))));
    }
    if let Some((t, volume)) = gameplay::pick_volume_t(session, ray, layers, projected) {
        return Some((t, Action::SelectVolume(Some(volume))));
    }
    if let Some((t, pick)) = session.nav_hit(ray, |id| layers.visible(id))
        && gameplay::in_front(session, ray, layers, t)
    {
        return Some((t, Action::SelectNav(Some(pick))));
    }
    session.pick_surface_t(ray, layers).map(|(t, surface)| (t, Action::SelectSurface(Some(surface))))
}

/// The `skip`th of [`pick_stack`] (wrapping), or a click on nothing.
pub(crate) fn pick_action_at(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
    skip: usize,
) -> Action {
    let stack = pick_stack(session, ray, layers, linked, projected);
    if stack.is_empty() {
        Action::Select(None)
    } else {
        stack[skip % stack.len()].clone()
    }
}

/// Whether the viewport's selection label names the selection, in place
/// of its caption: placements selected, in the objects mode, outside
/// edit mode and with no camera point picked.
fn labels_selection(app: &App) -> bool {
    app.areas.mode == crate::app::bsp_areas::AreaMode::Objects
        && mesh_tool::mesh_target(app).is_none()
        && app.cinematics.point.is_none()
        && app.session.selected().is_some()
}

fn selection_label(app: &App) -> String {
    let n = app.session.selection().len();
    if let (Some(i), Some(v)) = (app.session.selected_volume(), app.session.volumes()) {
        return v.label(i);
    }
    if let Some(s) = app.session.selected_surface_data() {
        return surface_label(s);
    }
    if let Some(pick) = app.session.selected_nav() {
        return nav::label(app, pick);
    }
    match (app.session.selected(), app.session.scenario()) {
        _ if n > 1 => format!("{n} placements"),
        (Some((kind, i)), Some(s)) => format!("{:?} {}", kind, s.label(kind, i)),
        _ => "the selection".into(),
    }
}

/// A collision surface as the status line and inspector name it.
pub(crate) fn surface_label(s: &scenario_edit::collision_view::CollisionSurface) -> String {
    match s.instance {
        Some(i) => format!("BSP {} instance {i} collision surface {}", s.bsp, s.surface),
        None => format!("BSP {} collision surface {}", s.bsp, s.surface),
    }
}

#[cfg(test)]
thread_local! {
    static COLLISION_UPLOADS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The level collision as three overlays: the structure's surfaces under
/// Level collision, instanced geometry's under Instance collision, the
/// uncovered ones of either again under Collision only (in its own
/// colour), each as translucent faces and wire edges, the selected
/// surface's edges in collision's kind colour; and the placed objects'
/// collision shapes as wire under Object collision. A hidden layer uploads
/// nothing, so a large map's collision costs nothing until it is shown.
fn upload_collision(vp: &mut Viewport, device: &wgpu::Device, app: &App) {
    use scenario_edit::marker_view::game_markers::{ZoneState, look};
    const BARRIER_FACE: f32 = look::BARRIER_FACE;
    const BARRIER_EDGE: f32 = ZoneState::Rest.look().edge;
    #[cfg(test)]
    COLLISION_UPLOADS.with(|n| n.set(n.get() + 1));
    use scenario_edit::collision_view::{CollisionSurface, SurfaceClass};
    let selected = app.session.selected_surface();
    let layers: [(LayerId, fn(&CollisionSurface) -> bool); 3] = [
        (LayerId::LevelCollision, |s| s.instance.is_none()),
        (LayerId::InstanceCollision, |s| s.instance.is_some()),
        (LayerId::CollisionOnly, |s| {
            s.class == SurfaceClass::CollisionOnly
        }),
    ];
    for (id, keep) in layers {
        let (mut faces, mut lines) = (Vec::new(), Vec::new());
        // The invisible walls draw as a barrier zone does
        // (`game_markers::volume_look`): faint faces under quiet edges, the
        // selected surface's edges white and full.
        let barrier = id == LayerId::CollisionOnly;
        if let Some(c) = app.session.collision().filter(|_| app.layers.visible(id)) {
            let color = crate::theme::layer_color(id);
            for (i, s) in c.surfaces.iter().enumerate() {
                if !keep(s) {
                    continue;
                }
                let n = s.normal();
                let tris: Vec<geometry::Tri> = s
                    .triangles()
                    .into_iter()
                    .map(|p| geometry::Tri { p, n })
                    .collect();
                let start = faces.len();
                faces.extend(render::overlay_vertices(&tris, color));
                if barrier {
                    for v in &mut faces[start..] {
                        v.alpha = BARRIER_FACE;
                    }
                }
                let picked = selected == Some(i);
                // The selected surface in collision's own colour
                // (`app::geometry_kind`), apart from visual geometry's.
                let edge = if picked {
                    let [r, g, b, _] = crate::app::geometry_kind::GeometryKind::Collision.outline();
                    [r, g, b]
                } else {
                    color
                };
                let alpha = if barrier && !picked { BARRIER_EDGE } else { 1.0 };
                for position in s.edges().into_iter().flatten() {
                    lines.push(render::Vertex {
                        alpha,
                        position,
                        center: position,
                        normal: n,
                        color: edge,
                    });
                }
            }
        }
        vp.set_layer_overlay(device, id, &faces, &lines);
    }
    let mut lines = Vec::new();
    if app.layers.visible(LayerId::ObjectCollision) {
        let color = crate::theme::layer_color(LayerId::ObjectCollision);
        let selection = app.session.selection();
        for shape in app.session.placed_object_shapes() {
            let m = shape.marker;
            if !app.layers.placement(m.block) {
                continue;
            }
            let edge = if selection.contains(&(m.block, m.index)) {
                crate::theme::VOLUME_SELECTED
            } else {
                color
            };
            for position in shape.lines.into_iter().flatten() {
                lines.push(render::Vertex {
                    alpha: 1.0,
                    position,
                    center: position,
                    normal: [0.0, 0.0, 1.0],
                    color: edge,
                });
            }
        }
    }
    vp.set_layer_overlay(device, LayerId::ObjectCollision, &[], &lines);
}

pub(crate) fn upload_overlays(vp: &mut Viewport, device: &wgpu::Device, app: &App) {
    let mut tris = Vec::new();
    if let Some(source) = app.compare().and_then(|c| c.view.as_ref().ok()) {
        let color = crate::theme::layer_color(LayerId::Halo1);
        tris = render::overlay_vertices(&crate::app::library_tris(source), color);
        tris.extend(render::glyph_vertices_styled(
            &crate::app::library_markers(source),
            &[],
            |_| false,
            |_| (color, None),
        ));
    }
    vp.set_layer_overlay(device, LayerId::Halo1, &tris, &[]);
    // `tag.uses highlight`: a square on the ground around each placement
    // it named.
    let mut lines = Vec::new();
    if !app.highlighted.is_empty() {
        let color = crate::theme::layer_color(LayerId::Markers);
        for m in app
            .session
            .markers()
            .iter()
            .filter(|m| app.highlighted.contains(&(m.block, m.index)))
        {
            let r = 0.75 * m.scale.max(0.25);
            let [f, l, u] = m.axes;
            let center = geometry::add(m.position, geometry::scale(u, 0.05));
            let corner = |a: f32, b: f32| {
                geometry::add(
                    geometry::add(center, geometry::scale(f, a * r)),
                    geometry::scale(l, b * r),
                )
            };
            let square = [
                corner(1.0, 1.0),
                corner(1.0, -1.0),
                corner(-1.0, -1.0),
                corner(-1.0, 1.0),
            ];
            let mut push = |p: [f32; 3]| lines.push(render::Vertex {
                alpha: 1.0,
                position: p,
                center: p,
                normal: [0.0, 0.0, 1.0],
                color,
            });
            for k in 0..4 {
                push(square[k]);
                push(square[(k + 1) % 4]);
            }
        }
    }
    vp.set_layer_overlay(device, LayerId::Markers, &[], &lines);
}

/// The render target's size in pixels for a viewport of `size` logical
/// points on a display scaled by `scale` (2 on a Retina screen): the
/// level is drawn at the framebuffer's resolution, and shown at `size`.
fn target_px(size: [f32; 2], scale: [f32; 2]) -> [u32; 2] {
    [(size[0] * scale[0]).round() as u32, (size[1] * scale[1]).round() as u32]
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::{RotationField, Transform};

    #[test]
    fn the_target_is_the_logical_size_times_the_display_scale() {
        assert_eq!(target_px([800.0, 450.5], [2.0, 2.0]), [1600, 901]);
        assert_eq!(target_px([800.0, 450.0], [1.0, 1.0]), [800, 450]);
    }

    #[test]
    fn placing_snaps_x_and_y_to_the_grid_and_keeps_the_surface_height() {
        assert_eq!(snap_to_grid([1.26, -0.74, 3.33], 0.5), [1.5, -0.5, 3.33]);
        assert_eq!(snap_to_grid([1.26, -0.74, 3.33], 0.0), [1.26, -0.74, 3.33]);
    }

    #[test]
    fn the_gizmo_snaps_only_what_is_switched_on() {
        let mut s = Snap::default();
        assert_eq!(gizmo_snap(GizmoOp::Translate, &s), None);
        s.grid = true;
        assert_eq!(gizmo_snap(GizmoOp::Translate, &s), Some([0.5; 3]));
        assert_eq!(gizmo_snap(GizmoOp::Rotate, &s), None);
        s.angle = true;
        s.angle_step = 45.0;
        assert_eq!(gizmo_snap(GizmoOp::Rotate, &s), Some([45.0, 0.0, 0.0]));
        assert!(gizmo_snap(GizmoOp::Scale, &s).is_some());
    }

    #[test]
    fn each_placement_gets_the_gizmo_it_can_take() {
        let t = |rotation| Transform {
            position: [0.0; 3],
            rotation,
        };
        let ypr = t(Some(RotationField::Ypr([0.0; 3])));
        let facing = t(Some(RotationField::Facing(0.0)));
        let none = t(None);
        assert_eq!(
            gizmo_operation(GizmoOp::Rotate, &ypr, true),
            Operation::ROTATE
        );
        assert_eq!(
            gizmo_operation(GizmoOp::Rotate, &facing, false),
            Operation::ROTATE_Z
        );
        assert_eq!(
            gizmo_operation(GizmoOp::Rotate, &none, false),
            Operation::TRANSLATE
        );
        assert_eq!(
            gizmo_operation(GizmoOp::Scale, &ypr, true),
            Operation::SCALE_UNIFORM
        );
        // A spawn has no scale: R moves it.
        assert_eq!(
            gizmo_operation(GizmoOp::Scale, &facing, false),
            Operation::TRANSLATE
        );
    }

    /// A volume's gizmo matrix is its box: a move keeps the axes and size,
    /// a turn keeps the centre and size, a stretch keeps the centre and
    /// axes, whatever else the matrix drifted by.
    #[test]
    fn a_volume_gizmo_moves_turns_or_stretches_only() {
        let before = Frame::around(
            [1.0, 2.0, 3.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [4.0, 2.0, 1.0],
        )
        .unwrap();
        let m = before.matrix().unwrap();
        assert_eq!(m[12..15], [1.0, 2.0, 3.0]);
        assert_eq!(Frame::from_matrix(&m), Some(before));
        assert_eq!(volume_gizmo_operation(GizmoOp::Scale), Operation::SCALE);

        // Moved by (5, 0, 0) and, by float drift, stretched a hair.
        let mut moved = m;
        moved[12] += 5.0;
        moved[0] *= 1.001;
        let f = volume_gizmo_frame(GizmoOp::Translate, &before, &moved).unwrap();
        let c = f.center().unwrap();
        assert!(
            (0..3).all(|k| (c[k] - [6.0, 2.0, 3.0][k]).abs() < 1e-5),
            "{c:?}"
        );
        assert_eq!(f.size, before.size);
        assert_eq!(f.forward, before.forward);

        // Turned a quarter about z: forward becomes +y; the centre stays.
        let mut turned = m;
        turned[0..3].copy_from_slice(&[0.0, 4.0, 0.0]);
        turned[4..7].copy_from_slice(&[-2.0, 0.0, 0.0]);
        turned[12] += 0.5;
        let f = volume_gizmo_frame(GizmoOp::Rotate, &before, &turned).unwrap();
        assert_eq!(f.forward, [0.0, 1.0, 0.0]);
        assert_eq!(f.center(), Some([1.0, 2.0, 3.0]));
        assert_eq!(f.size, before.size);

        // Stretched to twice the height.
        let mut tall = m;
        tall[10] = 2.0;
        let f = volume_gizmo_frame(GizmoOp::Scale, &before, &tall).unwrap();
        assert_eq!(f.size, [4.0, 2.0, 2.0]);
        assert_eq!(f.center(), Some([1.0, 2.0, 3.0]));
        assert_eq!(f.forward, before.forward);
    }
}

#[cfg(test)]
mod live_click_tests {
    use super::*;
    use crate::play::testing::Temp;
    use agent_proto::live::Object;

    #[test]
    fn click_on_moved_live_object_selects_its_authored_placement() {
        let temp = Temp::new("viewport-live-click");
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        let world = app.session.world_rev();
        let id = 0x0200_0003;
        app.pairing.stream_map = serde_json::json!({
            "epoch": 1, "name": "example", "checksum": app.session.source_checksum()
        });
        app.pairing.shown = Some(live_mirror::Sample {
            tick: 1,
            epoch: 1,
            stale: false,
            cameras: Vec::new(),
            players: vec![],
            objects: vec![Object {
                id,
                tag: Some(scenario_edit::fixture::id(2).0),
                kind: 2,
                placement: Some(0),
                position: [92.0, 12.0, 0.0],
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                scale: 1.0,
                ..Default::default()
            }],
        });
        app.layers.set(LayerId::Live, true);
        let ray = geometry::Ray {
            origin: [90.0, 12.0, 0.0],
            dir: [1.0, 0.0, 0.0],
        };
        let live = mirror::Scene::shown(&app);
        let mut actions = Vec::new();
        app.dispatch(Action::SetTool(crate::app::ToolKind::Tags));
        assert!(select_live_at(&mut app, &ray, &live.linked, None, false, &mut actions).is_some());
        assert_eq!(actions, [Action::Select(Some((BlockKind::Weapons, 0)))]);
        assert_eq!(app.tool, crate::app::ToolKind::Tags);
        assert_eq!(app.session.selected(), None);
        crate::ui::dispatch_actions(&mut app, actions);
        assert_eq!(app.tool, crate::app::ToolKind::Scenario);
        assert_eq!(app.session.selected(), Some((BlockKind::Weapons, 0)));
        assert_eq!(app.session.world_rev(), world);

        // Extending selection goes through the same queue and inspector switch.
        app.dispatch(Action::SetTool(crate::app::ToolKind::Tags));
        let mut actions = Vec::new();
        assert!(select_live_at(&mut app, &ray, &live.linked, None, true, &mut actions).is_some());
        assert_eq!(actions, [Action::ToggleSelect((BlockKind::Weapons, 0))]);
        crate::ui::dispatch_actions(&mut app, actions);
        assert_eq!(app.tool, crate::app::ToolKind::Scenario);
        assert_eq!(app.session.selected(), None);

        // Removing entry 0 moves the old entry 1 into that slot.
        app.session.remove_entry(BlockKind::Weapons, 0).unwrap();
        let live = mirror::Scene::shown(&app);
        assert!(live.linked.is_empty());
        let hit = clicked_live(&app, &ray, &live.linked, None).unwrap();
        assert_eq!(hit.placement, None);
        select::apply(&mut app, hit, false);
        assert_eq!(select::selected_object(&app), Some(id));
        assert_eq!(app.selection(), Some(crate::app::Selection::Tag(scenario_edit::fixture::id(2))));
        // Choosing this same definition in the tag tree selects all instances of it.
        app.dispatch(Action::Navigate(crate::app::NavAction::SelectTag(
            scenario_edit::fixture::id(2),
        )));
        assert_eq!(select::selected_object(&app), None);
    }
}
