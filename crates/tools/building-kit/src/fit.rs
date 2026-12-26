//! Fitting (docs/apps/studio/building-tool.md, "Fitting"): which pieces
//! close an open edge, and where they stand.
//!
//! Two edges close when one runs back along the other. A piece stands
//! upright, turned by quarter turns and mirrored only when it may be, so
//! there are at most eight ways to lay an edge along another; each is
//! measured, and the ones within the tolerances are ranked.

use std::collections::BTreeMap;
use std::fmt;

use crate::geom::{QUARTERS, Transform, Vec2, Vec3, add, dot, length, scale, sub};
use crate::pieces::{Library, Light, Piece, PieceId};
use crate::profile::OpenEdge;
use crate::role::Role;
use crate::style::Style;

/// How close two edges lie, best first.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grade {
    /// The corners are the same corners.
    Exact,
    /// The corners are drawn together and nothing shows.
    Close,
    /// It holds, and a trim piece covers the joint.
    NeedsTrim,
}

/// A grade's limits, in world units.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Limit {
    pub grade: Grade,
    /// The mean distance between the two edges.
    pub mean: f32,
    /// The largest.
    pub worst: f32,
}

/// The tolerance table. Past the last row a piece is refused.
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

/// Past this cosine between two surfaces' ways out of a shared edge, one
/// lies back over the other.
const FOLDS_BACK: f32 = 0.7;
/// How far a piece may be turned off the way that was asked for (a cosine,
/// about 35 degrees).
const AS_ASKED: f32 = 0.82;

/// What each part of the score counts for; every part runs from 0, the
/// best, to 1.
const SHAPE: f32 = 1.0;
const TEXTURE: f32 = 0.6;
const FOLD: f32 = 0.5;
const LEFT_OPEN: f32 = 0.3;
const MIRRORED: f32 = 0.05;
/// The level never put the piece there.
const UNTRIED: f32 = 0.02;

/// How the piece across an edge should lie.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    /// Its own way out over the edge, and its normal there.
    pub facing: Vec3,
    pub normal: Vec3,
    /// Refuse a piece that lies otherwise, or only rank it lower.
    pub strict: bool,
}

/// What the level had across an edge.
#[derive(Clone, Debug, PartialEq)]
pub struct Had {
    pub material: String,
    /// The piece and where it stood.
    pub piece: Option<(PieceId, Transform)>,
}

/// An open edge to close, where it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// In order, with the standing piece on the left.
    pub points: Vec<Vec3>,
    /// Per stretch, as [`OpenEdge::uvs`]; empty when no piece stands there.
    pub uvs: Vec<[Vec2; 2]>,
    pub facing: Vec3,
    pub normal: Vec3,
    /// The standing piece's material at the edge.
    pub material: Option<String>,
    /// Whether it goes round a doorway.
    pub door: bool,
    pub want: Option<Want>,
    pub had: Option<Had>,
}

impl Target {
    /// The open edge `edge` of `piece` standing at `at`. The piece across
    /// it is asked to lie as the level had it, loosely.
    pub fn of(piece: &Piece, edge: usize, at: &Transform) -> Option<Target> {
        let e = piece.edges.get(edge)?;
        let (mut points, mut uvs): (Vec<Vec3>, _) = (
            e.points.iter().map(|&p| at.point(p)).collect(),
            e.uvs.clone(),
        );
        if at.mirror {
            // A mirror swaps left and right: walked back, the piece is on
            // the left again.
            points.reverse();
            uvs = uvs.into_iter().rev().map(|[a, b]| [b, a]).collect();
        }
        Some(Target {
            points,
            uvs,
            facing: at.vector(e.facing),
            normal: at.vector(e.normal),
            material: Some(piece.materials[usize::from(e.material)].name.clone()),
            door: e.door.is_some(),
            want: e.beyond.as_ref().map(|b| Want {
                facing: at.vector(b.facing),
                normal: at.vector(b.normal),
                strict: false,
            }),
            had: e.beyond.as_ref().map(|b| Had {
                material: b.material.clone(),
                piece: b
                    .piece
                    .clone()
                    .zip(b.at)
                    .map(|(id, stood)| (id, at.of(&stood))),
            }),
        })
    }
}

