//! The transform gizmo's look and the selection's in-view widget
//! (docs/apps/studio/editor-scenario.md, "The gizmo"). ImGuizmo draws the
//! handles and takes the drag; this module sets its size and style each
//! frame, then draws on the same draw list what its style cannot: the
//! faint back of the rotate rings, the ring round the free-move centre,
//! the hovered handle's name, the readout while dragging, and the
//! selection's brackets and label.

use dear_imgui_rs::{DrawListMut, Ui};
use dear_imguizmo::{Color, GizmoUi, MoveType, Operation};
use scenario_edit::geometry::{self, Vec3};

use super::{GizmoOp, Snap};
use crate::theme;

/// A column-major model matrix whose columns are the point's forward,
/// left and up axes, then its position: the gizmo's view of it.
pub fn matrix(position: Vec3, orientation: Vec3) -> [f32; 16] {
    let [f, l, u] = geometry::rotation(orientation);
    let p = position;
    [
        f[0], f[1], f[2], 0.0, l[0], l[1], l[2], 0.0, u[0], u[1], u[2], 0.0, p[0], p[1], p[2], 1.0,
    ]
}

/// The gizmo's axis length in points, whatever the picture's size and
/// the selection's distance.
pub const GIZMO_POINTS: f32 = 76.0;
/// ImGuizmo draws its rotate rings this much wider than its axes
/// (`rotationDisplayFactor`).
pub const RING_FACTOR: f32 = 1.2;
/// Line weights: thin strokes, small heads (theme's Reach Sapien weight).
const AXIS_WIDTH: f32 = 1.5;
const RING_WIDTH: f32 = 1.75;
const ARROW: f32 = 5.0;
const DOT: f32 = 3.0;
/// ImGuizmo 0.23 tests the *area* of a translation square against its
/// axis limit, both for drawing its border and picking the plane.
const DEFAULT_AXIS_LIMIT: f32 = 0.0025;
/// The plane squares' fill.
const PLANE_ALPHA: f32 = 0.3;
/// The back half of a rotate ring, under ImGuizmo's facing half.
const BACK_RING_ALPHA: f32 = 0.22;
/// How far a hovered handle's colour goes toward white.
const HOVER_LIFT: f32 = 0.45;
/// The free-move ring's radius in points: ImGuizmo's hit square is 10
/// either side of the centre.
const CENTRE_RING: f32 = 7.0;
/// The plate under the readout, the hover name and the selection label.
pub const CHIP_FILL: [f32; 4] = [0.05, 0.06, 0.08, 0.86];
const CHIP_PAD: [f32; 2] = [6.0, 3.0];
/// Scale snaps in tenths.
pub const SCALE_STEP: f32 = 0.1;

/// ImGuizmo's size in clip space for an axis `points` long on a picture
/// `size` points: it draws an axis `clip * min(w, h) / 2` points long
/// (ImGuizmo.cpp, `ComputeContext` and `GetSegmentLengthClipSpace`), so
/// the gizmo keeps one size on screen.
pub fn clip_size(points: f32, size: [f32; 2]) -> f32 {
    2.0 * points / size[0].min(size[1]).max(1.0)
}

fn axis_colour(k: usize) -> [f32; 4] {
    theme::AXES[k.min(2)]
}

fn lift(c: [f32; 4], by: f32) -> [f32; 4] {
    [c[0] + (1.0 - c[0]) * by, c[1] + (1.0 - c[1]) * by, c[2] + (1.0 - c[2]) * by, c[3]]
}

