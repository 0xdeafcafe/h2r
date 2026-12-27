//! Fitting (docs/tools/building-kit/building-pieces.md, "Fitting"): which modules
//! close a join, and where they stand.
//!
//! Two joins close when the edges of one run back along the edges of the
//! other: a wall's end section against the next wall's, not a line against
//! a line. A module stands upright, at an angle the style's levels use to
//! what it joins, and mirrored only when it may be. Each way is measured,
//! and the ones within the tolerances are ranked.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::geom::{QUARTERS, Transform, Vec2, Vec3, add, dot, length, normalize, scale, sub};
use crate::modules::{Across, Join, Module, ModuleId, Segment, Turn, same_angle};
use crate::pieces::{Library, Light};
use crate::role::Role;
use crate::style::Style;

/// How close two joins lie, best first.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grade {
    /// The corners are the same corners.
    Exact,
    /// The corners are drawn together and nothing shows.
    Close,
    /// It holds, and trim covers the joint.
    NeedsTrim,
}

/// A grade's limits, in world units.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Limit {
    pub grade: Grade,
    /// The mean distance between the two joins.
    pub mean: f32,
    /// The largest.
    pub worst: f32,
}

/// The tolerance table. Past the last row a module is refused.
pub const LIMITS: [Limit; 3] = [
    Limit {
        grade: Grade::Exact,
        mean: 0.005,
        worst: 0.01,
    },
    Limit {
        grade: Grade::Close,
        mean: 0.03,
        worst: 0.08,
    },
    Limit {
        grade: Grade::NeedsTrim,
        mean: 0.1,
        worst: 0.25,
    },
];
/// The last row.
const LAST: Limit = LIMITS[2];
/// How much longer one join may be than the other and still close all of
/// it: the last limit at both ends.
const SPARE: f32 = 2.0 * LAST.worst;

/// Past this cosine between two surfaces' ways out of a shared edge, one
/// lies back over the other.
const FOLDS_BACK: f32 = 0.7;

/// What each part of the score counts for; every part runs from 0, the
/// best, to 1.
const SHAPE: f32 = 1.0;
const TEXTURE: f32 = 0.6;
const FOLD: f32 = 0.5;
const LEFT_OPEN: f32 = 0.3;
const MIRRORED: f32 = 0.05;
/// The level never put the module there.
const UNTRIED: f32 = 0.02;

/// A sample at least this often along a join, up to a number of them.
const STEP: f32 = 0.25;
const SAMPLES: f32 = 96.0;

/// A join to close, where it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// Its faces on the left of each segment.
    pub join: Join,
    /// Of each segment, its material; empty when no module stands there.
    pub materials: Vec<String>,
    /// How the standing module is turned. The angles tried are from it.
    pub turn: [f32; 2],
    /// The module the level had there, and where.
    pub had: Option<(ModuleId, Transform)>,
}

impl Target {
    /// The join `join` of `module` standing at `at`.
    pub fn of(module: &Module, join: usize, at: &Transform) -> Option<Target> {
        let j = module.joins.get(join)?;
        let segments = j.segments.iter().map(|s| moved(s, at)).collect();
        let name = |s: &Segment| module.materials[usize::from(s.material)].name.clone();
        Some(Target {
            join: Join::new(segments, j.across.clone()),
            materials: j.segments.iter().map(name).collect(),
            turn: at.turn,
            had: match &j.across {
                Across::Module { id, at: stood } => Some((id.clone(), at.of(stood))),
                _ => None,
            },
        })
    }
}

/// A segment where its module stands. A mirror swaps left and right:
/// walked back, the face is on the left again.
fn moved(s: &Segment, at: &Transform) -> Segment {
    let ([a, b], [ua, ub]) = (s.ends.map(|p| at.point(p)), s.uvs);
    Segment {
        ends: if at.mirror { [b, a] } else { [a, b] },
        uvs: if at.mirror { [ub, ua] } else { [ua, ub] },
        normal: at.vector(s.normal),
        met: s.met.map(|n| at.vector(n)),
        material: s.material,
    }
}

