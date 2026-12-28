//! The Cinematics panel's camera points in the viewport
//! (docs/apps/studio/cinematics.md, slice 2): each point with the way it
//! looks, the shown cutscene's camera path through them and the frustum
//! of the playhead's camera at the script's lens ([`shot`]), and the
//! gizmo's matrix for the picked point. Studio draws them over its own
//! view of the stage with no game, and gives them to the game as world
//! marks once it draws them ([`world`]). The set piece's actors stand
//! where [`crate::app::cinematics::set_piece::Actor::stand_at`] puts them
//! at the playhead: a diamond and their name, schematic.
//!
//! A package cinematic (docs/apps/studio/cinematics.md, "Package
//! cinematics") shows its own points and cutscene flags ([`shown`]): a
//! click on one picks it, the shared camera-keys gizmo moves or turns the
//! picked one ([`AuthoredKey`], one undo step a drag), and a right click
//! opens its menu (remove it, or add a point or a flag at the view).
use std::cell::Cell;

use dear_imgui_rs::{MouseButton, Ui};
use hs::cinematic::Timeline;
use hs::cinematic::level::CameraPoint;
use scenario_edit::geometry::{self, Camera, Vec3};

pub use super::gizmo_look::matrix;
use ::workspace::cinematic::Cinematic;

use super::desk::Desk;
use super::stage::Stage;
use super::{GizmoOp, StageAction, ViewportView};
use crate::app::cinematics::authored::{self, Edit, Pick};
use super::world_marks::{MARK_WIDTH, SELECTED_WIDTH};
use crate::app::camera_keys::CameraKeys;
use crate::app::cinematics::{lanes, lens_at, path, pose_at};
use crate::app::CinematicAction;
use crate::theme;

/// How far a point's look line reaches, world units.
pub const LOOK: f32 = 0.6;

/// The point the gizmo's matrix gives one that was at `position` and
/// `orientation`: a turn changes only the orientation, anything else only
/// the position (a camera point has no scale).
pub fn moved(op: GizmoOp, position: Vec3, orientation: Vec3, model: &[f32; 16]) -> (Vec3, Vec3) {
    let (at, ypr) = geometry::decompose(model);
    match op {
        GizmoOp::Rotate => (position, ypr),
        GizmoOp::Translate | GizmoOp::Scale => (at, orientation),
    }
}

/// The positions the camera path goes through: each of `visits` (indices
/// into `points`, as [`path`] gives) in order. A visit to a point that is
/// not there is left out, and a visit to the point the camera is already
/// at adds nothing.
pub fn polyline(points: &[CameraPoint], visits: &[usize]) -> Vec<Vec3> {
    let mut out = Vec::new();
    let mut last = None;
    for &i in visits {
        if let Some(p) = points.get(i)
            && last != Some(i)
        {
            out.push(p.position);
            last = Some(i);
        }
    }
    out
}

/// Each point's look line: [`LOOK`] along the way it faces.
pub fn looks(points: &[CameraPoint]) -> Vec<[Vec3; 2]> {
    points
        .iter()
        .map(|p| {
            let forward = geometry::rotation(p.orientation)[0];
            [p.position, geometry::add(p.position, geometry::scale(forward, LOOK))]
        })
        .collect()
}

/// The shape of the picture the shot's frustum is drawn for: the
/// cutscene's letterboxed 16:9.
pub const SHOT_ASPECT: f32 = 16.0 / 9.0;
/// How far the playhead camera's near face stands from its eye, world
/// units.
pub const NEAR: f32 = LOOK * 0.25;
/// How far its far face stands.
pub const FAR: f32 = LOOK * 2.0;

/// A camera's view between two depths: its eye and the corners of its near
/// and far faces, each top left, top right, bottom right, bottom left as
/// seen through it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frustum {
    pub eye: Vec3,
    pub near: [Vec3; 4],
    pub far: [Vec3; 4],
}

impl Frustum {
    /// The frustum of a camera at `position` looking along `orientation`
    /// (yaw, pitch, roll) through lens `fov` (the game's measure:
    /// horizontal degrees across 4:3, [`crate::camera::vertical_of`]), in a
    /// picture `aspect` wide over high (the game's widescreen rule,
    /// [`crate::camera::drawn_vertical`]), from `near` to `far` world units.
    pub fn new(position: Vec3, orientation: Vec3, fov: f32, aspect: f32, near: f32, far: f32) -> Self {
        let [forward, left, up] = geometry::rotation(orientation);
        let vertical = crate::camera::drawn_vertical(crate::camera::vertical_of(fov), aspect);
        let face = |depth: f32| {
            let half_h = depth * (vertical * 0.5).tan();
            let half_w = half_h * aspect;
            let centre = geometry::add(position, geometry::scale(forward, depth));
            let corner = |l: f32, u: f32| {
                geometry::add(centre, geometry::add(geometry::scale(left, l * half_w), geometry::scale(up, u * half_h)))
            };
            [corner(1.0, 1.0), corner(-1.0, 1.0), corner(-1.0, -1.0), corner(1.0, -1.0)]
        };
        Self { eye: position, near: face(near), far: face(far) }
    }

    /// The short line up from the middle of the far face's top edge, so
    /// the frustum shows which way is up.
    pub fn tick(&self) -> [Vec3; 2] {
        let mid = |a: Vec3, b: Vec3| geometry::scale(geometry::add(a, b), 0.5);
        let top = mid(self.far[0], self.far[1]);
        let bottom = mid(self.far[3], self.far[2]);
        [top, geometry::add(top, geometry::scale(geometry::sub(top, bottom), 0.175))]
    }

