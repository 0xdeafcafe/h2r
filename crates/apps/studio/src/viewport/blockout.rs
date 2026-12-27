//! Block-out mode over the World (docs/apps/studio/blockout.md, "The
//! block-out tools" and "Gauges"): the grid, the gauges (the Chief, the
//! vehicles, the jump's ring), the Draft preview of the document as it
//! builds, the picked brush with its face handles, and the pointer's tools:
//! drag on the grid to place a box, click a brush to pick it, drag a face
//! handle to push or pull it. While the Plan tool is on, the pointer draws
//! the draft's marks instead ([`plan_input`], `app::plan_marks`). The state
//! and the edits are
//! `app::blockout`; the placement picker is `ui/blockout.rs`, and the
//! brush's settings are `ui/screens/world/blockout.rs`.
//!
//! Over the game's picture the Draft preview is the edges of what
//! `blockout_build::build` made of the document at the last edit
//! ([`crease_lines`]) and the construction grid ([`grid_lines`]), projected
//! with the picture's camera and drawn through the draw list.

use dear_imgui_rs::{DrawListMut, Key, MouseButton, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use scenario_edit::geometry::{Camera, Vec3};
use scenario_edit::render::Vertex;

use super::{Gpu, Pointer, Press};
use crate::ui::controls;
use crate::ui::kit::tokens;
use crate::app::blockout::{self as bo, Drag};
use crate::app::blockout_tools::{self as tools, Gesture};
use crate::viewport::desk::{Desk, DeskMut};

const ACCENT: [f32; 4] = crate::theme::ACCENT;
const GHOST: [f32; 4] = [1.0, 1.0, 1.0, 0.9];
const CUT: [f32; 4] = [1.0, 0.45, 0.35, 0.95];
const STAND: [f32; 4] = [0.55, 0.90, 0.60, 0.95];
const VEHICLE: [f32; 4] = [1.0, 0.78, 0.30, 0.95];
const RING: [f32; 4] = [0.55, 0.90, 0.60, 0.55];
const PLAN: [f32; 4] = [0.45, 0.75, 1.0, 0.95];
const PLAN_QUIET: [f32; 4] = [0.75, 0.75, 0.75, 0.8];
const CHIP_TEXT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const CHIP_FILL: [f32; 4] = [0.05, 0.06, 0.08, 0.82];
/// Maximum density along either construction-plane axis.
const GRID_LINES: f32 = 64.0;
/// How near a face handle the pointer is to take it, pixels.
const HANDLE_REACH: f32 = 9.0;
/// How far a press moves before it is a drag, pixels.
const DRAG_START: f32 = 4.0;

/// The picture's rectangle and camera: world points to screen points.
struct Screen<'a> {
    camera: &'a Camera,
    aspect: f32,
    origin: [f32; 2],
    size: [f32; 2],
    /// The game draws the lines in its own frame ([`world`]): this draws
    /// none of them, only the text and the handles.
    by_game: bool,
}

impl Screen<'_> {
    fn at(&self, p: Vec3) -> Option<[f32; 2]> {
        let s = self.camera.project(p, self.aspect)?;
        Some([self.origin[0] + s[0] * self.size[0], self.origin[1] + s[1] * self.size[1]])
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// The pointer in block-out mode. Answers whether the mode took it (the
/// ordinary tools then skip this frame).
pub(crate) fn input(ui: &Ui, desk: &mut DeskMut<'_>, pointer: &Pointer, press: Press, hovered: bool, size: [f32; 2]) -> bool {
    if !desk.blockout.on || desk.blockout.doc().is_none() {
        return false;
    }
    let inside = hovered && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
    let ground = if inside || desk.blockout.drag.is_some() {
        bo::ground_hit(&pointer.ray, 0.0)
    } else {
        None
    };
    desk.blockout.cursor = if inside { ground } else { None };
    // The Plan tool takes the pointer from the brush tools while it is on.
    if desk.plan.tool.active() {
        plan_input(ui, desk, pointer, press, inside, size);
        return true;
    }
    let down = ui.is_mouse_down(MouseButton::Left);
    let here = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];
    let mouse = ui.io().mouse_pos();

    if press.cancel && desk.blockout.drag.take().is_none() {
        desk.blockout.selected = None;
    }
    if inside
        && desk.blockout.drag.is_none()
        && (ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace))
    {
        if let Err(e) = desk.blockout.remove_selected(&*desk.store) {
            desk.error(e);
        }
        return true;
    }

    if press.pressed && inside && desk.blockout.drag.is_none() {
        let selected = desk
            .blockout
            .selected
            .as_deref()
            .and_then(|id| desk.blockout.doc().and_then(|d| d.brush(id)))
            .cloned();
        let handle = selected.as_ref().and_then(|b| {
            bo::handles(b).into_iter().find(|h| {
                pointer
                    .camera
                    .project(h.centre, pointer.aspect)
                    .is_some_and(|s| dist([s[0] * size[0], s[1] * size[1]], here) <= HANDLE_REACH)
            })
        });
        let face = handle.zip(selected).and_then(|(h, b)| {
            bo::axis_param(&pointer.ray, h.centre, h.dir).map(|start| Drag::Face {
                axis: h.axis,
                high: h.high,
                centre: h.centre,
                dir: h.dir,
                start,
                original: b.clone(),
                current: b,
                note: None,
            })
        });
        let hit = desk.blockout.doc().and_then(|d| bo::pick(d, &pointer.ray));
        desk.blockout.drag = Some(face.unwrap_or(Drag::Pending { ground, screen: mouse, hit }));
    }

    if let Some(drag) = desk.blockout.drag.take() {
        let ended = press.released || !down;
        desk.blockout.drag = match drag {
            Drag::Pending { ground: from, screen, hit } => {
                let tool = desk.blockout.tool.clone();
                let click = tools::gesture(&tool) == Some(Gesture::Click);
                if ended {
                    // A click on bare ground with a click tool makes its brush;
                    // any other click picks (a group is picked with its brushes).
                    match from {
                        Some(g) if click && hit.is_none() => {
                            if let Err(e) = desk.blockout.place(&*desk.store, &tool, [g[0], g[1]], [g[0], g[1]]) {
                                desk.error(e);
                            }
                        }
                        _ => desk.blockout.selected = hit,
                    }
                    None
                } else if dist(mouse, screen) > DRAG_START
                    && let Some(g) = from
                {
                    let carries = hit.as_ref().is_some_and(|h| desk.blockout.picked().contains(h));
                    if carries {
                        // The picked brush, with its group, is carried over the grid.
                        Some(Drag::Move { from: [g[0], g[1]], by: [0.0, 0.0] })
                    } else if click {
                        Some(Drag::Pending { ground: from, screen, hit })
                    } else {
                        let to = ground.unwrap_or(g);
                        Some(Drag::Box { from: [g[0], g[1]], to: [to[0], to[1]] })
                    }
                } else {
                    Some(Drag::Pending { ground: from, screen, hit })
                }
            }
            Drag::Box { from, to } => {
                let to = ground.map_or(to, |g| [g[0], g[1]]);
                if ended {
                    let tool = desk.blockout.tool.clone();
                    if let Err(e) = desk.blockout.place(&*desk.store, &tool, from, to) {
                        desk.error(e);
                    }
                    None
                } else {
                    Some(Drag::Box { from, to })
                }
            }
            Drag::Move { from, by } => {
                let grid = desk.blockout.doc().map_or(16, |d| d.grid);
                let by = ground.map_or(by, |g| [bo::snap(g[0] - from[0], grid), bo::snap(g[1] - from[1], grid)]);
                if ended {
                    if by != [0.0, 0.0] {
                        let ids = desk.blockout.picked();
                        if let Err(e) = desk.blockout.move_by(&*desk.store, &ids, [by[0], by[1], 0.0]) {
                            desk.error(e);
                        }
                    }
                    None
                } else {
                    Some(Drag::Move { from, by })
                }
            }
            Drag::Face { axis, high, centre, dir, start, original, current, note } => {
                let (current, note) = match bo::axis_param(&pointer.ray, centre, dir) {
                    Some(now) => {
                        let doc = desk.blockout.doc().cloned();
                        let (n, note) = match doc {
                            Some(d) => tools::resize_snapped(
                                &d,
                                &original,
                                axis,
                                high,
                                now - start,
                                desk.blockout.snaps,
                                desk.blockout.gauges.as_ref(),
                            ),
                            None => (None, None),
                        };
                        (n.unwrap_or_else(|| original.clone()), note)
                    }
                    None => (current, note),
                };
                if ended {
                    if current != original {
                        if let Err(e) = desk.blockout.apply_brush(&*desk.store, &current) {
                            desk.error(e);
                        }
                    }
                    None
                } else {
                    Some(Drag::Face { axis, high, centre, dir, start, original, current, note })
                }
            }
        };
    }
    true
}

