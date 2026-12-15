//! The Cinematics panel's camera points in the viewport
//! (docs/apps/studio/cinematics.md, slice 2): each point with the way it
//! looks, the shown cutscene's camera path through them, the playhead's
//! camera, and the gizmo's matrix for the picked point. The set piece's
//! actors stand where [`crate::app::cinematics::set_piece::Actor::stand_at`]
//! puts them at the playhead: a diamond and their name, schematic.
//!
//! A package cinematic (docs/apps/studio/cinematics.md, "Package
//! cinematics") shows its own points and cutscene flags ([`shown`]): a
//! click on one picks it, the shared camera-keys gizmo moves or turns the
//! picked one ([`AuthoredKey`], one undo step a drag), and a right click
//! opens its menu (remove it, or add a point or a flag at the view).
use std::cell::Cell;

use dear_imgui_rs::{MouseButton, Ui};
use hs::cinematic::level::CameraPoint;
use scenario_edit::geometry::{self, Camera, Vec3};
use ::workspace::cinematic::Cinematic;

use super::{GizmoOp, ViewportView};
use crate::app::cinematics::authored::{self, Edit, Pick};
use super::world_marks::{MARK_WIDTH, SELECTED_WIDTH};
use crate::app::camera_keys::CameraKeys;
use crate::app::cinematics::{Placed, path};
use crate::app::{Action, App, CinematicAction};
use crate::theme;

/// How far a point's look line reaches, world units.
pub const LOOK: f32 = 0.6;

/// A column-major model matrix whose columns are the point's forward,
/// left and up axes, then its position: the gizmo's view of it.
pub fn matrix(position: Vec3, orientation: Vec3) -> [f32; 16] {
    let [f, l, u] = geometry::rotation(orientation);
    let p = position;
    [
        f[0], f[1], f[2], 0.0, l[0], l[1], l[2], 0.0, u[0], u[1], u[2], 0.0, p[0], p[1], p[2], 1.0,
    ]
}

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

/// What is drawn: the path's segments in order, and each point's look
/// line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lines {
    pub path: Vec<[Vec3; 2]>,
    pub looks: Vec<[Vec3; 2]>,
}

/// The lines for `points`, with the camera path through `visits` (indices
/// into them, as [`path`] gives). A visit to the point the camera is
/// already at draws nothing.
pub fn lines(points: &[CameraPoint], visits: &[usize]) -> Lines {
    let at = |i: usize| points.get(i).map(|p| p.position);
    Lines {
        path: visits
            .windows(2)
            .filter(|w| w[0] != w[1])
            .filter_map(|w| Some([at(w[0])?, at(w[1])?]))
            .collect(),
        looks: points
            .iter()
            .map(|p| {
                let forward = geometry::rotation(p.orientation)[0];
                [
                    p.position,
                    geometry::add(p.position, geometry::scale(forward, LOOK)),
                ]
            })
            .collect(),
    }
}

/// Each actor of the shown set piece that stands somewhere at the
/// playhead: its name, where, and on what grounds (`flag`, `placement`).
pub fn actors_at(app: &App) -> Vec<(String, Vec3, &'static str)> {
    let tool = &app.cinematics;
    let Some(piece) = tool.piece() else {
        return Vec::new();
    };
    let flags = tool.level().map_or(&[][..], |l| l.flags.as_slice());
    piece
        .actors
        .iter()
        .filter_map(|a| {
            let s = a.stand_at(tool.playhead, flags)?;
            Some((a.name.clone(), s.position, s.at))
        })
        .collect()
}

