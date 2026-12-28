//! The handles on what a tool of Ground did last
//! (docs/apps/studio/ground.md, "Handles"): where each is, and what the step
//! is once one was dragged. A handle changes the step it is on, so however
//! often one is dragged Undo takes it all back at once.

use std::borrow::Cow;

use ground_edit::brush::{MAX_BY, MAX_LEAN};
use ground_edit::{Area, Brush, Edit, Ground, Op, Stroke};
use scenario_edit::geometry::Vec3;

use super::stand::Stood;
use super::{Gesture, Holding, ShapeTool, TerrainTool, caves};
use crate::viewport::desk::DeskMut;

/// Shift turns by this much at a time, in degrees.
const NOTCH: f32 = 15.0;
/// How far from the line of a cut the arrow of its height is.
const ASIDE: f32 = 2.0;

/// What a handle changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// The place of an end of a line.
    Start,
    End,
    /// The height of an end of a ramp.
    StartUp,
    EndUp,
    /// The place of all of it.
    Place,
    /// Which way it is turned.
    Turn,
    /// How far up or down it goes, or how high a cave is.
    Up,
    /// How wide a cave is, and how far under the ground.
    Wide,
    Deep,
    /// The size of its chamber.
    Room,
    /// A point of its path between its ends, counted from its opening.
    Point(u8),
}

impl Which {
    /// All but the points, which there may be any number of.
    pub const ALL: [Which; 10] = [
        Which::Start,
        Which::End,
        Which::StartUp,
        Which::EndUp,
        Which::Place,
        Which::Turn,
        Which::Up,
        Which::Wide,
        Which::Deep,
        Which::Room,
    ];

    pub fn id(self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Which::Start => "start",
            Which::End => "end",
            Which::StartUp => "start_height",
            Which::EndUp => "end_height",
            Which::Place => "place",
            Which::Turn => "turn",
            Which::Up => "height",
            Which::Wide => "width",
            Which::Deep => "depth",
            Which::Room => "room",
            Which::Point(n) => return Cow::Owned(format!("point_{n}")),
        })
    }

    pub fn from_id(id: &str) -> Option<Which> {
        let point = || id.strip_prefix("point_")?.parse().ok().map(Which::Point);
        Self::ALL.into_iter().find(|w| w.id() == id).or_else(point)
    }

    /// Whether it goes straight up and down: an arrow. The others go over the
    /// level.
    pub const fn upright(self) -> bool {
        matches!(self, Which::StartUp | Which::EndUp | Which::Up | Which::Deep)
    }
}

/// A handle, and where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    pub which: Which,
    pub at: Vec3,
}

/// How far up for each unit east and north ground goes that is `angle`
/// degrees steep and rises towards `way`.
pub(super) fn lean_of(angle: f32, way: f32) -> [f32; 2] {
    let up = angle.clamp(0.0, 89.0).to_radians().tan().min(MAX_LEAN);
    let (sin, cos) = way.to_radians().sin_cos();
    [up * cos, up * sin]
}

/// The degrees of [`lean_of`].
pub(super) fn angle_of(lean: [f32; 2]) -> (f32, f32) {
    let up = lean[0].hypot(lean[1]);
    let way = if up > 1e-4 { lean[1].atan2(lean[0]).to_degrees() } else { 0.0 };
    (up.atan().to_degrees(), way)
}

/// Where the slope a flattening left is taken hold of: on its rim, the way
/// it rises.
fn rim(s: &Stroke, lean: [f32; 2]) -> [f32; 2] {
    let (sin, cos) = angle_of(lean).1.to_radians().sin_cos();
    let from = s.path[0];
    [from[0] + cos * s.radius, from[1] + sin * s.radius]
}