/// The Plan tool's pointer (`app::plan_marks`): a drag on the ground makes
/// a region, clicks a path (a double-click or Enter ends it), a click a
/// point; a press on a mark's handle carries it; Delete removes the picked
/// mark; while the two-point scale is picked, clicks pick its points. Every
/// edit is an `Op` staged the way `plan.place` stages it.
fn plan_input(ui: &Ui, desk: &mut DeskMut<'_>, pointer: &Pointer, press: Press, inside: bool, size: [f32; 2]) {
    use crate::app::plan_marks::{self as pm, DRAG_START, Drag as PlanDrag, snap2};
    use plan_gen::Section;
    let ground = if inside || desk.plan.tool.drag.is_some() { bo::ground_hit(&pointer.ray, 0.0) } else { None };
    let ground = ground.map(|g| [f64::from(g[0]), f64::from(g[1])]);
    let here = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];
    let mouse = ui.io().mouse_pos();
    let down = ui.is_mouse_down(MouseButton::Left);
    let t = &mut desk.plan.tool;

    if press.cancel {
        if t.drag.take().is_none() && std::mem::take(&mut t.path).is_empty() && t.scale.take().is_none() {
            t.picked = None;
        }
        return;
    }
    if t.kind == Some(Section::Paths)
        && t.path.len() >= 2
        && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter))
    {
        desk.plan_end_path();
        return;
    }
    if inside && t.drag.is_none() && (ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace)) {
        if let Some(id) = t.picked.clone() {
            desk.plan_gesture_shown(&pm::Op::Remove { id });
        }
        return;
    }

    if press.pressed && inside && t.drag.is_none() && let Some(g) = ground {
        // The two-point scale's clicks come first.
        if let Some(s) = t.scale.as_mut().filter(|s| s.points.len() < 2) {
            s.points.push(snap2(g));
            return;
        }
        // A press on a handle of the draft's marks carries it.
        let marks = desk.blockout.map().and_then(|m| desk.plan.draft_of(m)).and_then(|d| d.plan.as_ref());
        let handle = marks.and_then(|p| {
            pm::handles(p)
                .into_iter()
                .filter_map(|(id, i, at)| {
                    let s = pointer.camera.project([at[0] as f32, at[1] as f32, 0.02], pointer.aspect)?;
                    let d = dist([s[0] * size[0], s[1] * size[1]], here);
                    (d <= HANDLE_REACH).then_some((d, id, i, at))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
        });
        let t = &mut desk.plan.tool;
        if let Some((_, id, handle, at)) = handle {
            t.picked = Some(id.clone());
            t.drag = Some(PlanDrag::Handle { id, handle, from: at, to: at });
            return;
        }
        match t.kind {
            Some(Section::Regions) => t.drag = Some(PlanDrag::Pending { from: g, screen: mouse }),
            Some(Section::Paths) => {
                if ui.is_mouse_double_clicked(MouseButton::Left) {
                    desk.plan_end_path();
                } else if t.path.last() != Some(&snap2(g)) {
                    t.path.push(snap2(g));
                }
            }
            Some(Section::Points) => {
                if let Err(e) = desk.plan_draw_point(g) {
                    desk.error(format!("plan: {e}"));
                }
            }
            None => {}
        }
        return;
    }

    let ended = press.released || !down;
    let Some(drag) = desk.plan.tool.drag.take() else { return };
    desk.plan.tool.drag = match drag {
        PlanDrag::Pending { from, screen } => {
            if ended {
                // A click on bare ground with the Region tool picks nothing.
                desk.plan.tool.picked = None;
                None
            } else if dist(mouse, screen) > DRAG_START {
                Some(PlanDrag::Rect { from, to: ground.unwrap_or(from) })
            } else {
                Some(PlanDrag::Pending { from, screen })
            }
        }
        PlanDrag::Rect { from, to } => {
            let to = ground.unwrap_or(to);
            if ended {
                if snap2(from) != snap2(to)
                    && let Err(e) = desk.plan_draw_rect(from, to)
                {
                    desk.error(format!("plan: {e}"));
                }
                None
            } else {
                Some(PlanDrag::Rect { from, to })
            }
        }
        PlanDrag::Handle { id, handle, from, to } => {
            let to = ground.map_or(to, snap2);
            if ended {
                if to != from
                    && let Err(e) = desk.plan_drop_handle(&id, handle, to)
                {
                    desk.error(format!("plan: {e}"));
                }
                None
            } else {
                Some(PlanDrag::Handle { id, handle, from, to })
            }
        }
    };
}

/// A world-space line, if both ends are in front of the camera.
fn line(list: &DrawListMut<'_>, s: &Screen<'_>, a: Vec3, b: Vec3, colour: [f32; 4], width: f32) {
    if s.by_game {
        return;
    }
    if let (Some(a), Some(b)) = (s.at(a), s.at(b)) {
        list.add_line(a, b, colour).thickness(width).build();
    }
}

/// Line pairs of `vertices` (each two a line, in their colour and alpha).
fn vertex_lines(list: &DrawListMut<'_>, s: &Screen<'_>, vertices: &[Vertex], width: f32) {
    for pair in vertices.chunks_exact(2) {
        let c = pair[0].color;
        line(list, s, pair[0].position, pair[1].position, [c[0], c[1], c[2], pair[0].alpha], width);
    }
}

/// The twelve edges of a box given by its eight corners.
fn wire_box(list: &DrawListMut<'_>, s: &Screen<'_>, corners: [Vec3; 8], colour: [f32; 4], width: f32) {
    const EDGES: [(usize, usize); 12] =
        [(0, 1), (1, 3), (3, 2), (2, 0), (4, 5), (5, 7), (7, 6), (6, 4), (0, 4), (1, 5), (2, 6), (3, 7)];
    for (a, b) in EDGES {
        line(list, s, corners[a], corners[b], colour, width);
    }
}

fn box_corners(lo: Vec3, hi: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        [
            if i & 1 == 0 { lo[0] } else { hi[0] },
            if i & 2 == 0 { lo[1] } else { hi[1] },
            if i & 4 == 0 { lo[2] } else { hi[2] },
        ]
    })
}