/// The cinematic's cameras in world space, for the game to draw
/// (`super::world_marks`): each camera point a small frustum facing the
/// way it looks, in the colour [`overlay`] gives its look line (the picked
/// one white, one the path visits in the accent, the rest dim), the camera
/// path between them, the playhead's camera as a longer green frustum,
/// and the set piece's actors as diamonds. The names stay Studio's.
pub(super) fn world(app: &App, marks: &mut super::world_marks::Marks) {
    let tool = &app.cinematics;
    if tool.hide_points {
        return;
    }
    for (_, position, _) in actors_at(app) {
        marks.diamond(position, ACTOR_RADIUS, theme::WARN, 2.0);
    }
    let Some(shown) = shown(app) else {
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
    let all = lines(&shown.points, &visits);
    for [a, b] in &all.path {
        marks.line(*a, *b, theme::ACCENT, 2.0);
    }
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
    if let Some(Placed {
        position,
        orientation,
    }) = tool.camera()
    {
        marks.camera(position, orientation, LOOK * 2.0, theme::OK, SELECTED_WIDTH);
    }
}

/// How far an actor's diamond reaches, world units.
const ACTOR_RADIUS: f32 = 0.2;
/// How far a package cinematic's flag diamond reaches, world units.
const FLAG_RADIUS: f32 = 0.15;
/// How near the pointer picks a package cinematic's handle, points.
const PICK: f32 = 10.0;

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
pub fn shown(app: &App) -> Option<Shown> {
    let tool = &app.cinematics;
    if let Some(i) = app.cinematic_shown_authored() {
        let doc = &tool.authored.docs[i];
        let (point, flag) = match tool.authored.picked {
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
            Pick::Title(_) | Pick::Shot(_) => return None,
        };
        Some(Self { pick, name, position, orientation, op })
    }
}

impl CameraKeys for AuthoredKey {
    fn model(&self) -> [f32; 16] {
        matrix(self.position, self.orientation)
    }

    fn drag(&self, app: &mut App, model: &[f32; 16]) {
        let (position, orientation) = moved(self.op, self.position, self.orientation, model);
        let edit = match self.pick {
            Pick::Point(index) => Edit::PointSet { index, position: Some(position), orientation: Some(orientation) },
            Pick::Flag(index) => {
                Edit::FlagSet { index, position: Some(position), facing: Some([orientation[0], orientation[1]]) }
            }
            Pick::Title(_) | Pick::Shot(_) => return,
        };
        app.dispatch(Action::Cinematic(CinematicAction::AuthorDrag(edit)));
    }

    fn dragging(&self, app: &App) -> bool {
        app.cinematic_author_dragging()
    }

    fn end(&self, app: &mut App) {
        app.dispatch(Action::Cinematic(CinematicAction::AuthorEnd));
        let verb = if self.op == GizmoOp::Rotate { "turned" } else { "moved" };
        let what = if matches!(self.pick, Pick::Flag(_)) { "flag" } else { "camera point" };
        app.info(format!("{verb} {what} {}", self.name));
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
        app: &mut App,
        camera: &Camera,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        ATE_RIGHT.with(|a| a.set(false));
        if app.cinematics.hide_points {
            return None;
        }
        let i = app.cinematic_shown_authored()?;
        let doc = app.cinematics.authored.docs[i].clone();
        let picked = app.cinematics.authored.picked;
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
            r = self.camera_key_gizmo(ui, app, key, self.op, origin, size, view, proj);
        }
        let over_handle = near.is_some() && !r.1;
        if over_handle && !r.0 && ui.is_mouse_clicked(MouseButton::Left) {
            app.dispatch(Action::Cinematic(CinematicAction::AuthorPick(near)));
        }
        if over_handle && ui.is_mouse_clicked(MouseButton::Right) {
            app.dispatch(Action::Cinematic(CinematicAction::AuthorPick(near)));
            ui.open_popup("##cine-world-menu");
            ATE_RIGHT.with(|a| a.set(true));
        }
        crate::ui::cinematics::authored::world_menu(ui, app, "##cine-world-menu");
        let over = r.0 || over_handle;
        (key.is_some() || over).then_some((over, r.1))
    }
}