/// The handles on `op`, on `ground` as it left it. One that would be off the
/// sheet is not there.
pub(super) fn of(op: &Op, ground: &Ground) -> Vec<Grip> {
    let on = |which: Which, at: [f32; 2]| ground.at_place(at).map(|p| Grip { which, at: [at[0], at[1], p.z] });
    let out: Vec<Option<Grip>> = match op {
        Op::Ramp(r) => {
            let ends = [(r.path.first(), Which::Start, Which::StartUp), (r.path.last(), Which::End, Which::EndUp)];
            ends.into_iter().flat_map(|(p, place, up)| [place, up].map(|which| p.map(|p| Grip { which, at: *p }))).collect()
        }
        Op::Slice(s) => {
            let [a, b] = s.line;
            let (d, long) = ([b[0] - a[0], b[1] - a[1]], apart(a, b).max(f32::EPSILON));
            let aside = s.wall + ASIDE;
            let top = [(a[0] + b[0]) / 2.0 - d[1] / long * aside, (a[1] + b[1]) / 2.0 + d[0] / long * aside];
            vec![on(Which::Start, a), on(Which::End, b), on(Which::Up, top)]
        }
        Op::Mirror(m) => vec![on(Which::Start, m.line[0]), on(Which::End, m.line[1])],
        Op::Extrude(e) => {
            let at = middle(&e.outline);
            vec![on(Which::Place, at), on(Which::Up, at)]
        }
        Op::Stamp(s) => {
            let radius = match s.area {
                Area::Circle { radius, .. } => radius * s.scale,
                _ => 0.0,
            };
            let (sin, cos) = s.turn.to_radians().sin_cos();
            let out = [s.to[0] + cos * radius, s.to[1] + sin * radius];
            vec![on(Which::Place, s.to), on(Which::Turn, out).filter(|_| radius > 0.0)]
        }
        Op::Stroke(s) => match s.brush {
            Brush::Flatten { lean, .. } => {
                let at = rim(s, lean);
                vec![on(Which::Turn, at).filter(|_| lean != [0.0; 2]), on(Which::Up, at)]
            }
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    out.into_iter().flatten().collect()
}

pub(super) fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn middle(of: &[[f32; 2]]) -> [f32; 2] {
    let n = of.len().max(1) as f32;
    [0, 1].map(|a| of.iter().map(|p| p[a]).sum::<f32>() / n)
}

/// `to`, or with `snap` the nearest place to it on a line out of `from` that
/// runs by a whole number of [`NOTCH`]es.
pub(super) fn straight(from: [f32; 2], to: [f32; 2], snap: bool) -> [f32; 2] {
    let long = apart(from, to);
    if !snap || long == 0.0 {
        return to;
    }
    let way = notched((to[1] - from[1]).atan2(to[0] - from[0]).to_degrees()).to_radians();
    [from[0] + way.cos() * long, from[1] + way.sin() * long]
}

/// A height a person would write down: whole twentieths.
pub(super) fn even(z: f32) -> f32 {
    (z * 20.0).round() / 20.0
}

fn notched(degrees: f32) -> f32 {
    (degrees / NOTCH).round() * NOTCH
}

/// `degrees` between -180 and 180.
pub(super) fn half_turns(degrees: f32) -> f32 {
    let turned = degrees.rem_euclid(360.0);
    if turned > 180.0 { turned - 360.0 } else { turned }
}

/// `op` with the handle `which` dragged from `from` to `to`.
pub(super) fn moved(op: &Op, which: Which, from: Vec3, to: Vec3, snap: bool) -> Op {
    let by = [to[0] - from[0], to[1] - from[1]];
    let up = to[2] - from[2];
    let slid = |p: [f32; 2]| [p[0] + by[0], p[1] + by[1]];
    let end = |line: &mut [[f32; 2]; 2]| match which {
        Which::Start => line[0] = straight(line[1], slid(line[0]), snap),
        Which::End => line[1] = straight(line[0], slid(line[1]), snap),
        _ => {}
    };
    let mut op = op.clone();
    match &mut op {
        Op::Ramp(r) => {
            let last = r.path.len().saturating_sub(1);
            let (n, other) = if matches!(which, Which::Start | Which::StartUp) { (0, 1.min(last)) } else { (last, last.saturating_sub(1)) };
            if n == other {
                return op;
            }
            let over = [r.path[other][0], r.path[other][1]];
            let p = &mut r.path[n];
            if which.upright() {
                p[2] += up;
            } else {
                [p[0], p[1]] = straight(over, slid([p[0], p[1]]), snap);
            }
        }
        Op::Slice(s) if which == Which::Up => s.by = (s.by + up).clamp(-MAX_BY, MAX_BY),
        Op::Slice(s) => end(&mut s.line),
        Op::Mirror(m) => end(&mut m.line),
        Op::Extrude(e) if which == Which::Up => e.by = (e.by + up).clamp(-MAX_BY, MAX_BY),
        Op::Extrude(e) => e.outline.iter_mut().for_each(|p| *p = slid(*p)),
        Op::Stamp(s) if which == Which::Turn => {
            let way = |p: Vec3| (p[1] - s.to[1]).atan2(p[0] - s.to[0]).to_degrees();
            let turn = s.turn + way(to) - way(from);
            s.turn = half_turns(if snap { notched(turn) } else { turn });
        }
        Op::Stamp(s) => s.to = slid(s.to),
        Op::Water { level: Some(z) } => *z = even(*z + up),
        Op::Stroke(s) => {
            let from_middle = s.path[0];
            if let Brush::Flatten { lean, .. } = &mut s.brush {
                let (angle, way) = angle_of(*lean);
                *lean = if which == Which::Up {
                    let rise = lean[0].hypot(lean[1]) + up / s.radius;
                    // Past level it rises the other way.
                    let angle = rise.abs().atan().to_degrees();
                    let angle = if snap { (angle / 5.0).round() * 5.0 } else { angle };
                    lean_of(angle, if rise < 0.0 { way + 180.0 } else { way })
                } else {
                    let to = (to[1] - from_middle[1]).atan2(to[0] - from_middle[0]).to_degrees();
                    lean_of(angle, if snap { notched(to) } else { to })
                };
            }
        }
        _ => {}
    }
    op
}

/// What `op` comes to in a few words, beside the handle being dragged.
fn words(op: &Op, which: Which) -> Option<String> {
    let line = |a: [f32; 2], b: [f32; 2]| {
        let way = half_turns((b[1] - a[1]).atan2(b[0] - a[0]).to_degrees());
        Some(format!("{:.1} long, {way:.0}\u{b0}", apart(a, b)))
    };
    match op {
        Op::Ramp(r) => {
            let (a, b) = (r.path.first()?, r.path.last()?);
            let (long, rise) = (apart([a[0], a[1]], [b[0], b[1]]), b[2] - a[2]);
            Some(format!("{:.0}\u{b0}, {:.1} up over {long:.1}", rise.abs().atan2(long).to_degrees(), rise.abs()))
        }
        Op::Slice(s) if which == Which::Up => Some(format!("{:+.1}", s.by)),
        Op::Slice(s) => line(s.line[0], s.line[1]),
        Op::Mirror(m) => line(m.line[0], m.line[1]),
        Op::Extrude(e) if which == Which::Up => Some(format!("{:+.1}", e.by)),
        Op::Stamp(s) if which == Which::Turn => Some(format!("Turned {:.0}\u{b0}", s.turn)),
        Op::Stroke(Stroke { brush: Brush::Flatten { lean, .. }, .. }) => Some(format!("{:.0}\u{b0} steep", angle_of(*lean).0)),
        Op::Water { level: Some(z) } => Some(format!("Water at {z:.2}")),
        _ => None,
    }
}

impl TerrainTool {
    /// The last step, while the tool that made it is in hand and nothing is
    /// under way: what its handles change.
    fn last_op(&self) -> Option<&Op> {
        if self.holding != Holding::Shape || self.busy() {
            return None;
        }
        let sheet = self.sheet.as_ref()?;
        sheet.undo_name()?;
        let step = sheet.recipe().steps.last()?;
        let op = step.ops.first()?;
        let own = matches!(
            (self.tool, op),
            (ShapeTool::Ramp, Op::Ramp(_))
                | (ShapeTool::Slice, Op::Slice(_))
                | (ShapeTool::Mirror, Op::Mirror(_))
                | (ShapeTool::PullUp, Op::Extrude(_))
                | (ShapeTool::Copy, Op::Stamp(_))
                | (ShapeTool::Water, Op::Water { level: Some(_) })
                | (ShapeTool::Flatten, Op::Stroke(Stroke { brush: Brush::Flatten { .. }, .. }))
        );
        // With another half that goes by another rule there is no telling what
        // it would be.
        (own && self.on_both(vec![op.clone()]) == step.ops).then_some(op)
    }

    /// What a drag does now, or what the last step did while its handles
    /// show: the line, area or path the picture has.
    pub fn marked(&self) -> Option<&Op> {
        match &self.gesture {
            Some(_) => self.trial(),
            None => self.last_op(),
        }
    }

    /// The handles there are now.
    pub fn grips(&self) -> Vec<Grip> {
        let held = matches!(&self.gesture, None | Some(Gesture::Trial { grip: Some(_), .. }));
        if let (Some(cave), Some(sheet), true) = (self.cave(), &self.sheet, held) {
            return caves::grips(cave, sheet.ground());
        }
        let (Some(op), Some(sheet)) = (self.marked().filter(|_| held), &self.sheet) else { return Vec::new() };
        // Water is everywhere: its arrow is where it was pressed.
        if let (Op::Water { level: Some(z) }, Some(([x, y], _))) = (op, self.pressed) {
            return vec![Grip { which: Which::Up, at: [x, y, *z] }];
        }
        of(op, sheet.ground())
    }

    /// The handle being dragged, and what the step comes to.
    pub fn gripped(&self) -> Option<(Grip, String)> {
        let Some(Gesture::Trial { grip: Some((which, _)), ops, .. }) = &self.gesture else { return None };
        let words = match self.cave_says() {
            Some((words, _)) => words,
            None => words(ops.first()?, *which)?,
        };
        Some((self.grips().into_iter().find(|g| g.which == *which)?, words))
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl DeskMut<'_> {
    /// The handle `which` of the last step was taken at `from`: the step is
    /// done again as it is dragged. One of a cave dug before that is a step
    /// of its own.
    pub(crate) fn terrain_grip(&mut self, which: Which, from: Vec3) {
        let cave = self.terrain.cave().map(|c| (Op::Cave(c.clone()), self.terrain.dug_last(c)));
        let Some((op, again)) = cave.or_else(|| self.terrain.last_op().map(|op| (op.clone(), true))) else { return };
        if !again {
            self.terrain.gesture = Some(Gesture::Trial { from, grip: Some((which, op)), again, ops: Vec::new(), edit: Edit::default() });
            return;
        }
        let clock = self.session.step_clock();
        let ops = self.terrain.on_both(vec![op.clone()]);
        let Some(sheet) = self.terrain.sheet.as_mut() else { return };
        // What stands there is measured from the ground as it was, not from
        // the ground without the step.
        let was = Stood::on(sheet.ground());
        let half = super::halves::last_half(sheet);
        let undone = match sheet.undo(&clock) {
            Ok(change) => change.map(|c| c.blocks).unwrap_or_default(),
            Err(why) => return self.error(why),
        };
        match sheet.attempt(&ops) {
            Ok((edit, blocks)) => {
                self.terrain.gesture = Some(Gesture::Trial { from, grip: Some((which, op)), again, ops, edit });
                self.terrain.stood = Some(was);
                self.terrain.changed(&[undone, blocks].concat());
                self.terrain.copies.held = self.terrain_uncopy(half);
            }
            Err(why) => {
                let back = sheet.redo(&clock).err();
                self.error(back.unwrap_or(why));
            }
        }
    }

    /// Drags the handle `which` of the last step to `to`, as one move.
    pub(crate) fn terrain_adjust(&mut self, which: Which, to: Vec3) -> Result<(), String> {
        self.terrain_ready()?;
        let Some(grip) = self.terrain.grips().into_iter().find(|g| g.which == which) else {
            let have: Vec<Cow<'_, str>> = self.terrain.grips().iter().map(|g| g.which.id()).collect();
            return Err(match &have[..] {
                [] => "the last step has no handles: it takes one of flatten, ramp, slice, mirror, pull_up, copy, cave or water, with that tool in hand".to_owned(),
                _ => format!("there is no {} handle: there are {}", which.id(), have.join(", ")),
            });
        };
        self.terrain_grip(which, grip.at);
        self.terrain.held.smooth = false;
        self.terrain_drag(to);
        match self.terrain.said.clone() {
            Some(why) => {
                self.terrain_drop();
                Err(why)
            }
            None => {
                self.terrain_up();
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ground_edit::{Mirror, Ramp, Side, Slice, Stamp, Symmetry};

    fn slice() -> Op {
        Op::Slice(Slice { line: [[0.0, 0.0], [8.0, 0.0]], by: 2.0, wall: 0.5, reach: None })
    }

    #[test]
    fn a_line_s_ends_and_height_are_dragged_apart() {
        let ground = Ground::flat([-1, -1], [2, 2], 1.0).unwrap();
        let grips = of(&slice(), &ground);
        assert_eq!(grips.iter().map(|g| g.which.id()).collect::<Vec<_>>(), ["start", "end", "height"]);
        assert_eq!(grips[1].at, [8.0, 0.0, 1.0]);
        assert_eq!((grips[2].at[0], grips[2].at[1]), (4.0, 2.5), "on the side that moves");
        let Op::Slice(s) = moved(&slice(), Which::End, [8.0, 0.0, 1.0], [8.0, 1.0, 1.0], false) else { panic!() };
        assert_eq!((s.line, s.by), ([[0.0, 0.0], [8.0, 1.0]], 2.0));
        let Op::Slice(s) = moved(&slice(), Which::Up, [4.0, 2.5, 1.0], [4.0, 2.5, -2.0], false) else { panic!() };
        assert_eq!((s.line[1], s.by), ([8.0, 0.0], -1.0));
    }

    #[test]
    fn shift_keeps_a_line_to_every_fifteen_degrees() {
        assert_eq!(straight([0.0, 0.0], [8.0, 0.5], false), [8.0, 0.5]);
        let [x, y] = straight([0.0, 0.0], [8.0, 0.5], true);
        assert!(y.abs() < 1e-5 && (x - 8.0_f32.hypot(0.5)).abs() < 1e-4, "{x} {y}");
        let line = Op::Mirror(Mirror { line: [[0.0, -4.0], [0.0, 4.0]], symmetry: Symmetry::Mirror, seam: 0.0 });
        let Op::Mirror(m) = moved(&line, Which::End, [0.0, 4.0, 0.0], [0.4, 4.0, 0.0], true) else { panic!() };
        assert!(m.line[1][0].abs() < 1e-5, "{:?}", m.line);
    }

    #[test]
    fn a_copy_is_turned_by_its_rim_and_put_elsewhere_by_its_middle() {
        let copy = Op::Stamp(Stamp::new(Area::Circle { at: [0.0, 0.0], radius: 4.0 }, [10.0, 10.0], 1.0));
        let ground = Ground::flat([-1, -1], [2, 2], 0.0).unwrap();
        let rim = of(&copy, &ground)[1];
        assert_eq!((rim.which, rim.at), (Which::Turn, [14.0, 10.0, 0.0]));
        let Op::Stamp(s) = moved(&copy, Which::Turn, rim.at, [10.5, 14.0, 0.0], true) else { panic!() };
        assert_eq!((s.turn, s.to), (90.0, [10.0, 10.0]));
        let Op::Stamp(s) = moved(&copy, Which::Place, [10.0, 10.0, 0.0], [12.0, 9.0, 0.0], false) else { panic!() };
        assert_eq!((s.turn, s.to), (0.0, [12.0, 9.0]));
        assert_eq!((half_turns(270.0), half_turns(-190.0), half_turns(180.0)), (-90.0, 170.0, 180.0));
    }

    #[test]
    fn flat_ground_is_leaned_by_its_rim() {
        let brush = Brush::Flatten { to: Some(1.0), amount: 1.0, side: Side::Both, lean: [0.0; 2] };
        let flat = Op::Stroke(Stroke::new(brush, vec![[0.0, 0.0]], 4.0));
        let ground = Ground::flat([-1, -1], [2, 2], 1.0).unwrap();
        let level = of(&flat, &ground);
        assert_eq!(level.iter().map(|g| (g.which, g.at)).collect::<Vec<_>>(), [(Which::Up, [4.0, 0.0, 1.0])], "level ground faces no way");
        let leaned = moved(&flat, Which::Up, [4.0, 0.0, 1.0], [4.0, 0.0, 3.0], false);
        let lean = |op: &Op| match op {
            Op::Stroke(Stroke { brush: Brush::Flatten { lean, .. }, .. }) => angle_of(*lean),
            _ => panic!("{op:?}"),
        };
        assert!((lean(&leaned).0 - 0.5_f32.atan().to_degrees()).abs() < 1e-3 && lean(&leaned).1 == 0.0);
        assert_eq!(of(&leaned, &ground)[0].which, Which::Turn);
        let north = lean(&moved(&leaned, Which::Turn, [4.0, 0.0, 1.0], [0.3, 5.0, 1.0], true));
        assert!((north.1 - 90.0).abs() < 1e-3 && (north.0 - lean(&leaned).0).abs() < 1e-3, "{north:?}");
        let over = lean(&moved(&leaned, Which::Up, [4.0, 0.0, 3.0], [4.0, 0.0, -1.0], false));
        assert!((over.1.abs() - 180.0).abs() < 1e-3, "dragged past level: {over:?}");
        assert!(lean_of(89.0, 0.0)[0] <= MAX_LEAN);
    }

    #[test]
    fn the_foot_of_a_ramp_goes_without_its_top() {
        let ramp = Op::Ramp(Ramp { path: vec![[0.0, 0.0, 0.0], [10.0, 0.0, 4.0]], width: 3.0, soft: 1.0, side: Side::Both });
        let Op::Ramp(r) = moved(&ramp, Which::Start, [0.0; 3], [-2.0, 1.0, 0.0], false) else { panic!() };
        assert_eq!(r.path, [[-2.0, 1.0, 0.0], [10.0, 0.0, 4.0]]);
        let Op::Ramp(r) = moved(&ramp, Which::EndUp, [10.0, 0.0, 4.0], [10.0, 0.0, 6.5], false) else { panic!() };
        assert_eq!(r.path[1], [10.0, 0.0, 6.5]);
        assert_eq!(words(&ramp, Which::End).unwrap(), "22\u{b0}, 4.0 up over 10.0");
    }
}