/// What to look for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    /// Only these roles; empty: any.
    pub roles: Vec<Role>,
    /// Only modules that close the whole join.
    pub whole: bool,
}

/// A module that closes a join, or part of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub module: ModuleId,
    /// Which of its joins.
    pub join: usize,
    pub at: Transform,
    /// How much of the target's length it closes, from 0 to 1.
    pub covers: f32,
    pub grade: Grade,
    pub mean: f32,
    pub worst: f32,
    /// How badly the texture runs on: 0 without a seam.
    pub texture: f32,
    /// Lower is better.
    pub score: f32,
}

/// Why a module does not close a join.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    OtherStyle {
        from: String,
        style: String,
    },
    /// More of it glows than a trim.
    Glows,
    OtherRole {
        role: Role,
    },
    /// It has no join.
    Closed,
    /// Its join is longer than the target.
    Longer {
        by: f32,
    },
    /// Its join is shorter, and the whole was asked for.
    Shorter {
        by: f32,
    },
    /// No turn lays its join along the target.
    OtherWay,
    /// The joins run alike and lie too far apart.
    Shape {
        worst: f32,
    },
    /// It would lie back over the standing module.
    FoldsBack,
    /// It would close it mirrored, and it may not be.
    OnlyMirrored,
}

impl Refusal {
    /// How near the module came: the reason to give is the nearest one.
    fn rank(&self) -> (u8, f32) {
        match self {
            Refusal::OtherStyle { .. } => (0, 0.0),
            Refusal::Glows => (1, 0.0),
            Refusal::OtherRole { .. } => (2, 0.0),
            Refusal::Closed => (3, 0.0),
            Refusal::Longer { by } | Refusal::Shorter { by } => (4, -by),
            Refusal::OtherWay => (5, 0.0),
            Refusal::Shape { worst } => (6, -worst),
            Refusal::FoldsBack => (7, 0.0),
            Refusal::OnlyMirrored => (8, 0.0),
        }
    }

    /// Whether this module came nearer than `other`.
    pub(crate) fn beats(&self, other: &Refusal) -> bool {
        let (a, b) = (self.rank(), other.rank());
        a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).is_gt()
    }

    /// The nearer of two, the first of equals.
    fn or(self, other: Refusal) -> Refusal {
        if other.beats(&self) { other } else { self }
    }

    /// A short name to count by.
    pub fn key(&self) -> &'static str {
        match self {
            Refusal::OtherStyle { .. } => "another style",
            Refusal::Glows => "glows",
            Refusal::OtherRole { .. } => "another role",
            Refusal::Closed => "no join",
            Refusal::Longer { .. } => "too long",
            Refusal::Shorter { .. } => "too short",
            Refusal::OtherWay => "runs another way",
            Refusal::Shape { .. } => "another shape",
            Refusal::FoldsBack => "folds back",
            Refusal::OnlyMirrored => "only mirrored",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::OtherStyle { from, style } => {
                write!(f, "It is not {style}: it comes from {from}.")
            }
            Refusal::Glows => f.write_str("It is a light: more of it glows than a trim."),
            Refusal::OtherRole { role } => write!(
                f,
                "It is not what was asked for: {}.",
                role.name().to_lowercase()
            ),
            Refusal::Closed => f.write_str("It has no open side to join."),
            Refusal::Longer { by } => write!(f, "Its edge is {by:.2} units too long."),
            Refusal::Shorter { by } => write!(f, "Its edge is {by:.2} units too short."),
            Refusal::OtherWay => f.write_str("Its edge runs another way, however it is turned."),
            Refusal::Shape { worst } => {
                write!(f, "Its edge has another shape: it is {worst:.2} units off.")
            }
            Refusal::FoldsBack => {
                f.write_str("It would lie back over the module that stands there.")
            }
            Refusal::OnlyMirrored => {
                f.write_str("It fits only mirrored, and its markings would read backwards.")
            }
        }
    }
}

