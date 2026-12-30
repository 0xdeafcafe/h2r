//! The 3D viewport: the scenario crate's offscreen wgpu renderer
//! ([`scenario_edit::render::Viewport`]: the sky, the textured structure
//! BSP, the placed objects' models and a glyph per placement without one)
//! registered with `dear-imgui-wgpu` as an external texture and drawn as
//! an ImGui image, with picking (Ctrl/Cmd adds to the selection), the
//! game-editor camera of [`crate::camera`], an ImGuizmo move, rotate or
//! scale gizmo on the selection with grid and angle snapping, and placing
//! a new entry where the cursor meets the level.
pub(crate) mod action;
pub(crate) mod area;
pub(crate) mod cloud_marks;
pub(crate) mod daylight;
pub(crate) mod desk;
#[cfg(not(feature = "native"))]
pub(crate) mod edit_picture;
#[cfg(any(test, not(feature = "native")))]
mod edited_surface;
pub(crate) mod gameplay;
mod geometry_tool;
pub(crate) mod gizmo_look;
pub(crate) mod gizmo_mark;
#[cfg(not(feature = "native"))]
mod ground_picture;
pub(crate) mod left_behind;
pub(crate) mod live_records;
pub(crate) mod menus;
pub(crate) mod mirror;
pub(crate) mod modal;
pub(crate) mod nav;
pub(crate) mod picture_depth;
pub(crate) mod picture_marks;
pub(crate) mod placed;
mod placement_outline;
pub(crate) mod placements;
pub(crate) mod placing;
mod pool_tool;
pub(crate) mod selection_outline;
pub(crate) mod stage;
mod standing_on;
mod teach;
pub(crate) mod terrain_tool;
pub(crate) mod tools;
mod volume_faces;
pub(crate) use volume_faces::{FACE_NAMES, resize_face};
mod used_marks;
pub(crate) mod water_picture;
pub(crate) mod water_tool;
pub(crate) mod world_marks;
pub(crate) mod worn;

// The tools with documents of their own, and the game's picture.
mod game_setup;
#[cfg(feature = "native")]
mod level_tools;
#[cfg(not(feature = "native"))]
#[path = "viewport/no_tools.rs"]
mod level_tools;

pub(crate) mod blockout;
#[cfg(feature = "native")]
pub(crate) mod blockout_textured;
pub(crate) mod brush;
pub(crate) mod bsp_area;
mod bsp_build;
#[cfg(all(test, feature = "native"))]
pub(crate) use bsp_build::pull_arrows;
pub(crate) mod bsp_whole;
pub(crate) mod building_tool;
pub(crate) mod camera_keys;
pub(crate) mod camera_tool;
pub(crate) mod camera_track;
pub(crate) mod cinematics;
pub(crate) mod creatures;
#[cfg(feature = "native")]
mod decals;
pub(crate) mod encounters;
pub(crate) mod event_tool;
pub(crate) mod fog_tool;
pub(crate) mod edges_tool;
pub(crate) mod measure_tool;
pub(crate) mod slice_tool;
pub(crate) mod join_tool;
mod mist_tool;
pub(crate) mod framing;
pub(crate) mod ghost;
pub(crate) mod launch;
#[cfg(feature = "native")]
pub(crate) mod level;
mod light_tool;
mod lighting;
pub(crate) mod mesh_tool;
#[cfg(feature = "native")]
mod paint;
mod path_mesh;
pub(crate) mod path_tool;
pub(crate) mod place_tools;
#[cfg(feature = "native")]
pub(crate) mod playtest;
#[cfg(feature = "native")]
pub(crate) mod readiness;
#[cfg(feature = "native")]
mod apart_marks;
#[cfg(feature = "native")]
mod round_marks;
pub(crate) mod scatter;
pub(crate) mod sculpt;
mod sky_tool;
#[cfg(feature = "native")]
mod spots_overlay;
mod structures;
#[cfg(feature = "native")]
mod world_pick;

pub use action::StageAction;
pub use tools::{Pointer, Press};

use std::collections::BTreeSet;
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, Ui};
use dear_imgui_wgpu::{ExternalTextureId, WgpuRenderer};
use dear_imguizmo::{GizmoUi, GuizmoExt, Mode, MoveType, Operation};
use move_teach::Footing;
use scenario_edit::gameplay_view::Projected;
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::render::{self, Viewport};
use scenario_edit::volumes::Frame;
use scenario_edit::{BlockKind, Session, geometry};

use crate::camera;
use crate::ui::kit::pad::{self, Does, Fly};
use stage::{Live, Stage};

/// Draws the Textures tool's painted bitmaps in `vp`'s native level, as the
/// live viewport does (`view.snapshot` builds its own): how many textures
/// were written (docs/apps/studio/realtime-edits.md, R15).
#[cfg(feature = "native")]
pub(crate) fn follow_paint(vp: &mut Viewport, queue: &wgpu::Queue, desk: &desk::Desk<'_>) -> usize {
    paint::Painted::default().sync(vp, queue, desk).written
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
pub fn gizmo_action(op: GizmoOp, t: &scenario_edit::Transform, operation: Operation, model: &[f32; 16]) -> StageAction {
    if operation == Operation::SCALE_UNIFORM {
        let x = [model[0], model[1], model[2]];
        return StageAction::GestureScale(geometry::dot(x, x).sqrt());
    }
    let (pos, ypr) = geometry::decompose(model);
    let ypr = match t.rotation {
        _ if op != GizmoOp::Rotate => t.ypr(),
        Some(_) => ypr,
        None => [0.0; 3],
    };
    let position = if op == GizmoOp::Rotate { t.position } else { pos };
    StageAction::GestureSet { position, ypr }
}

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

/// The picture a frame is drawn over, for the tools: the camera it was
/// drawn from, its place in points, and whether the game drew the marks.
#[derive(Clone, Copy)]
struct Over<'a> {
    camera: &'a geometry::Camera,
    origin: [f32; 2],
    size: [f32; 2],
    by_game: bool,
}

impl Over<'_> {
    fn rect(&self) -> [f32; 4] {
        [self.origin[0], self.origin[1], self.size[0], self.size[1]]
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

/// What ImGuizmo did to the selected placement in a frame: from `t`, to
/// `model`.
struct Dragged<'a> {
    t: &'a scenario_edit::Transform,
    op: Operation,
    model: &'a [f32; 16],
    using: bool,
    changed: bool,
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
    desk: &desk::Desk<'_>,
    live: Option<&dyn Live>,
    ray: &geometry::Ray,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
) -> bool {
    live.and_then(|l| l.pick(ray)).is_none()
        && matches!(pick_action(desk.session, ray, false, desk.layers, linked, projected), Some(StageAction::Select(None)))
        && desk.session.surface_hit_visible(ray, desk.layers).is_none()
}

/// A left click at `ray`, on the viewport or the Game panel's picture:
/// the nearest live object or authored thing under the pointer that the
/// level does not hide; with `extend` (Ctrl/Cmd) it adds to or takes from
/// the selection. `skip` picks the thing that many behind it, wrapping
/// (Alt-click, or a click again on the same spot).
#[allow(clippy::too_many_arguments)]
pub(crate) fn pick_click(
    desk: &desk::Desk<'_>,
    live: Option<&dyn Live>,
    ray: &geometry::Ray,
    extend: bool,
    skip: usize,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
    actions: &mut Vec<StageAction>,
) {
    if extend || skip == 0 {
        if select_live_at(desk, live, ray, linked, projected, extend, actions).is_some() {
            return;
        }
        if let Some(action) = pick_action(desk.session, ray, extend, desk.layers, linked, projected) {
            actions.push(action);
        }
        return;
    }
    // Cycling: the live object is the first of the things under the pointer.
    let hit = clicked_live(desk, live, ray, linked, projected);
    let stack = pick_stack(desk.session, ray, desk.layers, linked, projected);
    let n = usize::from(hit.is_some()) + stack.len();
    if n == 0 {
        actions.push(StageAction::Select(None));
        return;
    }
    let mut at = skip % n;
    if let Some((live, hit)) = live.zip(hit) {
        if at == 0 {
            actions.push(live.pick_action(hit, false));
            return;
        }
        at -= 1;
    }
    actions.push(stack[at].clone());
}

/// Where the pointer is for [`ViewportView::camera_input`]: over the
/// picture or not, Alt held, a gizmo in use, the mouse in points, the ray
/// under it, and where the picture lies.
#[derive(Clone, Copy)]
pub(crate) struct CameraPointer {
    pub hovered: bool,
    pub alt: bool,
    pub using_gizmo: bool,
    pub mouse: [f32; 2],
    pub ray: scenario_edit::geometry::Ray,
    pub origin: [f32; 2],
    pub size: [f32; 2],
}

