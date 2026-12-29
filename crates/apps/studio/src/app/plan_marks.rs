//! The Plan tool and the Plan bench (docs/apps/studio/concepts.md, "Flow 1:
//! sketch to block-out", row Correct; docs/apps/studio/blockout.md, "The
//! Plan layer"): marks drawn by hand on the World's top view over the
//! draft's sketch, and the bench, `plan:<map>`, that lists them.
//!
//! Every edit of a mark is an [`Op`], made into the draft's next plan by
//! [`apply`] and staged through `Plans::draft_set`, the path
//! `plan.draft` takes: a gesture (Lineage::Hand) and `plan.place`
//! (Lineage::Agent) are one code path, and the draft's Undo steps back
//! through both. Points land on the plan's hundredths of a world unit; the
//! plan's frame grows to hold every mark; a new mark of a tip the generator
//! makes takes the sizes a drawing does not give ([`sizes`]).
//!
//! | Gesture | Op |
//! |---|---|
//! | drag a rectangle (Region) | `Add` of a region, its four corners |
//! | click points, double-click or Enter ends (Path) | `Add` of a path |
//! | click (Point) | `Add` of a point |
//! | drag a mark's handle | `Move` |
//! | the bench's tip picker | `Tip` |
//! | Delete, or the bench's Delete mark | `Remove` |

use std::path::Path;

use agent_proto::RpcError;
use hostfs as fs;
use plan_gen::sketch::{Calibration, Scale};
use plan_gen::{Mark, Plan, Section};

use super::App;
use super::blockout_plan::Plans;
use super::graph::Address;
use super::plan_draft::{Lineage, Status, decode, status};
use super::plan_refused::{code, err};
use crate::viewport::desk::DeskMut;

/// The address kind of a package's Plan bench.
pub const KIND: &str = "plan";

/// How far the frame of a new plan reaches past its first mark, world
/// units, when the draft has no sketch to take it from.
const MARGIN: f64 = 8.0;
/// A new sketch's world units a pixel until its scale is set.
const DEFAULT_UNITS_PER_PIXEL: f64 = 0.05;

/// The node of `map`'s Plan bench.
pub fn address(map: &str) -> Address {
    Address::Other { kind: KIND.into(), rest: map.to_owned() }
}

/// A length on the plan's hundredths of a world unit.
pub fn snap(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn snap2(p: [f64; 2]) -> [f64; 2] {
    [snap(p[0]), snap(p[1])]
}

/// The kind of mark a section holds, as the tool and `plan.place` name it.
pub fn kind_name(s: Section) -> &'static str {
    match s {
        Section::Regions => "region",
        Section::Paths => "path",
        Section::Points => "point",
    }
}

pub fn kind_of(name: &str) -> Option<Section> {
    Section::ALL.into_iter().find(|s| kind_name(*s) == name)
}

fn slot(s: Section) -> usize {
    match s {
        Section::Regions => 0,
        Section::Paths => 1,
        Section::Points => 2,
    }
}

/// One edit of a draft's marks.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// A new mark of `section` with `tip` at `points`: a region's outline,
    /// a path's points from its start, or a point's place. `id` defaults
    /// to the tip and a number.
    Add { section: Section, tip: String, points: Vec<[f64; 2]>, id: Option<String> },
    /// Handle `handle` (a corner, a path's point, the point) of mark `id` to `to`.
    Move { id: String, handle: usize, to: [f64; 2] },
    /// Mark `id` takes `tip`.
    Tip { id: String, tip: String },
    Remove { id: String },
}

impl Op {
    /// A region of the rectangle between corners `a` and `b`, its corners
    /// anticlockwise from the lowest: what a Region drag makes.
    pub fn rect(tip: &str, a: [f64; 2], b: [f64; 2]) -> Op {
        let (a, b) = (snap2(a), snap2(b));
        let (lo, hi) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
        Op::Add {
            section: Section::Regions,
            tip: tip.to_owned(),
            points: vec![lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]],
            id: None,
        }
    }

    pub fn path(tip: &str, points: &[[f64; 2]]) -> Op {
        Op::Add { section: Section::Paths, tip: tip.to_owned(), points: points.to_vec(), id: None }
    }

    pub fn point(tip: &str, at: [f64; 2]) -> Op {
        Op::Add { section: Section::Points, tip: tip.to_owned(), points: vec![at], id: None }
    }
}

