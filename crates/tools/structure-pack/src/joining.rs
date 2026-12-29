//! The open edges a slice left, and the faces that bridge two of them or fill
//! one (docs/apps/studio/whole-levels.md, "Open edges").
//!
//! ```text
//! a part's faces ─► those that end in its cut ─► ways along them, closed or not
//!                                                  │ one that another thing's edges run along meets
//!                                                  ▼
//!                     bridge(from, to) or fill(one) ─► faces, each wearing what is beside it
//! ```
//!
//! A new face goes on where the one beside it stopped: its picture runs over
//! the edge, and it is seen from the same side.

use std::collections::{BTreeMap, BTreeSet};

use mesh_edit::math::{Vec3, add, cross, dot, length, normalize, scale, sub};
use mesh_edit::triangulate;

use crate::handmade::{HandFace, Wear};
use crate::pack::{Packed, Stand};
use crate::placed::Placed;

/// A corner this near a cut is in it.
const IN: f32 = 4e-3;
/// Corners this near are one.
const SAME: f32 = 0.01;
/// Two edges this near each other are one, and leave no gap to see.
pub const MEETS: f32 = 0.05;
/// A way along an edge that is smaller than this both ways is no opening.
const SMALL: f32 = 0.25;
/// The most corners of a way along an edge that a bridge follows.
const MOST: usize = 600;

/// A way along an open edge.
#[derive(Clone, Debug, PartialEq)]
pub struct CutLine {
    pub points: Vec<Vec3>,
    /// It ends where it began; the last corner is not there twice.
    pub closed: bool,
}

type Segment = [Vec3; 2];

fn off(p: Vec3, [a, b]: Segment) -> f32 {
    let d = sub(b, a);
    let long = dot(d, d);
    let t = if long > 0.0 { (dot(sub(p, a), d) / long).clamp(0.0, 1.0) } else { 0.0 };
    length(sub(p, add(a, scale(d, t))))
}

fn middle(a: Vec3, b: Vec3) -> Vec3 {
    scale(add(a, b), 0.5)
}

impl CutLine {
    pub fn segments(&self) -> impl Iterator<Item = Segment> + '_ {
        let n = self.points.len();
        let ends = if self.closed { n } else { n.saturating_sub(1) };
        (0..ends).map(move |i| [self.points[i], self.points[(i + 1) % n]])
    }

    /// It where a thing that stands so has it.
    pub fn stood(&self, stand: &Stand) -> CutLine {
        CutLine { points: self.points.iter().map(|p| stand.point(*p)).collect(), closed: self.closed }
    }

    pub fn middle(&self) -> Vec3 {
        let (mut sum, mut long) = ([0.0; 3], 0.0);
        for [a, b] in self.segments() {
            let l = length(sub(b, a));
            sum = add(sum, scale(middle(a, b), l));
            long += l;
        }
        if long > 0.0 { scale(sum, 1.0 / long) } else { self.points.first().copied().unwrap_or_default() }
    }

    /// How wide it is over the ground and how high. One that lies flat has its
    /// two sides over the ground.
    pub fn size(&self) -> [f32; 2] {
        let reach = |way: Vec3| {
            let along = self.points.iter().map(|p| dot(*p, way));
            let ends = along.fold([f32::INFINITY, f32::NEG_INFINITY], |[lo, hi], x| [lo.min(x), hi.max(x)]);
            (ends[1] - ends[0]).max(0.0)
        };
        let up = reach([0.0, 0.0, 1.0]);
        let flat = [reach([1.0, 0.0, 0.0]), reach([0.0, 1.0, 0.0])];
        let across = flat[0].hypot(flat[1]);
        if up < 0.1 * across { flat } else { [across, up] }
    }

    fn is_small(&self) -> bool {
        self.size().iter().all(|s| *s < SMALL)
    }

    /// Whether `edges` run along all of it.
    pub fn meets(&self, edges: &[Segment]) -> bool {
        let is_by = |p: Vec3| edges.iter().any(|e| off(p, *e) < MEETS);
        self.segments().all(|[a, b]| is_by(a) && is_by(middle(a, b)))
    }

    /// How far `other` is from it: at the nearest place, and on the whole.
    pub fn apart(&self, other: &CutLine) -> [f32; 2] {
        let to = |p: Vec3, line: &CutLine| line.segments().map(|s| off(p, s)).fold(f32::INFINITY, f32::min);
        let here = self.points.iter().map(|p| to(*p, other));
        let there = other.points.iter().map(|p| to(*p, self));
        let all: Vec<f32> = here.chain(there).collect();
        let least = all.iter().copied().fold(f32::INFINITY, f32::min);
        [least, all.iter().sum::<f32>() / all.len().max(1) as f32]
    }
}

