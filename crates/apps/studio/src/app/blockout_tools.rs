//! The block-out brush tools, the snaps and the groups (docs/apps/studio/
//! blockout.md, "The block-out tools"), as plain functions of the document
//! so the World's pointer and the socket (`blockout.place`, `.group`,
//! `.move`) make the same edit.
//!
//! * A tool is a gesture and the brushes it makes: a rectangle (box, floor,
//!   platform), a line (wall, ramp, wedge, stairs, bridge) or a click
//!   (cover, pillar, arch, rock). [`tool_specs`] turns the gesture into
//!   [`Spec`]s; [`add_all`] adds them as one document, one undo step.
//! * A gauge snap stops a height or a width on the gauges read from the
//!   base (stand, crouch, step and its multiples, the jump, a vehicle's
//!   width and height) when it is within one grid step, and names which.
//!   A face snap stops a dragged face on the nearest parallel face of
//!   another brush within one grid step.
//! * A group is the brushes that share `Brush::group`: set and cleared as
//!   one edit, picked together and moved as one edit.

use std::collections::BTreeMap;

use blockout_build::{Brush, Document, Form, Gauges};
use forge_shapes::Shape;
use forge_shapes::units::{MAX, MIN};

use super::blockout::{self as bo, Spec};
use crate::viewport::desk::ToolStore;

/// The brush tools, in the order the toolbar's list shows them.
pub const TOOLS: [&str; 13] = [
    "box", "floor", "wall", "ramp", "wedge", "stairs", "platform", "cover", "pillar", "arch", "rock", "bridge", "water",
];

/// The angle snap of a line tool's turn, degrees.
pub const ANGLE: f32 = 15.0;

/// How a tool is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// Drag a rectangle on the grid.
    Rect,
    /// Drag a line: foot to top, end to end.
    Line,
    /// Click once.
    Click,
}

/// The gesture of `tool`, or `None` for a name that is no tool.
pub fn gesture(tool: &str) -> Option<Gesture> {
    match tool {
        "box" | "floor" | "platform" | "water" => Some(Gesture::Rect),
        "wall" | "ramp" | "wedge" | "stairs" | "bridge" => Some(Gesture::Line),
        "cover" | "pillar" | "arch" | "rock" => Some(Gesture::Click),
        _ => None,
    }
}

/// Which snaps are on; both are, until turned off in the brush's bench.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snaps {
    /// A dragged face stops on another brush's face.
    pub face: bool,
    /// A height or a gap stops on a gauge.
    pub gauge: bool,
}

impl Default for Snaps {
    fn default() -> Self {
        Self { face: true, gauge: true }
    }
}

// Gauge snaps.

/// The values a size can stop on, as `(name, units)`: for a height the
/// stand, the crouch, the step and its multiples, the jump and the
/// vehicles' heights; for a length the width, the jump across and the
/// vehicles' widths. Only those the gauges know.
pub fn gauge_targets(g: &Gauges, height: bool) -> Vec<(String, u16)> {
    let mut out = Vec::new();
    for r in g.rows() {
        let Some(v) = r.value.filter(|_| r.unit == "u") else { continue };
        let n = r.name.as_str();
        let keep = if height {
            matches!(n, "stand" | "crouch" | "step" | "jump up") || n.ends_with(" height")
        } else {
            n == "width" || n == "jump across" || n.ends_with(" width")
        };
        let units = v.round();
        if !keep || units < f32::from(MIN) || units > f32::from(MAX) {
            continue;
        }
        out.push((r.name.clone(), units as u16));
        if height && n == "step" {
            for k in 2..=64u32 {
                let m = units as u32 * k;
                if m > u32::from(MAX) {
                    break;
                }
                out.push((format!("{k} steps"), m as u16));
            }
        }
    }
    out
}

/// The target nearest `value` within `within` units.
pub fn snap_gauge(value: u16, targets: &[(String, u16)], within: u16) -> Option<(String, u16)> {
    targets
        .iter()
        .filter(|t| t.1.abs_diff(value) <= within)
        .min_by_key(|t| t.1.abs_diff(value))
        .cloned()
}

// Face snaps.

/// Whether a turn keeps a brush's faces parallel to the axes.
pub fn is_quarter(yaw: f32) -> bool {
    let r = yaw.rem_euclid(90.0);
    r.min(90.0 - r) < 1e-3
}