    /// Every edge drawn: the eye to each far corner (through the near
    /// one), the near and far faces' edges, and the [`Self::tick`].
    pub fn edges(&self) -> Vec<[Vec3; 2]> {
        let mut out = Vec::with_capacity(13);
        for k in 0..4 {
            out.push([self.eye, self.far[k]]);
            out.push([self.near[k], self.near[(k + 1) % 4]]);
            out.push([self.far[k], self.far[(k + 1) % 4]]);
        }
        out.push(self.tick());
        out
    }
}

/// The shown cutscene's camera as the viewport draws it: the path through
/// the points its `camera_set`s visit, and the frustum at the playhead.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    pub path: Vec<Vec3>,
    pub frustum: Option<Frustum>,
}

/// The shot of `timeline` over `points` at `tick`: the [`polyline`]
/// through the visits [`path`] gives, and the frustum of the camera
/// [`pose_at`] places there, with the lens [`lens_at`] reads, at
/// [`SHOT_ASPECT`] from [`NEAR`] to [`FAR`].
pub fn shot(timeline: &Timeline, points: &[CameraPoint], tick: u32) -> Shot {
    Shot {
        path: polyline(points, &path(timeline, points)),
        frustum: pose_at(timeline, points, tick)
            .map(|c| Frustum::new(c.position, c.orientation, lens_at(timeline, tick), SHOT_ASPECT, NEAR, FAR)),
    }
}

/// The shown cutscene's shot over its `points` at the playhead; empty with
/// no cutscene shown.
fn shot_shown(desk: &Desk<'_>, points: &[CameraPoint]) -> Shot {
    let tool = desk.cinematics;
    tool.row().map(|r| shot(&r.timeline, points, tool.shown_tick())).unwrap_or_default()
}

/// Each actor of the shown set piece that stands somewhere at the
/// playhead: its name, where, and on what grounds (`flag`, `placement`).
pub fn actors_at(desk: &Desk<'_>) -> Vec<(String, Vec3, &'static str)> {
    let tool = desk.cinematics;
    let Some(piece) = tool.piece() else {
        return Vec::new();
    };
    let flags = tool.level().map_or(&[][..], |l| l.flags.as_slice());
    piece
        .actors
        .iter()
        .filter_map(|a| {
            let s = a.stand_at(tool.shown_tick(), flags)?;
            Some((a.name.clone(), s.position, s.at))
        })
        .collect()
}

/// The cinematic's cameras in world space, for the game to draw
/// (`super::world_marks`): each camera point a small frustum facing the
/// way it looks, in the colour [`overlay`] gives its look line (the picked
/// one white, one the path visits in the accent, the rest dim), the camera
/// path between them, the playhead's camera as a green frustum with its
/// near face ([`shot`]), and the set piece's actors as diamonds. The
/// names stay Studio's.
pub(super) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    let tool = desk.cinematics;
    if tool.hide_points || tool.in_shot {
        return;
    }
    for (_, position, _) in actors_at(desk) {
        marks.diamond(position, ACTOR_RADIUS, theme::WARN, 2.0);
    }
    let Some(shown) = shown(desk) else {
        return;
    };
    for (j, f) in shown.flags.iter().enumerate() {
        let picked = shown.flag == Some(j);
        let colour = if picked { theme::TEXT } else { theme::TIMELINE_TEAL };
        marks.diamond(f.position, FLAG_RADIUS, colour, if picked { SELECTED_WIDTH } else { MARK_WIDTH });
    }
    if shown.points.is_empty() {
        return;
    }
    let visits = tool
        .row()
        .map(|r| path(&r.timeline, &shown.points))
        .unwrap_or_default();
    let shot = shot_shown(desk, &shown.points);
    marks.polyline(&shot.path, false, theme::ACCENT, 2.0);
    for (i, p) in shown.points.iter().enumerate() {
        let picked = shown.point == Some(i);
        let colour = if picked {
            theme::TEXT
        } else if visits.contains(&i) {
            theme::ACCENT
        } else {
            theme::DIM
        };
        marks.camera(p.position, p.orientation, LOOK, colour, if picked { SELECTED_WIDTH } else { MARK_WIDTH });
        marks.dot(p.position, if picked { 0.06 } else { 0.04 }, colour);
    }
    for (k, f) in setup_frustums(desk, &shown.points).iter().enumerate() {
        let [a, b, c, d] = f.far;
        marks.pyramid([f.eye, a, b, c, d], setup_colour(desk, k), MARK_WIDTH);
    }
    if let Some(f) = shot.frustum {
        let [a, b, c, d] = f.far;
        marks.pyramid([f.eye, a, b, c, d], theme::OK, SELECTED_WIDTH);
        marks.polyline(&f.near, true, theme::OK, SELECTED_WIDTH);
        let [a, b] = f.tick();
        marks.line(a, b, theme::OK, SELECTED_WIDTH);
    }
}