/// A mark's points: a region's outline, a path's points, a point's place.
pub fn points_of(section: Section, m: &Mark) -> Vec<[f64; 2]> {
    match section {
        Section::Regions => m.outline.clone().unwrap_or_default(),
        Section::Paths => m.points.clone().unwrap_or_default(),
        Section::Points => m.at.into_iter().collect(),
    }
}

fn set_points(section: Section, m: &mut Mark, points: Vec<[f64; 2]>) {
    match section {
        Section::Regions => m.outline = Some(points),
        Section::Paths => m.points = Some(points),
        Section::Points => m.at = points.first().copied(),
    }
}

/// Every handle of `plan`'s marks: the mark, the handle's index, where it is.
pub fn handles(plan: &Plan) -> Vec<(String, usize, [f64; 2])> {
    plan.marks()
        .flat_map(|(s, m)| points_of(s, m).into_iter().enumerate().map(|(i, p)| (m.id.clone(), i, p)).collect::<Vec<_>>())
        .collect()
}

/// Points of a mark checked: enough of them, finite, none twice, and a
/// region with an area. Snapped onto the hundredths.
fn checked(section: Section, points: &[[f64; 2]]) -> Result<Vec<[f64; 2]>, String> {
    let least = match section {
        Section::Regions => 3,
        Section::Paths => 2,
        Section::Points => 1,
    };
    if section == Section::Points && points.len() != 1 {
        return Err("a point has one place".to_owned());
    }
    if points.len() < least {
        return Err(format!("a {} has at least {least} points", kind_name(section)));
    }
    if points.iter().flatten().any(|v| !v.is_finite() || v.abs() >= 10_000.0) {
        return Err("points are finite, in world units".to_owned());
    }
    let out: Vec<[f64; 2]> = points.iter().copied().map(snap2).collect();
    // A flat rectangle repeats its corners: say it has no area, the cause.
    if section == Section::Regions {
        let area: f64 = out.iter().zip(out.iter().cycle().skip(1)).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum();
        if area.abs() < 1e-6 {
            return Err("the region has no area".to_owned());
        }
    }
    for (i, p) in out.iter().enumerate() {
        if out[..i].contains(p) {
            return Err(format!("{p:?} is there twice"));
        }
    }
    Ok(out)
}

/// A tip given: its text trimmed, not empty.
fn tip_of(tip: &str) -> Result<String, String> {
    let t = tip.trim();
    if t.is_empty() { Err("tip: name what the mark is (a tip of the vocabulary)".to_owned()) } else { Ok(t.to_owned()) }
}

/// An id no mark of `plan` has: the tip as a word, and a number.
fn fresh_id(plan: &Plan, tip: &str) -> String {
    let mut stem: String = tip
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '-' })
        .collect();
    stem = stem.trim_matches('-').chars().take(24).collect();
    if stem.is_empty() {
        stem = "mark".to_owned();
    }
    (1..).map(|n| format!("{stem}-{n}")).find(|id| plan.mark(id).is_none()).expect("a free id")
}

/// The sizes a mark of a tip the generator makes needs and a drawing does
/// not give, from the Boarding Lock study: a cover is 0.9 high, high ground
/// 1.25, a footpath 2 wide rising 1.25. A size the mark has is kept; a
/// mark given a new tip (`retip`) drops a width its tip does not take.
fn sizes(section: Section, m: &mut Mark, retip: bool) {
    if status(section, &m.tip) != Status::Makes {
        return;
    }
    match m.tip.as_str() {
        "cover" | "high-ground" => {
            let h = if m.tip == "cover" { 0.9 } else { 1.25 };
            m.height.get_or_insert(h);
            if retip {
                m.width = None;
            }
        }
        "footpath" => {
            m.width.get_or_insert(2.0);
            m.height.get_or_insert(1.25);
        }
        _ => {}
    }
}

/// The frame a new plan starts with: the sketch's, else the first mark's
/// bounds with a margin.
pub fn first_frame(sketch: Option<[[f64; 2]; 4]>, points: &[[f64; 2]]) -> ([f64; 2], [f64; 2]) {
    let corners: Vec<[f64; 2]> = sketch.map(|c| c.to_vec()).unwrap_or_default();
    let (all, margin) = if corners.is_empty() { (points.to_vec(), MARGIN) } else { (corners, 0.0) };
    let lo = |a: usize| all.iter().map(|p| p[a]).fold(f64::INFINITY, f64::min) - margin;
    let hi = |a: usize| all.iter().map(|p| p[a]).fold(f64::NEG_INFINITY, f64::max) + margin;
    if all.is_empty() {
        return ([-MARGIN, -MARGIN], [2.0 * MARGIN, 2.0 * MARGIN]);
    }
    let o = [(lo(0) * 100.0).floor() / 100.0, (lo(1) * 100.0).floor() / 100.0];
    let top = [(hi(0) * 100.0).ceil() / 100.0, (hi(1) * 100.0).ceil() / 100.0];
    (o, [snap(top[0] - o[0]).max(0.01), snap(top[1] - o[1]).max(0.01)])
}