/// Corners as one where they are the same to [`SAME`].
#[derive(Default)]
struct Corners {
    at: Vec<Vec3>,
    cells: BTreeMap<[i32; 3], Vec<usize>>,
}

impl Corners {
    fn number(&mut self, p: Vec3) -> usize {
        let cell = p.map(|x| (x / SAME).floor() as i32);
        for d in 0..27 {
            let near = [cell[0] + d % 3 - 1, cell[1] + d / 3 % 3 - 1, cell[2] + d / 9 - 1];
            let had = self.cells.get(&near).into_iter().flatten().find(|i| length(sub(self.at[**i], p)) < SAME);
            if let Some(i) = had {
                return *i;
            }
        }
        self.at.push(p);
        self.cells.entry(cell).or_default().push(self.at.len() - 1);
        self.at.len() - 1
    }
}

/// The ways along the open edges the cuts of `p` left. `faces` are what is
/// left of it, in its own space, and so is the answer; the largest is first.
pub fn cut_lines(p: &Placed, faces: &[[Vec3; 3]]) -> Vec<CutLine> {
    let mut out = Vec::new();
    for cut in &p.cuts {
        let [x, y, z, far] = cut.plane;
        let far = far - dot([x, y, z], p.middle);
        let mut corners = Corners::default();
        // An edge two faces have is not open, and one of a face that lies in
        // the cut is shut by that.
        let mut edges: BTreeMap<[usize; 2], usize> = BTreeMap::new();
        for face in faces {
            let is_in = face.map(|p| (dot([x, y, z], p) - far).abs() < IN);
            if is_in.iter().filter(|x| **x).count() < 2 {
                continue;
            }
            let flat = is_in == [true; 3];
            for k in (0..3).filter(|k| is_in[*k] && is_in[(k + 1) % 3]) {
                let [a, b] = [face[k], face[(k + 1) % 3]].map(|p| corners.number(p));
                if a != b {
                    *edges.entry([a.min(b), a.max(b)]).or_default() += if flat { 2 } else { 1 };
                }
            }
        }
        let open = edges.into_iter().filter(|(_, n)| *n == 1).map(|(e, _)| e).collect();
        out.extend(ways(&corners.at, open));
    }
    out.retain(|line| !line.is_small());
    let large = |line: &CutLine| line.size().iter().product::<f32>();
    out.sort_by(|a, b| large(b).total_cmp(&large(a)));
    out
}

/// Every edge that only one of `faces` has: all round what a person made.
pub fn rim_of(faces: &[[Vec3; 3]]) -> Vec<Segment> {
    let mut corners = Corners::default();
    let mut edges: BTreeMap<[usize; 2], usize> = BTreeMap::new();
    for face in faces {
        let n = face.map(|p| corners.number(p));
        for k in 0..3 {
            let (a, b) = (n[k], n[(k + 1) % 3]);
            if a != b {
                *edges.entry([a.min(b), a.max(b)]).or_default() += 1;
            }
        }
    }
    edges.into_iter().filter(|(_, n)| *n == 1).map(|(e, _)| e.map(|i| corners.at[i])).collect()
}