fn alpha(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

/// The axis a handle belongs to: an axis's line, ring or scale handle, or
/// the plane square across it. `None` for the centre and the view ring.
pub fn axis_of(t: MoveType) -> Option<usize> {
    match t {
        MoveType::MOVE_X | MoveType::ROTATE_X | MoveType::SCALE_X | MoveType::MOVE_YZ => Some(0),
        MoveType::MOVE_Y | MoveType::ROTATE_Y | MoveType::SCALE_Y | MoveType::MOVE_ZX => Some(1),
        MoveType::MOVE_Z | MoveType::ROTATE_Z | MoveType::SCALE_Z | MoveType::MOVE_XY => Some(2),
        _ => None,
    }
}

/// What the hover name calls a handle.
pub fn handle_name(t: MoveType) -> Option<&'static str> {
    Some(match t {
        MoveType::MOVE_X => "Move X",
        MoveType::MOVE_Y => "Move Y",
        MoveType::MOVE_Z => "Move Z",
        MoveType::MOVE_YZ => "Move in YZ",
        MoveType::MOVE_ZX => "Move in XZ",
        MoveType::MOVE_XY => "Move in XY",
        MoveType::MOVE_SCREEN => "Free move",
        MoveType::ROTATE_X => "Turn about X",
        MoveType::ROTATE_Y => "Turn about Y",
        MoveType::ROTATE_Z => "Turn about Z",
        MoveType::ROTATE_SCREEN => "Turn in view",
        MoveType::SCALE_X => "Scale X",
        MoveType::SCALE_Y => "Scale Y",
        MoveType::SCALE_Z => "Scale Z",
        MoveType::SCALE_XYZ => "Scale",
        _ => return None,
    })
}

/// Size and style the gizmo for a picture `size` points: thin lines in
/// the theme's axis colours, translucent plane squares, and the handle
/// `hovered` (last frame's) in its axis colour lifted toward white.
/// ImGuizmo's own text is hidden: [`readout`] replaces it.
pub fn begin(gizmo: &GizmoUi<'_>, size: [f32; 2], hovered: MoveType) {
    // The handles point the way their axis goes, as teach draws them.
    gizmo.allow_axis_flip(false);
    gizmo.set_gizmo_size_clip_space(clip_size(GIZMO_POINTS, size));
    let mut s = gizmo.style();
    s.set_translation_line_thickness(AXIS_WIDTH);
    s.set_translation_line_arrow_size(ARROW);
    s.set_rotation_line_thickness(RING_WIDTH);
    s.set_rotation_outer_line_thickness(1.0);
    s.set_scale_line_thickness(AXIS_WIDTH);
    s.set_scale_line_circle_size(ARROW - 1.0);
    s.set_center_circle_size(DOT);
    s.set_hatched_axis_line_thickness(1.0);
    let slots = [
        (Color::DirectionX, Color::PlaneX),
        (Color::DirectionY, Color::PlaneY),
        (Color::DirectionZ, Color::PlaneZ),
    ];
    for (k, (line, plane)) in slots.into_iter().enumerate() {
        s.set_color(line, axis_colour(k));
        s.set_color(plane, alpha(axis_colour(k), PLANE_ALPHA));
    }
    let selection = axis_of(hovered).map_or(theme::TEXT, |k| lift(axis_colour(k), HOVER_LIFT));
    s.set_color(Color::Selection, alpha(selection, 1.0));
    s.set_color(Color::Inactive, alpha(theme::FAINT, 0.6));
    s.set_color(Color::TranslationLine, alpha(theme::TEXT, 0.5));
    s.set_color(Color::ScaleLine, alpha(theme::TEXT, 0.5));
    s.set_color(Color::RotationUsingBorder, alpha(theme::TEXT, 0.9));
    s.set_color(Color::RotationUsingFill, alpha(theme::TEXT, 0.12));
    s.set_color(Color::HatchedAxisLines, [0.0, 0.0, 0.0, 0.3]);
    s.set_color(Color::Text, [0.0; 4]);
    s.set_color(Color::TextShadow, [0.0; 4]);
}

/// Show the plane squares when the pointer enters the handles. Clearing
/// only the fill leaves the borders in the axis colours. Keep the whole
/// plane, including its outer corners, reachable on approach.
pub(super) fn placement_move(gizmo: &GizmoUi<'_>, picture: &Picture, position: Vec3, mouse: [f32; 2]) {
    let over = picture.at(position).is_some_and(|p| {
        let reach = GIZMO_POINTS * picture.size[0].max(picture.size[1]) / picture.size[0].min(picture.size[1]).max(1.0);
        (p[0] - mouse[0]).hypot(p[1] - mouse[1]) <= reach * std::f32::consts::SQRT_2
    });
    gizmo.set_axis_limit(if over { DEFAULT_AXIS_LIMIT } else { f32::MAX });
    let mut style = gizmo.style();
    // World Select draws a 2.5-point stroke, a 13.3-unit centre radius
    // and a 28.7-unit arrow base in its 1780-wide picture.
    style.set_translation_line_thickness(2.5);
    style.set_translation_line_arrow_size(7.0);
    style.set_center_circle_size(6.3);
}