/// Grows `plan`'s frame to hold every mark; a frame that holds them is
/// left as it is.
fn fit_frame(plan: &mut Plan) {
    let o = plan.origin.unwrap_or([0.0, 0.0]);
    let (mut lo, mut hi) = (o, [o[0] + plan.size[0], o[1] + plan.size[1]]);
    let mut grew = false;
    for p in plan.marks().flat_map(|(s, m)| points_of(s, m)) {
        for a in 0..2 {
            if p[a] < lo[a] - 1e-9 {
                lo[a] = p[a];
                grew = true;
            }
            if p[a] > hi[a] + 1e-9 {
                hi[a] = p[a];
                grew = true;
            }
        }
    }
    if grew {
        let lo = snap2(lo);
        if lo != o {
            plan.origin = Some(lo);
        }
        plan.size = [snap(hi[0] - lo[0]), snap(hi[1] - lo[1])];
    }
}

/// The plan `op` makes of `plan` (none yet: a new plan of `map`, its frame
/// from `sketch`'s corners), and the mark it edited.
pub fn apply(plan: Option<&Plan>, map: &str, sketch: Option<[[f64; 2]; 4]>, op: &Op) -> Result<(Plan, String), String> {
    let mut next = match plan {
        Some(p) => p.clone(),
        None => {
            let Op::Add { points, .. } = op else {
                return Err("the draft has no marks yet".to_owned());
            };
            let (origin, size) = first_frame(sketch, &snap_all(points));
            Plan {
                map: map.to_owned(),
                origin: Some(origin),
                size,
                symmetry: None,
                note: None,
                regions: Vec::new(),
                paths: Vec::new(),
                points: Vec::new(),
                references: None,
            }
        }
    };
    let find = |p: &Plan, id: &str| p.mark(id).map(|(s, _)| s).ok_or_else(|| format!("no mark {id:?} in the draft"));
    let id = match op {
        Op::Add { section, tip, points, id } => {
            let tip = tip_of(tip)?;
            let points = checked(*section, points)?;
            let id = match id {
                Some(id) => {
                    plan_gen::plan::word(id, "id").map_err(|e| e.to_string())?;
                    if next.mark(id).is_some() {
                        return Err(format!("id: the draft has a mark {id:?} already"));
                    }
                    id.clone()
                }
                None => fresh_id(&next, &tip),
            };
            let mut m = Mark {
                id: id.clone(),
                tip,
                note: None,
                outline: None,
                points: None,
                at: None,
                height: None,
                bottom: None,
                width: None,
                brush: None,
                group: None,
                faces: Default::default(),
                rest: Default::default(),
            };
            set_points(*section, &mut m, points);
            sizes(*section, &mut m, false);
            next.section_mut(*section).push(m);
            id
        }
        Op::Move { id, handle, to } => {
            let section = find(&next, id.as_str())?;
            let m = next.section_mut(section).iter_mut().find(|m| m.id == *id).expect("found");
            let mut points = points_of(section, m);
            let Some(p) = points.get_mut(*handle) else {
                return Err(format!("{id} has {} handles; no handle {handle}", points_of(section, m).len()));
            };
            *p = *to;
            let points = checked(section, &points).map_err(|e| format!("{id}: {e}"))?;
            set_points(section, m, points);
            id.clone()
        }
        Op::Tip { id, tip } => {
            let section = find(&next, id.as_str())?;
            let tip = tip_of(tip)?;
            let m = next.section_mut(section).iter_mut().find(|m| m.id == *id).expect("found");
            if m.tip != tip {
                m.tip = tip;
                sizes(section, m, true);
            }
            id.clone()
        }
        Op::Remove { id } => {
            let section = find(&next, id.as_str())?;
            next.section_mut(section).retain(|m| m.id != *id);
            if let Some(r) = next.references.as_mut() {
                r.by_mark.remove(id);
            }
            id.clone()
        }
    };
    fit_frame(&mut next);
    Ok((next, id))
}