/// `edges` put end to end. Where several go on, the one that turns least does.
fn ways(at: &[Vec3], edges: BTreeSet<[usize; 2]>) -> Vec<CutLine> {
    let mut left = edges;
    let mut beside: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for [a, b] in &left {
        beside.entry(*a).or_default().push(*b);
        beside.entry(*b).or_default().push(*a);
    }
    let mut out = Vec::new();
    // One that has an end is walked from there.
    let ends = beside.iter().filter(|(_, to)| to.len() % 2 == 1).map(|(n, _)| *n);
    let starts: Vec<usize> = ends.chain(beside.keys().copied()).collect();
    for start in starts {
        loop {
            let mut way = vec![start];
            while let Some(next) = onward(at, &beside, &left, &way) {
                let here = way[way.len() - 1];
                left.remove(&[here.min(next), here.max(next)]);
                way.push(next);
                if next == start {
                    break;
                }
            }
            if way.len() < 2 {
                break;
            }
            let closed = way.len() > 3 && way[0] == way[way.len() - 1];
            if closed {
                way.pop();
            }
            out.push(CutLine { points: straightened(way.into_iter().map(|i| at[i]).collect(), closed), closed });
        }
    }
    out
}

fn onward(at: &[Vec3], beside: &BTreeMap<usize, Vec<usize>>, left: &BTreeSet<[usize; 2]>, way: &[usize]) -> Option<usize> {
    let here = *way.last()?;
    let is_left = |to: &&usize| left.contains(&[here.min(**to), here.max(**to)]);
    let ahead = way.len().checked_sub(2).map(|k| normalize(sub(at[here], at[way[k]])));
    let straight = |to: usize| ahead.map_or(0.0, |ahead| dot(ahead, normalize(sub(at[to], at[here]))));
    beside.get(&here)?.iter().filter(is_left).copied().max_by(|a, b| straight(*a).total_cmp(&straight(*b)))
}

/// Without the corners a straight stretch goes through.
fn straightened(points: Vec<Vec3>, closed: bool) -> Vec<Vec3> {
    let n = points.len();
    let turns = |i: usize| {
        if !closed && (i == 0 || i == n - 1) {
            return true;
        }
        off(points[i], [points[(i + n - 1) % n], points[(i + 1) % n]]) > 1e-3
    };
    let kept: Vec<Vec3> = (0..n).filter(|i| turns(*i)).map(|i| points[i]).collect();
    if kept.len() < 3 && closed { points } else { kept }
}

/// The face beside a stretch of an edge, and how its picture lies on it.
#[derive(Clone, Debug)]
struct Beside {
    wear: Wear,
    ends: Segment,
    uv: [f32; 2],
    /// How the picture's place changes for each unit along the edge, and past
    /// it.
    along: [f32; 2],
    past: [f32; 2],
    /// It is seen from the side `ends` and then past them turn left on.
    left: bool,
}

/// One side of a bridge: a way along an open edge in the map, and what is
/// beside each stretch of it.
#[derive(Clone, Debug)]
pub struct Shore {
    line: CutLine,
    beside: Vec<Option<Beside>>,
}