pub(super) fn end_placement_move(gizmo: &GizmoUi<'_>) {
    gizmo.set_axis_limit(DEFAULT_AXIS_LIMIT);
}

/// Every colour ImGuizmo draws with, clear: the gizmo still takes the hover
/// and the drag, but its handles are the game's to draw (`play::presence::gizmo`).
pub fn hide(gizmo: &GizmoUi<'_>) {
    let mut s = gizmo.style();
    for color in HANDLE_COLOURS {
        s.set_color(color, [0.0; 4]);
    }
}

/// The colour slots ImGuizmo's handles, planes and drag marks use.
const HANDLE_COLOURS: [Color; 15] = [
    Color::DirectionX,
    Color::DirectionY,
    Color::DirectionZ,
    Color::PlaneX,
    Color::PlaneY,
    Color::PlaneZ,
    Color::Selection,
    Color::Inactive,
    Color::TranslationLine,
    Color::ScaleLine,
    Color::RotationUsingBorder,
    Color::RotationUsingFill,
    Color::HatchedAxisLines,
    Color::Text,
    Color::TextShadow,
];

/// `snap` with grid and angle snapping each turned the other way while
/// the snap modifier (Ctrl or Cmd) is held.
pub fn snap_now(snap: Snap, flip: bool) -> Snap {
    if !flip {
        return snap;
    }
    Snap { grid: !snap.grid, angle: !snap.angle, ..snap }
}

/// `v` to the nearest multiple of `step` (unchanged for a step of 0 or
/// less).
pub fn round_to(v: f32, step: f32) -> f32 {
    if step > 0.0 { (v / step).round() * step } else { v }
}

/// What a drag has done so far.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Delta {
    /// The move, in world units.
    Move(Vec3),
    /// The turn about the dragged ring's axis, in degrees.
    Turn(f32),
    /// The scale against the start.
    Scale(f32),
}

/// A drag's start: the matrix before it and the handle it took.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub start: [f32; 16],
    pub handle: MoveType,
}

fn column(m: &[f32; 16], k: usize) -> Vec3 {
    [m[4 * k], m[4 * k + 1], m[4 * k + 2]]
}

fn length(v: Vec3) -> f32 {
    geometry::dot(v, v).sqrt()
}

/// The signed turn from `start` to `now` (column-major, as ImGuizmo
/// takes them) in degrees, positive counter-clockwise about `axis`
/// (unsigned with none).
pub fn turn_degrees(start: &[f32; 16], now: &[f32; 16], axis: Option<Vec3>) -> f32 {
    let unit = |m: &[f32; 16]| std::array::from_fn::<Vec3, 3, _>(|k| geometry::normalize(column(m, k)));
    let (r0, r1) = (unit(start), unit(now));
    // R1 R0ᵀ, the turn between them: row a, column b.
    let m = |a: usize, b: usize| (0..3).map(|k| r1[k][a] * r0[k][b]).sum::<f32>();
    let v = [m(2, 1) - m(1, 2), m(0, 2) - m(2, 0), m(1, 0) - m(0, 1)].map(|x| 0.5 * x);
    let cos = 0.5 * (m(0, 0) + m(1, 1) + m(2, 2) - 1.0);
    let angle = length(v).atan2(cos).to_degrees();
    match axis {
        Some(a) if geometry::dot(v, a) < 0.0 => -angle,
        _ => angle,
    }
}