fn brush_corners(b: &blockout_build::Brush) -> [Vec3; 8] {
    let bounds = b.bounds();
    let c = box_corners(
        [bounds[0][0], bounds[1][0], bounds[2][0]],
        [bounds[0][1], bounds[1][1], bounds[2][1]],
    );
    c.map(|p| bo::to_world(b, p))
}

/// Visible borders and creases of the built structure. Polygon splits on a
/// flat surface do not need a guide. Snap the edge keys to absorb CSG roundoff.
fn crease_lines(faces: &[content_kit::stage::mesh::Face]) -> Vec<Vertex> {
    let key = |p: Vec3| p.map(|c| (c * 10_000.0).round() as i64);
    let mut edges = std::collections::BTreeMap::new();
    for face in faces.iter().filter(|face| face.points.len() >= 3) {
        for (&a, &b) in face.points.iter().zip(face.points.iter().cycle().skip(1)) {
            let mut endpoints = [key(a), key(b)];
            if endpoints[0] == endpoints[1] {
                continue;
            }
            endpoints.sort_unstable();
            let entry = edges.entry(endpoints).or_insert((a, b, face.normal, 0, false));
            let n = entry.2;
            let dot = n[0] * face.normal[0] + n[1] * face.normal[1] + n[2] * face.normal[2];
            entry.4 |= dot < 0.995;
            entry.3 += 1;
        }
    }
    edges.into_values().filter(|(_, _, _, count, crease)| *count == 1 || *crease)
        .flat_map(|(a, b, normal, _, _)| [a, b].map(|p| Vertex {
            position: p, center: p, normal, color: [0.075, 0.14, 0.15], alpha: 0.65,
        }))
        .collect()
}

fn power_of_two_at_least(value: f32) -> i32 {
    value.max(1.0).log2().ceil().clamp(0.0, 24.0).exp2() as i32
}

/// Keep about 12 pixels between adjacent lines at the camera's focus.
/// Multiples of the snap step stay aligned as the view zooms.
pub(crate) fn grid_stride(doc: &blockout_build::Document, camera: &Camera, height: u32) -> i32 {
    let view_height = camera.distance * (camera.fov_y * 0.5).tan() * 2.0;
    let step = f32::from(doc.grid.max(1)) / 100.0;
    power_of_two_at_least(12.0 * view_height / (height.max(1) as f32 * step))
}

/// A quiet construction plane drawn in world space with the scene's depth.
pub(crate) fn grid_lines(doc: &blockout_build::Document, stride: i32) -> Vec<Vertex> {
    let (mut lo, mut hi) = ([-5.0f32, -5.0f32], [5.0f32, 5.0f32]);
    for b in &doc.brushes {
        let bounds = b.bounds();
        for k in 0..2 {
            lo[k] = lo[k].min(bounds[k][0] - 1.0);
            hi[k] = hi[k].max(bounds[k][1] + 1.0);
        }
    }
    let step = f32::from(doc.grid.max(1)) / 100.0;
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    let stride = stride.max(power_of_two_at_least(span / (GRID_LINES * step)));
    let interval = step * stride as f32;
    let mut vertices = Vec::new();
    for axis in 0..2 {
        let first = (lo[axis] / interval).floor() as i32;
        let last = (hi[axis] / interval).ceil() as i32;
        for line in first..=last {
            let (color, alpha) = match line {
                0 if axis == 0 => ([0.23, 0.39, 0.32], 0.34),
                0 => ([0.47, 0.28, 0.27], 0.34),
                n if n % 4 == 0 => ([0.40, 0.45, 0.51], 0.24),
                _ => ([0.36, 0.40, 0.45], 0.12),
            };
            for edge in [lo, hi] {
                let mut position = [edge[0], edge[1], -0.01];
                position[axis] = line as f32 * interval;
                vertices.push(Vertex { position, center: position, normal: [0.0, 0.0, 1.0], color, alpha });
            }
        }
    }
    vertices
}

