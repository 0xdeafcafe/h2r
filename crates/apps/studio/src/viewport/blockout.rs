//! Block-out mode over the World (docs/apps/studio/blockout.md, "The
//! block-out tools" and "Gauges"): the grid, the gauges (the Chief, the
//! vehicles, the jump's ring), the Draft preview of the document as it
//! builds, the picked brush with its face handles, and the pointer's tools:
//! drag on the grid to place a box, click a brush to pick it, drag a face
//! handle to push or pull it. The state and the edits are
//! `app::blockout`; the strip with the grid and Cut is `ui/blockout.rs`.
//!
//! The Draft preview is the built structure's faces painted over the
//! picture, back to front, lit by their normals: what `blockout_build::build`
//! made of the document at the last edit, with no map load and no game.

use dear_imgui_rs::{DrawListMut, Key, MouseButton, Ui};
use scenario_edit::geometry::{Camera, Vec3};

use super::{Pointer, Press};
use crate::app::App;
use crate::app::blockout::{self as bo, Drag};

const GRID: [f32; 4] = [1.0, 1.0, 1.0, 0.07];
const GRID_MAJOR: [f32; 4] = [1.0, 1.0, 1.0, 0.16];
const EDGE: [f32; 4] = [0.0, 0.0, 0.0, 0.35];
const ACCENT: [f32; 4] = [0.30, 0.62, 1.0, 1.0];
const GHOST: [f32; 4] = [1.0, 1.0, 1.0, 0.9];
const CUT: [f32; 4] = [1.0, 0.45, 0.35, 0.95];
const STAND: [f32; 4] = [0.55, 0.90, 0.60, 0.95];
const VEHICLE: [f32; 4] = [1.0, 0.78, 0.30, 0.95];
const RING: [f32; 4] = [0.55, 0.90, 0.60, 0.55];
const CHIP_TEXT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const CHIP_FILL: [f32; 4] = [0.05, 0.06, 0.08, 0.82];
/// The most grid lines drawn on an axis; a finer grid is drawn every few steps.
const MAX_LINES: i32 = 120;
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
pub(crate) fn input(ui: &Ui, app: &mut App, pointer: &Pointer, press: Press, hovered: bool, size: [f32; 2]) -> bool {
    if !app.blockout.on || app.blockout.doc().is_none() {
        return false;
    }
    let inside = hovered && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
    let ground = if inside || app.blockout.drag.is_some() {
        bo::ground_hit(&pointer.ray, 0.0)
    } else {
        None
    };
    app.blockout.cursor = if inside { ground } else { None };
    let down = ui.is_mouse_down(MouseButton::Left);
    let here = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];
    let mouse = ui.io().mouse_pos();

    if press.cancel && app.blockout.drag.take().is_none() {
        app.blockout.selected = None;
    }
    if inside
        && app.blockout.drag.is_none()
        && (ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace))
    {
        app.blockout_remove_selected();
        return true;
    }

    if press.pressed && inside && app.blockout.drag.is_none() {
        let selected = app
            .blockout
            .selected
            .as_deref()
            .and_then(|id| app.blockout.doc().and_then(|d| d.brush(id)))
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
            })
        });
        let hit = app.blockout.doc().and_then(|d| bo::pick(d, &pointer.ray));
        app.blockout.drag = Some(face.unwrap_or(Drag::Pending { ground, screen: mouse, hit }));
    }

    if let Some(drag) = app.blockout.drag.take() {
        let ended = press.released || !down;
        app.blockout.drag = match drag {
            Drag::Pending { ground: from, screen, hit } => {
                if ended {
                    app.blockout.selected = hit;
                    None
                } else if dist(mouse, screen) > DRAG_START
                    && let Some(g) = from
                {
                    let to = ground.unwrap_or(g);
                    Some(Drag::Box { from: [g[0], g[1]], to: [to[0], to[1]] })
                } else {
                    Some(Drag::Pending { ground: from, screen, hit })
                }
            }
            Drag::Box { from, to } => {
                let to = ground.map_or(to, |g| [g[0], g[1]]);
                if ended {
                    app.blockout_place_box(from, to);
                    None
                } else {
                    Some(Drag::Box { from, to })
                }
            }
            Drag::Face { axis, high, centre, dir, start, original, current } => {
                let grid = app.blockout.doc().map_or(16, |d| d.grid);
                let current = match bo::axis_param(&pointer.ray, centre, dir) {
                    Some(now) => bo::resize_face(&original, axis, high, now - start, grid)
                        .unwrap_or_else(|| original.clone()),
                    None => current,
                };
                if ended {
                    if current != original {
                        app.blockout_apply_brush(&current);
                    }
                    None
                } else {
                    Some(Drag::Face { axis, high, centre, dir, start, original, current })
                }
            }
        };
    }
    true
}

