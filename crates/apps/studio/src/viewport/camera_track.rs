//! The open camera track in World (docs/apps/studio/camera-tracks.md,
//! "In World"): once the editor rides it on a placement, the camera
//! marker, the path the camera sweeps as the pitch goes from straight down
//! to straight up, every control point as a handle with the way it looks,
//! and the scrubbed pitch's camera. A click on a handle selects its point
//! (the list's selection, the same), the move gizmo drags the selected one
//! (snapping as for placements, one undo step a drag), a right click opens
//! the point's menu, and the wheel over a handle or the inset scrubs the
//! pitch. The inset shows, schematically, what the third-person camera
//! sees at the scrubbed pitch: the ground round the unit, the unit, and the
//! track.
use std::cell::Cell;

use dear_imgui_rs::{MouseButton, Ui};
use dear_imguizmo::{GuizmoExt, Mode, Operation};
use jma::camera_track::Point;
use scenario_edit::geometry::{self, Camera, Vec3};

use super::world_marks::{MARK_WIDTH, Marks, SELECTED_WIDTH};
use super::{GizmoAt, GizmoOp, GizmoSurface, ViewportView, cinematics, gizmo_look, gizmo_snap};
use crate::app::App;
use crate::app::assets::camera_track::{self as track, Anchor};
use crate::theme;

thread_local! {
    /// The World gizmo's drag of a track point runs (the side view has its own).
    static GIZMO_DRAG: Cell<bool> = const { Cell::new(false) };
    /// Whether this frame's right click and wheel were the track's, not
    /// the camera's: (right, wheel).
    static ATE: Cell<(bool, bool)> = const { Cell::new((false, false)) };
}

/// How long a point's frustum is, world units.
const LOOK: f32 = 0.35;
/// How near the pointer picks a handle, points.
const PICK: f32 = 9.0;
/// The inset's size, points.
const INSET: [f32; 2] = [256.0, 144.0];
/// The inset's margin from the picture's corner, points.
const INSET_MARGIN: f32 = 12.0;
/// The inset's vertical field of view, radians (a schematic: the unit's
/// own field of view is not read).
const INSET_FOV: f32 = 70.0 * std::f32::consts::PI / 180.0;
/// How far the inset's ground grid reaches round the unit, world units.
const GROUND: i32 = 6;
/// A unit's height in the inset, world units (a biped's, schematic).
const UNIT_HEIGHT: f32 = 1.8;
/// The pitch step the swept path is drawn with, degrees.
const SWEEP_STEP: f32 = 3.0;
/// Degrees a wheel notch scrubs.
const WHEEL_DEGREES: f32 = 5.0;

/// Whether the track took this frame's right click (so the camera does
/// not fly).
pub(super) fn ate_right() -> bool {
    ATE.with(Cell::get).0
}

/// Whether the track took this frame's wheel (so the camera does not dolly).
pub(super) fn ate_wheel() -> bool {
    ATE.with(Cell::get).1
}

/// A point's camera: where it stands and which way it looks (yaw, pitch, roll).
fn place(anchor: &Anchor, p: &Point) -> (Vec3, Vec3) {
    (anchor.world(p.position), [anchor.yaw, p.pitch(), 0.0])
}

/// The path the camera sweeps from straight down to straight up.
fn sweep(anchor: &Anchor, points: &[Point]) -> Vec<Vec3> {
    let steps = (180.0 / SWEEP_STEP) as usize;
    (0..=steps)
        .filter_map(|k| track::sample(points, -90.0 + k as f32 * SWEEP_STEP))
        .map(|o| anchor.world(o))
        .collect()
}

/// The track's marks for the game (or Studio) to draw in world space.
pub(super) fn world(app: &App, marks: &mut Marks) {
    let _ = app;
    let Some((anchor, points, selected, pitch)) = track::shown() else {
        return;
    };
    marks.diamond(anchor.position, 0.15, theme::WARN, MARK_WIDTH);
    for w in sweep(&anchor, &points).windows(2) {
        marks.line(w[0], w[1], theme::ACCENT, MARK_WIDTH);
    }
    for (i, p) in points.iter().enumerate() {
        let picked = selected == Some(i);
        let colour = if picked { theme::TEXT } else { theme::ACCENT };
        let (at, ypr) = place(&anchor, p);
        marks.camera(at, ypr, LOOK, colour, if picked { SELECTED_WIDTH } else { MARK_WIDTH });
        marks.dot(at, if picked { 0.06 } else { 0.04 }, colour);
    }
    if let Some(o) = track::sample(&points, pitch) {
        marks.camera(anchor.world(o), [anchor.yaw, pitch.to_radians(), 0.0], LOOK * 2.0, theme::OK, SELECTED_WIDTH);
    }
}

/// The inset's rectangle (x, y, width, height) in a picture at `rect`.
fn inset_rect(rect: [f32; 4]) -> [f32; 4] {
    let w = INSET[0].min(rect[2] * 0.4);
    let h = w * INSET[1] / INSET[0];
    [rect[0] + rect[2] - w - INSET_MARGIN, rect[1] + rect[3] - h - INSET_MARGIN, w, h]
}