/// Sideways room kept between two labels, points.
const LABEL_GAP: f32 = 6.0;

/// Where each label (anchor x, wanted y, width) is drawn so none overlaps
/// another or an `avoid` rectangle (x0, y0, x1, y1: the picked brush's
/// handles): in order of height, a label that would sit within `line` of an
/// earlier one it overlaps sideways, or on an avoided rectangle, moves down
/// below it. `line` is the text's height plus its padding. One y per label,
/// in the order given.
fn stack_labels(labels: &[(f32, f32, f32)], line: f32, avoid: &[[f32; 4]]) -> Vec<f32> {
    let mut order: Vec<usize> = (0..labels.len()).collect();
    order.sort_by(|&a, &b| labels[a].1.total_cmp(&labels[b].1));
    let mut placed: Vec<(usize, f32)> = Vec::new();
    for i in order {
        let (x, mut y, w) = labels[i];
        loop {
            let label = placed.iter().find_map(|&(j, yj)| {
                let (xj, _, wj) = labels[j];
                (x < xj + wj + LABEL_GAP && xj < x + w + LABEL_GAP && (y - yj).abs() < line).then_some(yj + line)
            });
            let handle = avoid
                .iter()
                .find(|a| x < a[2] + LABEL_GAP && a[0] < x + w + LABEL_GAP && y < a[3] + 2.0 && a[1] < y + line - 3.0)
                .map(|a| a[3] + 2.0);
            match label.into_iter().chain(handle).reduce(f32::max) {
                Some(next) => y = next,
                None => break,
            }
        }
        placed.push((i, y));
    }
    let mut out = vec![0.0; labels.len()];
    for (i, y) in placed {
        out[i] = y;
    }
    out
}

/// The square a face handle takes on screen around `p`.
fn handle_rect(p: [f32; 2]) -> [f32; 4] {
    [p[0] - 4.0, p[1] - 4.0, p[0] + 4.0, p[1] + 4.0]
}

/// The figures and the ring of the gauges, stood where the cursor meets the
/// grid. Their labels are stacked so none overlaps another, a leader line
/// joining a moved one to its figure.
fn paint_gauges(ui: &Ui, list: &DrawListMut<'_>, s: &Screen<'_>, g: &blockout_build::Gauges, at: Vec3, avoid: &[[f32; 4]]) {
    let o = blockout_build::gauges::overlay(g, at);
    // (anchor on screen, colour, text)
    let mut labels: Vec<([f32; 2], [f32; 4], String)> = Vec::new();
    for f in &o.figures {
        let lo = [f.at[0] - f.size[0] * 0.5, f.at[1] - f.size[1] * 0.5, f.at[2]];
        let hi = [f.at[0] + f.size[0] * 0.5, f.at[1] + f.size[1] * 0.5, f.at[2] + f.size[2]];
        let colour = if f.name == "stand" || f.name == "crouch" { STAND } else { VEHICLE };
        wire_box(list, s, box_corners(lo, hi), colour, 1.5);
        if let Some(p) = s.at([f.at[0], f.at[1], hi[2]]) {
            labels.push((p, colour, format!("{} {:.0} u", f.name, f.size[2] * 100.0)));
        }
    }
    for r in &o.rings {
        let around = |k: usize| {
            let a = k as f32 / 48.0 * std::f32::consts::TAU;
            [r.at[0] + r.radius * a.cos(), r.at[1] + r.radius * a.sin(), r.at[2]]
        };
        for k in 0..48 {
            line(list, s, around(k), around(k + 1), RING, 1.0);
        }
        if let Some(p) = s.at(around(0)) {
            labels.push((p, RING, format!("{} {:.0} u", r.name, r.radius * 100.0)));
        }
    }
    let line_h = ui.calc_text_size("Ag")[1] + 5.0;
    let wanted: Vec<(f32, f32, f32)> =
        labels.iter().map(|(p, _, t)| (p[0] + 4.0, p[1] - 14.0, ui.calc_text_size(t)[0])).collect();
    let ys = stack_labels(&wanted, line_h, avoid);
    for ((anchor, colour, text), (&(x, y0, w), y)) in labels.iter().zip(wanted.iter().zip(ys)) {
        if (y - y0).abs() > 0.5 {
            list.add_line([anchor[0], anchor[1]], [x, y + line_h * 0.5], *colour).thickness(1.0).build();
        }
        list.add_text([x, y], *colour, text);
        controls::record_overlay(text, [x, y], [w, ui.calc_text_size("Ag")[1]]);
    }
}

/// The sketch of the block-out's Plan bench draft (`app::plan_draft`) on
/// the GPU, uploaded again when its picture changes.
#[derive(Default)]
pub(crate) struct UnderlayTexture {
    shown: Option<(String, wgpu::Texture, ExternalTextureId)>,
}

impl UnderlayTexture {
    /// The texture of the sketch the Plan layer shows now, if any.
    pub(crate) fn sync(&mut self, gpu: &mut Gpu<'_>, desk: &Desk<'_>) -> Option<TextureId> {
        let want = desk
            .blockout
            .map()
            .filter(|_| desk.blockout.on && desk.plan.show)
            .and_then(|m| desk.plan.draft_of(m))
            .and_then(|d| d.underlay.as_ref());
        let Some(u) = want else {
            if let Some((_, _, id)) = self.shown.take() {
                let _ = gpu.renderer.unregister_external_texture(id);
            }
            return None;
        };
        if self.shown.as_ref().is_none_or(|(digest, _, _)| *digest != u.digest) {
            if let Some((_, _, id)) = self.shown.take() {
                let _ = gpu.renderer.unregister_external_texture(id);
            }
            let [w, h] = u.transform.size;
            let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("plan sketch"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                // Dear ImGui takes texels as sRGB-encoded already.
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &u.rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
                extent,
            );
            let view = texture.create_view(&Default::default());
            let id = gpu.renderer.register_external_texture(&view).ok()?;
            self.shown = Some((u.digest.clone(), texture, id));
        }
        self.shown.as_ref().map(|(_, _, id)| id.texture_id())
    }
}