/// A world-space line, if both ends are in front of the camera.
fn line(list: &DrawListMut<'_>, s: &Screen<'_>, a: Vec3, b: Vec3, colour: [f32; 4], width: f32) {
    if let (Some(a), Some(b)) = (s.at(a), s.at(b)) {
        list.add_line(a, b, colour).thickness(width).build();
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

/// The built structure's faces, back to front.
fn paint_mesh(list: &DrawListMut<'_>, s: &Screen<'_>, built: &blockout_build::Built) {
    let eye = s.camera.eye();
    let light = {
        let l = [-0.35f32, -0.25, 0.9];
        let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        [l[0] / n, l[1] / n, l[2] / n]
    };
    let faces = &built.brushed.mesh.faces;
    let mut order: Vec<(f32, usize)> = faces
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let n = f.points.len().max(1) as f32;
            let c = f.points.iter().fold([0.0f32; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
            let d = [c[0] / n - eye[0], c[1] / n - eye[1], c[2] / n - eye[2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2], i)
        })
        .collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, i) in order {
        let f = &faces[i];
        let pts: Option<Vec<[f32; 2]>> = f.points.iter().map(|p| s.at(*p)).collect();
        let Some(pts) = pts.filter(|p| p.len() >= 3) else { continue };
        let n = f.normal;
        let lit = 0.42 + 0.58 * (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
        let base = if n[2] > 0.5 {
            [0.46, 0.55, 0.43]
        } else if n[2] < -0.5 {
            [0.36, 0.38, 0.45]
        } else {
            [0.60, 0.56, 0.50]
        };
        let fill = [base[0] * lit, base[1] * lit, base[2] * lit, 1.0];
        for k in 1..pts.len() - 1 {
            list.add_triangle(pts[0], pts[k], pts[k + 1], fill).filled(true).build();
        }
        for k in 0..pts.len() {
            list.add_line(pts[k], pts[(k + 1) % pts.len()], EDGE).thickness(1.0).build();
        }
    }
}

/// The block-out grid on the ground under the level.
fn paint_grid(list: &DrawListMut<'_>, s: &Screen<'_>, doc: &blockout_build::Document) {
    let (mut lo, mut hi) = ([-5.0f32, -5.0f32], [5.0f32, 5.0f32]);
    for b in &doc.brushes {
        let bounds = b.bounds();
        for k in 0..2 {
            lo[k] = lo[k].min(bounds[k][0] - 1.0);
            hi[k] = hi[k].max(bounds[k][1] + 1.0);
        }
    }
    let step = f32::from(doc.grid) / 100.0;
    let lines = |k: usize| ((hi[k] - lo[k]) / step).ceil() as i32;
    let stride = lines(0).max(lines(1)) / MAX_LINES + 1;
    let first = |k: usize| (lo[k] / step).floor() as i32 / stride * stride;
    let last = |k: usize| (hi[k] / step).ceil() as i32;
    let mut i = first(0);
    while i <= last(0) {
        let x = i as f32 * step;
        let major = (i / stride) % 4 == 0;
        line(list, s, [x, lo[1], 0.0], [x, hi[1], 0.0], if major { GRID_MAJOR } else { GRID }, 1.0);
        i += stride;
    }
    let mut j = first(1);
    while j <= last(1) {
        let y = j as f32 * step;
        let major = (j / stride) % 4 == 0;
        line(list, s, [lo[0], y, 0.0], [hi[0], y, 0.0], if major { GRID_MAJOR } else { GRID }, 1.0);
        j += stride;
    }
}

/// The figures and the ring of the gauges, stood where the cursor meets the grid.
fn paint_gauges(list: &DrawListMut<'_>, s: &Screen<'_>, g: &blockout_build::Gauges, at: Vec3) {
    let o = blockout_build::gauges::overlay(g, at);
    for f in &o.figures {
        let lo = [f.at[0] - f.size[0] * 0.5, f.at[1] - f.size[1] * 0.5, f.at[2]];
        let hi = [f.at[0] + f.size[0] * 0.5, f.at[1] + f.size[1] * 0.5, f.at[2] + f.size[2]];
        let colour = if f.name == "stand" || f.name == "crouch" { STAND } else { VEHICLE };
        wire_box(list, s, box_corners(lo, hi), colour, 1.5);
        if let Some(p) = s.at([f.at[0], f.at[1], hi[2]]) {
            list.add_text([p[0] + 4.0, p[1] - 14.0], colour, format!("{} {:.0} u", f.name, f.size[2] * 100.0));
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
            list.add_text([p[0] + 4.0, p[1] - 14.0], RING, format!("{} {:.0} u", r.name, r.radius * 100.0));
        }
    }
}

/// The grid, the gauges, the Draft preview and the picked brush over the
/// picture `camera` drew, in block-out mode.
pub(crate) fn overlay(ui: &Ui, app: &App, camera: &Camera, origin: [f32; 2], size: [f32; 2]) {
    let b = &app.blockout;
    let Some(doc) = b.doc().filter(|_| b.on) else { return };
    let s = Screen { camera, aspect: size[0] / size[1].max(1.0), origin, size };
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);

    if let Some(built) = &b.preview.built {
        paint_mesh(&list, &s, built);
    }
    paint_grid(&list, &s, doc);
    if let Some(g) = &b.gauges {
        paint_gauges(&list, &s, g, b.cursor.unwrap_or([0.0; 3]));
    }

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
        wire_box(&list, &s, brush_corners(br), ACCENT, 2.0);
        for h in bo::handles(br) {
            if let Some(p) = s.at(h.centre) {
                list.add_rect([p[0] - 4.0, p[1] - 4.0], [p[0] + 4.0, p[1] + 4.0], ACCENT).filled(true).build();
            }
        }
    }
    if let Some(Drag::Box { from, to }) = &b.drag {
        let (lo, sz) = bo::box_from_drag(*from, *to, doc.grid, b.height);
        let hi = [lo[0] + f32::from(sz[0]) / 100.0, lo[1] + f32::from(sz[1]) / 100.0, f32::from(sz[2]) / 100.0];
        wire_box(&list, &s, box_corners(lo, hi), if b.new_cut { CUT } else { GHOST }, 2.0);
    }

    let chip = |at: [f32; 2], text: &str| {
        let [w, h] = ui.calc_text_size(text);
        list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + w + 5.0, at[1] + h + 3.0], CHIP_FILL)
            .filled(true)
            .rounding(4.0)
            .build();
        list.add_text(at, CHIP_TEXT, text);
    };
    let mut y = origin[1] + size[1] - 26.0;
    if let Some(e) = &b.gauges_error {
        let short: String = e.chars().take(110).collect();
        chip([origin[0] + 10.0, y], &format!("Gauges not drawn: {short}"));
        y -= 24.0;
    }
    let text = match &b.preview.error {
        Some(e) => format!("Draft: {}", e.chars().take(110).collect::<String>()),
        None => format!(
            "Block-out: drag on the grid to place a box, click a brush to pick it, drag a handle to push or pull a face. Grid {} u",
            doc.grid
        ),
    };
    chip([origin[0] + 10.0, y], &text);
}
