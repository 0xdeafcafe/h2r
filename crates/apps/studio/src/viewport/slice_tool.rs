//! The Slice tool on the picture (docs/apps/studio/whole-levels.md, "The
//! Slice tool"): the flat cut through what is selected, and its handles.
//!
//! ```text
//!        o  top: tilts it
//!   +----|----+
//!   |  <─o─>  o  an end: turns it
//!   +---------+  the arrow: moves it
//! ```
//!
//! What is before the cut is blue and what is behind it orange, as the pane
//! has them. G and R begin a run on it, X and Y stand it across that way, and
//! Return slices. Nothing of the map changes until then.

use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, Ui};
use geometry_edit::mesh_edit::ModalKind;
use scenario_edit::Session;
use scenario_edit::geometry::{Bounds, Camera, Vec3, add, dot, normalize, scale, sub};
use starter_map::placed::Plane;

use super::desk::Desk;
use super::gizmo_look::round_to;
use super::measure_tool::ends;
use super::stage::Stage;
use super::world_marks::Marks;
use super::{Over, Snap, ViewportView};
use crate::app::standing::Standing;
use crate::app::standing::blade::{Blade, Halves};
use crate::app::world_tool::WorldTool;
use crate::theme;
use crate::ui::kit::key_strip::{self, StripKey};
use crate::ui::kit::marks;
use crate::ui::kit::run::{self, Run, Takes, Went};
use crate::ui::kit::tokens as t;
use crate::ui::kit::words::thousands;

/// What is before the cut, and what is behind it.
pub(crate) const SIDES: [[f32; 4]; 2] = [[0.36, 0.59, 0.84, 1.0], [0.83, 0.57, 0.26, 1.0]];
/// The cut itself.
pub(crate) const CUT: [f32; 4] = [0.94, 0.78, 0.38, 1.0];
const TINT: f32 = 0.34;
/// What is not cut is this dark while the cut is in hand.
const SHADE: f32 = 0.55;
/// How far a tint is before the face it is on.
const LIFT: f32 = 0.03;
/// The cut reaches this much further than what it cuts.
const MARGIN: f32 = 0.06;
/// Half the arrow it is moved by, in points.
const ARROW: f32 = 46.0;
/// How near the pointer takes a line, in points.
const REACH: f32 = 7.0;
/// Degrees a turn goes for each point, where the ground cannot be seen.
const TURN_BY: f32 = 0.4;

/// What of it the pointer is on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Middle,
    /// The end that is this way along it: 1 or -1.
    End(f32),
    Top,
}

impl Part {
    fn does(self) -> &'static str {
        match self {
            Part::Middle => "Move",
            Part::End(_) => "Turn",
            Part::Top => "Tilt",
        }
    }
}

/// A handle that is dragged.
#[derive(Clone, Copy, Debug)]
struct Held {
    part: Part,
    before: Blade,
    from: [f32; 2],
}

/// What the hand is to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    Slice,
    Leave,
}

/// What the halves were worked out of.
type Of = (Plane, Vec<u32>, Vec<(u32, [u32; 4], usize)>);

/// What the tool keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct SliceInput {
    /// The tool is in hand: its hand says so each frame.
    pub(crate) on: bool,
    pub(crate) blade: Blade,
    /// What is selected, and which of it is cut.
    picked: Vec<u32>,
    ids: Vec<u32>,
    bounds: Option<Bounds>,
    /// It was stood across what is selected now.
    stood: bool,
    of: Option<Of>,
    halves: Halves,
    /// The faces of all else that stands there.
    others: Vec<[Vec3; 3]>,
    held: Option<Held>,
    hot: Option<Part>,
    run: Option<(Run, Blade)>,
    ask: Option<Ask>,
}