/// What a drag from `drag` has done by `now`: its handle says whether it
/// moves, turns or scales (`op` when it names none). A ring turns about
/// its world axis, or the start's own with `local` axes.
pub fn delta(op: GizmoOp, drag: &Drag, local: bool, now: &[f32; 16]) -> Delta {
    let turning = matches!(
        drag.handle,
        MoveType::ROTATE_X | MoveType::ROTATE_Y | MoveType::ROTATE_Z | MoveType::ROTATE_SCREEN
    ) || (drag.handle.is_none() && op == GizmoOp::Rotate);
    let scaling = matches!(
        drag.handle,
        MoveType::SCALE_X | MoveType::SCALE_Y | MoveType::SCALE_Z | MoveType::SCALE_XYZ
    ) || (drag.handle.is_none() && op == GizmoOp::Scale);
    if turning {
        let axis = axis_of(drag.handle).map(|k| {
            if local {
                geometry::normalize(column(&drag.start, k))
            } else {
                std::array::from_fn(|i| if i == k { 1.0 } else { 0.0 })
            }
        });
        return Delta::Turn(turn_degrees(&drag.start, now, axis));
    }
    if scaling {
        let k = axis_of(drag.handle).unwrap_or(0);
        let before = length(column(&drag.start, k));
        return Delta::Scale(if before > 0.0 { length(column(now, k)) / before } else { 1.0 });
    }
    Delta::Move(geometry::sub(column(now, 3), column(&drag.start, 3)))
}

/// The snap step a drag's readout names: the grid step for a move, the
/// angle step for a turn, [`SCALE_STEP`] for a scale; `None` when that
/// snapping is off.
pub fn step_for(delta: &Delta, snap: &Snap) -> Option<f32> {
    match delta {
        Delta::Move(_) => snap.grid.then_some(snap.grid_step),
        Delta::Turn(_) => snap.angle.then_some(snap.angle_step),
        Delta::Scale(_) => snap.grid.then_some(SCALE_STEP),
    }
}

/// The readout by the cursor while dragging: the move in world units
/// (its length, then each axis), the turn in degrees or the scale, and
/// the snap step when snapping.
pub fn readout(delta: &Delta, step: Option<f32>) -> String {
    let (text, unit) = match delta {
        Delta::Move(d) => (
            format!("Move {:.2} wu  ({:+.2}, {:+.2}, {:+.2})", length(*d), d[0], d[1], d[2]),
            " wu",
        ),
        Delta::Turn(deg) => (format!("Turn {deg:+.1}°"), "°"),
        Delta::Scale(r) => (format!("Scale ×{r:.2}"), ""),
    };
    match step {
        Some(step) => format!("{text} · snap {step}{unit}"),
        None => text,
    }
}

/// A picture of the level: the camera it was drawn from and its place in
/// points.
pub struct Picture {
    pub view_proj: geometry::Mat4,
    pub right: Vec3,
    pub origin: [f32; 2],
    pub size: [f32; 2],
}

impl Picture {
    pub fn new(camera: &geometry::Camera, origin: [f32; 2], size: [f32; 2]) -> Self {
        Self {
            view_proj: camera.view_proj(size[0] / size[1].max(1.0)),
            right: camera.basis()[1],
            origin,
            size,
        }
    }

    /// Where `p` lands on the picture, in screen points; `None` behind
    /// the eye.
    pub fn at(&self, p: Vec3) -> Option<[f32; 2]> {
        let [x, y, _, w] = geometry::transform(&self.view_proj, [p[0], p[1], p[2], 1.0]);
        if w <= 1e-4 {
            return None;
        }
        let s = [
            self.origin[0] + (1.0 + x / w) * 0.5 * self.size[0],
            self.origin[1] + (1.0 - y / w) * 0.5 * self.size[1],
        ];
        s.iter().all(|v| v.is_finite() && v.abs() < 1e6).then_some(s)
    }

    /// How many points one world unit across the view spans at `p`.
    pub fn points_per_unit(&self, p: Vec3) -> Option<f32> {
        let (a, b) = (self.at(p)?, self.at(geometry::add(p, self.right))?);
        let d = (b[0] - a[0]).hypot(b[1] - a[1]);
        (d > 1e-6).then_some(d)
    }
}

/// The screen disc the gizmo for `operation` takes round its centre: its
/// axes or rings, plus a margin for their heads.
pub fn footprint(operation: Operation) -> f32 {
    let rings = operation.intersects(Operation::ROTATE);
    GIZMO_POINTS * if rings { RING_FACTOR } else { 1.0 } + 10.0
}