/// A group row of the Outliner that has marks in the World.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListRow {
    Kind(BlockKind),
    Volumes,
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

thread_local! {
    /// The pictures let go of since the last frame began ([`Gpu::retire`]).
    static RETIRED: std::cell::RefCell<Vec<ExternalTextureId>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Gpu<'_> {
    /// Lets go of a picture. What was drawn before in this frame may show it
    /// still, and a frame that shows a picture that is gone is not drawn at
    /// all: it goes when the next one begins.
    pub fn retire(&mut self, id: ExternalTextureId) {
        RETIRED.with_borrow_mut(|gone| gone.push(id));
    }

    /// Once as a frame begins: the frame before is on its way.
    pub(crate) fn free_retired(&mut self) {
        for id in RETIRED.take() {
            let _ = self.renderer.unregister_external_texture(id);
        }
    }
}

/// The World's picture this frame, for [`ViewportView::draw`]: where the
/// game's frame was drawn (in points) and the camera it was drawn from.
#[derive(Clone, Copy, Debug)]
pub struct World {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    /// The camera the game drew the frame from
    /// (`play::camera::Pose::camera`).
    pub camera: geometry::Camera,
    /// Studio's camera steers the picture (the Free cam): the mouse and
    /// keys fly it, and the game draws from it at its next frame.
    pub steer: bool,
    /// Escape this frame, with no popup open and no game holding the keys:
    /// the armed tool is put down.
    pub cancel: bool,
    /// The marks are in the picture already: the game drew them, and the
    /// captions and handles alone go over it.
    pub marks_by_game: bool,
    /// The gizmo is in the picture already: ImGuizmo's handles are clear.
    pub gizmo_by_game: bool,
}

impl World {
    /// The picture that is the last item drawn, seen from `camera`, which
    /// the pointer steers; Studio draws the marks and the gizmo.
    pub fn of_item(ui: &Ui, camera: geometry::Camera) -> Self {
        Self {
            origin: ui.item_rect_min(),
            size: ui.item_rect_size(),
            camera,
            steer: true,
            cancel: false,
            marks_by_game: false,
            gizmo_by_game: false,
        }
    }
}

/// The viewport's GPU state and camera interaction.
pub struct ViewportView {
    /// What the tools with documents of their own keep between frames.
    pub(crate) tools: level_tools::ToolView,
    live_scene: mirror::SceneCache,
    pub op: GizmoOp,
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
    /// A controller moves the camera.
    piloted: bool,
    /// The next left click in the viewport places a new entry of this
    /// block there (a copy of the entry, when given).
    pub placing: Option<(BlockKind, Option<usize>)>,
    /// The next left click places this ground label there, facing the way
    /// the camera looks (the AI and objectives group).
    pub placing_label: Option<scenario_edit::LabelKind>,
    /// Each left click places this tag there (`tag:<class>:<path>`), until
    /// it is put away.
    pub placing_tag: Option<String>,
    turning_piece: Option<tools::PieceDrag>,
    /// The ray under the pointer, wherever it is, as the last picture was
    /// drawn: what a thing carried over the picture lands on.
    pub(crate) under: Option<geometry::Ray>,
    /// The open world revision in which the next click places editor text.
    placing_text: Option<u64>,
    /// The next left drag on the level draws a trigger volume
    /// ([`tools::drawn_volume`]).
    pub drawing_volume: bool,
    /// The Volume tool is in hand: the volumes it works on draw, and the
    /// selected one has its gizmo, whatever the layers say.
    pub(crate) volume_tool: bool,
    /// The drawn volume's first corner, and the surface it was pressed on.
    volume_from: Option<(GizmoSurface, [f32; 3])>,
    pub(crate) volume_faces: bool,
    pub(crate) volume_isolate: bool,
    pub(crate) volume_keep_opposite: bool,
    pub(crate) volume_face: usize,
    volume_hover_face: Option<usize>,
    volume_drag: Option<volume_faces::FaceDrag>,
    path_trim: Option<path_tool::TrimDrag>,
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
    hover_at: Option<([f32; 2], geometry::Camera, u64)>,
    hover_live: Option<u32>,
    /// A grab, rotate or scale of the selection in progress
    /// ([`modal`]): it has the keyboard and the mouse.
    pub(crate) modal: Option<modal::Modal>,
    /// The add and pie menus and the More lists the keys open
    /// ([`menus`], `ui::viewport_menus`).
    pub(crate) menus: menus::Menus,
    /// The handles on the selected flag's area.
    area: area::AreaHandles,
    /// Where the last frame showed the image: origin and size in points.
    shown: Option<[f32; 4]>,
    /// The lens and pose the picture actually used, including any crop.
    pub(crate) drawn_by: Option<geometry::Camera>,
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
    /// [`Self::on_handle`].
    on_handle: bool,
    /// The viewport gizmo's screen disc this frame (centre, radius).
    gizmo_disc: Option<([f32; 2], f32)>,
    /// The placement or volume gizmo being run is the World's: `decorate`
    /// leaves it in `gizmo_seen` for the game to draw.
    world_gizmo: bool,
    /// [`World::gizmo_by_game`] of the picture being drawn over.
    gizmo_by_game: bool,
    /// The game draws the gizmo being run: ImGuizmo's handles are clear.
    game_draws_gizmo: bool,
    /// The World's gizmo this frame, as `editor.marks` takes it.
    gizmo_seen: Option<gizmo_mark::GizmoMark>,
    /// `teach` draws this gizmo's marks, so `decorate` draws none.
    teaching: bool,
    /// The run that the handle under the pointer begins.
    taught_handle: Option<move_teach::Run>,
    /// The tool in hand takes X, Y and Z (the World screen says).
    pub(crate) axis_runs: bool,
    /// The selection's label this frame (x0, y0, x1, y1) and its text.
    selection_chip: Option<([f32; 4], String)>,
    /// The placements' captions over the game's picture.
    picture_marks: picture_marks::PictureMarks,
    light_ink: light_tool::LightOutlines,
    surgery_ink: selection_outline::Outline,
    /// Where what is on its way stood ([`left_behind`]).
    left: left_behind::Left,
    /// What the move that is under way does about the ground.
    footing: Footing,
    /// A drag was put back with the button still down: nothing is taken
    /// hold of until it comes up.
    let_go: bool,
    /// The placements that the picture under it has no model of: their marks
    /// draw whatever Show says.
    pub(crate) unseen: Arc<BTreeSet<(BlockKind, usize)>>,
    /// The Outliner row whose marks draw, one a tree (`ui::placement_tree`),
    /// and the frame it was last drawn picked on.
    listed: [Option<(ListRow, usize)>; 2],
    /// What the overlays' world marks keep between frames.
    world_marks: world_marks::State,
    /// The frame a level's picture is taken in, while one is up.
    pub(crate) framing: Option<framing::Framing>,
    /// The clean picture being framed, before editor marks, and the part on screen.
    pub(crate) crop_source: Option<(dear_imgui_rs::TextureId, [u32; 2], [u32; 2])>,
    /// A screen has the picture alone: no mark and no tool of the World is over
    /// it, and the pointer is the screen's.
    pub(crate) bare: bool,
    /// What the last bare picture was drawn from, and where it is.
    pub(crate) bare_by: Option<Bare>,
}

/// A picture of the World with nothing over it: the camera it was drawn from,
/// and where it is on the screen.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bare {
    pub camera: geometry::Camera,
    /// The pointer is on it.
    pub hovered: bool,
    pub origin: [f32; 2],
    pub size: [f32; 2],
}

impl Default for ViewportView {
    fn default() -> Self {
        Self::new()
    }
}

impl ViewportView {
    /// The visible placement under a field's link drag.
    pub(crate) fn link_pick(&self, session: &Session, layers: &Layers) -> Option<(BlockKind, usize)> {
        gameplay::pick(session, self.under.as_ref()?, layers, &BTreeSet::new(), Some(self.picture_marks.projected()))
    }