thread_local! {
    /// The camera setup under the pointer last frame ([`setup_pick`]).
    static SETUP_HOVER: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Each camera setup of the shown cutscene over `points` as the frustum
/// its shot sees through, at its lens, in setup order
/// (`app::cinematics::lanes::setups`).
fn setup_frustums(desk: &Desk<'_>, points: &[CameraPoint]) -> Vec<Frustum> {
    let Some(row) = desk.cinematics.row() else {
        return Vec::new();
    };
    lanes::setups(&row.timeline, points)
        .iter()
        .map(|s| Frustum::new(s.position, s.orientation, s.lens, SHOT_ASPECT, NEAR, FAR))
        .collect()
}

/// Setup `k`'s colour: white under the pointer, green while it is the
/// shot at the shown tick, else the accent, faded.
fn setup_colour(desk: &Desk<'_>, k: usize) -> [f32; 4] {
    let tool = desk.cinematics;
    if SETUP_HOVER.with(Cell::get) == Some(k) {
        return theme::TEXT;
    }
    let active = tool.row().and_then(|r| lanes::active(&lanes::setups(&r.timeline, &tool.shown_points()), tool.shown_tick()));
    if active == Some(k) { theme::OK } else { theme::faded(theme::ACCENT, 0.7) }
}

/// How far `p` is from the segment `a` to `b`, points.
pub fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
    let q = [a[0] + dx * t, a[1] + dy * t];
    (p[0] - q[0]).hypot(p[1] - q[1])
}