impl Shore {
    /// `line`, in the map, is an open edge of `packed`, which stands at `stand`
    /// and is a building of the player's `own` or cut from the pack.
    pub fn new(line: &CutLine, packed: &Packed, stand: &Stand, own: bool) -> Shore {
        let mut bounds = crate::level::EMPTY;
        line.points.iter().for_each(|p| crate::level::grow(&mut bounds, *p));
        let is_by = |p: &Vec3| (0..3).all(|k| p[k] > bounds[0][k] - SAME && p[k] < bounds[1][k] + SAME);
        let segments: Vec<Segment> = line.segments().collect();
        let mut beside = vec![None; segments.len()];
        for face in &packed.faces {
            let at = face.corners.map(|c| stand.point(c.position));
            // An edge that lies along a longer stretch ends outside nothing.
            if at.iter().filter(|p| is_by(p)).count() < 2 {
                continue;
            }
            for (n, ends) in segments.iter().enumerate() {
                if beside[n].is_some() {
                    continue;
                }
                let k = (0..3).find(|k| {
                    let edge = [at[*k], at[(k + 1) % 3]];
                    length(sub(edge[1], edge[0])) > SAME && edge.iter().all(|p| off(*p, *ends) < SAME)
                });
                let Some(k) = k else { continue };
                let Some(look) = packed.materials.get(usize::from(face.material)) else { continue };
                let normal = stand.vector(face.corners.iter().fold([0.0; 3], |sum, c| add(sum, c.normal)));
                beside[n] = lies(at, face.corners.map(|c| c.uv), k, *ends, normal).map(|lies| Beside { wear: Wear::of(look, own), ..lies });
            }
        }
        Shore { line: line.clone(), beside }
    }

    /// What its faces wear, the most of it first.
    pub fn wears(&self) -> Vec<Wear> {
        let mut out: Vec<(Wear, f32)> = Vec::new();
        for b in self.beside.iter().flatten() {
            let long = length(sub(b.ends[1], b.ends[0]));
            match out.iter_mut().find(|(w, _)| *w == b.wear) {
                Some((_, had)) => *had += long,
                None => out.push((b.wear.clone(), long)),
            }
        }
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out.into_iter().map(|(w, _)| w).collect()
    }

    /// The one beside stretch `n`, or else beside the longest that has one.
    fn at(&self, n: usize) -> Option<&Beside> {
        let long = |b: &&Beside| length(sub(b.ends[1], b.ends[0]));
        let own = self.beside.get(n).and_then(Option::as_ref);
        own.or_else(|| self.beside.iter().flatten().max_by(|a, b| long(a).total_cmp(&long(b))))
    }

    /// Whether most of what is beside it is seen from the left.
    fn left(&self) -> Option<bool> {
        let of = |b: &Beside| length(sub(b.ends[1], b.ends[0])) * if b.left { 1.0 } else { -1.0 };
        let sum: f32 = self.beside.iter().flatten().map(of).sum();
        self.beside.iter().any(Option::is_some).then_some(sum >= 0.0)
    }

    fn turned(&self, from: usize, back: bool) -> Vec<Knot> {
        let n = self.line.points.len();
        let count = if self.line.closed { n + 1 } else { n };
        let stretch = |i: usize| if back { (from + 2 * n - i - 1) % n } else { (from + i) % n };
        let corner = |i: usize| if back { (from + 2 * n - i) % n } else { (from + i) % n };
        let mut out: Vec<Knot> = (0..count).map(|i| Knot { at: self.line.points[corner(i)], stretch: stretch(i), share: 0.0 }).collect();
        let mut gone = 0.0;
        for i in 1..out.len() {
            gone += length(sub(out[i].at, out[i - 1].at));
            out[i].share = gone;
        }
        out.iter_mut().for_each(|k| k.share /= gone.max(1e-6));
        out
    }

    /// Each way to go along it: from any corner of a closed one, both ways.
    fn orders(&self) -> Vec<Vec<Knot>> {
        let n = self.line.points.len();
        if !self.line.closed {
            return vec![self.turned(0, false), self.turned(n - 1, true)];
        }
        (0..n).flat_map(|from| [self.turned(from, false), self.turned(from, true)]).collect()
    }
}