    pub fn new() -> Self {
        Self {
            tools: Default::default(),
            live_scene: Default::default(),
            op: GizmoOp::Translate,
            local: false,
            snap: Snap::default(),
            camera: camera::Controller::new(),
            camera_world: None,
            flying: false,
            orbiting: false,
            panning: false,
            piloted: false,
            placing: None,
            placing_label: None,
            placing_tag: None,
            turning_piece: None,
            under: None,
            placing_text: None,
            drawing_volume: false,
            volume_tool: false,
            volume_from: None,
            volume_faces: false,
            volume_isolate: false,
            volume_keep_opposite: true,
            volume_face: 0,
            volume_hover_face: None,
            volume_drag: None,
            path_trim: None,
            hovered: false,
            cycle: None,
            alt_press: None,
            cycle_next: false,
            hover: None,
            hover_at: None,
            hover_live: None,
            modal: None,
            menus: Default::default(),
            area: Default::default(),
            shown: None,
            drawn_by: None,
            holds: GizmoHolds::default(),
            drag: [None; 2],
            slide_drag: [None, None],
            handle: [MoveType::NONE; 2],
            on_handle: false,
            gizmo_disc: None,
            world_gizmo: false,
            gizmo_by_game: false,
            game_draws_gizmo: false,
            gizmo_seen: None,
            teaching: false,
            taught_handle: None,
            axis_runs: false,
            selection_chip: None,
            picture_marks: Default::default(),
            light_ink: Default::default(),
            surgery_ink: Default::default(),
            left: Default::default(),
            footing: Footing::default(),
            let_go: false,
            unseen: Default::default(),
            listed: [None; 2],
            world_marks: Default::default(),
            framing: None,
            crop_source: None,
            bare: false,
            bare_by: None,
        }
    }

    /// Where the last frame drew the World over the game's picture
    /// (x, y, width, height in points).
    pub fn shown(&self) -> Option<[f32; 4]> {
        self.shown
    }

    pub fn hovered(&self) -> bool {
        self.hovered
    }

    /// Where the picture last shown has the place `at` of the level. None
    /// behind the camera, and before there is a picture.
    pub(crate) fn spot(&self, at: [f32; 3]) -> Option<[f32; 2]> {
        let ([x, y, w, h], camera) = (self.shown?, self.drawn_by.as_ref()?);
        let [u, v] = camera.project(at, w / h.max(1.0))?;
        Some([x + u * w, y + v * h])
    }

    /// The marks the World would draw over a `size` picture from `camera`,
    /// projected as a frame's draw projects them: a click picks only what
    /// is drawn (`tool_input`'s `projected`).
    #[cfg(test)]
    pub(crate) fn project_marks_for_tests(&mut self, stage: &dyn Stage, camera: &geometry::Camera, size: [u32; 2]) {
        self.picture_marks.refresh(&stage.desk(), camera, size);
    }

    /// The open group row picked in the Outliner's tree `slot` on `frame`:
    /// its marks draw while the tree says so.
    pub(crate) fn list(&mut self, slot: usize, row: Option<ListRow>, frame: usize) {
        self.listed[slot] = row.map(|row| (row, frame));
    }

    /// The marks being worked on (`picture_marks::Focus`): the Outliner's
    /// row, what the armed tool places, and what the pointer is over.
    fn focus(&self, stage: &dyn Stage, frame: usize) -> picture_marks::Focus {
        let volumes = self.volume_tool || self.drawing_volume || self.tools.on_volumes() || self.volume_faces;
        let mut focus = picture_marks::Focus { volumes, hover: self.hover, live_hover: self.hover_live, unseen: Arc::clone(&self.unseen), ..Default::default() };
        if self.volume_isolate {
            focus.isolated_volume = stage.desk().session.selected_volume();
        }
        // The face handles draw their own box, in hand or not. So does the
        // Event tool for the area of its event.
        focus.preview_volume = if self.volume_faces {
            volume_faces::selected(&stage.desk()).map(|(index, _)| index)
        } else {
            self.tools.event_area()
        };
        focus.isolated_volume = focus.isolated_volume.or(self.tools.event_area());
        // A tree that is not drawn any more says nothing.
        for (row, _) in self.listed.iter().flatten().filter(|(_, at)| frame.saturating_sub(*at) <= 2) {
            match row {
                ListRow::Kind(kind) => {
                    focus.kinds.insert(*kind);
                }
                ListRow::Volumes => focus.volumes = true,
            }
        }
        focus.kinds.extend(self.placing.map(|(kind, _)| kind));
        focus.kinds.extend(self.placing_label.map(|_| BlockKind::NetgameFlags));
        focus.kinds.extend(stage.forge_block());
        level_tools::focus(&stage.desk(), &mut focus);
        focus
    }

    /// Whether the camera has the mouse (keyboard shortcuts then fly).
    pub fn looking(&self) -> bool {
        self.flying
    }

    pub(crate) fn hide_surface(&mut self) {
        self.hovered = false;
        self.on_handle = false;
        self.flying = false;
        self.orbiting = false;
        self.panning = false;
        self.piloted = false;
        self.shown = None;
    }

    /// Last frame the pointer was on one of the gizmo's handles with the
    /// button up, or dragged one. ImGuizmo takes a press only where no other
    /// part is, so the picture under it steps back
    /// (`ui::game_view::draw_picture`).
    pub(crate) fn on_handle(&self) -> bool {
        self.on_handle
    }