/// The brush's plan in the world: `[x, y]`, each `[low, high]`.
pub fn plan_aabb(b: &Brush) -> [[f32; 2]; 2] {
    let bounds = b.bounds();
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for x in 0..2 {
        for y in 0..2 {
            let p = bo::to_world(b, [bounds[0][x], bounds[1][y], 0.0]);
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    [[lo[0], hi[0]], [lo[1], hi[1]]]
}

/// The faces other brushes have perpendicular to world `axis`, as
/// `(coordinate, brush id)`. A brush turned off the axes has none on x or y.
pub fn faces_along(doc: &Document, skip: &str, axis: usize) -> Vec<(f32, String)> {
    let mut out = Vec::new();
    for b in doc.brushes.iter().filter(|b| b.id != skip) {
        let [lo, hi] = if axis == 2 {
            b.bounds()[2]
        } else if is_quarter(b.yaw) {
            plan_aabb(b)[axis]
        } else {
            continue;
        };
        out.push((lo, b.id.clone()));
        out.push((hi, b.id.clone()));
    }
    out
}

/// The face of another brush nearest `coord` on world `axis`, if one is
/// within one grid step.
pub fn snap_face(doc: &Document, skip: &str, axis: usize, coord: f32, grid: u16) -> Option<(f32, String)> {
    let tol = f32::from(grid) / 100.0 + 1e-4;
    faces_along(doc, skip, axis)
        .into_iter()
        .filter(|f| (f.0 - coord).abs() <= tol)
        .min_by(|a, b| (a.0 - coord).abs().total_cmp(&(b.0 - coord).abs()))
}

/// `orig` with its face (`axis`, `high`) pulled by `delta` world units
/// along its outward direction: rounded to the grid, then stopped on a
/// face of another brush, else on a gauge, when those snaps are on. The
/// brush it makes (`None` when nothing moves) and what the face stopped on.
pub fn resize_snapped(
    doc: &Document,
    orig: &Brush,
    axis: usize,
    high: bool,
    delta: f32,
    snaps: Snaps,
    gauges: Option<&Gauges>,
) -> (Option<Brush>, Option<String>) {
    let grid = doc.grid;
    let units = (bo::snap(delta, grid) * 100.0).round() as i32;
    let Some(base) = bo::resize_units(orig, axis, high, units) else {
        return (None, None);
    };
    if snaps.face && (axis == 2 || is_quarter(orig.yaw)) {
        let (wa, sign) = if axis == 2 {
            (2, if high { 1.0f32 } else { -1.0 })
        } else {
            let h = bo::handles(orig).into_iter().find(|h| h.axis == axis && h.high == high);
            h.map_or((axis, 1.0), |h| {
                let wa = if h.dir[0].abs() > h.dir[1].abs() { 0 } else { 1 };
                (wa, h.dir[wa].signum())
            })
        };
        let coord = if axis == 2 {
            base.bounds()[2][usize::from(high)]
        } else {
            plan_aabb(&base)[wa][usize::from(sign > 0.0)]
        };
        if let Some((target, id)) = snap_face(doc, &orig.id, wa, coord, grid) {
            let extra = ((target - coord) * sign * 100.0).round() as i32;
            if let Some(n) = bo::resize_units(orig, axis, high, units + extra) {
                return (Some(n), Some(format!("face of {id}")));
            }
        }
    }
    if snaps.gauge
        && let Some(g) = gauges
        && let Some((name, u)) = snap_gauge(base.size[axis], &gauge_targets(g, axis == 2), grid)
    {
        let n = bo::resize_units(orig, axis, high, i32::from(u) - i32::from(orig.size[axis])).unwrap_or(base);
        return (Some(n), Some(format!("{name} {u} u")));
    }
    (Some(base), None)
}

// The tools.

/// What a tool's gesture is made with.
#[derive(Clone, Copy, Debug)]
pub struct Ctx<'a> {
    pub grid: u16,
    /// A box's or a ramp's height, units.
    pub height: u16,
    /// A wall's height, units.
    pub wall_height: u16,
    /// The turn's step in degrees; 0 turns freely.
    pub angle: f32,
    /// New brushes are cuts.
    pub cut: bool,
    pub gauges: Option<&'a Gauges>,
    pub snaps: Snaps,
    /// A rock's seed.
    pub seed: u16,
}

impl Ctx<'_> {
    /// `v` on `axis` (2 is the height) stopped on a gauge, when that is
    /// on and one is near; the stop is named in `notes`.
    fn size(&self, axis: usize, v: u16, notes: &mut Vec<String>) -> u16 {
        let Some(g) = self.gauges.filter(|_| self.snaps.gauge) else { return v };
        match snap_gauge(v, &gauge_targets(g, axis == 2), self.grid) {
            Some((name, u)) => {
                notes.push(format!("{name} {u} u"));
                u
            }
            None => v,
        }
    }

    fn named(&self, name: &str) -> Option<u16> {
        let g = self.gauges?;
        gauge_targets(g, true).into_iter().find(|t| t.0 == name).map(|t| t.1)
    }

    /// The widest vehicle's width, rounded up to the grid.
    fn vehicle_width(&self) -> Option<u16> {
        let g = self.gauges?;
        let w = gauge_targets(g, false).into_iter().filter(|t| t.0.ends_with(" width")).map(|t| t.1).max()?;
        let step = u32::from(self.grid.max(MIN));
        Some((u32::from(w).div_ceil(step) * step).min(u32::from(MAX)) as u16)
    }
}