/// What to look for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    /// Only these roles; empty: any.
    pub roles: Vec<Role>,
    /// Only pieces that close the whole edge.
    pub whole: bool,
}

/// A piece that closes an edge, or part of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub piece: PieceId,
    /// Which of its edges.
    pub edge: usize,
    pub at: Transform,
    /// The stretch of the target it closes, along its length.
    pub covers: [f32; 2],
    pub grade: Grade,
    pub mean: f32,
    pub worst: f32,
    /// How badly the texture runs on: 0 without a seam.
    pub texture: f32,
    /// Lower is better.
    pub score: f32,
}

/// Why a piece does not close an edge.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    OtherStyle {
        from: String,
        style: String,
    },
    /// It carries a glowing strip.
    Glows,
    OtherRole {
        role: Role,
    },
    /// It has no open edge that was measured.
    Closed,
    /// One of the two edges goes round a doorway and the other does not.
    Doorway {
        target: bool,
    },
    /// Its edge is longer than the target.
    Longer {
        by: f32,
    },
    /// Its edge is shorter, and the whole edge was asked for.
    Shorter {
        by: f32,
    },
    /// No quarter turn lays its edge along the target.
    OtherWay,
    /// The edges run alike and lie too far apart.
    Shape {
        worst: f32,
    },
    /// It would lie back over the standing piece.
    FoldsBack,
    /// It would not lie the way that was asked for.
    NotAsAsked,
    /// It would close it mirrored, and it may not be.
    OnlyMirrored,
    /// It would close it turned, and it may not be.
    OnlyTurned,
}

impl Refusal {
    /// How near the piece came: the reason to give is the nearest one.
    fn rank(&self) -> (u8, f32) {
        match self {
            Refusal::OtherStyle { .. } => (0, 0.0),
            Refusal::Glows => (1, 0.0),
            Refusal::OtherRole { .. } => (2, 0.0),
            Refusal::Closed => (3, 0.0),
            Refusal::Doorway { .. } => (4, 0.0),
            Refusal::Longer { by } | Refusal::Shorter { by } => (5, -by),
            Refusal::OtherWay => (6, 0.0),
            Refusal::Shape { worst } => (7, -worst),
            Refusal::FoldsBack => (8, 0.0),
            Refusal::NotAsAsked => (9, 0.0),
            Refusal::OnlyMirrored => (10, 0.0),
            Refusal::OnlyTurned => (11, 0.0),
        }
    }

    /// Whether this piece came nearer than `other`.
    fn beats(&self, other: &Refusal) -> bool {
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
            Refusal::Glows => "a glowing strip",
            Refusal::OtherRole { .. } => "another role",
            Refusal::Closed => "no open edge",
            Refusal::Doorway { .. } => "doorway or not",
            Refusal::Longer { .. } => "too long",
            Refusal::Shorter { .. } => "too short",
            Refusal::OtherWay => "runs another way",
            Refusal::Shape { .. } => "another shape",
            Refusal::FoldsBack => "folds back",
            Refusal::NotAsAsked => "lies another way",
            Refusal::OnlyMirrored => "only mirrored",
            Refusal::OnlyTurned => "only turned",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::OtherStyle { from, style } => {
                write!(f, "It is not {style}: it comes from {from}.")
            }
            Refusal::Glows => f.write_str("It has a glowing strip on it."),
            Refusal::OtherRole { role } => write!(
                f,
                "It is not what was asked for: {}.",
                role.name().to_lowercase()
            ),
            Refusal::Closed => f.write_str("It has no open edge to join."),
            Refusal::Doorway { target: true } => {
                f.write_str("This edge goes round a doorway and the piece has none.")
            }
            Refusal::Doorway { target: false } => {
                f.write_str("Its open edge goes round a doorway.")
            }
            Refusal::Longer { by } => write!(f, "Its edge is {by:.2} units too long."),
            Refusal::Shorter { by } => write!(f, "Its edge is {by:.2} units too short."),
            Refusal::OtherWay => f.write_str("Its edge runs another way, however it is turned."),
            Refusal::Shape { worst } => {
                write!(f, "Its edge has another shape: it is {worst:.2} units off.")
            }
            Refusal::FoldsBack => {
                f.write_str("It would lie back over the piece that stands there.")
            }
            Refusal::NotAsAsked => f.write_str("It would not face the way this edge needs."),
            Refusal::OnlyMirrored => {
                f.write_str("It fits only mirrored, and its markings would read backwards.")
            }
            Refusal::OnlyTurned => f.write_str("It fits only turned, and it may not be turned."),
        }
    }
}