/// A round length near `about`: 1, 2 or 5 times a power of ten.
fn round_length(about: f64) -> f64 {
    let ten = 10f64.powf(about.max(1e-6).log10().floor());
    [5.0, 2.0, 1.0].into_iter().map(|k| k * ten).find(|l| *l <= about).unwrap_or(ten)
}

/// The draft's sketch on the ground (`underlay` is its texture), outlined,
/// with a scale bar in world units along its south edge.
fn paint_underlay(ui: &Ui, list: &DrawListMut<'_>, s: &Screen<'_>, u: &crate::app::plan_draft::Underlay, underlay: Option<TextureId>) {
    let ground = |q: [f64; 2]| [q[0] as f32, q[1] as f32, 0.01];
    let corners = u.transform.corners();
    let on_screen = corners.map(|c| s.at(ground(c)));
    if let (Some(tex), [Some(a), Some(b), Some(c), Some(d)]) = (underlay, on_screen) {
        list.add_image_quad(tex, a, b, c, d, [0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [1.0, 1.0, 1.0, 0.8]);
    }
    for i in 0..4 {
        line(list, s, ground(corners[i]), ground(corners[(i + 1) % 4]), PLAN_QUIET, 1.0);
    }
    let lo = |a: usize| corners.iter().map(|c| c[a]).fold(f64::INFINITY, f64::min);
    let hi = |a: usize| corners.iter().map(|c| c[a]).fold(f64::NEG_INFINITY, f64::max);
    let length = round_length((hi(0) - lo(0)) * 0.25);
    let from = [lo(0) + length * 0.1, lo(1) + length * 0.1];
    let to = [from[0] + length, from[1]];
    line(list, s, ground(from), ground(to), CHIP_TEXT, 3.0);
    for end in [from, to] {
        line(list, s, ground([end[0], end[1] - length * 0.04]), ground([end[0], end[1] + length * 0.04]), CHIP_TEXT, 2.0);
    }
    if let Some(q) = s.at(ground(from)) {
        let text = format!("{length} world units");
        let at = [q[0], q[1] + 4.0];
        let size = ui.calc_text_size(&text);
        list.add_rect(at, [at[0] + size[0] + 6.0, at[1] + size[1] + 2.0], CHIP_FILL).filled(true).build();
        list.add_text([at[0] + 3.0, at[1] + 1.0], CHIP_TEXT, &text);
        controls::record_overlay(&text, at, size);
    }
}

/// The Plan layer (`app::blockout_plan`): the Plan bench draft's sketch
/// when it has one, then each mark of the draft's staged plan (else the
/// package's plan) on the ground, labelled with its id and tip, and in
/// place with why when the latest proposal makes nothing of it
/// (unsupported, unread, a conflict); the brushes that proposal adds or
/// changes as wire.
fn paint_plan(ui: &Ui, list: &DrawListMut<'_>, s: &Screen<'_>, desk: &Desk<'_>, underlay: Option<TextureId>) {
    use crate::app::blockout_plan::drawn;
    use plan_gen::Status;
    let p = desk.plan;
    let Some(map) = desk.blockout.map().filter(|_| p.show) else {
        return;
    };
    let draft = desk.plan.draft_of(map);
    if let Some(u) = draft.and_then(|d| d.underlay.as_ref()) {
        paint_underlay(ui, list, s, u, underlay);
    }
    let package = p.plan.as_ref().filter(|_| p.map.as_deref() == Some(map));
    if p.tool.active() {
        paint_plan_tool(list, s, &p.tool, draft.and_then(|d| d.plan.as_ref()));
    }
    let Some(plan) = draft.and_then(|d| d.plan.as_ref()).or(package) else {
        return;
    };
    let ready = p.ready(map).and_then(|g| g.outcome.as_ref().ok());
    let ground = |q: [f32; 2]| [q[0], q[1], 0.02];
    for m in drawn(plan, ready.map(|r| &r.receipt)) {
        let colour = match m.status {
            Some(Status::Unsupported | Status::Unread) => PLAN_QUIET,
            Some(Status::Conflict) => CUT,
            _ => PLAN,
        };
        for w in m.points.windows(2) {
            line(list, s, ground(w[0]), ground(w[1]), colour, 2.0);
        }
        if let (true, Some(first), Some(last)) = (m.closed && m.points.len() > 2, m.points.first(), m.points.last()) {
            line(list, s, ground(*last), ground(*first), colour, 2.0);
        }
        if let [at] = m.points.as_slice() {
            for d in [[0.3, 0.0], [0.0, 0.3]] {
                line(list, s, ground([at[0] - d[0], at[1] - d[1]]), ground([at[0] + d[0], at[1] + d[1]]), colour, 2.0);
            }
        }
        if let Some(q) = m.points.first().and_then(|q| s.at(ground(*q))) {
            let at = [q[0] + 4.0, q[1] - 16.0];
            list.add_text(at, colour, &m.label);
            controls::record_overlay(&m.label, at, ui.calc_text_size(&m.label));
        }
    }
    if let Some(r) = ready {
        for b in r.receipt.changed.iter().filter_map(|id| r.document.brush(id)) {
            wire_box(list, s, brush_corners(b), PLAN, 1.5);
        }
    }
}

/// The Plan tool's marks in hand (`app::plan_marks`): every handle of the
/// draft's marks, the picked mark's in the accent, and the gesture under
/// way: the rectangle, the path's points, the handle carried, the scale's
/// two points.
fn paint_plan_tool(list: &DrawListMut<'_>, s: &Screen<'_>, t: &crate::app::plan_marks::Tool, plan: Option<&plan_gen::Plan>) {
    use crate::app::plan_marks::{Drag as PlanDrag, handles};
    let ground = |q: [f64; 2]| [q[0] as f32, q[1] as f32, 0.02];
    let square = |q: [f64; 2], colour: [f32; 4]| {
        if let Some(p) = s.at(ground(q)) {
            let r = handle_rect(p);
            list.add_rect([r[0], r[1]], [r[2], r[3]], crate::theme::BG).filled(true).build();
            list.add_rect([r[0] + 1.0, r[1] + 1.0], [r[2] - 1.0, r[3] - 1.0], colour).filled(true).build();
        }
    };
    if let Some(plan) = plan {
        for (id, _, at) in handles(plan) {
            square(at, if t.picked.as_deref() == Some(id.as_str()) { ACCENT } else { PLAN });
        }
    }
    match &t.drag {
        Some(PlanDrag::Rect { from, to }) => {
            let c = [[from[0], from[1]], [to[0], from[1]], [to[0], to[1]], [from[0], to[1]]];
            for i in 0..4 {
                line(list, s, ground(c[i]), ground(c[(i + 1) % 4]), GHOST, 2.0);
            }
        }
        Some(PlanDrag::Handle { from, to, .. }) => {
            line(list, s, ground(*from), ground(*to), GHOST, 1.0);
            square(*to, GHOST);
        }
        _ => {}
    }
    for w in t.path.windows(2) {
        line(list, s, ground(w[0]), ground(w[1]), GHOST, 2.0);
    }
    for q in &t.path {
        square(*q, GHOST);
    }
    if let Some(pick) = &t.scale {
        for w in pick.points.windows(2) {
            line(list, s, ground(w[0]), ground(w[1]), CHIP_TEXT, 2.0);
        }
        for q in &pick.points {
            square(*q, CHIP_TEXT);
        }
    }
}

/// The block-out's lines in world space, for the game to draw
/// (`super::world_marks`): the construction grid, the built structure's
/// edges, the gauges' figures and rings, the plan layer (the sketch's
/// outline and scale bar, each mark's line, the brushes it changes, the
/// plan tool's gesture), the cuts, the picked brush and its group, and the
/// brushes a drag would make. The grid keeps its finest spacing (the Draft
/// thins it as the camera recedes: a camera is no part of the marks). The
/// handles, the sketch's picture and every caption stay Studio's
/// ([`overlay`]).
pub(crate) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    let b = desk.blockout;
    let Some(doc) = b.doc().filter(|_| b.on) else { return };
    let vertices = |marks: &mut super::world_marks::Marks, list: &[Vertex], width: f32| {
        for pair in list.chunks_exact(2) {
            let c = pair[0].color;
            marks.line(pair[0].position, pair[1].position, [c[0], c[1], c[2], pair[0].alpha], width);
        }
    };
    vertices(&mut *marks, &grid_lines(doc, 1), 1.0);
    if let Some(built) = &b.preview.built {
        vertices(&mut *marks, &crease_lines(&built.brushed.mesh.faces), 1.5);
    }
    if b.show_gauges && let Some(g) = &b.gauges {
        let o = blockout_build::gauges::overlay(g, b.cursor.unwrap_or([0.0; 3]));
        for f in &o.figures {
            let lo = [f.at[0] - f.size[0] * 0.5, f.at[1] - f.size[1] * 0.5, f.at[2]];
            let hi = [f.at[0] + f.size[0] * 0.5, f.at[1] + f.size[1] * 0.5, f.at[2] + f.size[2]];
            let colour = if f.name == "stand" || f.name == "crouch" { STAND } else { VEHICLE };
            marks.wire_box(box_corners(lo, hi), colour, 1.5);
        }
        for r in &o.rings {
            marks.ring(r.at, r.radius, RING, 1.0);
        }
    }
    plan_world(desk, marks);
    for br in doc.of_form(blockout_build::Form::Cut) {
        marks.wire_box(brush_corners(br), CUT, 1.0);
    }
    let dragged = match &b.drag {
        Some(Drag::Face { current, .. }) => Some(current),
        _ => None,
    };
    let picked = dragged.or_else(|| b.selected.as_deref().and_then(|id| doc.brush(id)));
    if let Some(br) = picked {
        let corners = brush_corners(br);
        marks.wire_box(corners, crate::theme::BG, 4.0);
        marks.wire_box(corners, ACCENT, 2.0);
    }
    let group: Vec<_> = b
        .selected
        .as_deref()
        .map(|id| tools::picked(doc, id))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|id| doc.brush(&id))
        .filter(|g| Some(g.id.as_str()) != picked.map(|p| p.id.as_str()))
        .collect();
    let carried = match &b.drag {
        Some(Drag::Move { by, .. }) => *by,
        _ => [0.0, 0.0],
    };
    for g in group.iter().copied().chain(picked.filter(|_| carried != [0.0, 0.0])) {
        let mut moved = g.clone();
        moved.at[0] += carried[0];
        moved.at[1] += carried[1];
        let colour = if carried == [0.0, 0.0] { ACCENT } else { GHOST };
        marks.wire_box(brush_corners(&moved), colour, if carried == [0.0, 0.0] { 1.0 } else { 2.0 });
    }
    if let Some(Drag::Box { from, to }) = &b.drag {
        let (ghosts, _) = tools::preview(b, *from, *to);
        for g in &ghosts {
            marks.wire_box(brush_corners(g), if b.new_cut { CUT } else { GHOST }, 2.0);
        }
    }
}