fn snap_all(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    points.iter().copied().map(snap2).collect()
}

/// A press that moves the pointer less than this is a click, pixels.
pub const DRAG_START: f32 = 4.0;

/// A gesture of the Plan tool under way.
#[derive(Clone, Debug, PartialEq)]
pub enum Drag {
    /// Pressed on the ground with the Region tool, not moved far yet.
    Pending { from: [f64; 2], screen: [f32; 2] },
    /// A region's rectangle being dragged out.
    Rect { from: [f64; 2], to: [f64; 2] },
    /// A mark's handle being carried.
    Handle { id: String, handle: usize, from: [f64; 2], to: [f64; 2] },
}

/// The two-point scale being picked on the sketch: the points clicked, and
/// the world units between them.
#[derive(Clone, Debug, PartialEq)]
pub struct ScalePick {
    pub points: Vec<[f64; 2]>,
    pub length: f32,
}

/// The Plan tool's state.
#[derive(Clone, Debug)]
pub struct Tool {
    /// What a gesture draws; none while the tool is off.
    pub kind: Option<Section>,
    /// The tip each kind's new marks take (regions, paths, points).
    pub tips: [String; 3],
    /// The mark picked: its handles are the accent and Delete removes it.
    pub picked: Option<String>,
    pub drag: Option<Drag>,
    /// A path's points so far.
    pub path: Vec<[f64; 2]>,
    pub scale: Option<ScalePick>,
}

impl Default for Tool {
    fn default() -> Self {
        Self {
            kind: None,
            tips: ["cover".into(), "footpath".into(), "sniper-perch".into()],
            picked: None,
            drag: None,
            path: Vec::new(),
            scale: None,
        }
    }
}

impl Tool {
    /// Whether the tool takes the World's pointer.
    pub fn active(&self) -> bool {
        self.kind.is_some() || self.scale.is_some()
    }

    /// The tip new marks of `s` take.
    pub fn tip(&self, s: Section) -> &str {
        &self.tips[slot(s)]
    }

    pub fn set_tip(&mut self, s: Section, tip: &str) {
        self.tips[slot(s)] = tip.to_owned();
    }

    /// What the tool asks of the pointer now, one line.
    pub fn hint(&self) -> Option<String> {
        if let Some(s) = &self.scale {
            return Some(match s.points.len() {
                0 => "Click the first of two points a known length apart".to_owned(),
                1 => "Click the second point".to_owned(),
                _ => "Give the length between the points and apply".to_owned(),
            });
        }
        Some(match self.kind? {
            Section::Regions => "Drag a rectangle on the ground; drag a handle to move it".to_owned(),
            Section::Paths if self.path.is_empty() => "Click the path's points; double-click or Enter ends it".to_owned(),
            Section::Paths => format!("{} points; double-click or Enter ends the path", self.path.len()),
            Section::Points => "Click to drop a point".to_owned(),
        })
    }
}

/// One row of the bench's mark list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub section: Section,
    pub tip: String,
    pub status: Status,
}

/// The marks of `plan` as the bench lists them.
pub fn rows(plan: &Plan) -> Vec<Row> {
    plan.marks()
        .map(|(s, m)| Row { id: m.id.clone(), section: s, tip: m.tip.clone(), status: status(s, &m.tip) })
        .collect()
}

/// The calibration a new sketch of `size` pixels starts with: its bottom
/// edge [`DEFAULT_UNITS_PER_PIXEL`] world units a pixel, centred on the
/// world's origin. The bench's two-point scale sets the real one.
pub fn first_calibration(size: [u32; 2]) -> Result<Calibration, String> {
    let [w, h] = size;
    let (from, to) = if w > 1 {
        ([0, h - 1], [w - 1, h - 1])
    } else if h > 1 {
        ([0, 0], [0, h - 1])
    } else {
        return Err("a picture of one pixel has no scale".to_owned());
    };
    let pixels = f64::from((to[0] - from[0]).max(to[1] - from[1]));
    let origin = [snap(-f64::from(w) * DEFAULT_UNITS_PER_PIXEL / 2.0), snap(-f64::from(h) * DEFAULT_UNITS_PER_PIXEL / 2.0)];
    Ok(Calibration { scale: Scale { from, to, is: snap(pixels * DEFAULT_UNITS_PER_PIXEL) }, origin, turn: 0 })
}