/// The handles, labels and inset over the picture at `rect` (origin and
/// size); the lines too when the game does not draw the world marks.
pub(super) fn overlay(ui: &Ui, app: &App, cam: &Camera, rect: [f32; 4], by_game: bool) {
    let _ = app;
    let Some((anchor, points, selected, pitch)) = track::shown() else {
        return;
    };
    let aspect = rect[2] / rect[3].max(1.0);
    let screen = |p: Vec3| cam.project(p, aspect).map(|[x, y]| [rect[0] + x * rect[2], rect[1] + y * rect[3]]);
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]], true);
    if !by_game {
        let path: Vec<_> = sweep(&anchor, &points).into_iter().map(screen).collect();
        for w in path.windows(2) {
            if let (Some(a), Some(b)) = (w[0], w[1]) {
                dl.add_line(a, b, theme::ACCENT).thickness(2.0).build();
            }
        }
    }
    if let Some(m) = screen(anchor.position) {
        dl.add_text([m[0] + 8.0, m[1] - 7.0], theme::WARN, "camera marker");
        // What an edit broke, under the marker while it lasts.
        let findings = jma::camera_track::check(&points);
        for (n, f) in findings.iter().take(3).enumerate() {
            let colour = if f.severity == jma::camera_track::Severity::Error { theme::ERROR } else { theme::WARN };
            dl.add_text([m[0] + 8.0, m[1] + 8.0 + n as f32 * 15.0], colour, &f.why);
        }
    }
    for (i, p) in points.iter().enumerate() {
        let (at, ypr) = place(&anchor, p);
        let Some(a) = screen(at) else {
            continue;
        };
        let picked = selected == Some(i);
        let colour = if picked { theme::TEXT } else { theme::ACCENT };
        if !by_game && let Some(b) = screen(geometry::add(at, geometry::scale(geometry::rotation(ypr)[0], LOOK))) {
            dl.add_line(a, b, colour).thickness(if picked { 2.0 } else { 1.0 }).build();
        }
        dl.add_circle(a, if picked { 6.0 } else { 4.5 }, colour).filled(true).build();
        let label = if picked { format!("{i}  {:.0}°", p.pitch().to_degrees()) } else { format!("{i}") };
        dl.add_text([a[0] + 8.0, a[1] - 7.0], colour, label);
    }
    if let Some(o) = track::sample(&points, pitch)
        && let Some(a) = screen(anchor.world(o))
    {
        dl.add_circle(a, 5.0, theme::OK).thickness(2.0).build();
    }
    inset(ui, inset_rect(rect), &anchor, &points, pitch);
}

/// What the third-person camera sees at `pitch`, schematic: the ground
/// grid round the unit, the unit as a post, the marker and the track.
fn inset(ui: &Ui, r: [f32; 4], anchor: &Anchor, points: &[Point], pitch: f32) {
    let Some(o) = track::sample(points, pitch) else {
        return;
    };
    let eye = anchor.world(o);
    let [f, l, u] = geometry::rotation([anchor.yaw, pitch.to_radians(), 0.0]);
    let tan = (INSET_FOV * 0.5).tan();
    let aspect = r[2] / r[3].max(1.0);
    let project = |q: Vec3| {
        let d = geometry::sub(q, eye);
        let x = geometry::dot(d, f);
        (x > 0.05).then(|| {
            let sx = -geometry::dot(d, l) / x / (tan * aspect);
            let sy = geometry::dot(d, u) / x / tan;
            [r[0] + (sx + 1.0) * 0.5 * r[2], r[1] + (1.0 - sy) * 0.5 * r[3]]
        })
    };
    let dl = ui.get_window_draw_list();
    let (lo, hi) = ([r[0], r[1]], [r[0] + r[2], r[1] + r[3]]);
    dl.add_rect(lo, hi, theme::INPUT).filled(true).build();
    let _clip = dl.push_clip_rect(lo, hi, true);
    let line = |a: Vec3, b: Vec3, colour: [f32; 4], width: f32| {
        if let (Some(a), Some(b)) = (project(a), project(b)) {
            dl.add_line(a, b, colour).thickness(width).build();
        }
    };
    let c = anchor.position;
    let g = GROUND as f32;
    for k in -GROUND..=GROUND {
        let k = k as f32;
        line([c[0] + k, c[1] - g, c[2]], [c[0] + k, c[1] + g, c[2]], theme::DIM, 1.0);
        line([c[0] - g, c[1] + k, c[2]], [c[0] + g, c[1] + k, c[2]], theme::DIM, 1.0);
    }
    let top = [c[0], c[1], c[2] + UNIT_HEIGHT];
    line(c, top, theme::WARN, 3.0);
    let across = geometry::scale(geometry::rotation([anchor.yaw, 0.0, 0.0])[1], 0.3);
    line(geometry::sub(top, across), geometry::add(top, across), theme::WARN, 3.0);
    let path = sweep(anchor, points);
    for w in path.windows(2) {
        line(w[0], w[1], theme::ACCENT, 1.0);
    }
    dl.add_rect(lo, hi, theme::DIM).build();
    dl.add_text([r[0] + 6.0, r[1] + 4.0], theme::TEXT, format!("third person at {pitch:.0}°, schematic"));
}