/// A profile measured along its length.
struct Line<'a> {
    points: &'a [Vec3],
    along: Vec<f32>,
}

impl<'a> Line<'a> {
    fn new(points: &'a [Vec3]) -> Line<'a> {
        let mut along = vec![0.0; points.len()];
        for i in 1..points.len() {
            along[i] = along[i - 1] + length(sub(points[i], points[i - 1]));
        }
        Line { points, along }
    }

    fn length(&self) -> f32 {
        self.along.last().copied().unwrap_or(0.0)
    }

    /// The stretch `s` along falls in, and how far along that.
    fn at(&self, s: f32) -> (usize, f32) {
        let i = self
            .along
            .partition_point(|&a| a <= s)
            .clamp(1, self.along.len() - 1)
            - 1;
        let run = self.along[i + 1] - self.along[i];
        (
            i,
            if run > 0.0 {
                ((s - self.along[i]) / run).clamp(0.0, 1.0)
            } else {
                0.0
            },
        )
    }

    fn point(&self, (i, t): (usize, f32)) -> Vec3 {
        add(
            self.points[i],
            scale(sub(self.points[i + 1], self.points[i]), t),
        )
    }
}

fn uv_at(uvs: &[[Vec2; 2]], (i, t): (usize, f32)) -> Option<Vec2> {
    let [a, b] = *uvs.get(i)?;
    Some([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
}

/// Every way `piece` closes `target`, best first, or the nearest it came.
pub fn fit(target: &Target, piece: &Piece, style: &Style, ask: &Ask) -> Result<Vec<Fit>, Refusal> {
    let other = |what: &str| Refusal::OtherStyle {
        from: what.to_string(),
        style: style.name.to_string(),
    };
    if !style.has_level(&piece.level) {
        return Err(other(&piece.level));
    }
    if !style.has_material(&piece.materials[0].name) {
        return Err(other(&piece.materials[0].name));
    }
    if piece.light == Light::Strip {
        return Err(Refusal::Glows);
    }
    if !ask.roles.is_empty() && !ask.roles.contains(&piece.role) {
        return Err(Refusal::OtherRole { role: piece.role });
    }
    let mut found: Vec<Fit> = Vec::new();
    let mut nearest = Refusal::Closed;
    let line = Line::new(&target.points);
    if !(line.length() > 0.0) {
        return Err(nearest);
    }
    for (i, edge) in piece.edges.iter().enumerate() {
        match lay(target, &line, piece, i, edge, ask) {
            Ok(fits) => found.extend(fits),
            Err(why) => nearest = nearest.or(why),
        }
    }
    if found.is_empty() {
        return Err(nearest);
    }
    found.sort_by(order);
    Ok(found)
}

/// Best first; between equals by name, edge and place, so the order never
/// depends on anything else.
fn order(a: &Fit, b: &Fit) -> std::cmp::Ordering {
    let place = |f: &Fit| {
        [
            f.covers[0],
            f.at.turn[0],
            f.at.turn[1],
            f.at.offset[0],
            f.at.offset[1],
            f.at.offset[2],
        ]
    };
    a.score
        .total_cmp(&b.score)
        .then_with(|| a.piece.cmp(&b.piece))
        .then(a.edge.cmp(&b.edge))
        .then(a.at.mirror.cmp(&b.at.mirror))
        .then_with(|| {
            let pairs = place(a).into_iter().zip(place(b));
            pairs
                .map(|(x, y)| x.total_cmp(&y))
                .find(|o| o.is_ne())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// Every way one edge of a piece lies along the target.
fn lay(
    target: &Target,
    line: &Line,
    piece: &Piece,
    i: usize,
    edge: &OpenEdge,
    ask: &Ask,
) -> Result<Vec<Fit>, Refusal> {
    if target.door != edge.door.is_some() {
        return Err(Refusal::Doorway {
            target: target.door,
        });
    }
    let (have, want) = (edge.length, line.length());
    if have > want + LAST.worst {
        return Err(Refusal::Longer { by: have - want });
    }
    let whole = have >= want - LAST.worst;
    if !whole && (ask.whole || target.door) {
        return Err(Refusal::Shorter { by: want - have });
    }
    // A shorter edge goes against either end; the middle is what the next
    // piece closes.
    let spans = if whole {
        vec![[0.0, want]]
    } else {
        vec![[0.0, have], [want - have, want]]
    };
    // No turn changes how far an edge runs or climbs, so most edges are
    // refused before they are measured.
    let reach = |from: Vec3, to: Vec3| {
        let d = sub(to, from);
        [(d[0] * d[0] + d[1] * d[1]).sqrt(), d[2].abs()]
    };
    let own = reach(edge.points[0], edge.points[edge.points.len() - 1]);
    let may = spans.iter().any(|span| {
        let [from, to] = span.map(|s| line.point(line.at(s)));
        let there = reach(from, to);
        (0..2).all(|k| (there[k] - own[k]).abs() <= 2.0 * LAST.worst)
    });
    if !may {
        return Err(Refusal::OtherWay);
    }
    let own = Line::new(&edge.points);
    let mut found = Vec::new();
    let mut nearest = Refusal::OtherWay;
    for mirror in [false, true] {
        for turn in QUARTERS {
            for &span in &spans {
                let spin = Transform {
                    mirror,
                    turn,
                    offset: [0.0; 3],
                };
                match measure(target, line, piece, edge, &own, spin, span) {
                    Ok(_) if mirror && !piece.mirrors => {
                        nearest = nearest.or(Refusal::OnlyMirrored)
                    }
                    Ok(_) if turn != QUARTERS[0] && !piece.turns => {
                        nearest = nearest.or(Refusal::OnlyTurned)
                    }
                    Ok(fit) => found.push(Fit { edge: i, ..fit }),
                    Err(why) => nearest = nearest.or(why),
                }
            }
        }
    }
    if found.is_empty() {
        Err(nearest)
    } else {
        Ok(found)
    }
}

/// Lays an edge along a stretch of the target, one way up, and measures.
fn measure(
    target: &Target,
    line: &Line,
    piece: &Piece,
    edge: &OpenEdge,
    own: &Line,
    spin: Transform,
    span: [f32; 2],
) -> Result<Fit, Refusal> {
    // The edge runs back along the target. Mirrored, its piece is on its
    // right, so there it runs along with it.
    let have = own.length();
    let on_own = |f: f32| {
        if spin.mirror {
            f * have
        } else {
            (1.0 - f) * have
        }
    };
    let on_target = |f: f32| span[0] + (span[1] - span[0]) * f;
    let there = |f: f32| line.point(line.at(on_target(f)));
    let here = |f: f32| spin.vector(own.point(own.at(on_own(f))));
    let chord = sub(sub(there(1.0), there(0.0)), sub(here(1.0), here(0.0)));
    if length(chord) > 2.0 * LAST.worst {
        return Err(Refusal::OtherWay);
    }
    // A sample every quarter of a unit catches a broken edge's corners.
    let n = ((have / 0.25) as usize).clamp(8, 64);
    let fractions = || (0..=n).map(move |k| k as f32 / n as f32);
    let count = (n + 1) as f32;
    let offset = scale(
        fractions().fold([0.0; 3], |sum, f| add(sum, sub(there(f), here(f)))),
        1.0 / count,
    );
    let (mut mean, mut worst) = (0.0, 0.0f32);
    for f in fractions() {
        let off = length(sub(there(f), add(here(f), offset)));
        mean += off / count;
        worst = worst.max(off);
    }
    let Some(limit) = LIMITS.iter().find(|l| mean <= l.mean && worst <= l.worst) else {
        return Err(Refusal::Shape { worst });
    };

    let (facing, normal) = (spin.vector(edge.facing), spin.vector(edge.normal));
    if dot(facing, target.facing) > FOLDS_BACK {
        return Err(Refusal::FoldsBack);
    }
    let fold = match &target.want {
        None => 0.0,
        Some(want) => {
            let lies = dot(facing, want.facing).min(dot(normal, want.normal));
            if want.strict && lies < AS_ASKED {
                return Err(Refusal::NotAsAsked);
            }
            (0.5 * (1.0 - lies)).clamp(0.0, 1.0)
        }
    };

    let at = Transform { offset, ..spin };
    let as_level_had = target
        .had
        .as_ref()
        .and_then(|h| h.piece.as_ref())
        .is_some_and(|(id, stood)| *id == piece.id && stood.is_near(&at, LAST.worst));
    let material = &piece.materials[usize::from(edge.material)].name;
    let texture = match (&target.material, &target.had) {
        _ if as_level_had => 0.0,
        (None, _) => 0.0,
        (Some(m), _) if m == material => {
            let seam = |f: f32| {
                let a = uv_at(&target.uvs, line.at(on_target(f)))?;
                let b = uv_at(&edge.uvs, own.at(on_own(f)))?;
                // Whole repeats of the texture do not show.
                let off = |k: usize| (a[k] - b[k] - (a[k] - b[k]).round()).abs();
                Some(off(0).max(off(1)))
            };
            // At most half a repeat off; a seam in one material shows half
            // as much as a change of material.
            fractions().map(|f| seam(f).unwrap_or(0.5)).sum::<f32>() / count
        }
        // The level put these two materials side by side.
        (_, Some(had)) if had.material == *material => 0.4,
        _ => 1.0,
    };
    let left_open = 1.0 - ((span[1] - span[0]) / line.length()).clamp(0.0, 1.0);
    let score = SHAPE * (mean / LAST.mean)
        + TEXTURE * texture
        + FOLD * fold
        + LEFT_OPEN * left_open
        + if spin.mirror { MIRRORED } else { 0.0 }
        + if as_level_had { 0.0 } else { UNTRIED };
    Ok(Fit {
        piece: piece.id.clone(),
        edge: 0,
        at,
        covers: span,
        grade: limit.grade,
        mean,
        worst,
        texture,
        score,
    })
}

/// What a library has for an edge.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fits {
    /// Best first.
    pub ranked: Vec<Fit>,
    /// How many pieces were refused, by [`Refusal::key`].
    pub refused: BTreeMap<&'static str, usize>,
    /// The refused piece that came nearest, and why.
    pub nearest: Option<(PieceId, Refusal)>,
}

/// Every piece of `library` that closes `target`. None may: then the edge
/// stays a gap, and `nearest` says what was missing.
pub fn fits(target: &Target, library: &Library, ask: &Ask) -> Fits {
    let mut out = Fits::default();
    for piece in &library.pieces {
        match fit(target, piece, &library.style, ask) {
            Ok(found) => out.ranked.extend(found),
            Err(why) => {
                *out.refused.entry(why.key()).or_insert(0) += 1;
                if out.nearest.as_ref().is_none_or(|(_, had)| why.beats(had)) {
                    out.nearest = Some((piece.id.clone(), why));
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