impl SliceInput {
    /// Takes what is selected now, and works out both sides of it when
    /// anything changed.
    pub(crate) fn follow(&mut self, standing: &Standing, session: &Session) {
        let picked: Vec<u32> = session.selected_stoods().map(|s| s.id).collect();
        if picked != self.picked {
            self.put_back();
            (self.picked, self.stood) = (picked, false);
        }
        let most = if self.blade.everything { self.picked.len() } else { 1 };
        self.ids = self.picked.iter().copied().take(most).collect();
        self.bounds = standing.box_of(session.stood(), &self.ids);
        let Some(bounds) = self.bounds else {
            (self.of, self.halves, self.others) = (None, Halves::default(), Vec::new());
            return;
        };
        if !std::mem::replace(&mut self.stood, true) {
            self.blade = self.blade.across(&bounds);
        }
        let plane = self.blade.plane(&bounds);
        let each = session.stood().iter().map(|s| {
            let [x, y, z] = s.position.map(f32::to_bits);
            (s.id, [x, y, z, s.yaw.to_bits()], Arc::as_ptr(&s.faces) as usize)
        });
        let of = (plane, self.ids.clone(), each.collect());
        if self.of.as_ref() != Some(&of) {
            self.halves = standing.halves(&self.ids, &plane);
            self.others = standing.others(&self.ids);
            self.of = Some(of);
        }
    }

    pub(crate) fn put_away(&mut self) {
        self.put_back();
        *self = Self { blade: Blade { moved: 0.0, ..self.blade }, ..Self::default() };
    }

    /// What would be cut, the last one picked first.
    pub(crate) fn ids(&self) -> &[u32] {
        &self.ids
    }

    pub(crate) fn picked(&self) -> usize {
        self.picked.len()
    }

    pub(crate) fn halves(&self) -> Option<&Halves> {
        self.bounds.map(|_| &self.halves)
    }

    pub(crate) fn plane(&self) -> Option<Plane> {
        Some(self.blade.plane(self.bounds.as_ref()?))
    }

    /// A handle is dragged or a run goes, which Escape puts back.
    pub(super) fn under_way(&self) -> bool {
        self.held.is_some() || self.run.is_some()
    }

    fn put_back(&mut self) {
        let before = self.held.take().map(|h| h.before);
        let before = before.or(self.run.take().map(|(_, before)| before));
        self.blade = before.unwrap_or(self.blade);
    }

    /// G or R was pressed: it follows the pointer, or a number.
    pub(crate) fn begin(&mut self, turns: bool) {
        if self.under_way() || self.bounds.is_none() {
            return;
        }
        let kind = if turns { ModalKind::Rotate } else { ModalKind::Move };
        self.run = Some((Run::new(kind, [0.0; 3], [0.0, 0.0, 1.0], None), self.blade));
    }

    /// `tool`'s key was pressed: G and R are for the cut while there is one.
    pub(crate) fn takes(&mut self, tool: WorldTool) -> bool {
        if !self.on || self.bounds.is_none() || !matches!(tool, WorldTool::Move | WorldTool::Rotate) {
            return false;
        }
        self.begin(tool == WorldTool::Rotate);
        true
    }

    /// X (0) or Y (1) was pressed.
    pub(crate) fn stand_across(&mut self, axis: usize) {
        if !self.under_way() {
            self.blade = self.blade.across_axis(axis);
        }
    }

    pub(crate) fn asks(&mut self, ask: Ask) {
        self.ask = Some(ask);
    }

    pub(crate) fn asked(&mut self) -> Option<Ask> {
        self.ask.take()
    }

    /// The four corners of what is drawn of it, from the low one at its end
    /// -1 on.
    fn corners(&self) -> Option<[Vec3; 4]> {
        let bounds = self.bounds.as_ref()?;
        let [low, high] = [bounds.min, bounds.max];
        let corners: [Vec3; 8] = std::array::from_fn(|i| std::array::from_fn(|k| if i >> k & 1 == 0 { low[k] } else { high[k] }));
        let [[left, right], [foot, top]] = self.blade.reach(bounds, &corners);
        let margin = MARGIN * (right - left).max(top - foot);
        let (middle, [along, up]) = (self.blade.middle(bounds), self.blade.sides());
        let at = |a: f32, b: f32| add(middle, add(scale(along, a), scale(up, b)));
        let (left, right, foot, top) = (left - margin, right + margin, foot - 0.25 * margin, top + margin);
        Some([at(left, foot), at(right, foot), at(right, top), at(left, top)])
    }

