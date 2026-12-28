//! What moving and turning a placement shows (docs/apps/studio/
//! editor-scenario.md, "The gizmo"): solid arrows and rings with their keys,
//! the box where it was, the way it has gone with the number on it, the drop
//! line to the ground and the strip of keys that work right now. ImGuizmo
//! still takes the hover and the drag, its own handles clear. The maths is
//! `move-teach`.

use dear_imgui_rs::Ui;
use dear_imguizmo::MoveType;
use move_teach::{Face, Keys, Run, State};
use scenario_edit::geometry::{self, Ray, Vec3};

use super::gizmo_look::{self, CHIP_FILL, GIZMO_POINTS, Picture, RING_FACTOR};
use super::modal::Kind;
use super::stage::Stage;
use super::{GizmoAt, GizmoSurface, Snap, ViewportView};
use crate::theme::{self, Paint};
use crate::ui::kit::key_strip::{self, StripKey};
use crate::ui::kit::words;

const WHITE: [f32; 4] = theme::TEXT;
/// The drop line to the ground.
const GOLD: [f32; 4] = [0.95, 0.80, 0.45, 0.9];
/// A shaft's and a ring's tube's thickness in points, and a hot one's.
const THICK: f32 = 2.5;
const HOT: f32 = 3.5;
/// Where an arrow starts and where a plane's square lies, of its length:
/// ImGuizmo's own, so what is seen is what can be taken.
const FROM: f32 = 0.18;
const PLANE: [f32; 2] = [0.5, 0.8];

/// What the run or the drag that is going has done, and about what.
struct Going {
    run: Run,
    /// The axis it is kept to.
    axis: Option<usize>,
    /// The plane it is kept to, by the axis across it.
    plane: Option<usize>,
    /// Where it began, and its axes there.
    start: [f32; 16],
}

fn column(m: &[f32; 16], k: usize) -> Vec3 {
    [m[4 * k], m[4 * k + 1], m[4 * k + 2]]
}

fn axes_of(m: &[f32; 16]) -> [Vec3; 3] {
    std::array::from_fn(|k| geometry::normalize(column(m, k)))
}