/// The camera setup frustum under the pointer over the picture at `rect`
/// seen by `cam` (while the stage is not in the shot): it lights up, says
/// its shot, and a click puts the playhead on that shot. Whether the
/// pointer is on one (the viewport's other clicks then leave it alone).
pub(super) fn setup_pick(ui: &Ui, desk: &Desk<'_>, cam: &Camera, rect: [f32; 4], hovered: bool, actions: &mut Vec<StageAction>) -> bool {
    SETUP_HOVER.with(|h| h.set(None));
    let tool = desk.cinematics;
    if tool.hide_points || tool.in_shot || !hovered {
        return false;
    }
    let (Some(row), Some(shown)) = (tool.row(), shown(desk)) else {
        return false;
    };
    let setups = lanes::setups(&row.timeline, &shown.points);
    let aspect = rect[2] / rect[3].max(1.0);
    let screen = |p: Vec3| cam.project(p, aspect).map(|[x, y]| [rect[0] + x * rect[2], rect[1] + y * rect[3]]);
    let mouse = ui.io().mouse_pos();
    let near = setups
        .iter()
        .enumerate()
        .filter_map(|(k, s)| {
            let f = Frustum::new(s.position, s.orientation, s.lens, SHOT_ASPECT, NEAR, FAR);
            let d = f
                .edges()
                .iter()
                .filter_map(|[a, b]| Some(segment_distance(mouse, screen(*a)?, screen(*b)?)))
                .fold(f32::INFINITY, f32::min);
            (d <= PICK).then_some((k, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1));
    let Some((k, _)) = near else {
        return false;
    };
    SETUP_HOVER.with(|h| h.set(Some(k)));
    let s = &setups[k];
    crate::ui::kit::tips::now(ui, format!(
        "Shot {} \u{b7} {} at {}, lens {:.0}\u{b0}. Click to put the playhead on it",
        k + 1,
        s.name,
        crate::app::cinematics::timeline::time_in(s.tick, tool.view.time),
        s.lens
    ));
    if ui.is_mouse_clicked(MouseButton::Left) {
        actions.push(StageAction::Cinematic(CinematicAction::Scrub(s.tick)));
        actions.push(StageAction::Cinematic(CinematicAction::ScrubEnd));
    }
    true
}

/// How far an actor's diamond reaches, world units.
const ACTOR_RADIUS: f32 = 0.2;
/// How far a package cinematic's flag diamond reaches, world units.
const FLAG_RADIUS: f32 = 0.15;
/// How near the pointer picks a package cinematic's handle, points.
pub(super) const PICK: f32 = 10.0;

thread_local! {
    /// Whether this frame's right click opened a package cinematic's
    /// handle menu, not the camera's flight.
    static ATE_RIGHT: Cell<bool> = const { Cell::new(false) };
}

/// Whether a package cinematic's handle took this frame's right click.
pub(super) fn ate_right() -> bool {
    ATE_RIGHT.with(Cell::get)
}

/// What the viewport draws for the shown cutscene: its camera points and
/// the picked one, and a package cinematic's flags and the picked one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub points: Vec<CameraPoint>,
    pub point: Option<usize>,
    pub flags: Vec<::workspace::cinematic::Flag>,
    pub flag: Option<usize>,
}

/// A package cinematic's own points (as compiled, so an animation shot's
/// samples too) and flags when one is shown, else the map's camera points.
pub fn shown(desk: &Desk<'_>) -> Option<Shown> {
    let tool = desk.cinematics;
    if let Some(i) = desk.cinematics.shown_authored() {
        let doc = &tool.authored.docs[i];
        let (point, flag) = match tool.authored.picked.map(|p| authored::standing(doc, p)) {
            Some(Pick::Point(p)) => (Some(p), None),
            Some(Pick::Flag(f)) => (None, Some(f)),
            _ => (None, None),
        };
        return Some(Shown { points: authored::camera_points(doc), point, flags: doc.flags.clone(), flag });
    }
    let level = tool.level()?;
    Some(Shown { points: level.points.clone(), point: tool.point, ..Shown::default() })
}

/// A package cinematic's picked point or flag under the shared camera-keys
/// gizmo: it moves, or turns with the toolbar's Rotate (a flag by its yaw
/// and pitch). Each frame is a frame of the document's drag and the end
/// closes it as one undo step, through the command layer as the agent
/// API's edits go.
pub(crate) struct AuthoredKey {
    pub pick: Pick,
    pub name: String,
    pub position: Vec3,
    pub orientation: Vec3,
    pub op: GizmoOp,
}

impl AuthoredKey {
    /// The key for `pick` in `doc`; none for a title or a shot, or one
    /// that is gone.
    pub fn of(doc: &Cinematic, pick: Pick, op: GizmoOp) -> Option<Self> {
        let (name, position, orientation) = match pick {
            Pick::Point(i) => doc.points.get(i).map(|p| (p.name.clone(), p.position, p.orientation))?,
            Pick::Flag(i) => doc.flags.get(i).map(|f| (f.name.clone(), f.position, [f.facing[0], f.facing[1], 0.0]))?,
            Pick::Title(_) | Pick::Shot(_) | Pick::Clip(_) | Pick::Track(_) => return None,
        };
        Some(Self { pick, name, position, orientation, op })
    }
}

impl CameraKeys for AuthoredKey {
    fn model(&self) -> [f32; 16] {
        matrix(self.position, self.orientation)
    }

    fn drag(&self, stage: &mut dyn Stage, model: &[f32; 16]) {
        let (position, orientation) = moved(self.op, self.position, self.orientation, model);
        let edit = match self.pick {
            Pick::Point(index) => Edit::PointSet { index, position: Some(position), orientation: Some(orientation) },
            Pick::Flag(index) => {
                Edit::FlagSet { index, position: Some(position), facing: Some([orientation[0], orientation[1]]) }
            }
            Pick::Title(_) | Pick::Shot(_) | Pick::Clip(_) | Pick::Track(_) => return,
        };
        stage.dispatch(StageAction::Cinematic(CinematicAction::AuthorDrag(edit)));
    }

    fn dragging(&self, stage: &dyn Stage) -> bool {
        stage.desk().cinematics.author_dragging()
    }

    fn end(&self, stage: &mut dyn Stage) {
        stage.dispatch(StageAction::Cinematic(CinematicAction::AuthorEnd));
        let verb = if self.op == GizmoOp::Rotate { "turned" } else { "moved" };
        let what = if matches!(self.pick, Pick::Flag(_)) { "flag" } else { "camera point" };
        stage.desk_mut().info(format!("{verb} {what} {}", self.name));
    }
}

impl ViewportView {
    /// The shown package cinematic's handles in World: a click picks a
    /// point or a flag, the gizmo drags the picked one, and a right click
    /// opens its menu. `None` leaves the pointer to the other gizmos: no
    /// package cinematic shown, or nothing picked and the pointer on no
    /// handle.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn authored_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        camera: &Camera,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        ATE_RIGHT.with(|a| a.set(false));
        // The World's Camera tool has the level's own (viewport/camera_tool.rs).
        if stage.desk().cinematics.hide_points || self.tools.camera.on {
            return None;
        }
        let i = stage.desk().cinematics.shown_authored()?;
        let doc = stage.desk().cinematics.authored.docs[i].clone();
        let picked = stage.desk().cinematics.authored.picked.map(|p| authored::standing(&doc, p));
        let aspect = size[0] / size[1].max(1.0);
        let mouse = ui.io().mouse_pos();
        let inside = mouse[0] >= origin[0] && mouse[1] >= origin[1] && mouse[0] < origin[0] + size[0] && mouse[1] < origin[1] + size[1];
        let hovered = ui.is_window_hovered() && inside;
        let handles = doc
            .points
            .iter()
            .enumerate()
            .map(|(k, p)| (Pick::Point(k), p.position))
            .chain(doc.flags.iter().enumerate().map(|(k, f)| (Pick::Flag(k), f.position)));
        let near = handles
            .filter_map(|(pick, at)| {
                let [x, y] = camera.project(at, aspect)?;
                let s = [origin[0] + x * size[0], origin[1] + y * size[1]];
                Some((pick, (s[0] - mouse[0]).hypot(s[1] - mouse[1])))
            })
            .filter(|(_, d)| *d <= PICK)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(pick, _)| pick)
            .filter(|_| hovered);
        let mut r = (false, false);
        let key = picked.and_then(|p| AuthoredKey::of(&doc, p, self.op));
        if let Some(key) = &key {
            r = self.camera_key_gizmo(ui, stage, key, self.op, origin, size, view, proj);
        }
        let over_handle = near.is_some() && !r.1;
        if over_handle && !r.0 && ui.is_mouse_clicked(MouseButton::Left) {
            stage.dispatch(StageAction::Cinematic(CinematicAction::AuthorPick(near)));
        }
        if over_handle && ui.is_mouse_clicked(MouseButton::Right) {
            stage.dispatch(StageAction::Cinematic(CinematicAction::AuthorPick(near)));
            ui.open_popup("##cine-world-menu");
            ATE_RIGHT.with(|a| a.set(true));
        }
        stage.authored_menu(ui, "##cine-world-menu");
        let over = r.0 || over_handle;
        (key.is_some() || over).then_some((over, r.1))
    }
}

/// How far the ground of [`framing`] goes each way, world units.
const GROUND: i32 = 8;
/// How high somebody is drawn in it.
const PERSON: f32 = 0.7;

/// The middle of [`framing`]'s ground: under the people, or ahead of a
/// camera that sees none.
fn ground(at: Vec3, turn: Vec3, stands: &[Vec3]) -> Vec3 {
    if stands.is_empty() {
        let ahead = geometry::add(at, geometry::scale(geometry::rotation(turn)[0], 4.0));
        return [ahead[0], ahead[1], at[2] - PERSON];
    }
    let share = 1.0 / stands.len() as f32;
    stands.iter().fold([0.0; 3], |sum, p| geometry::add(sum, geometry::scale(*p, share)))
}