/// The calibration that makes world points `a` and `b` of the sketch as it
/// is (`cal` over a picture of `t`) `length` world units apart: the pixels
/// under them, the origin and the turn kept.
pub fn scaled(cal: &Calibration, t: &plan_gen::sketch::Transform, a: [f64; 2], b: [f64; 2], length: f64) -> Calibration {
    let pixel = |w: [f64; 2]| {
        let p = t.to_pixel(w);
        [
            (p[0].floor().max(0.0) as u32).min(t.size[0] - 1),
            (p[1].floor().max(0.0) as u32).min(t.size[1] - 1),
        ]
    };
    Calibration { scale: Scale { from: pixel(a), to: pixel(b), is: length }, origin: cal.origin, turn: cal.turn }
}

impl Plans {
    /// Applies `op` to draft `index`'s marks and stages the plan it makes:
    /// an edit by `by`. The mark it edited.
    pub fn mark(&mut self, index: usize, op: &Op, by: Lineage) -> Result<String, RpcError> {
        let d = &self.drafts[index];
        let sketch = d.underlay.as_ref().map(|u| u.transform.corners());
        let (plan, id) = apply(d.plan.as_ref(), &d.map, sketch, op).map_err(|e| err(code::INVALID_PARAMS, e))?;
        self.draft_set(index, plan, by)?;
        if matches!(op, Op::Remove { .. }) {
            if self.tool.picked.as_deref() == Some(id.as_str()) {
                self.tool.picked = None;
            }
        } else {
            self.tool.picked = Some(id.clone());
        }
        Ok(id)
    }
}

impl DeskMut<'_> {
    /// A gesture's op on the open block-out's draft, drawn by hand. The
    /// mark it edited.
    pub(crate) fn plan_gesture(&mut self, op: &Op) -> Result<String, String> {
        let i = self.plan.draft_index(self.blockout.map(), None).map_err(|e| e.message)?;
        self.plan.mark(i, op, Lineage::Hand).map_err(|e| e.message)
    }

    /// [`Self::plan_gesture`], its refusal shown.
    pub(crate) fn plan_gesture_shown(&mut self, op: &Op) {
        if let Err(e) = self.plan_gesture(op) {
            self.error(format!("plan: {e}"));
        }
    }

    /// The Region tool's drag let go between `a` and `b`.
    pub(crate) fn plan_draw_rect(&mut self, a: [f64; 2], b: [f64; 2]) -> Result<String, String> {
        let tip = self.plan.tool.tip(Section::Regions).to_owned();
        self.plan_gesture(&Op::rect(&tip, a, b))
    }

    /// The Path tool's points, ended.
    pub(crate) fn plan_draw_path(&mut self, points: &[[f64; 2]]) -> Result<String, String> {
        let tip = self.plan.tool.tip(Section::Paths).to_owned();
        self.plan_gesture(&Op::path(&tip, points))
    }

    /// The Point tool's click at `at`.
    pub(crate) fn plan_draw_point(&mut self, at: [f64; 2]) -> Result<String, String> {
        let tip = self.plan.tool.tip(Section::Points).to_owned();
        self.plan_gesture(&Op::point(&tip, at))
    }

    /// A handle of mark `id` let go at `to`.
    pub(crate) fn plan_drop_handle(&mut self, id: &str, handle: usize, to: [f64; 2]) -> Result<String, String> {
        self.plan_gesture(&Op::Move { id: id.to_owned(), handle, to })
    }

    /// The path under way, ended: a path of its points when it has two.
    pub(crate) fn plan_end_path(&mut self) {
        let points = std::mem::take(&mut self.plan.tool.path);
        if points.len() >= 2
            && let Err(e) = self.plan_draw_path(&points)
        {
            self.error(format!("plan: {e}"));
        }
    }
}

// The App's side.

impl App {
    /// Turns the Plan tool to `kind` (none: off). On, it takes the World's
    /// pointer from the brush tools, brings the camera straight down over
    /// the ground and the Plan bench forward.
    pub fn plan_tool(&mut self, kind: Option<Section>) {
        let t = &mut self.plan.tool;
        t.kind = kind;
        t.drag = None;
        t.path.clear();
        if kind.is_none() {
            return;
        }
        self.plan.show = true;
        self.blockout.selected = None;
        self.blockout.drag = None;
        let camera = self.session.camera_mut();
        camera.yaw = -std::f32::consts::FRAC_PI_2;
        camera.pitch = 1.5;
        camera.exact = None;
        self.plan_open_bench();
    }

    /// The browser has the plan in the Block-out pane alone, which is there
    /// already.
    #[cfg(not(feature = "native"))]
    pub fn plan_open_bench(&mut self) {}