/// What [`decorate`] draws round one gizmo.
pub struct Decor<'a> {
    pub model: &'a [f32; 16],
    pub operation: Operation,
    pub local: bool,
    pub hovered: MoveType,
    pub using: bool,
    /// The readout while dragging.
    pub readout: Option<String>,
    /// The game draws the handles: leave out the back rings and the
    /// free-move ring, keep the hover name and the readout.
    pub hidden: bool,
    /// Studio says it all itself (`viewport::teach`): draw nothing.
    pub taught: bool,
}

/// Draw what ImGuizmo's style cannot round the gizmo on `picture`: the
/// rotate rings' faint back halves (ImGuizmo draws the facing half), a
/// ring round the free-move centre, the hovered handle's name or the
/// readout by the cursor. Returns the gizmo's screen disc (centre,
/// radius), for the selection's label to keep off.
pub fn decorate(ui: &Ui, picture: &Picture, d: &Decor<'_>) -> Option<([f32; 2], f32)> {
    let centre = column(d.model, 3);
    let at = picture.at(centre)?;
    if d.taught {
        return Some((at, footprint(d.operation)));
    }
    let list = ui.get_window_draw_list();
    let (x, y) = (picture.origin, picture.size);
    let _clip = list.push_clip_rect(x, [x[0] + y[0], x[1] + y[1]], true);
    if !d.using
        && !d.hidden
        && let Some(per_unit) = picture.points_per_unit(centre)
    {
        let radius = GIZMO_POINTS * RING_FACTOR / per_unit;
        let axes: [Vec3; 3] = if d.local {
            std::array::from_fn(|k| geometry::normalize(column(d.model, k)))
        } else {
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        };
        let rings = [Operation::ROTATE_X, Operation::ROTATE_Y, Operation::ROTATE_Z];
        for (k, ring) in rings.into_iter().enumerate() {
            if !d.operation.contains(ring) {
                continue;
            }
            let (u, v) = (axes[(k + 1) % 3], axes[(k + 2) % 3]);
            let points: Option<Vec<[f32; 2]>> = (0..=64)
                .map(|i| {
                    let t = i as f32 / 64.0 * std::f32::consts::TAU;
                    let p = geometry::add(geometry::scale(u, radius * t.cos()), geometry::scale(v, radius * t.sin()));
                    picture.at(geometry::add(centre, p))
                })
                .collect();
            if let Some(points) = points {
                list.add_polyline(points, alpha(axis_colour(k), BACK_RING_ALPHA)).thickness(1.0).build();
            }
        }
        if d.operation.contains(Operation::TRANSLATE) && d.hovered == MoveType::MOVE_SCREEN {
            list.add_circle(at, CENTRE_RING, theme::TEXT).thickness(1.5).build();
        }
    }
    let note = match (&d.readout, d.using) {
        (Some(text), true) => Some(text.clone()),
        (_, false) => handle_name(d.hovered).map(str::to_owned),
        _ => None,
    };
    if let Some(text) = note {
        let m = ui.io().mouse_pos();
        let [w, h] = ui.calc_text_size(&text);
        let size = [w + 2.0 * CHIP_PAD[0], h + 2.0 * CHIP_PAD[1]];
        let view = [x[0], x[1], x[0] + y[0], x[1] + y[1]];
        let corner = clamp_into([m[0] + 16.0, m[1] + 18.0], size, view);
        chip(ui, &list, corner, size, None, &text);
    }
    Some((at, footprint(d.operation)))
}

/// `at` (a box's top left) moved so a box of `size` lies inside `view`
/// (x0, y0, x1, y1), 4 points in, where it fits.
pub fn clamp_into(at: [f32; 2], size: [f32; 2], view: [f32; 4]) -> [f32; 2] {
    let inset = 4.0;
    let axis = |v: f32, lo: f32, hi: f32, s: f32| v.min(hi - inset - s).max(lo + inset);
    [axis(at[0], view[0], view[2], size[0]), axis(at[1], view[1], view[3], size[1])]
}