/// What a camera at `at`, turned `turn` with a lens of `lens` degrees sees
/// in `rect`, schematic: the ground, and a post for each of `stands`.
pub(crate) fn framing(ui: &Ui, rect: [f32; 4], at: Vec3, turn: Vec3, lens: f32, stands: &[Vec3]) {
    /// Nearer than this is behind the camera.
    const NEAR: f32 = 0.05;
    let [f, l, u] = geometry::rotation(turn);
    let aspect = rect[2] / rect[3].max(1.0);
    let tan = (crate::camera::drawn_vertical(crate::camera::vertical_of(lens), aspect) * 0.5).tan().max(1e-3);
    // How far to the left, how far up and how far in front of the camera.
    let seen = |p: Vec3| {
        let d = geometry::sub(p, at);
        [geometry::dot(d, l), geometry::dot(d, u), geometry::dot(d, f)]
    };
    let put = |[x, y, z]: [f32; 3]| [rect[0] + (1.0 - x / z / (tan * aspect)) * 0.5 * rect[2], rect[1] + (1.0 - y / z / tan) * 0.5 * rect[3]];
    let dl = ui.get_window_draw_list();
    let (lo, hi) = ([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]]);
    dl.add_rect(lo, hi, theme::INPUT).filled(true).build();
    {
        let _clip = dl.push_clip_rect(lo, hi, true);
        // A line that goes behind the camera is cut where it does.
        let line = |a: Vec3, b: Vec3, colour: [f32; 4], width: f32| {
            let (mut a, mut b) = (seen(a), seen(b));
            if a[2] < b[2] {
                std::mem::swap(&mut a, &mut b);
            }
            if a[2] <= NEAR {
                return;
            }
            if b[2] < NEAR {
                let t = (a[2] - NEAR) / (a[2] - b[2]);
                b = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
            }
            dl.add_line(put(a), put(b), colour).thickness(width).build();
        };
        let c = ground(at, turn, stands);
        let far = GROUND as f32;
        for k in -GROUND..=GROUND {
            let k = k as f32;
            line([c[0] + k, c[1] - far, c[2]], [c[0] + k, c[1] + far, c[2]], theme::DIM, 1.0);
            line([c[0] - far, c[1] + k, c[2]], [c[0] + far, c[1] + k, c[2]], theme::DIM, 1.0);
        }
        for p in stands {
            line(*p, [p[0], p[1], p[2] + PERSON], theme::WARN, 3.0);
        }
    }
    dl.add_rect(lo, hi, theme::DIM).build();
}

/// Draw the points over the viewport image at `rect` (origin and size).
pub(super) fn overlay(ui: &Ui, desk: &Desk<'_>, cam: &Camera, rect: [f32; 4], by_game: bool) {
    let tool = desk.cinematics;
    if tool.hide_points {
        return;
    }
    // Clear of the card the stage shows over the marks (nothing draws the level).
    let mut labels = Labels(crate::ui::kit::overlay::card_keep_out(ui).into_iter().collect());
    actors(ui, desk, cam, rect, by_game, &mut labels);
    if tool.in_shot {
        return;
    }
    let Some(shown) = shown(desk) else {
        return;
    };
    let aspect = rect[2] / rect[3].max(1.0);
    let screen = |p: Vec3| {
        cam.project(p, aspect)
            .map(|[x, y]| [rect[0] + x * rect[2], rect[1] + y * rect[3]])
    };
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect(
        [rect[0], rect[1]],
        [rect[0] + rect[2], rect[1] + rect[3]],
        true,
    );
    // A package cinematic's flags: a diamond (Studio's, until the game
    // draws the world marks) and the name.
    for (j, f) in shown.flags.iter().enumerate() {
        let Some(p) = screen(f.position) else {
            continue;
        };
        let colour = if shown.flag == Some(j) { theme::TEXT } else { theme::TIMELINE_TEAL };
        if !by_game {
            let r = 5.0;
            let corners = [[p[0], p[1] - r], [p[0] + r, p[1]], [p[0], p[1] + r], [p[0] - r, p[1]]];
            for (a, b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
                dl.add_line(*a, *b, colour).thickness(2.0).build();
            }
        }
        if labels.claim(ui, [p[0] + 8.0, p[1] - 7.0], &f.name) {
            dl.add_text([p[0] + 8.0, p[1] - 7.0], colour, &f.name);
        }
    }
    if shown.points.is_empty() {
        return;
    }
    let visits = tool
        .row()
        .map(|r| path(&r.timeline, &shown.points))
        .unwrap_or_default();
    // The path and the playhead's frustum are Studio's lines until the game
    // draws the world marks (`world`).
    let shot = shot_shown(desk, &shown.points);
    let segment = |a: Vec3, b: Vec3, colour: [f32; 4]| {
        if let (Some(a), Some(b)) = (screen(a), screen(b)) {
            dl.add_line(a, b, colour).thickness(2.0).build();
        }
    };
    if !by_game {
        for w in shot.path.windows(2) {
            segment(w[0], w[1], theme::ACCENT);
        }
        for (k, f) in setup_frustums(desk, &shown.points).iter().enumerate() {
            let colour = setup_colour(desk, k);
            for [a, b] in f.edges() {
                segment(a, b, colour);
            }
        }
        for [a, b] in shot.frustum.iter().flat_map(Frustum::edges) {
            segment(a, b, theme::OK);
        }
    }
    for (i, (p, [a, b])) in shown.points.iter().zip(looks(&shown.points)).enumerate() {
        let Some(a) = screen(a) else {
            continue;
        };
        let picked = shown.point == Some(i);
        let colour = if picked {
            theme::TEXT
        } else if visits.contains(&i) {
            theme::ACCENT
        } else {
            theme::DIM
        };
        if let Some(b) = screen(b).filter(|_| !by_game) {
            dl.add_line(a, b, colour)
                .thickness(if picked { 2.0 } else { 1.0 })
                .build();
        }
        let r = if picked { 5.0 } else { 3.5 };
        if !by_game {
            dl.add_rect([a[0] - r, a[1] - r], [a[0] + r, a[1] + r], colour)
                .filled(true)
                .build();
        }
        if (picked || visits.contains(&i)) && labels.claim(ui, [a[0] + 8.0, a[1] - 7.0], &p.name) {
            dl.add_text([a[0] + 8.0, a[1] - 7.0], colour, &p.name);
        }
    }
}