/// How the picture of face `at` lies at its edge `k`, along `ends`.
fn lies(at: [Vec3; 3], uv: [[f32; 2]; 3], k: usize, ends: Segment, normal: Vec3) -> Option<Beside> {
    let (e1, e2) = (sub(at[1], at[0]), sub(at[2], at[0]));
    let (aa, ab, bb) = (dot(e1, e1), dot(e1, e2), dot(e2, e2));
    let det = aa * bb - ab * ab;
    if det <= 1e-12 {
        return None;
    }
    // Where `p`, on the face's plane, is on the picture.
    let uv_of = |p: Vec3| -> [f32; 2] {
        let d = sub(p, at[0]);
        let (x, y) = (dot(d, e1), dot(d, e2));
        let (s, t) = ((bb * x - ab * y) / det, (aa * y - ab * x) / det);
        std::array::from_fn(|i| uv[0][i] + s * (uv[1][i] - uv[0][i]) + t * (uv[2][i] - uv[0][i]))
    };
    let along = normalize(sub(ends[1], ends[0]));
    let third = sub(ends[0], at[(k + 2) % 3]);
    let past = normalize(sub(third, scale(along, dot(third, along))));
    let start = uv_of(ends[0]);
    let step = |way: Vec3| -> [f32; 2] {
        let to = uv_of(add(ends[0], way));
        [to[0] - start[0], to[1] - start[1]]
    };
    let left = dot(cross(along, past), normal) >= 0.0;
    let wear = Wear { shader: String::new(), kind: building_kit::MaterialKind::Built, picture: None, cut_out: false, own: false };
    Some(Beside { wear, ends, uv: start, along: step(along), past: step(past), left })
}

/// A corner of a way that is walked, and the stretch after it.
#[derive(Copy, Clone, Debug)]
struct Knot {
    at: Vec3,
    stretch: usize,
    /// How far along the whole way it is, 0 to 1.
    share: f32,
}

fn at_share(way: &[Knot], share: f32) -> Vec3 {
    let after = way.partition_point(|k| k.share < share).clamp(1, way.len() - 1);
    let (a, b) = (way[after - 1], way[after]);
    let t = if b.share > a.share { (share - a.share) / (b.share - a.share) } else { 0.0 };
    add(a.at, scale(sub(b.at, a.at), t.clamp(0.0, 1.0)))
}

/// What the new faces wear instead of what is beside them.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub wear: Option<Wear>,
    /// How large the picture is on them, 1 as it is beside them.
    pub size: f32,
    /// Degrees it is turned.
    pub turn: f32,
}

impl Default for Surface {
    fn default() -> Surface {
        Surface { wear: None, size: 1.0, turn: 0.0 }
    }
}

impl Surface {
    fn face(&self, wear: &Wear, corners: [(Vec3, [f32; 2]); 3]) -> HandFace {
        let (s, c) = self.turn.to_radians().sin_cos();
        let by = 1.0 / self.size.max(0.01);
        let corners = corners.map(|([x, y, z], [u, v])| [x, y, z, by * (c * u - s * v), by * (s * u + c * v)]);
        HandFace { wear: self.wear.as_ref().unwrap_or(wear).clone(), corners }
    }
}

impl Beside {
    /// The place on the picture of `p`, on a face that goes on from the edge
    /// however much it bends there.
    fn uv_at(&self, p: Vec3) -> [f32; 2] {
        let way = normalize(sub(self.ends[1], self.ends[0]));
        let d = sub(p, self.ends[0]);
        let along = dot(d, way);
        let past = length(sub(d, scale(way, along)));
        std::array::from_fn(|k| self.uv[k] + along * self.along[k] + past * self.past[k])
    }
}