/// A square plate at `at` of `size` with `text` (after `glyph`, in its
/// colour), on `list` (the window's: one wrapper at a time), recorded
/// for the overlay gate.
pub fn chip(
    ui: &Ui,
    list: &DrawListMut<'_>,
    at: [f32; 2],
    size: [f32; 2],
    glyph: Option<theme::type_glyph::Glyph>,
    text: &str,
) {
    list.add_rect(at, [at[0] + size[0], at[1] + size[1]], CHIP_FILL).filled(true).build();
    let mut x = at[0] + CHIP_PAD[0];
    let y = at[1] + CHIP_PAD[1];
    let mut recorded = String::new();
    if let Some((shape, colour)) = glyph {
        list.add_text([x, y], colour, shape);
        x += ui.calc_text_size(shape)[0] + 4.0;
        recorded.push_str(shape);
        recorded.push(' ');
    }
    list.add_text([x, y], theme::TEXT, text);
    recorded.push_str(text);
    crate::ui::kit::overlay::record_overlay(&recorded, at, size);
}

/// The size of a [`chip`] holding `text` after `glyph`.
pub fn chip_size(ui: &Ui, glyph: Option<&str>, text: &str) -> [f32; 2] {
    let [mut w, h] = ui.calc_text_size(text);
    if let Some(g) = glyph {
        w += ui.calc_text_size(g)[0] + 4.0;
    }
    [w + 2.0 * CHIP_PAD[0], h + 2.0 * CHIP_PAD[1]]
}

/// The eight strokes of a 2D bracket round `r` (x0, y0, x1, y1): two at
/// each corner, each `len` long or a third of the side when shorter.
pub fn bracket_lines(r: [f32; 4], len: f32) -> [([f32; 2], [f32; 2]); 8] {
    let lx = len.min((r[2] - r[0]) / 3.0).max(0.0);
    let ly = len.min((r[3] - r[1]) / 3.0).max(0.0);
    let (x0, y0, x1, y1) = (r[0], r[1], r[2], r[3]);
    [
        ([x0, y0], [x0 + lx, y0]),
        ([x0, y0], [x0, y0 + ly]),
        ([x1, y0], [x1 - lx, y0]),
        ([x1, y0], [x1, y0 + ly]),
        ([x0, y1], [x0 + lx, y1]),
        ([x0, y1], [x0, y1 - ly]),
        ([x1, y1], [x1 - lx, y1]),
        ([x1, y1], [x1, y1 - ly]),
    ]
}

/// `r` grown to at least `min` points each way about its centre.
pub fn at_least(r: [f32; 4], min: f32) -> [f32; 4] {
    let grow = |a: f32, b: f32| {
        let (c, half) = (0.5 * (a + b), 0.5 * (b - a).max(min));
        (c - half, c + half)
    };
    let (x0, x1) = grow(r[0], r[2]);
    let (y0, y1) = grow(r[1], r[3]);
    [x0, y0, x1, y1]
}

/// Draw a bracket round `r` on `list`: dark fringe, then the stroke in
/// `colour`.
pub fn draw_bracket(list: &DrawListMut<'_>, r: [f32; 4], colour: [f32; 4], width: f32) {
    let lines = bracket_lines(r, 12.0);
    for (a, b) in lines {
        list.add_line(a, b, [0.0, 0.0, 0.0, 0.5]).thickness(width + 2.0).build();
    }
    for (a, b) in lines {
        list.add_line(a, b, colour).thickness(width).build();
    }
}

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn meets_disc(r: [f32; 4], (c, radius): ([f32; 2], f32)) -> bool {
    let nx = c[0].clamp(r[0], r[2]);
    let ny = c[1].clamp(r[1], r[3]);
    (c[0] - nx).hypot(c[1] - ny) < radius
}