/// The labels drawn over the stage this frame: a label that would land on
/// one already drawn is left out (its mark stays), so names never pile
/// into each other.
struct Labels(Vec<[f32; 4]>);

impl Labels {
    /// Whether `text` at `at` is clear of every label drawn so far; if so
    /// it is counted as drawn.
    fn claim(&mut self, ui: &Ui, at: [f32; 2], text: &str) -> bool {
        let [w, h] = ui.calc_text_size(text);
        let r = [at[0], at[1], at[0] + w, at[1] + h];
        if self.0.iter().any(|o| r[0] < o[2] && o[0] < r[2] && r[1] < o[3] && o[1] < r[3]) {
            return false;
        }
        self.0.push(r);
        true
    }
}

/// Actors standing within this many points of each other share a label.
const SAME_SPOT: f32 = 6.0;

/// One label for the actors at one spot: the first's name and where it
/// stands, and how many more stand there.
fn spot_label(names: &[(String, String)]) -> String {
    match names {
        [] => String::new(),
        [(name, at)] => format!("{name} ({at})"),
        [(name, at), rest @ ..] => format!("{name} +{} ({at})", rest.len()),
    }
}

/// The set piece's actors at the playhead, as diamonds with their names.
/// Actors at one spot (a scene puts them all at its anchor flag) share one
/// label: `miranda +7 (anchor_flag_intra3)`.
fn actors(ui: &Ui, desk: &Desk<'_>, cam: &Camera, rect: [f32; 4], by_game: bool, labels: &mut Labels) {
    let stand = actors_at(desk);
    if stand.is_empty() {
        return;
    }
    let aspect = rect[2] / rect[3].max(1.0);
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect(
        [rect[0], rect[1]],
        [rect[0] + rect[2], rect[1] + rect[3]],
        true,
    );
    let mut spots: Vec<([f32; 2], Vec<(String, String)>)> = Vec::new();
    for (name, position, at) in stand {
        let Some([x, y]) = cam.project(position, aspect) else {
            continue;
        };
        let p = [rect[0] + x * rect[2], rect[1] + y * rect[3]];
        let r = 5.0;
        let corners = [[p[0], p[1] - r], [p[0] + r, p[1]], [p[0], p[1] + r], [p[0] - r, p[1]]];
        for (a, b) in corners.iter().zip(corners.iter().cycle().skip(1)).filter(|_| !by_game) {
            dl.add_line(*a, *b, theme::WARN).thickness(2.0).build();
        }
        let near = |q: &[f32; 2]| (q[0] - p[0]).abs() <= SAME_SPOT && (q[1] - p[1]).abs() <= SAME_SPOT;
        match spots.iter_mut().find(|(q, _)| near(q)) {
            Some((_, names)) => names.push((name.to_string(), at.to_string())),
            None => spots.push((p, vec![(name.to_string(), at.to_string())])),
        }
    }
    for (p, names) in &spots {
        let text = spot_label(names);
        let at = [p[0] + 8.0, p[1] - 7.0];
        if labels.claim(ui, at, &text) {
            dl.add_text(at, theme::WARN, &text);
        }
    }
}

/// The Cinematics panel's picked camera point under the shared camera-keys
/// gizmo ([`super::ViewportView::camera_key_gizmo`]): it moves, or turns
/// with the toolbar's Rotate. Each frame and the drag's end go through the
/// command layer, as the agent API's edits do; the end writes the point to
/// the paired game (`cinematic.point.set`).
pub(crate) struct PointKey {
    pub index: usize,
    /// The point as the drag's frame found it.
    pub before: CameraPoint,
    pub op: GizmoOp,
}

impl CameraKeys for PointKey {
    fn model(&self) -> [f32; 16] {
        matrix(self.before.position, self.before.orientation)
    }

    fn drag(&self, stage: &mut dyn Stage, model: &[f32; 16]) {
        let (position, orientation) = moved(self.op, self.before.position, self.before.orientation, model);
        let index = self.index;
        stage.dispatch(StageAction::Cinematic(CinematicAction::Gesture { index, position, orientation }));
    }

    fn dragging(&self, stage: &dyn Stage) -> bool {
        stage.desk().cinematics.in_gesture()
    }

    fn end(&self, stage: &mut dyn Stage) {
        stage.dispatch(StageAction::Cinematic(CinematicAction::EndGesture));
        let verb = if self.op == GizmoOp::Rotate { "turned" } else { "moved" };
        stage.desk_mut().info(format!("{verb} camera point {}", self.before.name));
    }
}