    /// Brings the open block-out's Plan bench forward.
    #[cfg(feature = "native")]
    pub fn plan_open_bench(&mut self) {
        use super::frame::{Link, Scope};
        let Some(map) = self.blockout.map().map(str::to_owned) else { return };
        let address = address(&map);
        if self.frame.chain.current().map(|l| &l.address) == Some(&address) {
            return;
        }
        let scope = super::places::here_map(self).map_or(Scope::Everywhere, Scope::Level);
        let from = self.scenario_link();
        self.frame.chain.restore(from);
        self.frame.chain.hop(Link { address, lens: "primary".into(), selection: None, scope });
    }

    /// Whether Undo and Redo step the draft's marks: block-out mode with
    /// the Plan tool on or the Plan bench in front, and a draft to step.
    pub fn plan_takes_undo(&self) -> bool {
        let Some(map) = self.blockout.map().filter(|_| self.blockout.on) else { return false };
        #[cfg(feature = "native")]
        let front = self.frame.chain.current().is_some_and(|l| l.address == address(map));
        #[cfg(not(feature = "native"))]
        let front = false;
        (self.plan.tool.active() || front) && self.plan.draft_of(map).is_some()
    }

    /// Whether the open block-out's draft has a step to take back, or to
    /// make again.
    #[cfg(not(feature = "native"))]
    pub(super) fn plan_can_step(&self, undo: bool) -> bool {
        let draft = self.blockout.map().and_then(|map| self.plan.draft_of(map));
        draft.is_some_and(|d| !(if undo { &d.undo } else { &d.redo }).is_empty())
    }

    /// One step of the open block-out's draft marks, by hand.
    pub fn plan_undo_redo(&mut self, undo: bool) {
        let Ok(i) = self.plan_draft_index(None) else { return };
        self.plan.tool.drag = None;
        if self.plan.draft_step(i, undo, Lineage::Hand) {
            let marks = self.plan.drafts[i].plan.as_ref().map_or(0, |p| p.marks().count());
            if let Some(p) = self.plan.tool.picked.clone()
                && self.plan.drafts[i].plan.as_ref().is_none_or(|plan| plan.mark(&p).is_none())
            {
                self.plan.tool.picked = None;
            }
            self.info(format!("{} the plan's marks ({marks} now)", if undo { "undid" } else { "redid" }));
        } else {
            self.info(if undo { "nothing to undo" } else { "nothing to redo" });
        }
    }

    /// Imports the picture at `path` as the open block-out's sketch, at
    /// [`first_calibration`]: drawn by hand.
    pub fn plan_import_sketch(&mut self, path: &Path) -> Result<(), String> {
        let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (size, _) = decode(&bytes)?;
        let cal = first_calibration(size)?;
        let i = self.plan_draft_index(None).map_err(|e| e.message)?;
        self.plan_underlay(i, Some(path), cal, Lineage::Hand).map_err(|e| e.message)
    }

    /// Starts picking the two-point scale on the sketch.
    pub fn plan_scale_start(&mut self) {
        let length = self.plan.tool.scale.as_ref().map_or(1.0, |s| s.length);
        self.plan.tool.scale = Some(ScalePick { points: Vec::new(), length });
        self.plan.tool.drag = None;
    }

    /// The two picked points `length` world units apart: the sketch's
    /// scale, by hand. The pick ends.
    pub fn plan_scale_apply(&mut self) -> Result<(), String> {
        let pick = self.plan.tool.scale.clone().ok_or("no scale is being picked")?;
        let [a, b] = <[[f64; 2]; 2]>::try_from(pick.points).map_err(|_| "click two points on the sketch first")?;
        let i = self.plan_draft_index(None).map_err(|e| e.message)?;
        let u = self.plan.drafts[i].underlay.as_ref().ok_or("the draft has no sketch; import one first")?;
        let cal = scaled(&u.calibration, &u.transform, a, b, f64::from(pick.length));
        self.plan_underlay(i, None, cal, Lineage::Hand).map_err(|e| e.message)?;
        self.plan.tool.scale = None;
        Ok(())
    }

    /// Generates a proposal from the open block-out's draft.
    pub fn plan_bench_generate(&mut self) -> Result<u64, String> {
        let i = self.plan_draft_index(None).map_err(|e| e.message)?;
        let id = self.plan.drafts[i].id;
        self.plan_generate(0, None, Some(id)).map_err(|e| e.message)
    }