impl ViewportView {
    /// The open camera track's handles in World, when it rides on a
    /// placement: a click selects a point, the move gizmo drags the
    /// selected one (one undo step a drag, written and followed on the
    /// paired game when it ends), a right click opens its menu and the
    /// wheel over a handle or the inset scrubs the pitch. `None` leaves
    /// the pointer to the other gizmos: no track shown, or no point picked
    /// and the pointer on neither a handle nor the inset.
    pub(super) fn camera_track_gizmo(
        &mut self,
        ui: &Ui,
        app: &mut App,
        camera: &Camera,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> Option<(bool, bool)> {
        ATE.with(|a| a.set((false, false)));
        let (anchor, points, selected, pitch) = track::shown()?;
        let asset = app.camera_track_opened()?;
        let aspect = size[0] / size[1].max(1.0);
        let mouse = ui.io().mouse_pos();
        let inside = |r: [f32; 4]| mouse[0] >= r[0] && mouse[1] >= r[1] && mouse[0] < r[0] + r[2] && mouse[1] < r[1] + r[3];
        let hovered = ui.is_window_hovered() && inside([origin[0], origin[1], size[0], size[1]]);
        let over_inset = hovered && inside(inset_rect([origin[0], origin[1], size[0], size[1]]));
        let near = points
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let [x, y] = camera.project(anchor.world(p.position), aspect)?;
                let s = [origin[0] + x * size[0], origin[1] + y * size[1]];
                Some((i, (s[0] - mouse[0]).hypot(s[1] - mouse[1])))
            })
            .filter(|(_, d)| *d <= PICK)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
            .filter(|_| hovered);
        let mut r = (false, false);
        if let Some(i) = selected.filter(|i| *i < points.len()) {
            r = self.camera_track_drag(ui, app, &anchor, &points[i], i, origin, size, view, proj);
        }
        let over_handle = near.is_some() && !r.1;
        if over_handle && !r.0 && ui.is_mouse_clicked(MouseButton::Left) {
            track::with(|e| e.selected = near);
        }
        if over_handle && ui.is_mouse_clicked(MouseButton::Right) {
            track::with(|e| e.selected = near);
            ui.open_popup("##ct-world-menu");
            ATE.with(|a| a.set((true, a.get().1)));
        }
        crate::ui::camera_track::point_menu(ui, app, &asset, "##ct-world-menu");
        let wheel = ui.io().mouse_wheel();
        if (over_handle || over_inset) && wheel != 0.0 {
            crate::api::camera_track::scrub_at(pitch + wheel * WHEEL_DEGREES);
            ATE.with(|a| a.set((a.get().0, true)));
        }
        let over = r.0 || over_handle || over_inset;
        (selected.is_some() || over).then_some((over, r.1))
    }

    /// The move gizmo on the selected point `i`: its axes the unit's
    /// forward, left and up (the track's offset frame), snapping as a
    /// placement's.
    #[allow(clippy::too_many_arguments)]
    fn camera_track_drag(
        &mut self,
        ui: &Ui,
        app: &mut App,
        anchor: &Anchor,
        point: &Point,
        i: usize,
        origin: [f32; 2],
        size: [f32; 2],
        view: &[f32; 16],
        proj: &[f32; 16],
    ) -> (bool, bool) {
        let mut model = cinematics::matrix(anchor.world(point.position), [anchor.yaw, 0.0, 0.0]);
        let start = model;
        let gizmo = ui.guizmo();
        gizmo.set_drawlist_window();
        gizmo.set_rect(origin[0], origin[1], size[0], size[1]);
        gizmo.set_orthographic(false);
        let slot = GizmoSurface::Viewport.index();
        gizmo_look::begin(&gizmo, size, self.handle[slot]);
        let op = Operation::TRANSLATE;
        let mode = if self.local { Mode::Local } else { Mode::World };
        let snap = self.snap_now(ui);
        let mut config = gizmo.manipulate_config(view, proj, &mut model).operation(op).mode(mode);
        if let Some(snap) = gizmo_snap(GizmoOp::Translate, &snap) {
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
        // The readout reads the tool's operation: a move here, whatever it is.
        let tool_op = std::mem::replace(&mut self.op, GizmoOp::Translate);
        self.decorate(ui, &gizmo, &at, &start, &model, op, &snap);
        self.op = tool_op;
        if !r.1 {
            self.drag[slot] = None;
        }
        if changed {
            app.camera_track_gesture(i, anchor.offset([model[12], model[13], model[14]]));
            GIZMO_DRAG.with(|d| d.set(true));
        }
        if !r.1 && GIZMO_DRAG.with(Cell::get) {
            GIZMO_DRAG.with(|d| d.set(false));
            app.camera_track_end_gesture();
            app.info(format!("moved camera track point {i}"));
        }
        r
    }
}