    /// Its sheet, where it meets the faces, and the two colours.
    pub(super) fn world(&self, desk: &Desk<'_>, marks: &mut Marks) {
        let Some([a, b, c, d]) = self.corners().filter(|_| self.on) else { return };
        let eye = desk.session.camera().eye();
        let nearer = |p: Vec3| add(p, scale(normalize(sub(eye, p)), LIFT));
        for face in &self.others {
            let [a, b, c] = face.map(nearer);
            marks.tri(a, b, c, [0.0, 0.0, 0.0, SHADE]);
        }
        for (tint, [r, g, blue, _]) in self.halves.tints.iter().zip(SIDES) {
            for face in tint {
                let [a, b, c] = face.map(nearer);
                marks.tri(a, b, c, [r, g, blue, TINT]);
            }
        }
        let [r, g, blue, _] = CUT;
        for [a, b] in &self.halves.lines {
            marks.line(nearer(*a), nearer(*b), CUT, 2.0);
        }
        marks.tri(a, b, c, [r, g, blue, 0.13]);
        marks.tri(a, c, d, [r, g, blue, 0.13]);
        marks.polyline(&[a, b, c, d], true, [r, g, blue, 0.9], 1.5);
    }
}

/// The handles on the picture, in points.
struct Handles {
    middle: [f32; 2],
    /// The two tips of the arrow.
    tips: [[f32; 2]; 2],
    end: Option<[f32; 2]>,
    top: Option<[f32; 2]>,
    /// The sides that turn it, each with the way it is, and the one that
    /// tilts it.
    edges: Vec<(Part, [[f32; 2]; 2])>,
}