    /// What the Plan bench of `map` shows.
    pub fn plan_bench(&self, map: &str) -> Bench {
        let d = self.plan.draft_of(map);
        // One made from the level's own plan has no draft, and is on the
        // picture until it is taken or left.
        let shown = |g: &&super::blockout_plan::Generated| {
            g.map == map
                && match &g.draft {
                    Some(from) => d.is_some_and(|d| d.id == from.draft),
                    None => g.state == super::blockout_plan::State::Ready,
                }
        };
        let proposal = self.plan.result(None).filter(shown).map(|g| {
            match &g.outcome {
                Err(why) => Proposal { id: g.id, state: g.state.name(), line: format!("Refused: {why}"), ready: false },
                Ok(p) => {
                    let r = &p.receipt;
                    let n = |s: plan_gen::Status| r.of(s).count();
                    Proposal {
                        id: g.id,
                        state: g.state.name(),
                        line: format!(
                            "{} brushes change, {} unsupported, {} unread, {} conflicts",
                            r.changed.len(),
                            n(plan_gen::Status::Unsupported),
                            n(plan_gen::Status::Unread),
                            n(plan_gen::Status::Conflict)
                        ),
                        ready: g.state == super::blockout_plan::State::Ready,
                    }
                }
            }
        });
        let generate_off = match d {
            None => Some("Draw a mark first"),
            Some(d) if d.plan.as_ref().is_none_or(|p| p.marks().count() == 0) => Some("Draw a mark first"),
            Some(d) if !d.cleared() => Some("The owner approves the agent's read first"),
            _ => None,
        };
        Bench {
            map: map.to_owned(),
            lineage: d.map(|d| d.lineage),
            approved: d.is_some_and(|d| d.lineage == Lineage::Agent && d.cleared()),
            sketch: d.and_then(|d| d.underlay.as_ref()).map(|u| (u.transform.size, u.transform.units_per_pixel)),
            rows: d.and_then(|d| d.plan.as_ref()).map(rows).unwrap_or_default(),
            tool: self.plan.tool.clone(),
            undo: d.map_or((0, 0), |d| (d.undo.len(), d.redo.len())),
            proposal,
            generate_off,
        }
    }
}

/// The latest proposal of the bench's draft.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub id: u64,
    pub state: &'static str,
    /// What it changes, one line.
    pub line: String,
    /// Accept may take it.
    pub ready: bool,
}