/// The Plan layer's lines in world space ([`world`]); the same marks as
/// [`paint_plan`] and [`paint_underlay`] draw.
fn plan_world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    use crate::app::blockout_plan::drawn;
    use crate::app::plan_marks::Drag as PlanDrag;
    use plan_gen::Status;
    let p = desk.plan;
    let Some(map) = desk.blockout.map().filter(|_| p.show) else {
        return;
    };
    let draft = desk.plan.draft_of(map);
    if let Some(u) = draft.and_then(|d| d.underlay.as_ref()) {
        let ground = |q: [f64; 2]| [q[0] as f32, q[1] as f32, 0.01];
        let corners = u.transform.corners();
        for i in 0..4 {
            marks.line(ground(corners[i]), ground(corners[(i + 1) % 4]), PLAN_QUIET, 1.0);
        }
        let lo = |a: usize| corners.iter().map(|c| c[a]).fold(f64::INFINITY, f64::min);
        let hi = |a: usize| corners.iter().map(|c| c[a]).fold(f64::NEG_INFINITY, f64::max);
        let length = round_length((hi(0) - lo(0)) * 0.25);
        let from = [lo(0) + length * 0.1, lo(1) + length * 0.1];
        let to = [from[0] + length, from[1]];
        marks.line(ground(from), ground(to), CHIP_TEXT, 3.0);
        for end in [from, to] {
            marks.line(ground([end[0], end[1] - length * 0.04]), ground([end[0], end[1] + length * 0.04]), CHIP_TEXT, 2.0);
        }
    }
    let package = p.plan.as_ref().filter(|_| p.map.as_deref() == Some(map));
    if p.tool.active() {
        let ground = |q: [f64; 2]| [q[0] as f32, q[1] as f32, 0.02];
        let t = &p.tool;
        match &t.drag {
            Some(PlanDrag::Rect { from, to }) => {
                let c = [[from[0], from[1]], [to[0], from[1]], [to[0], to[1]], [from[0], to[1]]];
                for i in 0..4 {
                    marks.line(ground(c[i]), ground(c[(i + 1) % 4]), GHOST, 2.0);
                }
            }
            Some(PlanDrag::Handle { from, to, .. }) => marks.line(ground(*from), ground(*to), GHOST, 1.0),
            _ => {}
        }
        for w in t.path.windows(2) {
            marks.line(ground(w[0]), ground(w[1]), GHOST, 2.0);
        }
        if let Some(pick) = &t.scale {
            for w in pick.points.windows(2) {
                marks.line(ground(w[0]), ground(w[1]), CHIP_TEXT, 2.0);
            }
        }
    }
    let Some(plan) = draft.and_then(|d| d.plan.as_ref()).or(package) else {
        return;
    };
    let ready = p.ready(map).and_then(|g| g.outcome.as_ref().ok());
    let ground = |q: [f32; 2]| [q[0], q[1], 0.02];
    for m in drawn(plan, ready.map(|r| &r.receipt)) {
        let colour = match m.status {
            Some(Status::Unsupported | Status::Unread) => PLAN_QUIET,
            Some(Status::Conflict) => CUT,
            _ => PLAN,
        };
        let points: Vec<Vec3> = m.points.iter().map(|q| ground(*q)).collect();
        marks.polyline(&points, m.closed, colour, 2.0);
        if let [at] = m.points.as_slice() {
            for d in [[0.3, 0.0], [0.0, 0.3]] {
                marks.line(ground([at[0] - d[0], at[1] - d[1]]), ground([at[0] + d[0], at[1] + d[1]]), colour, 2.0);
            }
        }
    }
    if let Some(r) = ready {
        for b in r.receipt.changed.iter().filter_map(|id| r.document.brush(id)) {
            marks.wire_box(brush_corners(b), PLAN, 1.5);
        }
    }
}