/// Draw the points over the viewport image at `rect` (origin and size).
pub(super) fn overlay(ui: &Ui, app: &App, cam: &Camera, rect: [f32; 4], by_game: bool) {
    let tool = &app.cinematics;
    if tool.hide_points {
        return;
    }
    actors(ui, app, cam, rect, by_game);
    let Some(shown) = shown(app) else {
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
        dl.add_text([p[0] + 8.0, p[1] - 7.0], colour, &f.name);
    }
    if shown.points.is_empty() {
        return;
    }
    let visits = tool
        .row()
        .map(|r| path(&r.timeline, &shown.points))
        .unwrap_or_default();
    let all = lines(&shown.points, &visits);
    for [a, b] in all.path.iter().filter(|_| !by_game) {
        if let (Some(a), Some(b)) = (screen(*a), screen(*b)) {
            dl.add_line(a, b, theme::ACCENT).thickness(2.0).build();
        }
    }
    for (i, (p, [a, b])) in shown.points.iter().zip(&all.looks).enumerate() {
        let Some(a) = screen(*a) else {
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
        if let Some(b) = screen(*b).filter(|_| !by_game) {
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
        if picked || visits.contains(&i) {
            dl.add_text([a[0] + 8.0, a[1] - 7.0], colour, &p.name);
        }
    }
    if let Some(Placed {
        position,
        orientation,
    }) = tool.camera()
    {
        let forward = geometry::rotation(orientation)[0];
        let tip = geometry::add(position, geometry::scale(forward, LOOK * 2.0));
        if let (Some(a), Some(b)) = (screen(position), screen(tip))
            && !by_game
        {
            dl.add_line(a, b, theme::OK).thickness(2.0).build();
            dl.add_rect(
                [a[0] - 4.0, a[1] - 4.0],
                [a[0] + 4.0, a[1] + 4.0],
                theme::OK,
            )
            .build();
        }
    }
}

/// The set piece's actors at the playhead, as diamonds with their names.
fn actors(ui: &Ui, app: &App, cam: &Camera, rect: [f32; 4], by_game: bool) {
    let stand = actors_at(app);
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
        dl.add_text([p[0] + 8.0, p[1] - 7.0], theme::WARN, format!("{name} ({at})"));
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

    fn drag(&self, app: &mut App, model: &[f32; 16]) {
        let (position, orientation) = moved(self.op, self.before.position, self.before.orientation, model);
        let index = self.index;
        app.dispatch(Action::Cinematic(CinematicAction::Gesture { index, position, orientation }));
    }

    fn dragging(&self, app: &App) -> bool {
        app.cinematic_in_gesture()
    }

    fn end(&self, app: &mut App) {
        app.dispatch(Action::Cinematic(CinematicAction::EndGesture));
        let verb = if self.op == GizmoOp::Rotate { "turned" } else { "moved" };
        app.info(format!("{verb} camera point {}", self.before.name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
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

    #[test]
    fn the_path_joins_the_visited_points_and_each_point_shows_its_look() {
        let point = |name: &str, position, orientation| CameraPoint {
            name: name.into(),
            position,
            orientation,
        };
        let points = vec![
            point("a", [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            point(
                "b",
                [10.0, 0.0, 0.0],
                [std::f32::consts::FRAC_PI_2, 0.0, 0.0],
            ),
            point("c", [10.0, 10.0, 0.0], [0.0, 0.0, 0.0]),
        ];
        let l = lines(&points, &[0, 1, 1, 0, 9]);
        // The repeat draws nothing; the visit to a point that is not
        // there is left out.
        assert_eq!(
            l.path,
            [
                [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]],
                [[10.0, 0.0, 0.0], [0.0, 0.0, 0.0]]
            ]
        );
        assert_eq!(l.looks.len(), 3);
        assert!(near(l.looks[0][1], [LOOK, 0.0, 0.0]));
        // Yaw turns from +x towards +y.
        assert!(
            near(l.looks[1][1], [10.0, LOOK, 0.0]),
            "{:?}",
            l.looks[1][1]
        );
        assert!(lines(&points, &[]).path.is_empty());
    }
}