/// How far `p` is from the line `a` to `b`.
fn off([x, y]: [f32; 2], [a, b]: [[f32; 2]; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let long = d[0] * d[0] + d[1] * d[1];
    let share = if long > 0.0 { (((x - a[0]) * d[0] + (y - a[1]) * d[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
    (x - a[0] - share * d[0]).hypot(y - a[1] - share * d[1])
}

impl Handles {
    fn at(&self, p: [f32; 2]) -> Option<Part> {
        let on = |at: Option<[f32; 2]>| at.is_some_and(|at| (p[0] - at[0]).hypot(p[1] - at[1]) <= 1.5 * REACH);
        if on(self.top) {
            return Some(Part::Top);
        }
        if on(self.end) {
            return Some(Part::End(1.0));
        }
        if off(p, self.tips) <= REACH {
            return Some(Part::Middle);
        }
        self.edges.iter().find(|(_, line)| off(p, *line) <= REACH).map(|(part, _)| *part)
    }
}

/// The picture the cut is on.
#[derive(Clone, Copy)]
struct Picture<'a> {
    camera: &'a Camera,
    origin: [f32; 2],
    size: [f32; 2],
}

impl Picture<'_> {
    fn aspect(&self) -> f32 {
        self.size[0] / self.size[1].max(1.0)
    }

    fn at(&self, p: Vec3) -> Option<[f32; 2]> {
        let at = self.camera.project(p, self.aspect())?;
        Some([0, 1].map(|i| self.origin[i] + at[i] * self.size[i]))
    }

    /// How many units of the level a point of the picture is, at `p`.
    fn per_point(&self, p: Vec3) -> f32 {
        run::seen(self.camera, p, self.size[1]).units_per_px
    }

    /// Where the pointer at `mouse` meets the flat through `p`.
    fn meets(&self, mouse: [f32; 2], p: Vec3, normal: Vec3) -> Option<Vec3> {
        let uv = [0, 1].map(|i| (mouse[i] - self.origin[i]) / self.size[i].max(1.0));
        self.camera.ray(uv[0], uv[1], self.aspect()).plane(p, normal)
    }

    /// How far a drag of `by` points goes along `way` from `at`. Seen from
    /// its end that is up and down the picture.
    fn along(&self, at: Vec3, way: Vec3, by: [f32; 2]) -> f32 {
        let each = self.per_point(at);
        let far = 100.0 * each;
        let seen = self.at(at).zip(self.at(add(at, scale(way, far))));
        let [x, y] = seen.map_or([0.0; 2], |(a, b)| [b[0] - a[0], b[1] - a[1]]);
        let long = x * x + y * y;
        if long < 400.0 {
            return -by[1] * each;
        }
        (by[0] * x + by[1] * y) / long * far
    }
}

/// Where a drag from `from` to `to` leaves the cut, by whole steps when the
/// picture snaps.
fn dragged(held: Held, bounds: &Bounds, picture: &Picture<'_>, to: [f32; 2], snap: &Snap) -> Blade {
    let before = held.before;
    let middle = before.middle(bounds);
    let whole = |turn: f32| if snap.angle { round_to(turn, snap.angle_step) } else { turn };
    match held.part {
        Part::Middle => {
            let by = [to[0] - held.from[0], to[1] - held.from[1]];
            moved_by(before, picture.along(middle, before.normal(), by), snap)
        }
        Part::End(side) => {
            let at = picture.meets(to, middle, [0.0, 0.0, 1.0]);
            let turn = at.and_then(|at| before.turn_to(bounds, at, side));
            turn.map_or(before, |turn| before.turned(whole(turn)))
        }
        Part::Top => {
            let [along, _] = before.sides();
            let tilt = picture.meets(to, middle, along).and_then(|at| before.tilt_to(bounds, at));
            tilt.map_or(before, |tilt| before.tilted(whole(tilt)))
        }
    }
}

fn moved_by(before: Blade, by: f32, snap: &Snap) -> Blade {
    let to = before.moved + by;
    Blade { moved: if snap.grid { round_to(to, snap.grid_step) } else { to }, ..before }
}

/// Where a run that began with the pointer at `from` has it.
fn followed(run: &Run, before: Blade, bounds: &Bounds, picture: &Picture<'_>, [from, to]: [[f32; 2]; 2], snap: &Snap) -> Blade {
    let turns = run.modal.kind == ModalKind::Rotate;
    if !run.modal.typed_text().is_empty() {
        let by = run.modal.typed().unwrap_or(0.0);
        return if turns { before.turned(before.turn + by) } else { Blade { moved: before.moved + by, ..before } };
    }
    if !turns {
        return dragged(Held { part: Part::Middle, before, from }, bounds, picture, to, snap);
    }
    let middle = before.middle(bounds);
    let way = |mouse| picture.meets(mouse, middle, [0.0, 0.0, 1.0]).and_then(|at| before.turn_to(bounds, at, 1.0));
    let by = match (way(from), way(to)) {
        (Some(a), Some(b)) => b - a,
        _ => (to[0] - from[0]) * TURN_BY,
    };
    let turn = before.turn + by;
    before.turned(if snap.angle { round_to(turn, snap.angle_step) } else { turn })
}

impl ViewportView {
    /// The cut's frame: its handles, its keys and what is said of it. Whether
    /// the pointer is on it, and whether it is dragged. `free` is a pointer
    /// on the picture and off every other handle.
    pub(super) fn slice_run(&mut self, ui: &Ui, stage: &dyn Stage, over: &Over<'_>, free: bool) -> (bool, bool) {
        let snap = self.snap_now(ui);
        let slice = &mut self.tools.slice;
        if !slice.on {
            return (false, false);
        }
        slice.follow(stage.desk().standing, stage.desk().session);
        let Some(bounds) = slice.bounds else {
            slice.hot = None;
            return (false, false);
        };
        let picture = Picture { camera: over.camera, origin: over.origin, size: over.size };
        let mouse = ui.io().mouse_pos();
        let was = slice.blade;
        let busy = slice.keys(ui, &bounds, &picture, mouse, &snap, free);
        if slice.blade != was {
            slice.follow(stage.desk().standing, stage.desk().session);
            crate::perf::keep_drawing("the cut");
        }
        let Some(handles) = slice.handles(&bounds, &picture) else { return (busy, busy) };
        let hot = if busy { slice.held.map(|h| h.part) } else { handles.at(mouse).filter(|_| free) };
        if hot != std::mem::replace(&mut slice.hot, hot) {
            crate::perf::keep_drawing("the handle under the pointer");
        }
        slice.draw(ui, over, &picture, &handles, &snap);
        (busy || hot.is_some(), busy)
    }
}

impl SliceInput {
    /// The run, the drag and Return. Whether either goes on.
    fn keys(&mut self, ui: &Ui, bounds: &Bounds, picture: &Picture<'_>, mouse: [f32; 2], snap: &Snap, free: bool) -> bool {
        if let Some((mut run, before)) = self.run.take() {
            let from = run.began(mouse);
            let takes = Takes { axes: 0, planes: false, amount: true, click: true };
            match run.keys(ui, takes) {
                Went::Kept => return true,
                Went::Back => {
                    self.blade = before;
                    return true;
                }
                Went::Over(ModalKind::Scale) => {}
                Went::Over(kind) => run.becomes(kind),
                Went::On => {}
            }
            self.blade = followed(&run, before, bounds, picture, [from, mouse], snap);
            self.run = Some((run, before));
            return true;
        }
        if let Some(held) = self.held {
            if ui.is_key_pressed_with_repeat(Key::Escape, false) {
                self.put_back();
                return true;
            }
            self.blade = dragged(held, bounds, picture, mouse, snap);
            if !ui.is_mouse_down(MouseButton::Left) {
                self.held = None;
            }
            return true;
        }
        if free && !ui.io().key_alt() && ui.is_mouse_clicked(MouseButton::Left)
            && let Some(part) = self.hot
        {
            self.held = Some(Held { part, before: self.blade, from: mouse });
            return true;
        }
        // Return is a field's while one is typed in, and a button's while
        // that has the keys.
        let own = !ui.io().want_text_input() && !ui.is_any_item_active() && (ui.is_window_focused() || free && !ui.is_any_item_focused());
        if own && [Key::Enter, Key::KeypadEnter].into_iter().any(|key| ui.is_key_pressed_with_repeat(key, false)) {
            self.asks(Ask::Slice);
        }
        false
    }

    fn handles(&self, bounds: &Bounds, picture: &Picture<'_>) -> Option<Handles> {
        let middle = self.blade.middle(bounds);
        let half = scale(self.blade.normal(), ARROW * picture.per_point(middle));
        let [a, b, c, d] = self.corners()?;
        let between = |p: Vec3, q: Vec3| scale(add(p, q), 0.5);
        let edges = [(Part::End(1.0), [b, c]), (Part::End(-1.0), [a, d]), (Part::Top, [c, d])];
        let seen = |line: [Vec3; 2]| {
            let [p, q] = ends(picture.camera, picture.aspect(), line)?;
            Some([p, q].map(|p| [0, 1].map(|i| picture.origin[i] + p[i] * picture.size[i])))
        };
        Some(Handles {
            middle: picture.at(middle)?,
            tips: [picture.at(add(middle, half))?, picture.at(sub(middle, half))?],
            end: picture.at(between(b, c)),
            top: picture.at(between(c, d)),
            edges: edges.into_iter().filter_map(|(part, line)| Some((part, seen(line)?))).collect(),
        })
    }

    fn draw(&self, ui: &Ui, over: &Over<'_>, picture: &Picture<'_>, handles: &Handles, snap: &Snap) {
        let marks = marks::Over::new(over.origin, over.size);
        let share = |p: [f32; 2]| [0, 1].map(|i| (p[i] - over.origin[i]) / over.size[i].max(1.0));
        let turning = self.run.as_ref().map(|(run, _)| run.modal.kind == ModalKind::Rotate);
        let hot = match turning {
            Some(true) => Some(Part::End(1.0)),
            Some(false) => Some(Part::Middle),
            None => self.hot,
        };
        for tip in handles.tips {
            marks.arrow(share(handles.middle), share(tip), CUT, hot == Some(Part::Middle));
        }
        marks.knob(share(handles.middle), t::MARK, hot == Some(Part::Middle));
        if let Some(end) = handles.end {
            marks.turner(ui, share(end), None, CUT, matches!(hot, Some(Part::End(_))));
        }
        if let Some(top) = handles.top {
            // What is said of it while it is pointed at stands there instead.
            let name = (hot != Some(Part::Top)).then(|| Part::Top.does());
            marks.turner(ui, share(top), name, CUT, hot == Some(Part::Top));
        }

        for (half, ink) in self.halves.sides.iter().zip(SIDES) {
            if half.solids == 0 {
                continue;
            }
            let Some(at) = picture.at(half.at) else { continue };
            // Clear of the handles, which are at the middle.
            let words = format!("{} faces", thousands(half.solids));
            marks.keyed(ui, [at[0], at[1] - 30.0], &words, ink);
        }
        self.say(ui, &marks, handles, hot, snap);

        let key = |cap: &'static str, word: &'static str, colour| StripKey { cap, word, lit: false, colour };
        let typed = self.run.as_ref().map_or("", |(run, _)| run.modal.typed_text());
        let (title, groups) = match turning {
            Some(turns) => {
                let number = StripKey { cap: if typed.is_empty() { "0-9" } else { typed }, word: "Exactly", lit: !typed.is_empty(), colour: None };
                (Some(if turns { "Turn" } else { "Move" }), vec![vec![number], vec![key("enter", "Keep", None), key("esc", "Put back", None)]])
            }
            None => (None, vec![
                vec![key("G", "Move", None), key("R", "Turn", None)],
                vec![key("X", "Across", Some(theme::AXES[0])), key("Y", "Along", Some(theme::AXES[1]))],
                vec![key("enter", "Slice", None)],
            ]),
        };
        key_strip::draw(ui, over.origin, over.size, title, &groups);
    }

    /// The number of what is dragged, or what a handle under the pointer
    /// does.
    fn say(&self, ui: &Ui, marks: &marks::Over, handles: &Handles, hot: Option<Part>, snap: &Snap) {
        let Some(part) = hot else { return };
        let at = match part {
            Part::Middle => handles.middle,
            Part::End(_) => handles.end.unwrap_or(handles.middle),
            Part::Top => handles.top.unwrap_or(handles.middle),
        };
        let words = if self.under_way() { self.number(part, snap) } else { part.does().to_owned() };
        marks.chip(ui, [at[0] + 14.0, at[1] - 34.0], &words, t::TEXT);
    }

    fn number(&self, part: Part, snap: &Snap) -> String {
        let is_typed = self.run.as_ref().is_some_and(|(run, _)| !run.modal.typed_text().is_empty());
        let step = if is_typed { None } else { stepped(part, snap) };
        let of = |number: String, unit: &str| match step {
            Some(step) => format!("{number}{unit}, snapped to {step}{unit}"),
            None => format!("{number}{unit}"),
        };
        match part {
            Part::Middle => format!("{:.2} units", self.blade.moved),
            Part::End(_) => of(format!("{:.0}", self.blade.turn), "\u{b0}"),
            Part::Top => of(format!("{:.0}", self.blade.tilt), "\u{b0}"),
        }
    }
}

/// The step a handle goes by, when it goes by one.
fn stepped(part: Part, snap: &Snap) -> Option<f32> {
    (part != Part::Middle && snap.angle).then_some(snap.angle_step)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [f32; 2] = [800.0, 600.0];

    fn hall() -> Bounds {
        Bounds { min: [0.0; 3], max: [4.0, 10.0, 3.0] }
    }

    fn free(angle: bool) -> Snap {
        Snap { grid: false, grid_step: 1.0, angle, angle_step: 15.0 }
    }

    /// It is looked at from above one corner.
    fn camera() -> Camera {
        Camera::frame(&hall())
    }

    fn tool() -> SliceInput {
        let blade = Blade::default().across(&hall());
        SliceInput { on: true, blade, bounds: Some(hall()), picked: vec![1], ids: vec![1], stood: true, ..SliceInput::default() }
    }

    #[test]
    fn a_drag_of_the_arrow_an_end_and_the_top_does_what_the_handle_shows() {
        let camera = camera();
        let picture = Picture { camera: &camera, origin: [10.0, 20.0], size: SIZE };
        let slice = tool();
        let handles = slice.handles(&hall(), &picture).unwrap();
        assert_eq!(handles.at(handles.middle), Some(Part::Middle));
        assert_eq!(handles.at(handles.end.unwrap()), Some(Part::End(1.0)));
        assert_eq!(handles.at(handles.top.unwrap()), Some(Part::Top));
        assert_eq!(handles.at([10.0, 20.0]), None);

        let held = |part, from| Held { part, before: slice.blade, from };
        let to = picture.at(add(slice.blade.middle(&hall()), [0.0, 1.0, 0.0])).unwrap();
        let went = dragged(held(Part::Middle, handles.middle), &hall(), &picture, to, &free(false));
        assert!((went.moved - 1.0).abs() < 0.25, "{went:?}");

        let to = picture.at(add(slice.blade.middle(&hall()), [-3.0, -3.0, 0.0])).unwrap();
        let went = dragged(held(Part::End(1.0), handles.end.unwrap()), &hall(), &picture, to, &free(true));
        assert_eq!((went.turn, went.moved), (135.0, 0.0));

        let to = picture.at(add(slice.blade.middle(&hall()), [0.0, -2.0, 2.0])).unwrap();
        let went = dragged(held(Part::Top, handles.top.unwrap()), &hall(), &picture, to, &free(true));
        assert_eq!((went.tilt, went.upright), (45.0, false));
    }

    #[test]
    fn escape_puts_back_what_goes_on_and_leaves_what_does_not() {
        let mut slice = tool();
        let was = slice.blade;
        slice.begin(false);
        assert!(slice.under_way());
        slice.blade.moved = 4.0;
        slice.stand_across(0);
        assert_eq!(slice.blade.turn, was.turn, "X waits until the run is over");
        slice.put_back();
        assert_eq!((slice.blade, slice.under_way()), (was, false));
        slice.stand_across(0);
        assert_eq!(slice.blade.turn, 0.0);
        slice.put_away();
        assert!(!slice.on && slice.ids().is_empty() && slice.plane().is_none());
        slice.begin(true);
        assert!(!slice.under_way(), "there is nothing to turn");
    }

    #[test]
    fn a_number_is_exact_and_adds_to_where_it_was() {
        let camera = camera();
        let picture = Picture { camera: &camera, origin: [0.0; 2], size: SIZE };
        let before = Blade { moved: 1.0, ..tool().blade };
        for (kind, want) in [(ModalKind::Move, (90.0, 13.5)), (ModalKind::Rotate, (102.5, 1.0))] {
            let mut run = Run::new(kind, [0.0; 3], [0.0, 0.0, 1.0], None);
            for c in "12.5".chars() {
                run.modal.type_char(c);
            }
            let got = followed(&run, before, &hall(), &picture, [[0.0; 2], [90.0, 40.0]], &free(true));
            assert_eq!((got.turn, got.moved), want);
        }
    }

    #[test]
    fn what_is_dragged_says_its_number_and_its_step() {
        let slice = tool();
        assert_eq!(slice.number(Part::End(1.0), &free(true)), "90\u{b0}, snapped to 15\u{b0}");
        assert_eq!(slice.number(Part::Top, &free(false)), "0\u{b0}");
        assert_eq!(slice.number(Part::Middle, &free(true)), "0.00 units");
    }
}