/// A point of a join.
struct Sample {
    at: Vec3,
    /// Along the join there.
    way: Vec3,
    uv: Vec2,
    segment: usize,
}

fn samples(segments: &[Segment], whole: f32) -> Vec<Sample> {
    let step = STEP.max(whole / SAMPLES);
    let mut out = Vec::new();
    for (segment, s) in segments.iter().enumerate() {
        let [a, b] = s.ends;
        let d = sub(b, a);
        let n = ((length(d) / step).ceil() as usize).max(1);
        for k in 0..n {
            let t = (k as f32 + 0.5) / n as f32;
            out.push(Sample {
                at: add(a, scale(d, t)),
                way: normalize(d),
                uv: uv_at(s, t),
                segment,
            });
        }
    }
    out
}

fn uv_at(s: &Segment, t: f32) -> Vec2 {
    let [a, b] = s.uvs;
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// The segment that runs back past `p` nearest to it: how far, which, and
/// how far along.
fn nearest(p: &Sample, segments: &[Segment]) -> (f32, usize, f32) {
    let mut best = (f32::INFINITY, 0, 0.0);
    for (i, s) in segments.iter().enumerate() {
        let d = sub(s.ends[1], s.ends[0]);
        let long2 = dot(d, d);
        if long2 <= 0.0 || dot(d, p.way) > -0.5 * long2.sqrt() {
            continue;
        }
        let t = (dot(sub(p.at, s.ends[0]), d) / long2).clamp(0.0, 1.0);
        let far = length(sub(p.at, add(s.ends[0], scale(d, t))));
        if far < best.0 {
            best = (far, i, t);
        }
    }
    best
}

/// Every way `module` closes `target`, best first, or the nearest it came.
/// `turns` are the angles to try, as [`Library::turns`].
pub fn fit(
    target: &Target,
    module: &Module,
    style: &Style,
    turns: &[Turn],
    ask: &Ask,
) -> Result<Vec<Fit>, Refusal> {
    let other = |what: &str| Refusal::OtherStyle {
        from: what.to_string(),
        style: style.name.to_string(),
    };
    if !style.has_level(&module.level) {
        return Err(other(&module.level));
    }
    if !style.has_material(&module.materials[0].name) {
        return Err(other(&module.materials[0].name));
    }
    if module.light == Light::Panel {
        return Err(Refusal::Glows);
    }
    if !ask.roles.is_empty() && !ask.roles.contains(&module.role) {
        return Err(Refusal::OtherRole { role: module.role });
    }
    let mut found: Vec<Fit> = Vec::new();
    let mut why = Refusal::Closed;
    if target.join.length <= 0.0 {
        return Err(why);
    }
    for (i, join) in module.joins.iter().enumerate() {
        match lay(target, module, i, join, turns, ask) {
            Ok(fits) => found.extend(fits),
            Err(reason) => why = why.or(reason),
        }
    }
    if found.is_empty() {
        return Err(why);
    }
    found.sort_by(order);
    Ok(found)
}

/// Best first; between equals by name, join and place, so the order never
/// depends on anything else.
fn order(a: &Fit, b: &Fit) -> std::cmp::Ordering {
    let place = |f: &Fit| {
        [
            f.at.turn[0],
            f.at.turn[1],
            f.at.offset[0],
            f.at.offset[1],
            f.at.offset[2],
        ]
    };
    a.score
        .total_cmp(&b.score)
        .then_with(|| a.module.cmp(&b.module))
        .then(a.join.cmp(&b.join))
        .then(a.at.mirror.cmp(&b.at.mirror))
        .then_with(|| {
            let pairs = place(a).into_iter().zip(place(b));
            pairs
                .map(|(x, y)| x.total_cmp(&y))
                .find(|o| o.is_ne())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// The size of the box round some points.
fn reach(points: impl Iterator<Item = Vec3>) -> Vec3 {
    let mut bounds = crate::geom::EMPTY;
    points.for_each(|p| crate::geom::grow(&mut bounds, p));
    crate::geom::extent(&bounds)
}

/// Every way one join of a module lies along the target.
fn lay(
    target: &Target,
    module: &Module,
    i: usize,
    join: &Join,
    turns: &[Turn],
    ask: &Ask,
) -> Result<Vec<Fit>, Refusal> {
    let (have, want) = (join.length, target.join.length);
    if have > want + SPARE {
        return Err(Refusal::Longer { by: have - want });
    }
    let whole = have >= want - SPARE;
    if !whole && ask.whole {
        return Err(Refusal::Shorter { by: want - have });
    }
    // No turn changes how much of a join runs level and how much climbs,
    // so most are refused before they are measured.
    let same = |a: f32, b: f32| a <= b + SPARE && (!whole || a >= b - SPARE);
    if !same(join.run, target.join.run) || !same(join.rise, target.join.rise) {
        return Err(Refusal::OtherWay);
    }
    let room = reach(target.join.segments.iter().flat_map(|s| s.ends));
    let there = whole.then(|| samples(&target.join.segments, want));
    let mut found = Vec::new();
    let mut why = Refusal::OtherWay;
    for mirror in [false, true] {
        for angle in turns {
            for [c, s] in QUARTERS {
                let [a, b] = angle.turn;
                let spin = Transform {
                    mirror,
                    turn: times(target.turn, times([c, s], [a, b])),
                    offset: [0.0; 3],
                };
                let turned = reach(
                    join.segments
                        .iter()
                        .flat_map(|s| s.ends)
                        .map(|p| spin.vector(p)),
                );
                if !(0..3).all(|k| same(turned[k], room[k])) {
                    continue;
                }
                for offset in offsets(&target.join, join, &spin, whole) {
                    let at = Transform { offset, ..spin };
                    match measure(target, there.as_deref(), module, join, at) {
                        Ok(_) if mirror && !module.mirrors => why = why.or(Refusal::OnlyMirrored),
                        Ok(fit) => found.push(Fit { join: i, ..fit }),
                        Err(reason) => why = why.or(reason),
                    }
                }
            }
        }
    }
    if found.is_empty() {
        Err(why)
    } else {
        Ok(found)
    }
}

/// One turn after another.
fn times([a, b]: [f32; 2], [c, d]: [f32; 2]) -> [f32; 2] {
    [a * c - b * d, a * d + b * c]
}

/// Where a turned join goes: middle on middle, or, when it is shorter, with
/// one of its ends at one of the target's.
fn offsets(target: &Join, join: &Join, spin: &Transform, whole: bool) -> Vec<Vec3> {
    if whole {
        return vec![sub(target.middle, spin.vector(join.middle))];
    }
    let mut out: Vec<Vec3> = Vec::new();
    for to in target.far {
        for from in join.far {
            let offset = sub(to, spin.vector(from));
            if !out
                .iter()
                .any(|o| length(sub(*o, offset)) < LIMITS[0].worst)
            {
                out.push(offset);
            }
        }
    }
    out
}

/// Measures a module's join, standing at `at`, against the target. `there`
/// is the target's samples when all of it must be closed.
fn measure(
    target: &Target,
    there: Option<&[Sample]>,
    module: &Module,
    join: &Join,
    at: Transform,
) -> Result<Fit, Refusal> {
    let laid: Vec<Segment> = join.segments.iter().map(|s| moved(s, &at)).collect();
    let here = samples(&laid, join.length);
    let to_target: Vec<(f32, usize, f32)> = here
        .iter()
        .map(|p| nearest(p, &target.join.segments))
        .collect();
    let mut offs = vec![to_target.iter().map(|t| t.0).collect::<Vec<f32>>()];
    if let Some(there) = there {
        offs.push(there.iter().map(|p| nearest(p, &laid).0).collect());
    }
    // The worse of the two ways to look at it.
    let (mut mean, mut worst) = (0.0f32, 0.0f32);
    for off in &offs {
        mean = mean.max(off.iter().sum::<f32>() / off.len() as f32);
        worst = off.iter().copied().fold(worst, f32::max);
    }
    let Some(limit) = LIMITS.iter().find(|l| mean <= l.mean && worst <= l.worst) else {
        return Err(Refusal::Shape { worst });
    };

    let as_level_had = target
        .had
        .as_ref()
        .is_some_and(|(id, stood)| *id == module.id && stood.is_near(&at, LAST.worst));
    let count = here.len() as f32;
    let (mut folded, mut fold, mut texture) = (0.0, 0.0, 0.0);
    for (p, &(_, i, t)) in here.iter().zip(&to_target) {
        let (mine, its) = (&laid[p.segment], &target.join.segments[i]);
        folded += dot(mine.facing(), its.facing()) / count;
        if let Some(met) = its.met {
            fold += (0.5 * (1.0 - dot(mine.normal, met))).clamp(0.0, 1.0) / count;
        }
        let material = &module.materials[usize::from(mine.material)].name;
        texture += match target.materials.get(i) {
            _ if as_level_had => 0.0,
            None => 0.0,
            Some(m) if m == material => {
                // Whole repeats of the texture do not show.
                let uv = uv_at(its, t);
                let off = |k: usize| (uv[k] - p.uv[k] - (uv[k] - p.uv[k]).round()).abs();
                off(0).max(off(1))
            }
            Some(_) => 1.0,
        } / count;
    }
    if folded > FOLDS_BACK {
        return Err(Refusal::FoldsBack);
    }
    let covers = if there.is_some() {
        1.0
    } else {
        (join.length / target.join.length).clamp(0.0, 1.0)
    };
    let score = SHAPE * (mean / LAST.mean)
        + TEXTURE * texture
        + FOLD * fold
        + LEFT_OPEN * (1.0 - covers)
        + if at.mirror { MIRRORED } else { 0.0 }
        + if as_level_had { 0.0 } else { UNTRIED };
    Ok(Fit {
        module: module.id.clone(),
        join: 0,
        at,
        covers,
        grade: limit.grade,
        mean,
        worst,
        texture,
        score,
    })
}

/// Whether a library's modules stand at this turn to each other often
/// enough for it to be tried.
pub(crate) fn is_tried(turns: &[Turn], turn: [f32; 2]) -> bool {
    turns.iter().any(|t| same_angle(t.turn, turn))
}

/// What a library has for a join.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fits {
    /// Best first.
    pub ranked: Vec<Fit>,
    /// How many modules were refused, by [`Refusal::key`].
    pub refused: BTreeMap<&'static str, usize>,
    /// The refused module that came nearest, and why.
    pub nearest: Option<(ModuleId, Refusal)>,
}

impl Fits {
    /// The best place of each kind of module, best first: the choices a
    /// person has.
    pub fn choices<'a>(&'a self, library: &Library) -> Vec<&'a Fit> {
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        self.ranked
            .iter()
            .filter(|f| {
                library
                    .module(&f.module)
                    .is_some_and(|m| seen.insert(m.kind))
            })
            .collect()
    }
}

/// Every module of `library` that closes `target`. None may: then the join
/// stays a gap, and `nearest` says what was missing.
pub fn fits(target: &Target, library: &Library, ask: &Ask) -> Fits {
    let mut out = Fits::default();
    for module in &library.modules {
        match fit(target, module, &library.style, &library.turns, ask) {
            Ok(found) => out.ranked.extend(found),
            Err(why) => {
                *out.refused.entry(why.key()).or_insert(0) += 1;
                if out.nearest.as_ref().is_none_or(|(_, had)| why.beats(had)) {
                    out.nearest = Some((module.id.clone(), why));
                }
            }
        }
    }
    out.ranked.sort_by(order);
    out
}

#[cfg(test)]
#[path = "fit_tests.rs"]
mod tests;