/// Where the selection's label of `size` goes beside its bracket
/// `target` (x0, y0, x1, y1): above it, below it, to either side, then
/// clear of the gizmo's disc on either side, each kept inside `view`.
/// The first spot clear of the gizmo and of `avoid` (other captions)
/// wins, else the first clear of the gizmo, else the first.
pub fn label_spot(
    target: [f32; 4],
    size: [f32; 2],
    disc: Option<([f32; 2], f32)>,
    avoid: &[[f32; 4]],
    view: [f32; 4],
) -> [f32; 2] {
    let gap = 6.0;
    let [w, h] = size;
    let [x0, y0, x1, y1] = target;
    let mut spots = vec![
        [x0, y0 - gap - h],
        [x0, y1 + gap],
        [x1 + gap, y0],
        [x0 - gap - w, y0],
        [x1 - w, y0 - gap - h],
        [x1 - w, y1 + gap],
    ];
    if let Some((c, r)) = disc {
        spots.extend([
            [c[0] + r + gap, c[1] - 0.5 * h],
            [c[0] - r - gap - w, c[1] - 0.5 * h],
            [c[0] - 0.5 * w, c[1] + r + gap],
            [c[0] - 0.5 * w, c[1] - r - gap - h],
        ]);
    }
    let rects: Vec<([f32; 2], [f32; 4])> = spots
        .into_iter()
        .map(|s| {
            let s = clamp_into(s, size, view);
            (s, [s[0], s[1], s[0] + w, s[1] + h])
        })
        .collect();
    let clear_of_gizmo = |r: &[f32; 4]| disc.is_none_or(|d| !meets_disc(*r, d));
    rects
        .iter()
        .find(|(_, r)| clear_of_gizmo(r) && !avoid.iter().any(|a| overlaps(*r, *a)))
        .or_else(|| rects.iter().find(|(_, r)| clear_of_gizmo(r)))
        .unwrap_or(&rects[0])
        .0
}