/// What a gesture makes.
#[derive(Clone, Debug, Default)]
pub struct Placed {
    pub specs: Vec<Spec>,
    /// What the sizes stopped on, for the readout.
    pub notes: Vec<String>,
}

fn spec(kind: &str, shape: Shape, size: [u16; 3], param: u16, at: [f32; 3], yaw: f32, form: Form) -> Spec {
    Spec {
        id: None,
        kind: Some(kind.to_owned()),
        shape: Some(shape),
        size: Some(size),
        param: Some(param),
        at: at.map(|v| (v * 1000.0).round() / 1000.0),
        yaw,
        form,
        faces: BTreeMap::new(),
        group: None,
    }
}

/// A line's start on the grid, its length on the grid and its turn.
fn line_frame(a: [f32; 2], b: [f32; 2], c: &Ctx<'_>) -> ([f32; 2], u16, f32) {
    let a = [bo::snap(a[0], c.grid), bo::snap(a[1], c.grid)];
    let d = [b[0] - a[0], b[1] - a[1]];
    let mut yaw = d[1].atan2(d[0]).to_degrees();
    if c.angle > 0.0 {
        yaw = (yaw / c.angle).round() * c.angle;
    }
    let step = f32::from(c.grid.max(MIN));
    let raw = (d[0] * d[0] + d[1] * d[1]).sqrt() * 100.0;
    let len = ((raw / step).round() * step).clamp(step, f32::from(MAX)) as u16;
    (a, len, yaw.rem_euclid(360.0))
}

/// The lowest corner of a brush `len` by `width` units whose plan starts
/// at `a` and runs along `yaw`, `offset` units to its left of the line.
fn along(a: [f32; 2], len: u16, width: u16, yaw: f32, offset: f32, z: f32) -> [f32; 3] {
    let (s, co) = yaw.to_radians().sin_cos();
    let half = f32::from(len) / 200.0;
    let side = offset / 100.0;
    let m = [a[0] + co * half - s * side, a[1] + s * half + co * side];
    [m[0] - half, m[1] - f32::from(width) / 200.0, z]
}

/// The smallest `<stem>-<n>` no brush has as a group.
pub fn new_group(doc: &Document, stem: &str) -> String {
    (1..)
        .map(|n| format!("{stem}-{n}"))
        .find(|g| !doc.brushes.iter().any(|b| b.group.as_deref() == Some(g)))
        .expect("a free group")
}