/// The gauges, the Draft preview and the picked brush over the
/// picture `camera` drew, in block-out mode.
pub(crate) fn overlay(ui: &Ui, desk: &Desk<'_>, camera: &Camera, origin: [f32; 2], size: [f32; 2], underlay: Option<TextureId>, by_game: bool) {
    let b = desk.blockout;
    let Some(doc) = b.doc().filter(|_| b.on) else { return };
    let s = Screen { camera, aspect: size[0] / size[1].max(1.0), origin, size, by_game };
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);

    // The construction grid, then the built structure's edges: the Draft
    // over the game's picture.
    let stride = grid_stride(doc, camera, size[1].max(1.0) as u32);
    if !by_game {
        vertex_lines(&list, &s, &grid_lines(doc, stride), 1.0);
    }
    if let Some(built) = b.preview.built.as_ref().filter(|_| !by_game) {
        vertex_lines(&list, &s, &crease_lines(&built.brushed.mesh.faces), 1.5);
    }

    if b.show_gauges && let Some(g) = &b.gauges {
        // The picked brush's handles are drawn after the gauges: the labels keep off them.
        let handles: Vec<[f32; 4]> = b
            .selected
            .as_deref()
            .and_then(|id| doc.brush(id))
            .map(|br| bo::handles(br).into_iter().filter_map(|h| s.at(h.centre)).map(handle_rect).collect())
            .unwrap_or_default();
        paint_gauges(ui, &list, &s, g, b.cursor.unwrap_or([0.0; 3]), &handles);
    }

    paint_plan(ui, &list, &s, desk, underlay);
    // Cuts are not in the built faces: shown as wire.
    for br in doc.of_form(blockout_build::Form::Cut) {
        wire_box(&list, &s, brush_corners(br), CUT, 1.0);
    }
    // The picked brush and its face handles; a drag shows its brush as it is now.
    let dragged = match &b.drag {
        Some(Drag::Face { current, .. }) => Some(current),
        _ => None,
    };
    let picked = dragged.or_else(|| b.selected.as_deref().and_then(|id| doc.brush(id)));
    if let Some(br) = picked {
        let corners = brush_corners(br);
        wire_box(&list, &s, corners, crate::theme::BG, 4.0);
        wire_box(&list, &s, corners, ACCENT, 2.0);
        for h in bo::handles(br) {
            if let Some(p) = s.at(h.centre) {
                let r = handle_rect(p);
                list.add_rect([r[0], r[1]], [r[2], r[3]], ACCENT).filled(true).build();
                controls::record_overlay_block("face handle", [r[0], r[1]], [r[2] - r[0], r[3] - r[1]]);
            }
        }
    }
    // The rest of a picked group is outlined with it; a move shows them carried.
    let group: Vec<_> = b
        .selected
        .as_deref()
        .map(|id| tools::picked(doc, id))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|id| doc.brush(&id))
        .filter(|g| Some(g.id.as_str()) != picked.map(|p| p.id.as_str()))
        .collect();
    let carried = match &b.drag {
        Some(Drag::Move { by, .. }) => *by,
        _ => [0.0, 0.0],
    };
    for g in group.iter().copied().chain(picked.filter(|_| carried != [0.0, 0.0])) {
        let mut moved = g.clone();
        moved.at[0] += carried[0];
        moved.at[1] += carried[1];
        let colour = if carried == [0.0, 0.0] { ACCENT } else { GHOST };
        wire_box(&list, &s, brush_corners(&moved), colour, if carried == [0.0, 0.0] { 1.0 } else { 2.0 });
    }
    // The tool's brushes as they would be made, and what their sizes stopped on.
    if let Some(Drag::Box { from, to }) = &b.drag {
        let (ghosts, notes) = tools::preview(b, *from, *to);
        for g in &ghosts {
            wire_box(&list, &s, brush_corners(g), if b.new_cut { CUT } else { GHOST }, 2.0);
        }
        if let (Some(first), false) = (ghosts.first(), notes.is_empty())
            && let Some(p) = s.at(brush_corners(first)[7])
        {
            list.add_text([p[0] + 6.0, p[1] - 16.0], GHOST, notes.join(", "));
        }
    }
    // What a dragged face stopped on.
    if let Some(Drag::Face { current, note: Some(n), .. }) = &b.drag
        && let Some(p) = s.at(brush_corners(current)[7])
    {
        list.add_text([p[0] + 6.0, p[1] - 16.0], GHOST, n);
    }

    // Chips stack up from above the World's own chip at the picture's foot.
    let room = (size[0] - 30.0).max(40.0);
    let chip = |at: [f32; 2], text: &str| {
        let shown = controls::fit_text(ui, text, room);
        let [w, h] = ui.calc_text_size(&shown);
        let (lo, hi) = ([at[0] - 5.0, at[1] - 3.0], [at[0] + w + 5.0, at[1] + h + 3.0]);
        list.add_rect(lo, hi, CHIP_FILL).filled(true).rounding(4.0).build();
        list.add_text(at, CHIP_TEXT, &shown);
        controls::record_overlay(&shown, at, [w, h]);
        let m = ui.io().mouse_pos();
        if shown != text && m[0] >= lo[0] && m[0] <= hi[0] && m[1] >= lo[1] && m[1] <= hi[1] {
            ui.tooltip_text(text);
        }
    };
    let mut y = origin[1] + size[1] - 26.0 - tokens::size::TOOL - tokens::space::WORD;
    if b.show_gauges && let Some(e) = &b.gauges_error {
        let short: String = e.chars().take(110).collect();
        chip([origin[0] + 10.0, y], &format!("Gauges not drawn: {short}"));
        y -= 24.0;
    }
    if let Some(error) = &b.preview.error {
        chip([origin[0] + 10.0, y], &format!("Blockout: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn construction_lines_share_the_snap_origin_and_thin_as_the_camera_recedes() {
        let doc = starter_map::Template::named("courtyard").unwrap().structure.unwrap();
        let close = Camera { distance: 4.0, ..Camera::default() };
        let far = Camera { distance: 200.0, ..close };
        let nearest = grid_stride(&doc, &close, 720);
        let farthest = grid_stride(&doc, &far, 720);
        assert!(nearest < farthest);
        let detailed = grid_lines(&doc, nearest);
        let sparse = grid_lines(&doc, farthest);
        assert!(detailed.len() > sparse.len());
        for line in sparse.chunks_exact(2) {
            let axis = usize::from(line[0].position[0] != line[1].position[0]);
            let steps = line[0].position[axis] / (f32::from(doc.grid) / 100.0);
            assert!((steps - steps.round()).abs() < 0.001);
        }
    }

    fn built() -> blockout_build::Built {
        let doc = starter_map::Template::named("courtyard")
            .expect("the courtyard template")
            .structure
            .expect("a structure");
        let starter = blockout_build::Starter::builtin().expect("the starter set");
        blockout_build::build(&doc, &starter).expect("the courtyard builds")
    }

    #[test]
    fn gauge_labels_stack_so_none_overlaps() {
        // Three labels at one anchor, a fourth far to the side.
        let ys = stack_labels(&[(10.0, 50.0, 80.0), (10.0, 52.0, 70.0), (10.0, 51.0, 90.0), (400.0, 51.0, 60.0)], 15.0, &[]);
        let mut near = [ys[0], ys[1], ys[2]];
        near.sort_by(f32::total_cmp);
        assert!(near[1] - near[0] >= 15.0 && near[2] - near[1] >= 15.0, "{ys:?}");
        assert_eq!(ys[3], 51.0, "a label clear sideways stays put");
    }

    #[test]
    fn gauge_labels_keep_off_the_handles() {
        // A handle square where the first label wants to be, and a second
        // handle that the first label's move down must not land on.
        let handles = [[8.0, 44.0, 16.0, 56.0], [8.0, 61.0, 16.0, 73.0]];
        let ys = stack_labels(&[(10.0, 50.0, 80.0), (10.0, 52.0, 70.0)], 15.0, &handles);
        for (k, &(x, w)) in [(10.0f32, 80.0f32), (10.0, 70.0)].iter().enumerate() {
            for a in &handles {
                let clear = x + w + LABEL_GAP <= a[0] || a[2] + LABEL_GAP <= x || ys[k] + 12.0 <= a[1] || a[3] <= ys[k];
                assert!(clear, "label {k} at {} sits on a handle: {ys:?}", ys[k]);
            }
        }
        assert!((ys[0] - ys[1]).abs() >= 15.0, "{ys:?}");
    }

    #[test]
    fn the_draft_gets_the_built_edges_in_pairs() {
        let built = built();
        let lines = crease_lines(&built.brushed.mesh.faces);
        assert!(!lines.is_empty() && lines.len() % 2 == 0, "{}", lines.len());
    }

    #[test]
    fn a_degenerate_face_draws_nothing() {
        let mut built = built();
        built.brushed.mesh.faces.iter_mut().for_each(|f| f.points.truncate(2));
        assert!(crease_lines(&built.brushed.mesh.faces).is_empty());
    }

    #[test]
    fn edge_guides_mark_a_crease_and_skip_a_coplanar_split() {
        use content_kit::stage::mesh::{Face, Surface};

        let origin = [0.0, 0.0, 0.0];
        let right = [1.0, 0.0, 0.0];
        let back = [0.0, 1.0, 0.0];
        let up = [0.0, 0.0, 1.0];
        let make = |points, normal| Face { points, normal, surface: Surface::Grid, bay: 0, uvs: Vec::new() };
        let floor = make(vec![origin, right, back], up);
        let continuation = make(vec![right, origin, [0.0, -1.0, 0.0]], up);
        let wall = make(vec![right, origin, up], [0.0, 1.0, 0.0]);
        assert_eq!(crease_lines(&[floor.clone(), continuation]).len(), 4 * 2);
        assert_eq!(crease_lines(&[floor, wall]).len(), 5 * 2);
    }
}