/// Whether a label at `at` of `size` meets the gizmo's disc.
#[cfg(test)]
pub fn label_meets_disc(at: [f32; 2], size: [f32; 2], disc: ([f32; 2], f32)) -> bool {
    meets_disc([at[0], at[1], at[0] + size[0], at[1] + size[1]], disc)
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    /// The gizmo keeps one length on screen: ImGuizmo's clip size scales
    /// inversely with the picture's shorter side.
    #[test]
    fn the_gizmo_keeps_its_screen_size() {
        for size in [[800.0, 600.0], [1600.0, 1200.0], [600.0, 900.0]] {
            let clip = clip_size(GIZMO_POINTS, size);
            let drawn = clip * f32::min(size[0], size[1]) * 0.5;
            assert!((drawn - GIZMO_POINTS).abs() < 1e-3, "{size:?}: {drawn}");
        }
        assert!(clip_size(GIZMO_POINTS, [0.0, 0.0]).is_finite());
    }

    /// Ctrl or Cmd turns grid and angle snapping each the other way.
    #[test]
    fn the_modifier_flips_snapping() {
        let snap = Snap { grid: true, angle: false, ..Snap::default() };
        assert_eq!(snap_now(snap, false), snap);
        let flipped = snap_now(snap, true);
        assert!(!flipped.grid && flipped.angle);
        assert_eq!((flipped.grid_step, flipped.angle_step), (snap.grid_step, snap.angle_step));
    }

    #[test]
    fn snapping_rounds_to_the_nearest_step() {
        assert_eq!(round_to(0.74, 0.5), 0.5);
        assert_eq!(round_to(0.76, 0.5), 1.0);
        assert_eq!(round_to(-22.0, 15.0), -15.0);
        assert_eq!(round_to(23.0, 15.0), 30.0);
        assert_eq!(round_to(1.234, 0.0), 1.234);
    }

    fn turned_about_z(deg: f32) -> [f32; 16] {
        let (s, c) = deg.to_radians().sin_cos();
        [c, s, 0.0, 0.0, -s, c, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]
    }

    #[test]
    fn a_drag_reads_its_move_turn_and_scale() {
        let start = turned_about_z(0.0);
        let mut moved = start;
        moved[12..15].copy_from_slice(&[1.5, 0.0, -2.0]);
        let drag = Drag { start, handle: MoveType::MOVE_XY };
        assert_eq!(delta(GizmoOp::Translate, &drag, false, &moved), Delta::Move([1.5, 0.0, -2.0]));

        let ring = Drag { start, handle: MoveType::ROTATE_Z };
        let Delta::Turn(deg) = delta(GizmoOp::Rotate, &ring, false, &turned_about_z(30.0)) else { panic!() };
        assert!((deg - 30.0).abs() < 1e-3, "{deg}");
        let Delta::Turn(deg) = delta(GizmoOp::Rotate, &ring, false, &turned_about_z(-45.0)) else { panic!() };
        assert!((deg + 45.0).abs() < 1e-3, "clockwise is negative: {deg}");

        let mut scaled = start;
        for v in &mut scaled[..12] {
            *v *= 1.25;
        }
        let uniform = Drag { start, handle: MoveType::SCALE_XYZ };
        let Delta::Scale(r) = delta(GizmoOp::Scale, &uniform, false, &scaled) else { panic!() };
        assert!((r - 1.25).abs() < 1e-5);
    }

    #[test]
    fn the_readout_names_the_change_and_the_step() {
        let snap = Snap { grid: true, angle: true, grid_step: 0.5, angle_step: 15.0 };
        let moved = Delta::Move([3.0, -4.0, 0.0]);
        assert_eq!(
            readout(&moved, step_for(&moved, &snap)),
            "Move 5.00 wu  (+3.00, -4.00, +0.00) · snap 0.5 wu"
        );
        let turned = Delta::Turn(-30.0);
        assert_eq!(readout(&turned, step_for(&turned, &snap)), "Turn -30.0° · snap 15°");
        let scaled = Delta::Scale(1.2);
        assert_eq!(readout(&scaled, step_for(&scaled, &snap)), "Scale ×1.20 · snap 0.1");
        let free = Snap::default();
        assert_eq!(readout(&turned, step_for(&turned, &free)), "Turn -30.0°");
    }

    #[test]
    fn handles_name_their_axis() {
        assert_eq!(axis_of(MoveType::MOVE_YZ), Some(0), "a plane takes its normal's colour");
        assert_eq!(axis_of(MoveType::ROTATE_Y), Some(1));
        assert_eq!(axis_of(MoveType::MOVE_SCREEN), None);
        assert_eq!(handle_name(MoveType::MOVE_XY), Some("Move in XY"));
        assert_eq!(handle_name(MoveType::NONE), None);
    }

    /// A bracket is two strokes at each corner, each at most a third of
    /// its side.
    #[test]
    fn a_bracket_marks_the_four_corners() {
        let r = [10.0, 20.0, 110.0, 50.0];
        let lines = bracket_lines(r, 12.0);
        for (a, b) in lines {
            assert!([r[0], r[2]].contains(&a[0]) && [r[1], r[3]].contains(&a[1]), "{a:?} is a corner");
            let l = (b[0] - a[0]).hypot(b[1] - a[1]);
            let horizontal = a[1] == b[1];
            assert_eq!(l, if horizontal { 12.0 } else { 10.0 }, "{a:?} {b:?}");
        }
        assert_eq!(at_least([5.0, 5.0, 6.0, 7.0], 16.0), [-2.5, -2.0, 13.5, 14.0]);
    }

    /// The label sits beside the bracket and never on the gizmo, nor on
    /// another caption when it can help it.
    #[test]
    fn the_label_keeps_off_the_gizmo() {
        let view = [0.0, 0.0, 800.0, 600.0];
        let size = [90.0, 20.0];
        let target = [380.0, 280.0, 420.0, 320.0];
        // No gizmo: just above the bracket's top left.
        assert_eq!(label_spot(target, size, None, &[], view), [380.0, 254.0]);
        // A gizmo round the placement takes the bracket's neighbourhood.
        let disc = ([400.0, 310.0], footprint(Operation::ROTATE));
        let at = label_spot(target, size, Some(disc), &[], view);
        assert!(!label_meets_disc(at, size, disc), "{at:?}");
        assert!(at[0] >= 4.0 && at[1] >= 4.0 && at[0] + size[0] <= 796.0 && at[1] + size[1] <= 596.0);
        // A caption in the first clear spot moves it on.
        let taken = [at[0], at[1], at[0] + size[0], at[1] + size[1]];
        let next = label_spot(target, size, Some(disc), &[taken], view);
        assert_ne!(next, at);
        assert!(!label_meets_disc(next, size, disc));
        // Near the picture's edge the label stays on it.
        let corner = label_spot([2.0, 2.0, 20.0, 20.0], size, None, &[], view);
        assert!(corner[0] >= 4.0 && corner[1] >= 4.0);
    }
}