/// The brushes the gesture of `tool` from `a` to `b` (ground points, world
/// units; `b` is ignored by a click) makes in `doc`.
pub fn tool_specs(doc: &Document, tool: &str, a: [f32; 2], b: [f32; 2], c: &Ctx<'_>) -> Result<Placed, String> {
    let form = if c.cut { Form::Cut } else { Form::Structure };
    let mut notes = Vec::new();
    let mut specs = Vec::new();
    match tool {
        "box" | "platform" => {
            let (at, mut size) = bo::box_from_drag(a, b, c.grid, c.height);
            size[2] = c.size(2, size[2], &mut notes);
            specs.push(spec(tool, Shape::Block, size, 0, at, 0.0, form));
        }
        "water" => {
            // A flat surface at the ground: the bounds are thin and their
            // top is the water's level (`blockout.set {at}` moves it).
            let (mut at, mut size) = bo::box_from_drag(a, b, c.grid, 8);
            size[2] = 8;
            at[2] = -0.08;
            specs.push(spec(tool, Shape::Block, size, 0, at, 0.0, Form::Water));
        }
        "floor" => {
            let (mut at, size) = bo::box_from_drag(a, b, c.grid, 16);
            // The plate's top is the ground.
            at[2] = -0.16;
            specs.push(spec(tool, Shape::FloorPlate, size, 0, at, 0.0, form));
        }
        "wall" => {
            let (start, len, yaw) = line_frame(a, b, c);
            let len = c.size(0, len, &mut notes);
            let at = along(start, len, 32, yaw, 0.0, 0.0);
            specs.push(spec(tool, Shape::Wall, [len, 32, c.wall_height.clamp(MIN, MAX)], 0, at, yaw, form));
        }
        "ramp" | "wedge" | "stairs" => {
            let (start, len, yaw) = line_frame(a, b, c);
            let width = c.vehicle_width().unwrap_or(256);
            let mut rise = c.size(2, c.height.clamp(MIN, MAX), &mut notes);
            let (shape, param) = if tool == "stairs" {
                let step = c.named("step").filter(|_| c.snaps.gauge);
                let steps = match step {
                    Some(s) => (f32::from(rise) / f32::from(s)).round().clamp(2.0, 32.0) as u16,
                    None => (rise / 16).clamp(2, 32),
                };
                if let Some(s) = step {
                    rise = steps.saturating_mul(s).clamp(MIN, MAX);
                    notes.push(format!("{steps} steps of {s} u"));
                }
                (Shape::Stairs, steps)
            } else if tool == "ramp" {
                (Shape::Ramp, 0)
            } else {
                (Shape::Wedge, 0)
            };
            specs.push(spec(tool, shape, [len, width, rise], param, along(start, len, width, yaw, 0.0, 0.0), yaw, form));
        }
        "bridge" => {
            let (start, len, yaw) = line_frame(a, b, c);
            let width = c.vehicle_width().map_or(288, |w| (u32::from(w) * 3 / 2).min(u32::from(MAX)) as u16);
            let rail = c.named("crouch").unwrap_or(50);
            let group = new_group(doc, "bridge");
            specs.push(spec("floor", Shape::Block, [len, width, 16], 0, along(start, len, width, yaw, 0.0, 0.0), yaw, form));
            for side in [-1.0f32, 1.0] {
                let off = side * (f32::from(width) - 16.0) / 2.0;
                specs.push(spec("wall", Shape::Block, [len, 16, rail], 0, along(start, len, 16, yaw, off, 0.16), yaw, form));
            }
            for s in &mut specs {
                s.group = Some(group.clone());
            }
        }
        "cover" | "pillar" | "arch" | "rock" => {
            let (shape, mut size, mut param) = bo::kind_def(tool).ok_or_else(|| format!("tool {tool:?} is not a kind"))?;
            match tool {
                "cover" => {
                    if let Some(h) = c.named("crouch") {
                        size[2] = h;
                    }
                }
                "arch" => {
                    if let Some(w) = c.vehicle_width() {
                        size[0] = (u32::from(w) * 3 / 2).min(u32::from(MAX)) as u16;
                    }
                }
                "rock" => param = c.seed,
                _ => {}
            }
            let at = [
                bo::snap(a[0] - f32::from(size[0]) / 200.0, c.grid),
                bo::snap(a[1] - f32::from(size[1]) / 200.0, c.grid),
                0.0,
            ];
            specs.push(spec(tool, shape, size, param, at, 0.0, form));
        }
        other => return Err(format!("tool: {other:?} is not one of {}", TOOLS.join(", "))),
    }
    Ok(Placed { specs, notes })
}

/// `doc` with every spec added in order, and the ids they took.
pub fn add_all(doc: &Document, specs: Vec<Spec>) -> Result<(Document, Vec<String>), String> {
    let mut next = doc.clone();
    let mut ids = Vec::with_capacity(specs.len());
    for s in specs {
        let (d, id) = bo::add(&next, s)?;
        next = d;
        ids.push(id);
    }
    Ok((next, ids))
}

// Groups.

/// The groups of `doc` in the order their first brush appears, each with its members.
pub fn groups(doc: &Document) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for b in &doc.brushes {
        let Some(g) = &b.group else { continue };
        match out.iter_mut().find(|(n, _)| n == g) {
            Some((_, m)) => m.push(b.id.clone()),
            None => out.push((g.clone(), vec![b.id.clone()])),
        }
    }
    out
}

/// What picking `id` picks: its group's brushes, else itself.
pub fn picked(doc: &Document, id: &str) -> Vec<String> {
    match doc.brush(id).and_then(|b| b.group.as_deref()) {
        Some(g) => doc.brushes.iter().filter(|b| b.group.as_deref() == Some(g)).map(|b| b.id.clone()).collect(),
        None => doc.brush(id).map(|b| vec![b.id.clone()]).unwrap_or_default(),
    }
}

/// `doc` with `ids` in `group` (or out of any, with `None`).
pub fn set_group(doc: &Document, ids: &[String], group: Option<&str>) -> Result<Document, String> {
    if ids.is_empty() {
        return Err("ids: at least one brush".into());
    }
    if group.is_some_and(str::is_empty) {
        return Err("group: a name, or null to leave the group".into());
    }
    let mut next = doc.clone();
    for id in ids {
        let b = next
            .brushes
            .iter_mut()
            .find(|b| &b.id == id)
            .ok_or_else(|| format!("ids: no brush {id:?} in the document"))?;
        b.group = group.map(str::to_owned);
    }
    next.check().map_err(|e| e.to_string())?;
    Ok(next)
}