/// What the Plan bench shows (`ui/screens/world/blockout/plan.rs` draws it).
#[derive(Clone, Debug)]
pub struct Bench {
    pub map: String,
    /// None before the package has a draft.
    pub lineage: Option<Lineage>,
    /// An agent's read the owner approved as it is now.
    pub approved: bool,
    /// The sketch's size, pixels, and its world units a pixel.
    pub sketch: Option<([u32; 2], f64)>,
    pub rows: Vec<Row>,
    pub tool: Tool,
    /// The draft's Undo and Redo steps.
    pub undo: (usize, usize),
    pub proposal: Option<Proposal>,
    /// Why Generate is off, if it is.
    pub generate_off: Option<&'static str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Plan {
        Plan::parse("map: yard\norigin: [-10, -10]\nsize: [20, 20]\n").unwrap()
    }

    #[test]
    fn a_rectangle_is_a_region_of_four_corners_on_the_hundredths() {
        let (p, id) = apply(Some(&plan()), "yard", None, &Op::rect("cover", [2.004, 3.0], [-1.0, 1.236])).unwrap();
        assert_eq!(id, "cover-1");
        assert_eq!(p.regions[0].outline, Some(vec![[-1.0, 1.24], [2.0, 1.24], [2.0, 3.0], [-1.0, 3.0]]));
        assert_eq!(p.regions[0].height, Some(0.9), "a cover gets the study's height to generate");
        let (p2, _) = apply(Some(&p), "yard", None, &Op::Tip { id: "cover-1".into(), tip: "high-ground".into() }).unwrap();
        assert_eq!(p2.regions[0].height, Some(0.9), "a height it has is kept");
        // Each point lands on the plan's hundredths: the generator reads it.
        let frame = p.frame().unwrap();
        assert!(p.regions[0].geometry(Section::Regions, frame).is_ok());
        let (p, id) = apply(Some(&p), "yard", None, &Op::rect("cover", [0.0, 0.0], [1.0, 1.0])).unwrap();
        assert_eq!((id, p.regions.len()), ("cover-2".to_owned(), 2));
    }

    #[test]
    fn a_flat_rectangle_or_a_repeated_point_is_refused() {
        assert!(apply(Some(&plan()), "yard", None, &Op::rect("cover", [1.0, 1.0], [1.0, 4.0])).unwrap_err().contains("area"));
        assert!(apply(Some(&plan()), "yard", None, &Op::path("road", &[[1.0, 1.0], [1.001, 1.0]])).unwrap_err().contains("twice"));
        assert!(apply(Some(&plan()), "yard", None, &Op::path("road", &[[1.0, 1.0]])).is_err());
        assert!(apply(Some(&plan()), "yard", None, &Op::point(" ", [1.0, 1.0])).unwrap_err().starts_with("tip"));
    }

    #[test]
    fn a_handle_moves_onto_the_hundredths_and_the_frame_grows_to_hold_it() {
        let (p, id) = apply(Some(&plan()), "yard", None, &Op::path("footpath", &[[0.0, 0.0], [4.0, 0.0]])).unwrap();
        let (p, _) = apply(Some(&p), "yard", None, &Op::Move { id: id.clone(), handle: 1, to: [12.3456, -0.004] }).unwrap();
        assert_eq!(p.paths[0].points, Some(vec![[0.0, 0.0], [12.35, 0.0]]));
        assert_eq!((p.origin, p.size), (Some([-10.0, -10.0]), [22.35, 20.0]));
        assert!(apply(Some(&p), "yard", None, &Op::Move { id: id.clone(), handle: 2, to: [0.0, 1.0] }).is_err());
        assert!(apply(Some(&p), "yard", None, &Op::Move { id, handle: 1, to: [0.0, 0.0] }).unwrap_err().contains("twice"));
    }

    #[test]
    fn a_first_mark_makes_a_plan_framed_by_the_sketch_or_the_mark() {
        let (p, _) = apply(None, "yard", None, &Op::point("choke", [1.0, 2.0])).unwrap();
        assert_eq!((p.map.as_str(), p.origin, p.size), ("yard", Some([-7.0, -6.0]), [16.0, 16.0]));
        let sketch = [[-5.0, 5.0], [5.0, 5.0], [5.0, -5.0], [-5.0, -5.0]];
        let (p, _) = apply(None, "yard", Some(sketch), &Op::point("choke", [1.0, 2.0])).unwrap();
        assert_eq!((p.origin, p.size), (Some([-5.0, -5.0]), [10.0, 10.0]));
        assert!(apply(None, "yard", None, &Op::Remove { id: "x".into() }).is_err());
    }

    #[test]
    fn removing_a_mark_drops_its_references_and_a_tip_is_set_in_place() {
        let (p, id) = apply(Some(&plan()), "yard", None, &Op::point("choke", [1.0, 2.0])).unwrap();
        let (p, _) = apply(Some(&p), "yard", None, &Op::Tip { id: id.clone(), tip: "teleporter".into() }).unwrap();
        assert_eq!(p.points[0].tip, "teleporter");
        let mut with_refs = p.clone();
        with_refs.references = Some(plan_gen::References {
            index: "0".repeat(64),
            cards: vec!["a".into()],
            by_mark: [(id.clone(), vec!["a".to_owned()])].into(),
        });
        let (p, _) = apply(Some(&with_refs), "yard", None, &Op::Remove { id: id.clone() }).unwrap();
        assert!(p.points.is_empty());
        assert!(p.references.unwrap().by_mark.is_empty());
        assert!(apply(Some(&plan()), "yard", None, &Op::Remove { id }).is_err());
    }

    #[test]
    fn a_new_sketch_is_calibrated_and_two_points_rescale_it() {
        let cal = first_calibration([200, 100]).unwrap();
        let t = cal.transform([200, 100]).unwrap();
        assert!((t.units_per_pixel - DEFAULT_UNITS_PER_PIXEL).abs() < 1e-9);
        assert!(first_calibration([1, 1]).is_err());
        // Two points 100 pixels apart along the bottom row, said to be 20
        // world units: a fifth of a world unit a pixel.
        let a = t.to_world([10.5, 99.5]);
        let b = t.to_world([110.5, 99.5]);
        let again = scaled(&cal, &t, a, b, 20.0);
        assert_eq!((again.scale.from, again.scale.to), ([10, 99], [110, 99]));
        assert!((again.transform([200, 100]).unwrap().units_per_pixel - 0.2).abs() < 1e-9);
        assert_eq!((again.origin, again.turn), (cal.origin, cal.turn));
    }
}