/// The faces between two open edges. Each stretch of either has one that
/// wears what is beside it.
pub fn bridge(from: &Shore, to: &Shore, surface: &Surface) -> Result<Vec<HandFace>, String> {
    for shore in [from, to] {
        let n = shore.line.points.len();
        if n < 2 {
            return Err("There is no edge there to bridge".into());
        }
        if n > MOST {
            return Err(format!("That edge has {n} corners, and a bridge follows at most {MOST}"));
        }
    }
    let Some(left) = from.left().or_else(|| to.left().map(|l| !l)) else {
        return Err("Nothing beside the edges has a material to go on with".into());
    };
    let a = from.turned(0, false);
    let far = |b: &[Knot]| -> f32 { (0..=16).map(|i| i as f32 / 16.0).map(|s| length(sub(at_share(&a, s), at_share(b, s)))).sum() };
    let orders = to.orders();
    let b = orders.into_iter().map(|b| (far(&b), b)).min_by(|x, y| x.0.total_cmp(&y.0)).map(|(_, b)| b).unwrap_or_default();

    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i + 1 < a.len() || j + 1 < b.len() {
        let first = j + 1 >= b.len() || i + 1 < a.len() && a[i + 1].share <= b[j + 1].share;
        // Each goes round the same way: a stretch of the first, or one of the
        // second backwards.
        let (corners, shore, stretch) = if first {
            i += 1;
            ([a[i - 1].at, a[i].at, b[j].at], from, a[i - 1].stretch)
        } else {
            j += 1;
            ([a[i].at, b[j].at, b[j - 1].at], to, b[j - 1].stretch)
        };
        let beside = shore.at(stretch).or_else(|| if first { to.at(0) } else { from.at(0) });
        let Some(beside) = beside else { continue };
        let [p, q, r] = corners.map(|p| (p, beside.uv_at(p)));
        out.push(surface.face(&beside.wear, if left { [p, q, r] } else { [p, r, q] }));
    }
    Ok(out)
}

/// The faces that shut one open edge. One that does not end where it began is
/// shut straight across. `kept` is a place on the side the thing is on.
pub fn fill(shore: &Shore, kept: Vec3, surface: &Surface) -> Result<Vec<HandFace>, String> {
    let points = &shore.line.points;
    if points.len() < 3 {
        return Err("That edge is a straight line: there is nothing round it to fill".into());
    }
    if points.len() > MOST {
        return Err(format!("That edge has {} corners, and a fill follows at most {MOST}", points.len()));
    }
    let long = |b: &&Beside| length(sub(b.ends[1], b.ends[0]));
    let most = shore.wears().into_iter().next();
    let beside = shore.beside.iter().flatten().filter(|b| Some(&b.wear) == most.as_ref()).max_by(|a, b| long(a).total_cmp(&long(b)));
    let beside = beside.ok_or("Nothing beside the edge has a material to go on with")?;

    // A shell seen from inside is shut for whoever is in it.
    let normal = normalize(mesh_edit::math::newell(points));
    let centre = shore.line.middle();
    let mut inside = 0.0;
    for b in shore.beside.iter().flatten() {
        let along = normalize(sub(b.ends[1], b.ends[0]));
        let to_part = scale(normal, dot(normal, sub(kept, centre)).signum());
        // `past` goes out of the part there, across the cut.
        let seen = scale(cross(along, scale(to_part, -1.0)), if b.left { 1.0 } else { -1.0 });
        inside += long(&b) * dot(seen, sub(centre, middle(b.ends[0], b.ends[1]))).signum();
    }
    let to_part = dot(normal, sub(kept, centre)) >= 0.0;
    let as_is = to_part == (inside >= 0.0);
    let way = normalize(sub(beside.ends[1], beside.ends[0]));
    let across = normalize(cross(normal, way));
    let across = if dot(across, sub(centre, beside.ends[0])) < 0.0 { scale(across, -1.0) } else { across };
    let uv = |p: Vec3| -> [f32; 2] {
        let d = sub(p, beside.ends[0]);
        std::array::from_fn(|k| beside.uv[k] + dot(d, way) * beside.along[k] + dot(d, across) * beside.past[k])
    };
    let faces = triangulate(points).into_iter().map(|t| {
        let [p, q, r] = t.map(|i| (points[i], uv(points[i])));
        surface.face(&beside.wear, if as_is { [p, q, r] } else { [p, r, q] })
    });
    Ok(faces.collect())
}

#[cfg(test)]
#[path = "joining_tests.rs"]
mod tests;