/// `doc` with `ids` moved by `by` world units.
pub fn move_brushes(doc: &Document, ids: &[String], by: [f32; 3]) -> Result<Document, String> {
    if ids.is_empty() {
        return Err("id or group is required".into());
    }
    if by.iter().any(|v| !v.is_finite()) {
        return Err("by: finite world units".into());
    }
    let mut next = doc.clone();
    for id in ids {
        let b = next
            .brushes
            .iter_mut()
            .find(|b| &b.id == id)
            .ok_or_else(|| format!("id: no brush {id:?} in the document"))?;
        for k in 0..3 {
            b.at[k] = ((b.at[k] + by[k]) * 1000.0).round() / 1000.0;
        }
    }
    next.check().map_err(|e| e.to_string())?;
    Ok(next)
}

/// The brush a spec would make, as the World draws it before the edit.
fn ghost(s: &Spec) -> Brush {
    Brush {
        id: "ghost".into(),
        kind: s.kind.clone(),
        shape: s.shape.unwrap_or(Shape::Block),
        size: s.size.unwrap_or([MIN; 3]),
        param: s.param.unwrap_or(0),
        at: s.at,
        yaw: s.yaw,
        form: s.form,
        faces: BTreeMap::new(),
        group: s.group.clone(),
    }
}

/// What the gesture of `tool` from `a` to `b` makes in the mode's state.
fn placed(st: &bo::Blockout, tool: &str, a: [f32; 2], b: [f32; 2]) -> Result<Placed, String> {
    let doc = st.doc().ok_or("no block-out document is open")?;
    let ctx = Ctx {
        grid: doc.grid,
        height: st.height,
        wall_height: st.wall_height,
        angle: ANGLE,
        cut: st.new_cut,
        gauges: st.gauges.as_ref(),
        snaps: st.snaps,
        seed: (doc.brushes.len() + 1).min(usize::from(u16::MAX)) as u16,
    };
    tool_specs(doc, tool, a, b, &ctx)
}

/// The brushes the picked tool would make from `a` to `b`, and what their
/// sizes stopped on: the World's ghost while a drag is in progress.
pub fn preview(st: &bo::Blockout, a: [f32; 2], b: [f32; 2]) -> (Vec<Brush>, Vec<String>) {
    match placed(st, &st.tool, a, b) {
        Ok(p) => (p.specs.iter().map(ghost).collect(), p.notes),
        Err(_) => (Vec::new(), Vec::new()),
    }
}

impl bo::Blockout {
    /// The gesture of the picked tool from `a` to `b`, added as one undo
    /// step. The first brush made is picked. Answers the ids and what the
    /// sizes stopped on.
    pub(crate) fn place(
        &mut self,
        store: &dyn ToolStore,
        tool: &str,
        a: [f32; 2],
        b: [f32; 2],
    ) -> Result<(Vec<String>, Vec<String>), String> {
        let placed = placed(self, tool, a, b)?;
        let (specs, notes) = (placed.specs, placed.notes);
        let name = tool.to_owned();
        let ids = self.edit(store, |d| {
            add_all(d, specs).map(|(n, ids)| {
                let what = format!("{name} {}", ids.join(" "));
                (n, what, ids)
            })
        })?;
        if let Some(size) = ids.first().and_then(|id| self.doc()?.brush(id)).map(|b| b.size) {
            match tool {
                "box" | "platform" => self.height = size[2],
                "wall" => self.wall_height = size[2],
                _ => {}
            }
        }
        self.selected = ids.first().cloned();
        Ok((ids, notes))
    }

    /// `ids` take `group` (or leave theirs), one undo step.
    pub(crate) fn group(&mut self, store: &dyn ToolStore, ids: &[String], group: Option<&str>) -> Result<(), String> {
        let what = match group {
            Some(g) => format!("group {} in {g}", ids.join(" ")),
            None => format!("ungroup {}", ids.join(" ")),
        };
        self.edit(store, |d| set_group(d, ids, group).map(|n| (n, what, ())))
    }

    /// `ids` move by `by` world units, one undo step.
    pub(crate) fn move_by(&mut self, store: &dyn ToolStore, ids: &[String], by: [f32; 3]) -> Result<(), String> {
        let what = format!("move {}", ids.first().map_or("", String::as_str));
        let what = if ids.len() > 1 { format!("{what} and {} more", ids.len() - 1) } else { what };
        self.edit(store, |d| move_brushes(d, ids, by).map(|n| (n, what, ())))
    }