impl ViewportView {
    /// The gizmo on the camera point picked in the Cinematics panel
    /// (docs/apps/studio/cinematics.md, slice 2) or with the Camera tool: the
    /// shared camera-keys gizmo ([`camera_keys`]) moves or turns the point, a
    /// whole drag as one undo step, written to the paired game when the drag
    /// ends.
    pub(super) fn camera_point_gizmo(
        &mut self,
        ui: &Ui,
        stage: &mut dyn Stage,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        let own = self.tools.camera.on;
        // Nothing stands before the camera the picture is seen through.
        if own && self.tools.camera.through {
            return None;
        }
        // A package cinematic's own points take the gizmo ([`Self::authored_gizmo`]).
        if !own && stage.desk().cinematics.shown_authored().is_some() {
            return None;
        }
        let index = stage.desk().cinematics.point?;
        if !own && stage.desk().cinematics.hide_points {
            return None;
        }
        let before = stage.desk().cinematics.level()?.points.get(index)?.clone();
        let key = PointKey { index, before, op: self.op };
        Some(self.camera_key_gizmo(ui, stage, &key, self.op, origin, size, view, proj))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn actors_at_one_spot_share_one_label() {
        let one = |n: &str| (n.to_owned(), "placement".to_owned());
        assert_eq!(spot_label(&[one("index")]), "index (placement)");
        assert_eq!(spot_label(&[one("miranda"), one("monitor"), one("tartarus")]), "miranda +2 (placement)");
        assert_eq!(spot_label(&[]), "");
    }

    #[test]
    fn the_gizmo_moves_or_turns_a_camera_point_and_never_both() {
        let (position, orientation) = ([1.0, 2.0, 3.0], [0.5, 0.25, 0.0]);
        let m = matrix(position, orientation);
        assert_eq!(&m[12..15], &position[..]);
        // The matrix reads back as the point.
        let (at, ypr) = geometry::decompose(&m);
        assert!(
            near(at, position) && near(ypr, orientation),
            "{at:?} {ypr:?}"
        );
        // A dragged matrix that also turned: a move keeps the orientation
        // to the bit, a turn keeps the position to the bit.
        let dragged = matrix([4.0, 5.0, 6.0], [1.0, 0.1, 0.0]);
        let (at, ypr) = moved(GizmoOp::Translate, position, orientation, &dragged);
        assert!(near(at, [4.0, 5.0, 6.0]));
        assert_eq!(ypr, orientation);
        let (at, ypr) = moved(GizmoOp::Rotate, position, orientation, &dragged);
        assert_eq!(at, position);
        assert!(near(ypr, [1.0, 0.1, 0.0]), "{ypr:?}");
        // A camera point has no scale: the scale tool moves it.
        assert_eq!(
            moved(GizmoOp::Scale, position, orientation, &dragged).1,
            orientation
        );
    }

    #[test]
    fn the_gizmo_takes_a_package_cinematics_point_or_flag_and_a_flag_turns_by_its_facing() {
        let mut doc = Cinematic::new("Intro", "example");
        authored::fill(&mut doc, authored::Template::Orbit, [0.0; 3], [1.0, 0.0, 0.0]);
        let point = AuthoredKey::of(&doc, Pick::Point(1), GizmoOp::Translate).unwrap();
        assert_eq!((point.name.as_str(), point.position), ("orbit_1", doc.points[1].position));
        let flag = AuthoredKey::of(&doc, Pick::Flag(0), GizmoOp::Rotate).unwrap();
        let f = &doc.flags[0];
        assert_eq!(flag.orientation, [f.facing[0], f.facing[1], 0.0]);
        assert!(AuthoredKey::of(&doc, Pick::Shot(0), GizmoOp::Translate).is_none());
        assert!(AuthoredKey::of(&doc, Pick::Point(9), GizmoOp::Translate).is_none());
    }

    fn point(name: &str, position: Vec3, orientation: Vec3) -> CameraPoint {
        CameraPoint { name: name.into(), position, orientation }
    }

    #[test]
    fn the_path_joins_the_visited_points_and_each_point_shows_its_look() {
        let points = vec![
            point("a", [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            point("b", [10.0, 0.0, 0.0], [std::f32::consts::FRAC_PI_2, 0.0, 0.0]),
            point("c", [10.0, 10.0, 0.0], [0.0, 0.0, 0.0]),
        ];
        // The repeat adds nothing; the visit to a point that is not there
        // is left out, and the path goes on past it.
        assert_eq!(
            polyline(&points, &[0, 1, 1, 0, 9, 2]),
            [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 0.0, 0.0], [10.0, 10.0, 0.0]]
        );
        assert!(polyline(&points, &[]).is_empty());
        let l = looks(&points);
        assert_eq!(l.len(), 3);
        assert!(near(l[0][1], [LOOK, 0.0, 0.0]));
        // Yaw turns from +x towards +y.
        assert!(near(l[1][1], [10.0, LOOK, 0.0]), "{:?}", l[1][1]);
    }

    #[test]
    fn the_frustum_opens_at_the_lens_and_widens_with_the_picture() {
        let lens = crate::camera::DEFAULT_FOV;
        let half = (lens.to_radians() * 0.5).tan();
        // Looking along +x from the origin: left is +y, up is +z.
        let square = Frustum::new([0.0; 3], [0.0; 3], lens, 4.0 / 3.0, 1.0, 2.0);
        assert_eq!(square.eye, [0.0; 3]);
        // At 4:3 the lens is the horizontal angle, and the height is 3/4
        // of the width.
        assert!(near(square.far[0], [2.0, 2.0 * half, 1.5 * half]), "{:?}", square.far[0]);
        assert!(near(square.far[2], [2.0, -2.0 * half, -1.5 * half]), "{:?}", square.far[2]);
        // The near face is the far one scaled to its depth.
        for k in 0..4 {
            assert!(near(square.near[k], geometry::scale(square.far[k], 0.5)), "{k}");
        }
        // Wider than 4:3 keeps the height and grows the width (Hor+).
        let wide = Frustum::new([0.0; 3], [0.0; 3], lens, 16.0 / 9.0, 1.0, 2.0);
        assert!(near(wide.far[0], [2.0, 2.0 * half * 4.0 / 3.0, 1.5 * half]), "{:?}", wide.far[0]);
        // A narrower lens narrows it.
        let narrow = Frustum::new([0.0; 3], [0.0; 3], 40.0, 4.0 / 3.0, 1.0, 2.0);
        assert!(narrow.far[0][1] < square.far[0][1]);
        // Twelve edges and the tick, which stands up over the far face.
        assert_eq!(square.edges().len(), 13);
        let [a, b] = square.tick();
        assert!(near(a, [2.0, 0.0, 1.5 * half]), "{a:?}");
        assert!(b[2] > a[2] && near([b[0], b[1], 0.0], [2.0, 0.0, 0.0]), "{b:?}");
        // The frustum turns with the camera: yawed a quarter, it looks
        // along +y.
        let turned = Frustum::new([1.0, 2.0, 3.0], [std::f32::consts::FRAC_PI_2, 0.0, 0.0], lens, 4.0 / 3.0, 1.0, 2.0);
        let centre = geometry::scale(turned.far.iter().fold([0.0; 3], |s, c| geometry::add(s, *c)), 0.25);
        assert!(near(centre, [1.0, 4.0, 3.0]), "{centre:?}");
    }

    #[test]
    fn the_shot_draws_the_path_and_the_playheads_frustum_at_the_scripts_lens() {
        let source = "(script static void intro\n  (cinematic_start)\n  (camera_set a 0)\n  (sleep 30)\n  \
                      (camera_set_field_of_view 40 0)\n  (camera_set b 0)\n  (sleep 30))";
        let timeline = hs::cinematic::timeline(source, "intro", &|_| false).unwrap();
        let points = vec![point("a", [0.0; 3], [0.0; 3]), point("b", [10.0, 0.0, 0.0], [1.0, 0.0, 0.0])];
        let first = shot(&timeline, &points, 0);
        assert_eq!(first.path, [[0.0; 3], [10.0, 0.0, 0.0]]);
        let lens = crate::camera::DEFAULT_FOV;
        assert_eq!(first.frustum, Some(Frustum::new([0.0; 3], [0.0; 3], lens, SHOT_ASPECT, NEAR, FAR)));
        let cut = shot(&timeline, &points, 30);
        assert_eq!(cut.path, first.path);
        assert_eq!(cut.frustum, Some(Frustum::new([10.0, 0.0, 0.0], [1.0, 0.0, 0.0], 40.0, SHOT_ASPECT, NEAR, FAR)));
        // No camera_set run yet, or a point the map does not have: the
        // path stays and there is no frustum.
        assert_eq!(shot(&timeline, &points[1..], 0).frustum, None);
        assert_eq!(shot(&hs::cinematic::Timeline::default(), &points, 0), Shot::default());
    }

    #[test]
    fn the_lens_follows_the_scripts_field_of_view_calls() {
        let source = "(script static void intro\n  (camera_set_field_of_view 50 20)\n  (sleep 10)\n  \
                      (camera_set_field_of_view 80 10)\n  (sleep 20)\n  (camera_set_field_of_view my_lens 0)\n  (sleep 5))";
        let timeline = hs::cinematic::timeline(source, "intro", &|_| false).unwrap();
        let lens = |tick| lens_at(&timeline, tick);
        // From the game's default, 70, towards 50 over 20 ticks.
        assert_eq!(lens(0), crate::camera::DEFAULT_FOV);
        assert!((lens(5) - 65.0).abs() < 1e-4, "{}", lens(5));
        // The second call starts from where the first had got to (60).
        assert!((lens(10) - 60.0).abs() < 1e-4, "{}", lens(10));
        assert!((lens(15) - 70.0).abs() < 1e-4, "{}", lens(15));
        assert_eq!(lens(20), 80.0);
        // An angle that is not a number leaves the lens as it was.
        assert_eq!(lens(32), 80.0);
        assert_eq!(lens_at(&hs::cinematic::Timeline::default(), 7), crate::camera::DEFAULT_FOV);
    }

    /// A frustum is picked by how near the pointer comes to its edges.
    #[test]
    fn a_point_is_as_far_from_a_segment_as_its_nearest_point() {
        assert_eq!(segment_distance([5.0, 3.0], [0.0, 0.0], [10.0, 0.0]), 3.0);
        assert_eq!(segment_distance([-3.0, 4.0], [0.0, 0.0], [10.0, 0.0]), 5.0);
        assert_eq!(segment_distance([13.0, 4.0], [0.0, 0.0], [10.0, 0.0]), 5.0);
        assert_eq!(segment_distance([3.0, 4.0], [0.0, 0.0], [0.0, 0.0]), 5.0);
    }
}