    /// The World over the game's picture (docs/apps/studio/frame.md, "One
    /// World"): the caller has just drawn the game's frame as the last item
    /// at `world.origin`, `world.size`; this draws the editor's overlays
    /// over it with the camera the game drew it from, and runs every tool's
    /// input on it. The actions it asks for go to `actions`. The `stage` is
    /// all it needs of the program round it
    /// (docs/apps/studio-web/viewport-desk.md, "In a screen").
    pub(crate) fn draw(&mut self, ui: &Ui, stage: &mut dyn Stage, gpu: &mut Gpu<'_>, world: &World, actions: &mut Vec<StageAction>) {
        let World { origin, size, camera: drawn_by, steer, cancel, marks_by_game: by_game, gizmo_by_game } = *world;
        self.gizmo_by_game = gizmo_by_game;
        let hovered = ui.is_item_hovered();
        self.hovered = hovered;
        let over = Over { camera: &drawn_by, origin, size, by_game };
        let rect = over.rect();
        self.shown = Some(rect);
        self.drawn_by = Some(drawn_by);
        let aspect = size[0] / size[1].max(1.0);
        stage.begin_world(aspect);
        if self.bare {
            self.bare_by = Some(Bare { camera: drawn_by, hovered, origin, size });
            (self.under, self.hover, self.hover_live) = (None, None, None);
            self.on_handle = false;
            if let Some(live) = stage.live_mut() {
                live.point_ray(None);
            }
            return;
        }
        if self.frame_picture(ui, stage, world) {
            self.under = None;
            self.hover = None;
            self.hover_live = None;
            if let Some(live) = stage.live_mut() {
                live.point_ray(None);
            }
            return;
        }
        // The game draws every placement itself: no live object stands
        // for one in Studio's place.
        let linked = BTreeSet::new();
        level_tools::begin(ui, stage, &over, actions);
        let face_hit = self.volume_face_input(ui, stage, &over, hovered, cancel);
        let labelled = labels_selection(&stage.desk());
        // The layer overlays, then the placements' marks and captions,
        // hidden behind the level (`picture_marks`, `picture_depth`).
        let captions = {
            let _t = crate::perf::span("viewport.labels");
            let (live, live_changed) = self.live_scene.shown(&stage.desk(), stage.live());
            // The game draws the markers and volumes, and every overlay's
            // world marks, once it holds them (`play::presence::placements`):
            // until then these are Studio's, and after it only the captions
            // and handles stay (`world_marks`).
            self.picture_marks.set_game_draws(by_game);
            let focus = self.focus(stage, ui.frame_count());
            let focus = picture_marks::Focus {
                surface_outline: self.tools.structure_hover.is_some() || live_holds_a_surface(stage),
                ..focus
            };
            self.picture_marks.set_focus(focus);
            self.picture_marks.set_live_scene(Arc::clone(&live));
            let desk = stage.desk();
            let extras = world_marks::collect(&mut self.world_marks, &desk, &live, live_changed, |marks| self.tools.world(&desk, ui.frame_count(), marks));
            self.picture_marks.set_extras(extras);
            let unshown = if by_game {
                Vec::new()
            } else {
                self.world_marks.unshown(|marks| {
                    structures::unshown(&desk, marks);
                    self.tools.unshown(&desk, marks);
                })
            };
            self.picture_marks.set_unshown(unshown);
            live.overlay(ui, &drawn_by, rect, by_game);
            level_tools::under(ui, &desk, &over, self.tools.camera.on);
            self.tools.event.names(ui, &desk, &over);
            used_marks::overlay(ui, &desk, &drawn_by, rect);
            if self.volume_faces {
                self.picture_marks.draw_geometry(ui, &desk, &drawn_by, rect);
                let avoid = self.draw_volume_faces(ui, &desk, &over);
                mirror::draw_labels(ui, &drawn_by, rect, self.picture_marks.labels(), labelled, &avoid)
            } else {
                self.picture_marks.draw(ui, &desk, &drawn_by, rect, labelled)
            }
        };
        self.tools.squad.outline(ui, &stage.desk(), &drawn_by, rect, hovered && !self.flying, self.picture_marks.depth());
        mesh_tool::surgery_outline(&mut self.surgery_ink, ui, &stage.desk(), &drawn_by, rect, self.picture_marks.depth());
        let shots = hovered && !face_hit && !self.flying && !self.tools.camera.on;
        let over_setup = level_tools::setup_pick(ui, &stage.desk(), &over, shots, actions);
        // Say what the markers are, for the game to draw.
        if let Some(placed) = self.picture_marks.placed()
            && let Some(live) = stage.live_mut()
        {
            live.show_marks(placed);
        }

        self.let_go &= ui.is_mouse_down(MouseButton::Left);
        ui.guizmo().enable(!self.let_go);
        self.left_behind(ui, stage, gpu, &over);
        self.gizmo_seen = None;
        let (over_gizmo, using_gizmo) = self.gizmo(ui, stage, &drawn_by, origin, size);
        let on_handle = using_gizmo || (over_gizmo && !ui.is_mouse_down(MouseButton::Left));
        if on_handle != std::mem::replace(&mut self.on_handle, on_handle) {
            crate::perf::keep_drawing("the handle under the pointer");
        }
        let (over_gizmo, using_gizmo) = (over_gizmo || face_hit, using_gizmo || self.volume_drag.is_some());
        // The game draws the placement's or volume's gizmo: say where it is
        // and which handle is hot or held (`play::presence`).
        if let Some(mark) = self.gizmo_seen.take()
            && let Some(live) = stage.live_mut()
        {
            live.show_gizmo(mark);
        }
        // The selection's brackets and label, clear of the gizmo and the
        // captions.
        self.selection_widget(ui, &stage.desk(), &drawn_by, rect, labelled, &captions);
        // The area's handles, on the selected netgame flag.
        let (over_area, using_area) = self.area.run(ui, stage, origin, size, &drawn_by);
        let (over_tool, using_tool) = self.run_tools(ui, stage, gpu, &over, hovered && !over_gizmo && !using_gizmo);
        let (over_gizmo, using_gizmo) = (over_gizmo || over_area || over_tool || over_setup, using_gizmo || using_area || using_tool);

        let io = ui.io();
        let alt = io.key_alt();
        let cmd = io.key_ctrl() || io.key_super();
        let m = io.mouse_pos();
        let uv = [(m[0] - origin[0]) / size[0], (m[1] - origin[1]) / size[1]];
        let ray = drawn_by.ray(uv[0], uv[1], aspect);
        self.under = Some(ray);
        if hovered && stage.desk().tool_options.readout {
            let hit = stage.desk().session.surface_hit_visible(&ray, stage.desk().layers);
            stage.desk_mut().tool_options.pointer = hit.map(|p| if self.snap.grid { snap_to_grid(p, self.snap.grid_step) } else { p });
        }
        let world_rev = stage.desk().session.world_rev();
        if let Some(live) = stage.live_mut() {
            live.point_ray(hovered.then_some((ray, world_rev)));
        }
        // What the pointer is over, found again only when it moves: its
        // annotation draws in its hover state from the next frame. The
        // marks are packed at the picture's size in points.
        let pixel = std::array::from_fn(|i| uv[i] * size[i].clamp(1.0, 8192.0));
        let pointer_at = (hovered && !self.flying && !using_gizmo).then_some(pixel);
        let projected = Some(self.picture_marks.projected());
        let cluster = projected.and_then(|p| p.clusters.iter().find(|c| c.hit(pixel)))
            .map(|c| c.bounds);
        let dot = projected.and_then(|p| p.dot_at(pixel));
        let desk = stage.desk();
        let pointer_key = pointer_at.map(|at| (at, drawn_by, desk.session.markers_rev()));
        if pointer_key.is_none() || pointer_key != self.hover_at {
            self.hover_at = pointer_key;
            let target = pointer_at.filter(|_| cluster.is_none()).and_then(|_| {
                dot.or_else(|| gameplay::hover_target(desk.session, &ray, desk.layers, &linked, projected))
            });
            let live_target = pointer_at
                .filter(|_| cluster.is_none() && dot.is_none() && geometry_tool::objects(&desk)
                    && !geometry_tool::editing_mesh(&desk) && !self.tool_armed() && !stage.forge_armed())
                .and_then(|_| clicked_live(&desk, stage.live(), &ray, &linked, projected));
            let (target, live_id) = match live_target {
                Some(hit) => (hit.placement.map(|(b, i)| scenario_edit::gameplay_view::Target::Placement(b, i)), Some(hit.object)),
                None => (target, None),
            };
            if (self.hover, self.hover_live) != (target, live_id) {
                (self.hover, self.hover_live) = (target, live_id);
                crate::perf::keep_drawing("gameplay hover");
            }
            // The authored decal marker has only a position. Let the
            // running picture supply the actual quad under the pointer.
            let surface = target.is_none() || matches!(target,
                Some(scenario_edit::gameplay_view::Target::Placement(BlockKind::Decals, _)));
            let free = pointer_at.is_some() && surface && live_id.is_none() && cluster.is_none();
            self.hover_rest(stage, &ray, &linked, uv, free);
        }
        self.hover_marks(ui, stage, &over, uv, hovered && !over_gizmo && !alt && !self.flying);

        // Camera: right button looks and flies, Alt + left orbits, middle
        // pans, the wheel dollies (or sets the fly speed while flying). The
        // live view sends the moved eye after drawing. A Placed camera
        // stays where it was put.
        if steer {
            self.camera_input(ui, stage, CameraPointer { hovered, alt, using_gizmo, mouse: m, ray, origin, size });
        }

        // The pointer from the camera the picture was drawn from, as the
        // cursor's hover above.
        let pointer = Pointer::at(drawn_by, uv, aspect);
        // A middle click that does not drag opens the pie menu; a drag pans.
        self.menus.pointer = hovered.then_some(pointer);
        if stage.forge_dragging() {
            let end = [origin[0] + size[0], origin[1] + size[1]];
            let hit = self.level_hit(stage, &pointer).map(|p| p.point);
            if stage.forge_drop(ui, [origin, end], hit) {
                return;
            }
        }
        if hovered && ui.is_mouse_clicked(MouseButton::Middle) {
            self.menus.middle = Some(m);
        }
        if ui.is_mouse_released(MouseButton::Middle) && self.menus.middle_click(m) && hovered && self.modal.is_none() {
            self.ask_menu(stage, menus::Ask::Pie, m);
        }
        // A grab, rotate or scale has the pointer until it is kept or cancelled.
        if face_hit || self.modal_input(ui, stage, &pointer, actions) {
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
        if self.tool_takes(ui, stage, &pointer, press, hovered && !over_gizmo, size) {
            return;
        }
        let double =
            hovered && !alt && !over_gizmo && ui.is_mouse_double_clicked(MouseButton::Left);
        let editing_mesh = geometry_tool::editing_mesh(&stage.desk());
        // Double-click focuses what is under the cursor: a live object or a
        // placement, else the surface. An armed tool takes the click
        // instead.
        // In edit mode it selects the loop under the cursor.
        let objects = geometry_tool::objects(&stage.desk());
        if press.pressed && !self.tool_armed() && !stage.forge_armed()
            && !editing_mesh && objects
        {
            if let Some(bounds) = cluster {
                let to = gameplay::frame_cluster(&drawn_by, &bounds, aspect);
                self.camera.go_to(stage.desk_mut().session.camera_mut(), to);
                crate::perf::keep_drawing("frame marker cluster");
                return;
            }
            if let Some(target) = dot {
                use scenario_edit::gameplay_view::Target;
                let action = match target {
                    Target::Placement(b, i) if cmd => StageAction::ToggleSelect((b, i)),
                    Target::Placement(b, i) => StageAction::Select(Some((b, i))),
                    Target::Volume(i) => StageAction::SelectVolume(Some(i)),
                    // Read only: it is hovered, not selected.
                    Target::SpawnZone(_) => return,
                };
                actions.push(action);
                if double && !cmd {
                    actions.push(StageAction::FocusSelected);
                }
                return;
            }
        }
        if double && !self.tool_armed() && !editing_mesh && objects {
            self.focus_at(stage, &ray, &linked, actions);
            return;
        }
        if self.placing_tag.is_some() && !stage.forge_armed() && !press.cancel
            && self.piece_input(ui, stage, &pointer, press, actions)
        {
            return;
        }
        let press = Press { double, ..press };
        // The armed tool, or a pick (Ctrl/Cmd adds to or takes from the
        // selection).
        self.tool_input(stage, GizmoSurface::Viewport, &pointer, press, &linked, actions);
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
        stage: &mut dyn Stage,
        ray: &geometry::Ray,
        linked: &BTreeSet<(BlockKind, usize)>,
        actions: &mut Vec<StageAction>,
    ) {
        let ray = *ray;
        let projected = Some(self.picture_marks.projected());
        if let Some(point) = select_live_at(&stage.desk(), stage.live(), &ray, linked, projected, false, actions) {
            let to = camera::focus_point(stage.desk().session.camera(), point, 30.0);
            self.camera.go_to(stage.desk_mut().session.camera_mut(), to);
            return;
        }
        match gameplay::pick(stage.desk().session, &ray, stage.desk().layers, linked, projected) {
            Some(hit) => {
                actions.push(StageAction::Select(Some(hit)));
                actions.push(StageAction::FocusSelected);
            }
            None => {
                if let Some(volume) = gameplay::pick_volume(stage.desk().session, &ray, stage.desk().layers, projected) {
                    actions.push(StageAction::SelectVolume(Some(volume)));
                    actions.push(StageAction::FocusSelected);
                } else if let Some(pick) = stage.desk().session.pick_nav(&ray, stage.desk().layers) {
                    actions.push(StageAction::SelectNav(Some(pick)));
                    actions.push(StageAction::FocusSelected);
                } else if let Some((_, id)) = structure_hit(stage.desk().session, &ray, stage.desk().layers, &[]) {
                    actions.push(StageAction::SelectStructure(Some(id)));
                    actions.push(StageAction::FocusSelected);
                } else if let Some(action) = geometry_tool::area_at(stage, &ray) {
                    actions.push(action);
                } else if let Some(surface) = stage.desk().session.pick_surface(&ray, stage.desk().layers) {
                    actions.push(StageAction::SelectSurface(Some(surface)));
                    actions.push(StageAction::FocusSelected);
                } else if let Some(p) = stage.desk().session.surface_hit_visible(&ray, stage.desk().layers) {
                    let to = camera::focus_point(stage.desk().session.camera(), p, 30.0);
                    self.camera.go_to(stage.desk_mut().session.camera_mut(), to);
                } else {
                    level_tools::focus_sky(stage, &ray);
                }
            }
        }
    }

    /// The gizmo on the primary selection over the picture `camera` drew;
    /// the rest of a multi-selection moves with it. The game draws every
    /// placement, so the gizmo shows on any selected placement whose layer
    /// is on. Returns whether the mouse is over it and whether it is being
    /// dragged.
    fn gizmo(&mut self, ui: &Ui, stage: &mut dyn Stage, camera: &geometry::Camera, origin: [f32; 2], size: [f32; 2]) -> (bool, bool) {
        let aspect = size[0] / size[1].max(1.0);
        self.gizmo_disc = None;
        self.taught_handle = None;
        let view = geometry::flat(&camera.view());
        let proj = geometry::flat(&camera.proj(aspect));
        if let Some(r) = self.tool_gizmo(ui, stage, camera, origin, size, &view, &proj) {
            return r;
        }
        // The geometry mode has no placement gizmo: only edit mode's own.
        let objects = geometry_tool::objects(&stage.desk());
        let session = stage.desk().session;
        let shown = objects
            && (session.selected_stood().is_some()
                || session.selected().is_some_and(|(kind, _)| stage.desk().layers.placement(kind)));
        let at = GizmoAt {
            surface: GizmoSurface::Viewport,
            camera: *camera,
            origin,
            size,
            aspect,
        };
        self.gizmo_at(ui, stage, &at, shown)
    }

    /// The camera's mouse and keys, over the World's picture whichever
    /// draws it (Studio's own drawing or the game's picture): right button
    /// looks and flies, Alt + left orbits, middle pans, the wheel dollies
    /// (or sets the fly speed while flying). A controller flies it with no
    /// button held (`ui::kit::pad`). The game's picture follows the moved
    /// camera through `render.view` (`play::camera`).
    pub(crate) fn camera_input(&mut self, ui: &Ui, stage: &mut dyn Stage, at: CameraPointer) {
        let io = ui.io();
        // A modal transform's right click cancels it, not flies.
        if at.hovered
            && !self.tools.ate_right()
            && self.modal.is_none()
            && ui.is_mouse_clicked(MouseButton::Right)
        {
            self.flying = true;
        }
        if !ui.is_mouse_down(MouseButton::Right) {
            self.flying = false;
        }
        if at.hovered && at.alt && !at.using_gizmo && ui.is_mouse_clicked(MouseButton::Left) {
            self.alt_press = Some(at.mouse);
            let pivot = stage
                .desk()
                .session
                .selection_sphere()
                .map(|(c, _)| c)
                .or_else(|| stage.desk().session.surface_hit_visible(&at.ray, stage.desk().layers))
                .unwrap_or(stage.desk().session.camera().target);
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
        if self.camera_world != Some(stage.desk().session.world_rev()) {
            self.camera.reset();
            self.camera_world = Some(stage.desk().session.world_rev());
        }
        let mode = stage.live().map_or_else(Default::default, |live| live.camera_mode());
        let pad = self.pad(ui, stage, at, mode);
        self.piloted = pad.moves();
        let water_wheel = at.hovered && !at.using_gizmo && pool_tool::takes_wheel(ui, stage);
        let building_wheel = at.hovered && !at.using_gizmo && !self.flying && self.tools.building.on
            && io.mouse_wheel() != 0.0 && stage.desk().building.is_carried() && !stage.desk().building.is_busy()
            && stage.desk().building.ghost().is_some();
        if building_wheel && let Some(mut stand) = stage.desk().building.ghost() {
            let step = if self.snap.angle { self.snap.angle_step } else { 5.0 };
            stand.turn = (stand.turn + io.mouse_wheel() * step).rem_euclid(360.0);
            stage.desk_mut().building.set_ghost(Some(stand));
        }
        let piece_wheel = at.hovered && !at.using_gizmo && !self.flying
            && building_tool::rooms::wheel_turns(&self.tools.building, stage.desk().building);
        if piece_wheel && io.mouse_wheel() != 0.0 {
            stage.desk_mut().building.rooms.turn(if io.mouse_wheel() > 0.0 { 1 } else { -1 });
        }
        let input = camera::Input {
            dt: io.delta_time(),
            mouse: io.mouse_delta(),
            wheel: if (at.hovered || self.flying) && !self.tools.ate_wheel() && !water_wheel && !building_wheel && !piece_wheel {
                io.mouse_wheel()
            } else {
                0.0
            },
            fly: self.flying,
            orbit: self.orbiting,
            pan: self.panning,
            keys,
            fast: io.key_shift(),
            pad_go: pad.go,
            pad_look: pad.look,
            pad_faster: pad.faster,
            height: at.size[1],
        };
        self.camera.speed = stage.fly_speed();
        // The flight out of the Spartan's head (`play::fly_out`), stepped by
        // `Play::drive_fly_out`: any input of the user's own ends it.
        if stage.live().is_some_and(|live| live.in_flight()) {
            if input.moves() && let Some(camera) = stage.live_mut().and_then(|live| live.leave_flight()) {
                *stage.desk_mut().session.camera_mut() = camera;
            }
            // The flight is not a change from outside to glide to.
            self.camera.reset();
            crate::perf::keep_drawing("camera");
        }
        self.camera.update_shared(stage.desk_mut().session.camera_mut(), &input, mode);
        stage.set_fly_speed(self.camera.speed);
        if pad.picked {
            stage.dispatch(StageAction::FocusSelected);
        }
        // A glide or a fly easing out moves with no input: keep drawing
        // (crate::perf::Redraw).
        if self.camera.moving() {
            crate::perf::keep_drawing("camera");
        }
    }

    /// What a controller asks of the camera. A player's own eyes and the
    /// game's camera are not Studio's to move, and a shot of a cinematic has
    /// nowhere to go but where it is put.
    fn pad(&self, ui: &Ui, stage: &dyn Stage, at: CameraPointer, mode: camera::CameraMode) -> Fly {
        // What is steered has it (`viewport::modal`), and takes the camera along.
        if self.modal.as_ref().is_some_and(|run| run.kind == modal::Kind::Steer) {
            return Fly::default();
        }
        let picked = (!stage.desk().in_shot()).then_some("Goes to what is picked");
        let does = match mode {
            camera::CameraMode::Free => Does { slides: true, picked },
            camera::CameraMode::Follow => Does { slides: false, picked: None },
            camera::CameraMode::Eyes | camera::CameraMode::Game => return Fly::default(),
        };
        let max = [0, 1].map(|i| at.origin[i] + at.size[i]);
        let fly = pad::fly(ui, "world", [at.origin, max], does);
        Fly { picked: fly.picked && does.picked.is_some(), ..fly }
    }

    /// Direct manipulation only. A focus glide can also change the camera
    /// here, but its destination has already been sent this frame.
    pub(crate) fn steering(&self) -> bool {
        self.flying || self.orbiting || self.panning || self.piloted
    }

    /// The Bot superbounce spots layer alone over the Spartan's view, where
    /// the World has no camera of its own to draw from.
    #[cfg(feature = "native")]
    pub(crate) fn picture_spots(&mut self, ui: &Ui, stage: &dyn Stage, camera: &geometry::Camera, origin: [f32; 2], size: [f32; 2]) {
        spots_overlay::overlay(ui, &stage.desk(), camera, [origin[0], origin[1], size[0], size[1]], false);
    }

    /// The selection's gizmo (a shown volume's, and the placement's when
    /// `shown`) at `at`, under the surface's own ImGuizmo id so a drag
    /// over one picture never moves the other's. The gesture ends when no
    /// surface holds a drag.
    fn gizmo_at(&mut self, ui: &Ui, stage: &mut dyn Stage, at: &GizmoAt, shown: bool) -> (bool, bool) {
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
        self.world_gizmo = false;
        self.game_draws_gizmo = false;
        self.teaching = false;
        if let Some(r) = self.geometry_gizmo(ui, stage, &gizmo, at, &view, &proj, mode, &snap) {
            return r;
        }
        let slot = at.surface.index();
        let mut over = false;
        let mut using = false;
        // Face handles replace the move and scale gizmo on this box.
        if self.volume_faces && stage.desk().session.selected_volume().is_some() {
            return (false, false);
        }
        // The selected world-space trigger volume, when one is shown.
        if let Some(index) = stage.desk().session.selected_volume()
            && let Some(before) = stage.desk().session.selected_volume_frame()
            && (self.volume_tool || stage.desk().session.volumes().is_some_and(|v| {
                v.kinds(index)
                    .into_iter()
                    .any(|k| stage.desk().layers.visible(LayerId::Volume(k)))
            }))
            && let Some(mut model) = before.matrix()
        {
            self.world_gizmo_begin(at, &gizmo);
            self.teaching = at.surface == GizmoSurface::Viewport;
            if self.teaching && !self.game_draws_gizmo {
                gizmo_look::hide(&gizmo);
            }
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
            if self.puts_back(ui, using) {
                let moved = self.drag[slot].is_some_and(|d| d.start != start);
                stage.dispatch(StageAction::EndGesture);
                if moved {
                    stage.dispatch(StageAction::Undo);
                }
                using = false;
            } else if changed && let Some(frame) = volume_gizmo_frame(self.op, &before, &model) {
                // Through the command layer, as the agent API's edits.
                stage.dispatch(StageAction::VolumeGesture(frame));
            }
            if let Some(now) = stage.desk().session.selected_volume_frame().and_then(|f| f.matrix()) {
                let subject = teach::Subject { model: now, ypr: [0.0; 3], what: teach::What::Volume, run: teach::run_by(volume_gizmo_operation(self.op)), turns: [true; 3] };
                self.teach(ui, stage, at, using, &subject, &snap);
            }
        }
        if shown && let Some(t) = stage.desk().session.selected_transform() {
            self.world_gizmo_begin(at, &gizmo);
            let scale = stage.desk().session.selected_scale();
            let mut model = t.matrix();
            if self.op == GizmoOp::Scale
                && let Some(s) = scale
            {
                for v in &mut model[..12] {
                    *v *= s;
                }
            }
            let op = gizmo_operation(self.op, &t, scale.is_some());
            // Studio draws the handles itself, unless the game does.
            self.teaching = at.surface == GizmoSurface::Viewport;
            if self.teaching && !self.game_draws_gizmo {
                gizmo_look::hide(&gizmo);
            }
            if op == Operation::TRANSLATE {
                let picture = gizmo_look::Picture::new(&at.camera, at.origin, at.size);
                gizmo_look::placement_move(&gizmo, &picture, t.position, ui.io().mouse_pos());
            }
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
            if op == Operation::TRANSLATE {
                gizmo_look::end_placement_move(&gizmo);
            }
            if using && self.drag[slot].is_none() {
                self.begin_footing(stage);
            }
            self.decorate(ui, &gizmo, at, &start, &model, op, &snap);
            if self.puts_back(ui, using) {
                let mut actions = Vec::new();
                self.take_back(stage, &mut actions);
                actions.into_iter().for_each(|a| stage.dispatch(a));
                using = false;
            } else {
                self.drag_step(ui, stage, at, &Dragged { t: &t, op, model: &model, using, changed }, &snap);
            }
            let rings = gizmo_operation(GizmoOp::Rotate, &t, false);
            let turns = [Operation::ROTATE_X, Operation::ROTATE_Y, Operation::ROTATE_Z].map(|ring| rings.contains(ring));
            if let Some(now) = stage.desk().session.selected_transform() {
                let mut model = now.matrix();
                let size = stage.desk().session.selected_scale().unwrap_or(1.0);
                model[..12].iter_mut().for_each(|v| *v *= size);
                let subject = teach::Subject { model, ypr: now.ypr(), what: teach::What::Placement, run: teach::run_by(op), turns };
                self.teach(ui, stage, at, using, &subject, &snap);
            }
        }
        self.holds.set(at.surface, using);
        if !using {
            self.drag[at.surface.index()] = None;
            self.slide_drag[at.surface.index()] = None;
        }
        // A grab, rotate or scale run from the keys (`viewport::modal`) holds
        // the gesture until it is kept or cancelled: one undo step.
        if !self.holds.any() && stage.desk().session.in_gesture() && self.modal.is_none() {
            stage.dispatch(StageAction::EndGesture);
            let what = selection_label(&stage.desk());
            let verb = match self.op {
                GizmoOp::Translate => "moved",
                GizmoOp::Rotate => "turned",
                GizmoOp::Scale => "scaled",
            };
            stage.desk_mut().info(format!("{verb} {what}"));
        }
        (over, using)
    }

    /// Escape puts back what a held handle did, and lets go of it: nothing is
    /// taken hold of again until the button comes up.
    pub(super) fn puts_back(&mut self, ui: &Ui, using: bool) -> bool {
        let back = using && ui.is_key_pressed_with_repeat(Key::Escape, false);
        self.let_go |= back;
        back
    }

    /// One frame of a placement's drag, or of none.
    fn drag_step(&mut self, ui: &Ui, stage: &mut dyn Stage, at: &GizmoAt, dragged: &Dragged<'_>, snap: &Snap) {
        let Dragged { t, op, model, using, changed } = *dragged;
        let slot = at.surface.index();
        let moves = using && op == Operation::TRANSLATE;
        let was = self.footing;
        let pressed = moves && {
            let mut actions = Vec::new();
            let pressed = self.footing_keys(ui, stage, &mut actions);
            actions.into_iter().for_each(|a| stage.dispatch(a));
            pressed
        };
        // It is back where it was: the next frame takes it to the pointer.
        if pressed && self.footing.lets_go_of(was) {
            self.slide_drag[slot] = None;
            return;
        }
        // A move in slide mode (the option, or Shift held) follows the
        // surface under the pointer, not the handle's axes.
        let slides = ui.io().key_shift() || (stage.desk().tool_options.slide && self.footing.ground);
        if moves && slides && stage.desk().session.selected_stood().is_none() {
            return self.slide_step(ui, stage, at, snap);
        }
        self.slide_drag[slot] = None;
        if !changed && !pressed {
            return;
        }
        // Through the command layer, as the agent API's edits.
        stage.dispatch(gizmo_action(self.op, t, op, model));
        let handle = self.handle[slot];
        // Up and down is off the ground.
        if !moves || handle == MoveType::MOVE_Z {
            return;
        }
        let to = [model[12], model[13], model[14]];
        if let Some(down) = self.set_down(stage.desk().session, to, None, None) {
            stage.dispatch(down);
        }
    }

    /// The placement's or a volume's gizmo is about to run on the World:
    /// `decorate` leaves it for the game to draw, and while the game does
    /// (`play::presence::gizmo`) ImGuizmo's handles are clear, so the one
    /// the game draws is the only one in the picture.
    fn world_gizmo_begin(&mut self, at: &GizmoAt, gizmo: &GizmoUi<'_>) {
        self.world_gizmo = at.surface == GizmoSurface::Viewport;
        self.game_draws_gizmo = self.world_gizmo && self.gizmo_by_game;
        if self.game_draws_gizmo {
            gizmo_look::hide(gizmo);
        }
    }

    /// One frame of a slide drag: the pointer's ray slides the selection
    /// over the surface it meets ([`StageAction::GestureSlide`]), holding the
    /// object where the drag took it and the toolbar's grid and angle
    /// snaps, tilting to the surface with the ground-align option.
    fn slide_step(&mut self, ui: &Ui, stage: &mut dyn Stage, at: &GizmoAt, snap: &Snap) {
        let m = ui.io().mouse_pos();
        let uv = [(m[0] - at.origin[0]) / at.size[0].max(1.0), (m[1] - at.origin[1]) / at.size[1].max(1.0)];
        let ray = at.camera.ray(uv[0], uv[1], at.aspect);
        let slot = at.surface.index();
        let drag = match self.slide_drag[slot].take() {
            Some(d) => d,
            None => {
                let grab = stage
                    .desk()
                    .session
                    .slide_hit(&ray, &stage.desk().session.selection())
                    .zip(stage.desk().session.selected_transform())
                    .map_or([0.0; 2], |(h, t)| [h.point[0] - t.position[0], h.point[1] - t.position[1]]);
                SlideDrag { offsets: stage.desk().session.slide_offsets(), grab }
            }
        };
        let opts = scenario_edit::session::SlideOpts {
            align: self.footing.slope,
            grid: snap.grid.then_some(snap.grid_step),
            angle: snap.angle.then_some(snap.angle_step),
        };
        stage.dispatch(StageAction::GestureSlide { ray, grab: drag.grab, offsets: drag.offsets.clone(), opts });
        self.slide_drag[slot] = Some(drag);
    }

    /// The selection's in-view widget (docs/apps/studio/editor-scenario.md,
    /// "The gizmo"): the type and name or count beside the silhouette.
    /// A respawn label waits for hover or Show. Keep the label clear of
    /// the gizmo's disc and the captions.
    fn selection_widget(&mut self, ui: &Ui, desk: &desk::Desk<'_>, camera: &geometry::Camera, rect: [f32; 4], labelled: bool, captions: &[[f32; 4]]) {
        self.selection_chip = None;
        if !labelled {
            return;
        }
        let selection: Vec<_> = desk
            .session
            .selection()
            .into_iter()
            .filter(|(kind, _)| desk.layers.placement(*kind))
            .collect();
        let Some(&first) = selection.first() else {
            return;
        };
        if let &[(BlockKind::NetgameEquipment, i)] = selection.as_slice()
            && !self.picture_marks.drawn().contains(&scenario_edit::gameplay_view::Target::Placement(first.0, i))
        {
            return;
        }
        let (origin, size) = ([rect[0], rect[1]], [rect[2], rect[3]]);
        let view = [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]];
        let picture = gizmo_look::Picture::new(camera, origin, size);
        let glyph_box = geometry::Bounds { min: [-0.3, -0.3, 0.0], max: [0.3, 0.3, 0.6] };
        let mut union: Option<[f32; 4]> = None;
        for &(kind, i) in &selection {
            let Some(m) = desk.session.markers().iter().find(|m| (m.block, m.index) == (kind, i)) else {
                continue;
            };
            let bounds = desk.session.placement_bounds(m);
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
        let (kind, i) = desk.session.selected().filter(|p| selection.contains(p)).unwrap_or(first);
        let glyph = crate::theme::type_glyph::placement(kind);
        let text = if many {
            format!("{} selected", selection.len())
        } else {
            mirror::selected_caption(self.picture_marks.labels(), kind, i)
                .or_else(|| desk.session.scenario().map(|s| s.label(kind, i)))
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
            &gizmo_look::Decor {
                model,
                operation,
                local: self.local,
                hovered,
                using,
                readout,
                hidden: self.game_draws_gizmo,
                taught: self.teaching,
            },
        );
        if self.world_gizmo
            && let Some(points_per_unit) = picture.points_per_unit([model[12], model[13], model[14]])
        {
            self.gizmo_seen = gizmo_mark::build(&gizmo_mark::Frame {
                model,
                operation,
                local: self.local,
                handle: hovered,
                using,
                points_per_unit,
            });
        }
        if at.surface == GizmoSurface::Viewport && disc.is_some() {
            self.gizmo_disc = disc;
        }
    }

    /// The viewport gizmo's screen disc this frame (centre, radius), and
    /// the selection's label (x0, y0, x1, y1, and its text): the headless
    /// tests check the label keeps off the gizmo.
    #[cfg(test)]
    pub(crate) fn gizmo_widgets(&self) -> (Option<([f32; 2], f32)>, Option<&([f32; 4], String)>) {
        (self.gizmo_disc, self.selection_chip.as_ref())
    }
}

/// Whether the running game has a surface picked or asked about, which is
/// outlined over everything else.
#[cfg(feature = "native")]
fn live_holds_a_surface(stage: &dyn Stage) -> bool {
    stage.live().is_some_and(|live| live.picked().is_some() || live.hovering())
}

/// The game in a page answers no picks.
#[cfg(not(feature = "native"))]
fn live_holds_a_surface(_: &dyn Stage) -> bool {
    false
}

/// A linked hit uses the same frame action as an authored placement click.
fn select_live_at(
    desk: &desk::Desk<'_>,
    live: Option<&dyn Live>,
    ray: &geometry::Ray,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
    extend: bool,
    actions: &mut Vec<StageAction>,
) -> Option<geometry::Vec3> {
    let hit = clicked_live(desk, live, ray, linked, projected)?;
    actions.push(live?.pick_action(hit, extend));
    Some(hit.point)
}

/// A foreground authoring glyph or static mesh can cover a live object.
fn clicked_live(
    desk: &desk::Desk<'_>,
    live: Option<&dyn Live>,
    ray: &geometry::Ray,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
) -> Option<live_records::Hit> {
    let live = live?.pick(ray)?;
    let (session, layers) = (desk.session, desk.layers);
    let Some(entry) = gameplay::pick(session, ray, layers, linked, projected) else {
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
        && layers.visible(LayerId::Markers)
        && (model.is_none() || LayerId::gameplay(marker.block).is_some() || linked.contains(&entry) || session.selection().contains(&entry));
    if glyph_drawn && geometry::pick_glyph([marker], ray).is_some_and(|(t, _, _)| t < live.distance)
    {
        return None;
    }
    if layers.visible(LayerId::Objects)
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
/// them); with `extend` (Ctrl/Cmd) a placement or a structure toggles.
pub(crate) fn pick_action(
    session: &Session,
    ray: &geometry::Ray,
    extend: bool,
    layers: &Layers,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
) -> Option<StageAction> {
    if extend {
        let placed = gameplay::pick(session, ray, layers, linked, projected).map(StageAction::ToggleSelect);
        return placed.or_else(|| structure_hit(session, ray, layers, &[]).map(|(_, id)| StageAction::ToggleStructure(id)));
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
/// navigation lies over the collision it was made from), and a ready-made
/// structure comes before the surfaces it is made of. Anything behind
/// the shown structure is left out, unless X-ray is on.
pub(crate) fn pick_stack(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
) -> Vec<StageAction> {
    let mut stack = Vec::new();
    let mut offset = 0.0_f32;
    while stack.len() < CYCLE_DEPTH {
        let at = geometry::Ray { origin: geometry::add(ray.origin, geometry::scale(ray.dir, offset)), dir: ray.dir };
        let Some((t, action)) = pick_nearest(session, &at, layers, linked, projected, &stack) else { break };
        // What a structure is made of can be picked behind it.
        if !matches!(action, StageAction::SelectStructure(_)) {
            offset += t.max(0.0) + 0.05;
        }
        stack.push(action);
    }
    stack
}

/// The nearest ready-made structure along `ray` that is none of `but` and
/// that nothing hides.
fn structure_hit(session: &Session, ray: &geometry::Ray, layers: &Layers, but: &[u32]) -> Option<(f32, u32)> {
    session.stood_hit(ray, but).filter(|(t, _)| gameplay::in_front(session, ray, layers, *t))
}

/// The thing [`pick_stack`] puts first along `ray`, and how far along it is.
/// `taken` is what it has already: no structure is in it twice.
fn pick_nearest(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
    taken: &[StageAction],
) -> Option<(f32, StageAction)> {
    if let Some((t, row)) = gameplay::pick_t(session, ray, layers, linked, projected) {
        return Some((t, StageAction::Select(Some(row))));
    }
    if let Some((t, volume)) = gameplay::pick_volume_t(session, ray, layers, projected) {
        return Some((t, StageAction::SelectVolume(Some(volume))));
    }
    if let Some((t, pick)) = session.nav_hit(ray, |id| layers.visible(id))
        && gameplay::in_front(session, ray, layers, t)
    {
        return Some((t, StageAction::SelectNav(Some(pick))));
    }
    let but: Vec<u32> = taken
        .iter()
        .filter_map(|a| match a {
            StageAction::SelectStructure(id) => *id,
            _ => None,
        })
        .collect();
    if let Some((t, id)) = structure_hit(session, ray, layers, &but) {
        return Some((t, StageAction::SelectStructure(Some(id))));
    }
    session.pick_surface_t(ray, layers).map(|(t, surface)| (t, StageAction::SelectSurface(Some(surface))))
}

/// The `skip`th of [`pick_stack`] (wrapping), or a click on nothing.
pub(crate) fn pick_action_at(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&Projected>,
    skip: usize,
) -> StageAction {
    let stack = pick_stack(session, ray, layers, linked, projected);
    if stack.is_empty() {
        StageAction::Select(None)
    } else {
        stack[skip % stack.len()].clone()
    }
}

/// Whether the viewport's selection label names the selection, in place
/// of its caption: placements selected, in the objects mode, outside
/// edit mode and with no camera point picked.
fn labels_selection(desk: &desk::Desk<'_>) -> bool {
    level_tools::selection_free(desk) && desk.session.selected().is_some()
}

fn selection_label(desk: &desk::Desk<'_>) -> String {
    let n = desk.session.selection().len();
    if let (Some(i), Some(v)) = (desk.session.selected_volume(), desk.session.volumes()) {
        return v.label(i);
    }
    if let Some(s) = desk.session.selected_surface_data() {
        return surface_label(s);
    }
    if let Some(pick) = desk.session.selected_nav() {
        return nav::label(desk.session, pick);
    }
    if let Some(s) = desk.session.selected_stood() {
        return match desk.session.selected_stoods().count() {
            1 => s.name.clone(),
            n => format!("{n} things"),
        };
    }
    match (desk.session.selected(), desk.session.scenario()) {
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
fn upload_collision(vp: &mut Viewport, device: &wgpu::Device, desk: &desk::Desk<'_>) {
    use scenario_edit::marker_view::game_markers::{ZoneState, look};
    const BARRIER_FACE: f32 = look::BARRIER_FACE;
    const BARRIER_EDGE: f32 = ZoneState::Rest.look().edge;
    #[cfg(test)]
    COLLISION_UPLOADS.with(|n| n.set(n.get() + 1));
    use scenario_edit::collision_view::{CollisionSurface, SurfaceClass};
    let selected = desk.session.selected_surface();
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
        if let Some(c) = desk.session.collision().filter(|_| desk.layers.visible(id)) {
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
                // (`theme::geo`), apart from visual geometry's.
                let edge = if picked {
                    let [r, g, b, _] = crate::theme::geo::COLLISION;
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
    if desk.layers.visible(LayerId::ObjectCollision) {
        let color = crate::theme::layer_color(LayerId::ObjectCollision);
        let selection = desk.session.selection();
        for shape in desk.session.placed_object_shapes() {
            let m = shape.marker;
            if !desk.layers.placement(m.block) {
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

/// What a picture made without the World's overlays has of them. `halo1` is
/// a converted map's own source, laid over it.
#[cfg(feature = "native")]
pub(crate) fn upload_overlays(vp: &mut Viewport, device: &wgpu::Device, desk: &desk::Desk<'_>, halo1: &[render::Vertex]) {
    vp.set_layer_overlay(device, LayerId::Halo1, halo1, &[]);
    // `tag.uses highlight`: a square on the ground around each placement
    // it named.
    let mut lines = Vec::new();
    if !desk.highlighted.is_empty() {
        let color = crate::theme::layer_color(LayerId::Markers);
        for m in desk
            .session
            .markers()
            .iter()
            .filter(|m| desk.highlighted.contains(&(m.block, m.index)))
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

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::App;
    use scenario_edit::{RotationField, Transform};

    /// The kinds being worked on are the Outliner's open row's and what an
    /// armed tool places; a tree no longer drawn says nothing.
    #[test]
    fn the_outliners_row_and_the_armed_tool_ask_for_their_kinds() {
        let app = App::new();
        let mut viewport = ViewportView::new();
        assert_eq!(viewport.focus(&app, 10), picture_marks::Focus::default());

        viewport.list(0, Some(ListRow::Kind(BlockKind::StartingLocations)), 10);
        viewport.list(1, Some(ListRow::Volumes), 10);
        let focus = viewport.focus(&app, 11);
        assert_eq!(focus.kinds, [BlockKind::StartingLocations].into());
        assert!(focus.volumes);
        viewport.list(1, None, 11);
        assert!(!viewport.focus(&app, 11).volumes);
        assert!(viewport.focus(&app, 20).kinds.is_empty(), "the Outliner is closed");

        viewport.arm_place(BlockKind::Vehicles, None);
        assert_eq!(viewport.focus(&app, 20).kinds, [BlockKind::Vehicles].into());
        viewport.arm_volume();
        assert!(viewport.focus(&app, 20).volumes);
        viewport.disarm();
        assert_eq!(viewport.focus(&app, 20), picture_marks::Focus::default());
        // Nothing left to draw, and the tool still in hand.
        viewport.volume_tool = true;
        assert!(viewport.focus(&app, 20).volumes);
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

#[cfg(all(test, feature = "native"))]
mod live_click_tests {
    use super::*;
    use crate::app::{Action, App};
    use crate::play::select;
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
        assert!(select_live_at(&app.desk(), Some(&app), &ray, &live.linked, None, false, &mut actions).is_some());
        assert_eq!(actions, [StageAction::Select(Some((BlockKind::Weapons, 0)))]);
        assert_eq!(app.tool, crate::app::ToolKind::Tags);
        assert_eq!(app.session.selected(), None);
        crate::ui::dispatch_actions(&mut app, actions);
        assert_eq!(app.tool, crate::app::ToolKind::Scenario);
        assert_eq!(app.session.selected(), Some((BlockKind::Weapons, 0)));
        assert_eq!(app.session.world_rev(), world);

        // Extending selection goes through the same queue and inspector switch.
        app.dispatch(Action::SetTool(crate::app::ToolKind::Tags));
        let mut actions = Vec::new();
        assert!(select_live_at(&app.desk(), Some(&app), &ray, &live.linked, None, true, &mut actions).is_some());
        assert_eq!(actions, [StageAction::ToggleSelect((BlockKind::Weapons, 0))]);
        crate::ui::dispatch_actions(&mut app, actions);
        assert_eq!(app.tool, crate::app::ToolKind::Scenario);
        assert_eq!(app.session.selected(), None);

        // Removing entry 0 moves the old entry 1 into that slot.
        app.session.remove_entry(BlockKind::Weapons, 0).unwrap();
        let live = mirror::Scene::shown(&app);
        assert!(live.linked.is_empty());
        let hit = clicked_live(&app.desk(), Some(&app), &ray, &live.linked, None).unwrap();
        assert_eq!(hit.placement, None);
        let picked = select::apply(&app, hit, false);
        app.stage_dispatch(picked);
        assert_eq!(select::selected_object(&app), Some(id));
        assert_eq!(app.selection(), Some(crate::app::Selection::Tag(scenario_edit::fixture::id(2))));
        // Choosing this same definition in the tag tree selects all instances of it.
        app.dispatch(Action::Navigate(crate::app::NavAction::SelectTag(
            scenario_edit::fixture::id(2),
        )));
        assert_eq!(select::selected_object(&app), None);
    }
}