    /// The picked brush and the rest of its group.
    pub fn picked(&self) -> Vec<String> {
        match (self.doc(), self.selected.as_deref()) {
            (Some(d), Some(id)) => picked(d, id),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blockout_build::gauges::{Measured, Vehicle, VehicleMeasure};

    fn gauges() -> Gauges {
        Gauges {
            biped: "example".into(),
            stand: 0.72,
            crouch: 0.50,
            radius: 0.14,
            jump_velocity: 1.2,
            slope_degrees: 45.0,
            run_speed: 1.9,
            vehicles: vec![Vehicle {
                name: "warthog".into(),
                tag: "example".into(),
                bound_radius: 1.0,
                grip_degrees: None,
                measure: VehicleMeasure { width: Some(1.8), height: Some(1.5), turn: Some(5.6) },
            }],
            measured: Measured { gravity: Some(1.2), step: Some(0.18), ..Measured::default() },
        }
    }

    fn doc() -> Document {
        Document::parse(
            "map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n  - {id: a, shape: block, size: [200, 200, 100], at: [0, 0, 0]}\n  - {id: b, shape: block, size: [100, 100, 100], at: [4.0, 0.0, 0.0]}\n  - {id: c, shape: block, size: [100, 100, 100], at: [8.0, 0.0, 0.0], group: pair}\n  - {id: d, shape: block, size: [100, 100, 100], at: [8.0, 4.0, 0.0], group: pair}\n",
        )
        .unwrap()
    }

    fn ctx(g: Option<&Gauges>) -> Ctx<'_> {
        Ctx { grid: 16, height: 128, wall_height: 256, angle: ANGLE, cut: false, gauges: g, snaps: Snaps::default(), seed: 3 }
    }

    #[test]
    fn a_gauge_snap_stops_on_the_nearest_value_within_a_step() {
        let g = gauges();
        let height = gauge_targets(&g, true);
        let named = |n: &str| height.iter().find(|t| t.0 == n).map(|t| t.1);
        assert_eq!((named("stand"), named("crouch"), named("step"), named("7 steps")), (Some(72), Some(50), Some(18), Some(126)));
        assert_eq!(named("jump up"), Some(60));
        assert_eq!(snap_gauge(70, &height, 16), Some(("stand".into(), 72)));
        assert_eq!(snap_gauge(20, &height, 4), Some(("step".into(), 18)));
        assert_eq!(snap_gauge(5000, &height, 16), None);
        // A length stops on the Warthog's width, not on a height.
        let across = gauge_targets(&g, false);
        assert_eq!(snap_gauge(176, &across, 16), Some(("warthog width".into(), 180)));
        assert!(across.iter().all(|t| t.0 != "stand"));
        // No step measured: no multiples either.
        let mut none = g.clone();
        none.measured.step = None;
        assert!(gauge_targets(&none, true).iter().all(|t| !t.0.contains("step")));
    }

    #[test]
    fn a_face_snap_stops_on_a_parallel_face_within_a_grid_step() {
        let d = doc();
        // Brush a's high x face is at 2.00; b's low face is at 4.00.
        assert_eq!(snap_face(&d, "b", 0, 2.10, 16).map(|f| f.1), Some("a".into()));
        assert_eq!(snap_face(&d, "b", 0, 3.00, 16), None);
        // Pull b's low x face (a world x of 4.00) out by 1.80, to 2.24: a's face at 2.00 is 20 u away, too far.
        let b = d.brush("b").unwrap();
        let (n, note) = resize_snapped(&d, b, 0, false, 1.80, Snaps::default(), None);
        assert_eq!(note, None);
        assert_eq!(n.unwrap().size[0], 100 + 176);
        // Pulled to within a step of it, the face lands on 2.00 exactly.
        let (n, note) = resize_snapped(&d, b, 0, false, 1.92, Snaps::default(), None);
        let n = n.unwrap();
        assert_eq!(note.as_deref(), Some("face of a"));
        assert!((n.at[0] - 2.0).abs() < 1e-3 && n.size[0] == 300, "{:?} {:?}", n.at, n.size);
        // The high end stays where it was.
        assert!((n.at[0] + f32::from(n.size[0]) / 100.0 - 5.0).abs() < 1e-3);
        // Off, the grid alone decides.
        let (n, note) = resize_snapped(&d, b, 0, false, 1.92, Snaps { face: false, gauge: true }, None);
        assert_eq!((note, n.unwrap().size[0]), (None, 100 + 192));
        // A height stops on a brush's top and on a gauge.
        let (n, note) = resize_snapped(&d, b, 2, true, 0.0, Snaps::default(), None);
        assert_eq!((n, note), (None, None));
        let g = gauges();
        let (n, note) = resize_snapped(&d, b, 2, true, 0.80, Snaps::default(), Some(&g));
        // 100 + 80 = 180 u: a 10-step stack (180) is a step multiple.
        assert_eq!(n.unwrap().size[2], 180);
        assert_eq!(note.as_deref(), Some("10 steps 180 u"));
    }

    #[test]
    fn every_tool_makes_its_brush_and_a_gauge_gives_the_measure() {
        let d = doc();
        let g = gauges();
        let one = |tool: &str, a: [f32; 2], b: [f32; 2], g: Option<&Gauges>| tool_specs(&d, tool, a, b, &ctx(g)).unwrap();
        // Rect tools.
        let s = one("box", [0.0, 0.0], [1.28, 0.64], None).specs;
        assert_eq!((s[0].shape, s[0].size), (Some(Shape::Block), Some([128, 64, 128])));
        let s = one("floor", [0.0, 0.0], [5.12, 5.12], None).specs;
        assert_eq!((s[0].shape, s[0].size, s[0].at[2]), (Some(Shape::FloorPlate), Some([512, 512, 16]), -0.16));
        let p = one("platform", [0.0, 0.0], [2.56, 2.56], Some(&g));
        assert_eq!(p.specs[0].size, Some([256, 256, 126]), "{:?}", p.notes);
        assert_eq!(p.notes, vec!["7 steps 126 u".to_owned()]);
        // Line tools: along +x, 512 long.
        let s = one("wall", [0.0, 0.0], [5.12, 0.0], None).specs;
        assert_eq!((s[0].shape, s[0].size, s[0].yaw), (Some(Shape::Wall), Some([512, 32, 256]), 0.0));
        let w = one("wall", [0.0, 0.0], [0.0, 1.76], Some(&g));
        assert_eq!((w.specs[0].size, w.specs[0].yaw), (Some([180, 32, 256]), 90.0), "a wall at the Warthog's width");
        let s = one("ramp", [0.0, 0.0], [5.12, 0.0], None).specs;
        assert_eq!((s[0].shape, s[0].size), (Some(Shape::Ramp), Some([512, 256, 128])));
        let s = one("wedge", [0.0, 0.0], [2.56, 0.0], None).specs;
        assert_eq!((s[0].shape, s[0].size), (Some(Shape::Wedge), Some([256, 256, 128])));
        // A ramp is as wide as the Warthog needs, to the grid.
        let s = one("ramp", [0.0, 0.0], [5.12, 0.0], Some(&g)).specs;
        assert_eq!(s[0].size, Some([512, 192, 126]));
        // Stairs: the riser is the step gauge, the count follows.
        let s = one("stairs", [0.0, 0.0], [5.12, 0.0], Some(&g));
        assert_eq!((s.specs[0].size, s.specs[0].param), (Some([512, 192, 126]), Some(7)));
        assert!(s.notes.contains(&"7 steps of 18 u".to_owned()), "{:?}", s.notes);
        let s = one("stairs", [0.0, 0.0], [5.12, 0.0], None).specs;
        assert_eq!((s[0].size, s[0].param), (Some([512, 256, 128]), Some(8)));
        // Click tools.
        let s = one("cover", [1.0, 1.0], [1.0, 1.0], Some(&g)).specs;
        assert_eq!((s[0].shape, s[0].size), (Some(Shape::Block), Some([192, 64, 50])));
        let s = one("pillar", [1.0, 1.0], [1.0, 1.0], None).specs;
        assert_eq!((s[0].shape, s[0].param), (Some(Shape::Cylinder), Some(12)));
        let s = one("arch", [1.0, 1.0], [1.0, 1.0], Some(&g)).specs;
        assert_eq!((s[0].shape, s[0].size.map(|v| v[0])), (Some(Shape::Arch), Some(288)));
        let s = one("rock", [1.0, 1.0], [1.0, 1.0], None).specs;
        assert_eq!((s[0].shape, s[0].param), (Some(Shape::Boulder), Some(3)));
        // A bridge: a deck and two rails, one group.
        let s = one("bridge", [0.0, 0.0], [5.12, 0.0], None).specs;
        assert_eq!(s.len(), 3);
        assert!(s.iter().all(|x| x.group.as_deref() == Some("bridge-1")));
        assert_eq!((s[0].size, s[1].size), (Some([512, 288, 16]), Some([512, 16, 50])));
        assert!(tool_specs(&d, "palace", [0.0; 2], [0.0; 2], &ctx(None)).is_err());
        // A cut tool makes cuts.
        let mut c = ctx(None);
        c.cut = true;
        assert_eq!(tool_specs(&d, "box", [0.0; 2], [1.0; 2], &c).unwrap().specs[0].form, Form::Cut);
        // Every named tool has a gesture and a maker.
        for t in TOOLS {
            assert!(gesture(t).is_some(), "{t}");
            assert!(tool_specs(&d, t, [0.0, 0.0], [2.56, 1.28], &ctx(None)).is_ok(), "{t}");
        }
    }

    #[test]
    fn a_turned_line_keeps_its_brush_on_the_line() {
        let d = doc();
        // A wall 512 long up the y axis: turned a quarter about its middle.
        let s = tool_specs(&d, "wall", [0.0, 0.0], [0.0, 5.12], &ctx(None)).unwrap().specs;
        let b = Brush {
            id: "w".into(),
            kind: None,
            shape: Shape::Wall,
            size: s[0].size.unwrap(),
            param: 0,
            at: s[0].at,
            yaw: s[0].yaw,
            form: Form::Structure,
            faces: BTreeMap::new(),
            group: None,
        };
        let aabb = plan_aabb(&b);
        assert!(aabb[1][0].abs() < 1e-3 && (aabb[1][1] - 5.12).abs() < 1e-3, "{aabb:?}");
        assert!((aabb[0][0] + 0.16).abs() < 1e-3 && (aabb[0][1] - 0.16).abs() < 1e-3, "{aabb:?}");
    }

    #[test]
    fn a_group_is_one_pick_and_one_edit() {
        let d = doc();
        assert_eq!(groups(&d), vec![("pair".to_owned(), vec!["c".to_owned(), "d".to_owned()])]);
        assert_eq!(picked(&d, "c"), vec!["c", "d"]);
        assert_eq!(picked(&d, "a"), vec!["a"]);
        assert!(picked(&d, "nope").is_empty());
        let moved = move_brushes(&d, &picked(&d, "d"), [1.0, 0.5, 0.0]).unwrap();
        assert_eq!((moved.brush("c").unwrap().at, moved.brush("d").unwrap().at), ([9.0, 0.5, 0.0], [9.0, 4.5, 0.0]));
        assert_eq!(moved.brush("a"), d.brush("a"));
        assert!(move_brushes(&d, &[], [0.0; 3]).is_err());
        assert!(move_brushes(&d, &["nope".into()], [0.0; 3]).is_err());
        assert!(move_brushes(&d, &["a".into()], [f32::NAN, 0.0, 0.0]).is_err());
        let g = set_group(&d, &["a".into(), "b".into()], Some("front")).unwrap();
        assert_eq!(picked(&g, "a"), vec!["a", "b"]);
        let off = set_group(&g, &["a".into()], None).unwrap();
        assert_eq!(picked(&off, "a"), vec!["a"]);
        assert!(set_group(&d, &[], Some("x")).is_err() && set_group(&d, &["a".into()], Some("")).is_err());
        assert_eq!(new_group(&d, "pair"), "pair-1");
        assert_eq!(new_group(&d, "bridge"), "bridge-1");
    }

    #[test]
    fn a_tool_is_one_undo_step_and_a_group_moves_back_in_one() {
        let mut app = crate::app::App::new();
        app.blockout.open_in_memory("yard", doc(), Some(gauges()));
        let before = app.blockout.doc().unwrap().clone();
        // A bridge is three brushes and one step.
        let (ids, _) = app.blockout.place(&app.tool_store(), "bridge", [-6.0, -6.0], [-0.88, -6.0]).unwrap();
        assert_eq!(ids.len(), 3);
        assert_eq!(app.blockout.selected.as_deref(), Some(ids[0].as_str()));
        assert_eq!(app.blockout.picked().len(), 3, "picking one of a group picks the group");
        let placed = app.blockout.doc().unwrap().clone();
        // Moving the picked brush moves the bridge, and is one step.
        app.blockout.move_by(&app.tool_store(), &app.blockout.picked(), [1.0, 1.0, 0.0]).unwrap();
        let moved = app.blockout.doc().unwrap().clone();
        for id in &ids {
            let (a, b) = (placed.brush(id).unwrap().at, moved.brush(id).unwrap().at);
            assert!((b[0] - a[0] - 1.0).abs() < 1e-3 && (b[1] - a[1] - 1.0).abs() < 1e-3, "{id}");
        }
        assert_eq!(app.blockout.step(&app.tool_store(), true).unwrap().as_deref(), Some(&*format!("move {} and 2 more", ids[0])));
        assert_eq!(app.blockout.doc().unwrap(), &placed);
        // Grouping and leaving the group are steps too.
        app.blockout.group(&app.tool_store(), &["a".into(), "b".into()], Some("front")).unwrap();
        assert_eq!(picked(app.blockout.doc().unwrap(), "a"), vec!["a", "b"]);
        assert!(app.blockout.step(&app.tool_store(), true).unwrap().is_some());
        assert_eq!(app.blockout.doc().unwrap(), &placed);
        assert!(app.blockout.step(&app.tool_store(), true).unwrap().is_some());
        assert_eq!(app.blockout.doc().unwrap(), &before);
        assert!(app.blockout.place(&app.tool_store(), "palace", [0.0; 2], [0.0; 2]).is_err());
    }
}