const WORLD: [Vec3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn along(at: Vec3, way: Vec3, by: f32) -> Vec3 {
    geometry::add(at, geometry::scale(way, by))
}

fn alpha(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

/// The run a handle would begin.
fn run_of(handle: MoveType) -> Option<Run> {
    match handle {
        MoveType::MOVE_X | MoveType::MOVE_Y | MoveType::MOVE_Z => Some(Run::Move),
        MoveType::MOVE_YZ | MoveType::MOVE_ZX | MoveType::MOVE_XY | MoveType::MOVE_SCREEN => Some(Run::Move),
        MoveType::ROTATE_X | MoveType::ROTATE_Y | MoveType::ROTATE_Z | MoveType::ROTATE_SCREEN => Some(Run::Turn),
        _ => None,
    }
}

fn plane_of(handle: MoveType) -> Option<usize> {
    match handle {
        MoveType::MOVE_YZ => Some(0),
        MoveType::MOVE_ZX => Some(1),
        MoveType::MOVE_XY => Some(2),
        _ => None,
    }
}

/// The line through `points`, as far as they are before the eye.
fn line(dl: &Paint, picture: &Picture, points: &[Vec3], colour: [f32; 4], thickness: f32) {
    for pair in points.windows(2) {
        if let (Some(a), Some(b)) = (picture.at(pair[0]), picture.at(pair[1])) {
            dl.add_line(a, b, colour).thickness(thickness).build();
        }
    }
}

fn split(from: Vec3, to: Vec3, pieces: usize) -> Vec<Vec3> {
    (0..=pieces).map(|i| along(from, geometry::sub(to, from), i as f32 / pieces as f32)).collect()
}

fn dashes(dl: &Paint, picture: &Picture, from: Vec3, to: Vec3, colour: [f32; 4]) {
    for pair in split(from, to, 24).chunks(2) {
        line(dl, picture, pair, colour, 1.5);
    }
}

fn solid(dl: &Paint, picture: &Picture, eye: Vec3, middle: Vec3, faces: &[Face], colour: [f32; 4], back: f32) {
    for flat in move_teach::flatten(faces, eye, middle, |p| picture.at(p)) {
        let shade = [colour[0] * flat.light, colour[1] * flat.light, colour[2] * flat.light];
        let a = if flat.behind { back } else { colour[3] };
        dl.add_poly(&flat.corners, [shade[0], shade[1], shade[2], a]);
    }
}

/// A chip with the number large and what it counts after it, centred on `at`.
fn number(ui: &Ui, dl: &Paint, at: [f32; 2], said: &(String, String)) {
    let big = {
        let _bold = words::push_bold(ui);
        ui.calc_text_size(&said.0)
    };
    let small = ui.calc_text_size(&said.1);
    let size = [big[0] + 8.0 + small[0] + 16.0, big[1].max(small[1]) + 8.0];
    let a = [(at[0] - size[0] * 0.5).round(), (at[1] - size[1] * 0.5).round()];
    dl.add_rect(a, [a[0] + size[0], a[1] + size[1]], CHIP_FILL).filled(true).rounding(3.0).build();
    {
        let _bold = words::push_bold(ui);
        dl.add_text([a[0] + 8.0, a[1] + 4.0], WHITE, &said.0);
    }
    dl.add_text([a[0] + 16.0 + big[0], a[1] + 4.0], theme::FAINT, &said.1);
}

/// An axis's key at `at`, and `word` after it.
fn lettered(ui: &Ui, dl: &Paint, at: [f32; 2], axis: usize, lit: bool, word: Option<&str>) {
    let letter = ["X", "Y", "Z"][axis];
    let w = key_strip::cap_width(ui, letter);
    let corner = [at[0] - w * 0.5, at[1] - 10.0];
    let w = key_strip::cap(ui, dl, corner, letter, Some(theme::AXES[axis]), lit);
    if let Some(word) = word {
        let _bold = words::push_bold(ui);
        dl.add_text([corner[0] + w + 5.0, words::text_top(ui, corner[1], 20.0)], theme::AXES[axis], word);
    }
}

impl ViewportView {
    /// The run that X, Y or Z would begin because the pointer is on a
    /// handle of the selection.
    pub(crate) fn handle_run(&self) -> Option<Kind> {
        if !self.hovered {
            return None;
        }
        self.taught_handle.map(|run| match run {
            Run::Turn => Kind::Rotate,
            Run::Move => Kind::Grab,
            Run::Size => Kind::Scale,
        })
    }

    fn going(&self, at: &GizmoAt, using: bool) -> Option<Going> {
        if let Some(modal) = &self.modal {
            let run = match modal.kind {
                Kind::Grab => Run::Move,
                Kind::Rotate => Run::Turn,
                Kind::Scale => Run::Size,
                Kind::Steer => return None,
            };
            return Some(Going { run, axis: modal.axis_index(), plane: None, start: gizmo_look::matrix(modal.start.position, modal.start.ypr) });
        }
        let drag = self.drag[at.surface.index()].filter(|_| using)?;
        let run = run_of(drag.handle)?;
        let plane = plane_of(drag.handle);
        let axis = if plane.is_some() { None } else { gizmo_look::axis_of(drag.handle) };
        Some(Going { run, axis, plane, start: drag.start })
    }

    /// Draw it all over the picture at `at`, for the selected placement.
    /// `handles` when the arrows and rings are Studio's to
    /// draw (the game draws its own). `turns` says which rings it has.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn teach(&mut self, ui: &Ui, stage: &mut dyn Stage, at: &GizmoAt, using: bool, handles: bool, turns: [bool; 3], snap: &Snap) {
        if at.surface != GizmoSurface::Viewport {
            return;
        }
        let hovered = self.handle[at.surface.index()];
        self.taught_handle = run_of(hovered);
        let going = self.going(at, using);
        let turning = match &going {
            Some(g) => g.run == Run::Turn,
            None => self.op == super::GizmoOp::Rotate,
        };
        let sizing = going.as_ref().map_or(self.op == super::GizmoOp::Scale, |g| g.run == Run::Size);
        let picture = Picture::new(&at.camera, at.origin, at.size);
        // Where it stands now, snapped and on its ground.
        let Some(now) = stage.desk().session.selected_transform() else {
            return;
        };
        let model = &now.matrix();
        let centre = column(model, 3);
        let dl = theme::paint();
        {
            let end = [at.origin[0] + at.size[0], at.origin[1] + at.size[1]];
            let _clip = dl.clip(at.origin, end);
            if let Some(per_unit) = picture.points_per_unit(centre)
                && !sizing
            {
                let length = GIZMO_POINTS / per_unit;
                let eye = at.camera.eye();
                let axes = if self.local { axes_of(model) } else { WORLD };
                if let Some(g) = &going {
                    let dragged = self.modal.is_none();
                    self.where_it_was(stage, &dl, &picture, g, model);
                    let drawn_axes = if dragged && self.local { axes_of(&g.start) } else { WORLD };
                    match g.run {
                        Run::Turn => {
                            // A run's number is what it added to its angle, past
                            // half a turn and all.
                            let (axis, radians) = move_teach::turn_between(axes_of(&g.start), axes_of(model));
                            let k = g.axis.unwrap_or(2);
                            let added = self.modal.as_ref().map(|m| (now.ypr()[2 - k] - m.start.ypr[2 - k]).to_degrees());
                            let degrees = added.unwrap_or_else(|| {
                                let about = drawn_axes[k];
                                let sign = if geometry::dot(axis, about) < 0.0 { -1.0 } else { 1.0 };
                                sign * radians.to_degrees()
                            });
                            let radians = if degrees.abs() > 180.0 { radians - std::f32::consts::TAU } else { radians };
                            let forward = column(&g.start, 0);
                            let facing = if geometry::dot(geometry::normalize(forward), axis).abs() > 0.9 { column(&g.start, 2) } else { forward };
                            let rim = move_teach::sweep(centre, axis, facing, radians, length * RING_FACTOR);
                            let tint = theme::AXES[k];
                            if let Some(c) = picture.at(centre) {
                                for pair in rim.windows(2) {
                                    if let (Some(a), Some(b)) = (picture.at(pair[0]), picture.at(pair[1])) {
                                        dl.triangle(c, a, b, alpha(tint, 0.22));
                                    }
                                }
                            }
                            line(&dl, &picture, &rim, WHITE, 3.0);
                            for end in [rim.first(), rim.last()].into_iter().flatten() {
                                line(&dl, &picture, &[centre, *end], alpha(WHITE, 0.7), 1.0);
                            }
                            if let Some(mid) = rim.get(rim.len() / 2).and_then(|p| picture.at(*p)) {
                                number(ui, &dl, [mid[0], mid[1] - 18.0], &move_teach::turned(k, degrees));
                            }
                        }
                        Run::Move => {
                            let from = column(&g.start, 3);
                            let by = geometry::sub(centre, from);
                            if let Some(k) = g.axis {
                                let way = drawn_axes[k];
                                let gone = geometry::dot(by, way);
                                let end = along(from, way, gone);
                                line(&dl, &picture, &split(along(from, way, -length * 12.0), along(from, way, length * 12.0), 64), alpha(theme::AXES[k], 0.55), 1.0);
                                let across = picture.at(from).zip(picture.at(along(from, way, length))).map(|(a, b)| {
                                    let (x, y) = (b[0] - a[0], b[1] - a[1]);
                                    let l = x.hypot(y).max(1e-3);
                                    [-y / l, x / l]
                                });
                                if let Some([x, y]) = across {
                                    for (p, whole) in move_teach::ticks(from, way, gone) {
                                        if let Some(p) = picture.at(p) {
                                            let h = if whole { 7.0 } else { 3.5 };
                                            let ink = if whole { WHITE } else { alpha(theme::AXES[k], 0.8) };
                                            dl.add_line([p[0] - x * h, p[1] - y * h], [p[0] + x * h, p[1] + y * h], ink).thickness(1.0).build();
                                        }
                                    }
                                }
                                line(&dl, &picture, &[from, end], WHITE, 3.0);
                                let mut said = [0.0; 3];
                                said[k] = gone;
                                if let Some(mid) = picture.at(along(from, way, gone * 0.5)) {
                                    number(ui, &dl, [mid[0], mid[1] - 22.0], &move_teach::moved(Some(k), said));
                                }
                            } else if geometry::dot(by, by) > 0.0025 {
                                dashes(&dl, &picture, from, centre, WHITE);
                                if let Some(mid) = picture.at(along(from, by, 0.5)) {
                                    number(ui, &dl, [mid[0], mid[1] - 18.0], &move_teach::moved(None, by));
                                }
                            }
                        }
                        Run::Size => {}
                    }
                }
                self.drop_line(ui, stage, &dl, &picture, centre, length);
                if handles {
                    let hot_axis = if plane_of(hovered).is_some() { None } else { gizmo_look::axis_of(hovered) };
                    let locked = going.as_ref().and_then(|g| g.axis);
                    if turning {
                        let radius = length * RING_FACTOR;
                        for k in (0..3).filter(|k| turns[*k] && locked.is_none_or(|l| l == *k)) {
                            let hot = locked == Some(k) || (going.is_none() && hot_axis == Some(k));
                            let tube = if hot { HOT } else { THICK * 0.8 } / per_unit;
                            let faces = move_teach::ring(centre, axes[k], radius, tube);
                            solid(&dl, &picture, eye, centre, &faces, theme::AXES[k], if hot { 0.6 } else { 0.3 });
                            // Its key, on the near side.
                            let turn = [0.6, -0.6, 0.6][k];
                            let spot = move_teach::sweep(centre, axes[k], geometry::sub(eye, centre), turn, radius);
                            if let Some(p) = spot.last().and_then(|p| picture.at(*p)) {
                                lettered(ui, &dl, p, k, hot, Some(["Roll", "Tip", "Turn"][k]));
                            }
                        }
                    } else {
                        let lit_plane = going.as_ref().map_or_else(|| plane_of(hovered), |g| g.plane);
                        for k in (0..3).filter(|_| locked.is_none()) {
                            let (u, v) = (axes[(k + 1) % 3], axes[(k + 2) % 3]);
                            let corner = |a: f32, b: f32| picture.at(along(along(centre, u, a * length), v, b * length));
                            let [lo, hi] = PLANE;
                            if let (Some(a), Some(b), Some(c), Some(d)) = (corner(lo, lo), corner(hi, lo), corner(hi, hi), corner(lo, hi)) {
                                let lit = lit_plane == Some(k);
                                let mut square = [a, b, c, d];
                                move_teach::clockwise(&mut square);
                                dl.add_poly(&square, alpha(theme::AXES[k], if lit { 0.6 } else { 0.18 }));
                                if lit {
                                    for (p, q) in [(a, b), (b, c), (c, d), (d, a)] {
                                        dl.add_line(p, q, WHITE).thickness(1.5).build();
                                    }
                                }
                            }
                        }
                        for k in (0..3).filter(|k| locked.is_none_or(|l| l == *k)) {
                            let hot = locked == Some(k) || (going.is_none() && hot_axis == Some(k));
                            let reach = if hot { length * 1.12 } else { length };
                            let tip = along(centre, axes[k], reach);
                            let radius = if hot { HOT } else { THICK } / per_unit;
                            let faces = move_teach::arrow(along(centre, axes[k], length * FROM), tip, radius);
                            solid(&dl, &picture, eye, centre, &faces, theme::AXES[k], 1.0);
                            if let Some(p) = picture.at(along(centre, axes[k], reach + 14.0 / per_unit)) {
                                let word = (going.is_none() && hot_axis == Some(k)).then(|| ["Forward", "Sideways", "Up"][k]);
                                lettered(ui, &dl, p, k, hot, word);
                            }
                        }
                        if locked.is_none()
                            && let Some(c) = picture.at(centre)
                        {
                            let hot = hovered == MoveType::MOVE_SCREEN;
                            dl.add_circle(c, if hot { 8.0 } else { 5.0 }, alpha(WHITE, 0.9)).filled(hot).thickness(1.5).build();
                        }
                    }
                }
            }
        }
        self.strip(ui, stage, at, going.as_ref(), using, snap);
    }

    /// The box of the placement as it stood when this began.
    fn where_it_was(&self, stage: &mut dyn Stage, dl: &Paint, picture: &Picture, going: &Going, model: &[f32; 16]) {
        let start = going.start;
        if start.iter().zip(model).all(|(a, b)| (a - b).abs() < 1e-3) {
            return;
        }
        let desk = stage.desk();
        let Some((kind, i)) = desk.session.selected() else {
            return;
        };
        let Some(marker) = desk.session.markers().iter().find(|m| (m.block, m.index) == (kind, i)) else {
            return;
        };
        let Some(bounds) = desk.session.placement_bounds(marker) else {
            return;
        };
        let size = desk.session.selected_scale().unwrap_or(1.0);
        let axes = axes_of(&start);
        let corners: [Vec3; 8] = std::array::from_fn(|n| {
            (0..3).fold(column(&start, 3), |p, k| {
                let side = if n & (1 << k) != 0 { bounds.max[k] } else { bounds.min[k] };
                along(p, axes[k], side * size)
            })
        });
        let tint = theme::ACCENT;
        for [a, b, c, d] in [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]] {
            if let (Some(a), Some(b), Some(c), Some(d)) = (picture.at(corners[a]), picture.at(corners[b]), picture.at(corners[c]), picture.at(corners[d])) {
                let mut face = [a, b, c, d];
                move_teach::clockwise(&mut face);
                dl.add_poly(&face, alpha(tint, 0.07));
            }
        }
        for (a, b) in scenario_edit::gameplay_view::box_edges() {
            line(dl, picture, &[corners[a], corners[b]], alpha(tint, 0.8), 1.0);
        }
    }

    /// From a thing in the air to the ground under it, with how high it is.
    fn drop_line(&self, ui: &Ui, stage: &mut dyn Stage, dl: &Paint, picture: &Picture, from: Vec3, length: f32) {
        let desk = stage.desk();
        let ray = Ray { origin: from, dir: [0.0, 0.0, -1.0] };
        let Some(ground) = desk.session.surface_hit_visible(&ray, desk.layers) else {
            return;
        };
        let height = from[2] - ground[2];
        if height < 0.05 {
            return;
        }
        dashes(dl, picture, from, ground, GOLD);
        let ring = move_teach::sweep(ground, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], std::f32::consts::TAU, length * 0.2);
        line(dl, picture, &ring, GOLD, 1.5);
        if let Some(mid) = picture.at(along(from, [0.0, 0.0, -1.0], height * 0.5)) {
            number(ui, dl, [mid[0] - 56.0, mid[1]], &(format!("{height:.2}"), "units up".into()));
        }
    }

    fn strip(&self, ui: &Ui, stage: &mut dyn Stage, at: &GizmoAt, going: Option<&Going>, using: bool, snap: &Snap) {
        let io = ui.io();
        let step = |run: Run| match run {
            Run::Move => Some((snap.grid_step, self.snap.grid)),
            Run::Turn => Some((snap.angle_step, self.snap.angle)),
            Run::Size => None,
        };
        let typed = self.modal.as_ref().map_or("", |m| m.typed());
        let state = match going {
            Some(g) if self.modal.is_some() => State::Running {
                run: g.run,
                axis: g.axis,
                typed,
                step: step(g.run).filter(|s| s.1).map(|s| s.0),
                fine: io.key_shift(),
            },
            Some(g) => State::Held {
                run: g.run,
                axis: g.axis,
                step: step(g.run),
                flipped: io.key_ctrl() || io.key_super(),
                ground: (g.run == Run::Move && stage.desk().session.selected_stood().is_none())
                    .then(|| stage.desk().tool_options.slide || io.key_shift()),
            },
            // A drag of a handle this says nothing about.
            None if using || self.modal.is_some() => return,
            None => State::Idle { axes: self.axis_runs.then_some(match self.op {
                super::GizmoOp::Translate => Some(Run::Move),
                super::GizmoOp::Rotate => Some(Run::Turn),
                super::GizmoOp::Scale => None,
            }).flatten().or(self.taught_handle) },
        };
        let Keys { title, groups } = move_teach::keys(state);
        let groups: Vec<Vec<StripKey<'_>>> = groups
            .iter()
            .map(|g| g.iter().map(|k| StripKey { cap: &k.cap, word: &k.word, lit: k.lit, colour: k.axis.map(|a| theme::AXES[a]) }).collect())
            .collect();
        key_strip::draw(ui, at.origin, at.size, title, &groups);
    }
}
