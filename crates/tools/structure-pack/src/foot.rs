//! Where a structure met the ground: the line to join new ground to.
//!
//! The line is measured, never drawn round. It is where the structure's
//! faces go into the level's ground, and the edges the two shared. Each
//! closed way round it is a [`Rim`], ready to be a `ground_edit::Join`'s
//! outline. A line that does not close is listed.

use std::collections::{BTreeMap, BTreeSet};

use mesh_edit::math::{Vec3, add, cross, dot, length, lerp, normalize, scale, sub};

use crate::level::{EMPTY, Level, grow, points};
use crate::matter::{Matter, Words, matter};
use crate::plan::Grid;
use crate::recipe::{Kind, Recipe};
use crate::rim::{Across, OpenEdge, Weld};
use crate::take::Taken;

/// Points of the line this close are one.
const WELD: f32 = 0.02;
/// Two loose ends this close are joined.
const GAP: f32 = 0.25;
/// A way round less than this many square units is not a rim.
const LEAST: f32 = 0.25;
/// An edge up to this far above the ground is on it.
const ON_GROUND: f32 = 0.1;
/// Ground up to this far above an edge hides it.
const BURIED: f32 = 3.0;
/// A floor's edge this near the ground line is met by ground.
const LEVEL: f32 = 0.3;
/// Room for someone to stand or crouch in.
const CROUCH: f32 = 0.7;

/// One closed way round where a structure met the ground, in level space.
#[derive(Clone, Debug, PartialEq)]
pub struct Rim {
    /// Counter-clockwise from above. The last joins the first.
    pub points: Vec<Vec3>,
    /// How much of it closes small gaps in what was measured.
    pub bridged: f32,
    /// How far the structure goes on below it, at its shallowest: new ground
    /// may dip this much and still meet it.
    pub deep: f32,
}

/// A part of the line that is no rim.
#[derive(Clone, Debug, PartialEq)]
pub struct Loose {
    pub at: Vec3,
    pub length: f32,
    pub why: Why,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// It does not come back round to where it began.
    Open,
    /// It goes round next to nothing.
    Small,
}

/// Where a structure stood.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Foot {
    /// Every stretch where ground meets it, closed way round or not.
    pub line: Vec<[Vec3; 2]>,
    pub rims: Vec<Rim>,
    pub loose: Vec<Loose>,
    /// Square units inside the rims where the floor was the ground itself,
    /// which stayed behind.
    pub bare: f32,
    /// By open edge: whether ground meets or hides it.
    pub grounded: Vec<bool>,
}

impl Foot {
    /// The height of the middle of the line, by its length. `None` when no
    /// ground met it.
    pub fn height(&self) -> Option<f32> {
        height_of(self.line.iter().copied())
    }
}

fn height_of(line: impl Iterator<Item = [Vec3; 2]>) -> Option<f32> {
    let mut parts: Vec<(f32, f32)> = line
        .map(|[a, b]| (0.5 * (a[2] + b[2]), length(sub(b, a))))
        .collect();
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = 0.5 * parts.iter().map(|p| p.1).sum::<f32>();
    let mut before = 0.0;
    let middle = parts.iter().find(|(_, long)| {
        before += long;
        before >= half
    });
    middle.map(|p| p.0)
}

/// The level's ground round a structure.
struct Ground {
    faces: Vec<[Vec3; 3]>,
    grid: Grid,
    cells: BTreeMap<usize, Vec<u32>>,
}

impl Ground {
    fn new(level: &Level, taken: &Taken, matters: &[Matter]) -> Ground {
        if taken.faces.is_empty() {
            // It has no box to look round.
            return Ground {
                faces: Vec::new(),
                grid: Grid::over(&[[0.0; 3]; 2], 1.0, 0.0),
                cells: BTreeMap::new(),
            };
        }
        let kept: BTreeSet<u32> = taken.faces.iter().map(|f| f.from).collect();
        let within = [
            taken.bounds[0].map(|x| x - 1.0),
            taken.bounds[1].map(|x| x + 1.0),
        ];
        let mut out = Ground {
            faces: Vec::new(),
            grid: Grid::over(&within, 1.0, 0.0),
            cells: BTreeMap::new(),
        };
        for (i, f) in level.structure.faces.iter().enumerate() {
            let is = matters.get(usize::from(f.material)).copied();
            if is != Some(Matter::Ground) || kept.contains(&(i as u32)) {
                continue;
            }
            let mut p = points(f);
            let mut bounds = EMPTY;
            p.into_iter().for_each(|p| grow(&mut bounds, p));
            if (0..3).any(|k| bounds[0][k] > within[1][k] || bounds[1][k] < within[0][k]) {
                continue;
            }
            // Counter-clockwise from the side that shows.
            let shown = f.corners.iter().fold([0.0; 3], |n, c| add(n, c.normal));
            if dot(cross(sub(p[1], p[0]), sub(p[2], p[0])), shown) < 0.0 {
                p.swap(1, 2);
            }
            let index = out.faces.len() as u32;
            let cells = &mut out.cells;
            out.grid
                .cover(p, |cell, _, _| cells.entry(cell).or_default().push(index));
            out.faces.push(p);
        }
        out
    }

    /// The faces over any of the cells a triangle is over.
    fn near(&self, p: [Vec3; 3]) -> BTreeSet<u32> {
        let mut out = BTreeSet::new();
        self.grid.cover(p, |cell, _, _| {
            out.extend(self.cells.get(&cell).into_iter().flatten());
        });
        out
    }

    /// The heights of the ground at a place, of what faces up.
    fn heights(&self, x: f32, y: f32) -> impl Iterator<Item = f32> + '_ {
        let cell = self.grid.at([x, y, 0.0]);
        let faces = cell.and_then(|c| self.cells.get(&c));
        faces
            .into_iter()
            .flatten()
            .filter_map(move |i| height(self.faces[*i as usize], x, y))
    }

    /// Whether ground meets `p` or hides it.
    fn hides(&self, p: Vec3) -> bool {
        self.heights(p[0], p[1])
            .any(|z| z >= p[2] - ON_GROUND && z <= p[2] + BURIED)
    }
}

/// The height of a face that faces up over a place it is over.
fn height(p: [Vec3; 3], x: f32, y: f32) -> Option<f32> {
    let turn = |a: Vec3, b: Vec3| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
    let of = [turn(p[1], p[2]), turn(p[2], p[0]), turn(p[0], p[1])];
    let all = of[0] + of[1] + of[2];
    if all <= 1e-9 || of.iter().any(|w| *w < -1e-4 * all) {
        return None;
    }
    Some((0..3).map(|k| of[k] / all * p[k][2]).sum())
}

/// Where the triangle `a` goes through the triangle `b`.
pub fn through(a: [Vec3; 3], b: [Vec3; 3]) -> Option<[Vec3; 2]> {
    let normal = normalize(cross(sub(b[1], b[0]), sub(b[2], b[0])));
    let off = a.map(|p| {
        let d = dot(normal, sub(p, b[0]));
        if d.abs() < 1e-4 { 0.0 } else { d }
    });
    let mut on: Vec<Vec3> = Vec::with_capacity(2);
    for k in 0..3 {
        let n = (k + 1) % 3;
        if off[k] == 0.0 {
            on.push(a[k]);
        }
        if off[k] * off[n] < 0.0 {
            on.push(lerp(a[k], a[n], off[k] / (off[k] - off[n])));
        }
    }
    // Three: it lies in the plane.
    let [mut from, mut to] = <[Vec3; 2]>::try_from(on).ok()?;
    for k in 0..3 {
        let side = sub(b[(k + 1) % 3], b[k]);
        let inward = normalize(cross(normal, side));
        let [s, e] = [from, to].map(|p| dot(inward, sub(p, b[k])));
        if s < -1e-5 && e < -1e-5 {
            return None;
        }
        if s < 0.0 && e >= 0.0 {
            from = lerp(from, to, s / (s - e));
        } else if e < 0.0 && s >= 0.0 {
            to = lerp(from, to, s / (s - e));
        }
    }
    (length(sub(to, from)) > 1e-3).then_some([from, to])
}

/// A stretch of the line, and how far the structure goes on below it.
#[derive(Copy, Clone)]
pub(crate) struct Part {
    ends: [Vec3; 2],
    deep: f32,
}

/// Where ground meets a structure, before the ways round it are looked for.
#[derive(Clone, Default)]
pub(crate) struct Met {
    parts: Vec<Part>,
    /// By open edge: whether ground meets or hides it.
    grounded: Vec<bool>,
}

impl Met {
    /// [`Foot::height`] of it.
    pub fn height(&self) -> Option<f32> {
        height_of(self.parts.iter().map(|part| part.ends))
    }

    /// The line and the edges on it. The rims, what is loose and what is
    /// bare are left empty.
    pub fn line(self) -> Foot {
        Foot {
            line: self.parts.iter().map(|part| part.ends).collect(),
            grounded: self.grounded,
            ..Foot::default()
        }
    }
}

/// A structure in the ground round it. Each part is worked out when it is
/// asked for: the ways round the foot go over every two stretches of the
/// line, and few callers want them.
pub(crate) struct Stood<'a> {
    taken: &'a Taken,
    matters: Vec<Matter>,
    ground: Ground,
}

impl<'a> Stood<'a> {
    pub fn new(level: &Level, taken: &'a Taken, words: &Words) -> Stood<'a> {
        let materials = level.structure.materials.iter();
        let matters: Vec<Matter> = materials.map(|m| matter(m, words)).collect();
        Stood {
            taken,
            ground: Ground::new(level, taken, &matters),
            matters,
        }
    }

    /// Whether ground meets one of the open edges, and whether it meets or
    /// hides it.
    fn meets(&self, recipe: &Recipe, e: &OpenEdge) -> [bool; 2] {
        let is = |face: u32| {
            let material = usize::from(self.taken.faces[face as usize].face.material);
            let is = self.matters.get(material).copied();
            is.unwrap_or(Matter::Unseen)
        };
        let flush = match e.across {
            Across::Left {
                matter: Matter::Ground,
                ..
            } => true,
            // The edge of ground that came along.
            Across::Cut(_) => is(e.face) == Matter::Ground,
            _ => false,
        };
        // A floor or paving that went on, level with the ground.
        let paved = recipe.kind != Kind::Room
            && e.across != Across::Open
            && e.normal[2] > 0.7
            && e.ends.iter().all(|p| (p[2] - recipe.ground).abs() < LEVEL);
        let meets = e.door.is_none() && (flush || paved);
        let middle = scale(add(e.ends[0], e.ends[1]), 0.5);
        let hidden = || {
            [e.ends[0], middle, e.ends[1]]
                .iter()
                .all(|p| self.ground.hides(*p))
        };
        [meets, meets || hidden()]
    }

    /// Whether ground meets or hides one of the open edges.
    pub fn grounds(&self, recipe: &Recipe, e: &OpenEdge) -> bool {
        self.meets(recipe, e)[1]
    }

    /// Where the faces go into the ground, whatever the recipe says of it.
    pub fn crossed(&self) -> Vec<Part> {
        let mut out = Vec::new();
        for f in &self.taken.faces {
            let p = points(&f.face);
            let low = p.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
            for i in self.ground.near(p) {
                if let Some(ends) = through(p, self.ground.faces[i as usize]) {
                    let deep = (ends[0][2].min(ends[1][2]) - low).max(0.0);
                    out.push(Part { ends, deep });
                }
            }
        }
        out
    }

    /// The whole line: where the faces cross, and the edges ground meets.
    pub fn met(&self, recipe: &Recipe, crossed: &[Part], edges: &[OpenEdge]) -> Met {
        let mut out = Met {
            parts: crossed.to_vec(),
            grounded: Vec::with_capacity(edges.len()),
        };
        for e in edges {
            let [meets, grounded] = self.meets(recipe, e);
            if meets {
                out.parts.push(Part {
                    ends: e.ends,
                    deep: 0.0,
                });
            }
            out.grounded.push(grounded);
        }
        out
    }

    /// The line with the ways round it, for new ground to join.
    pub fn foot(&self, met: Met) -> Foot {
        if self.taken.faces.is_empty() {
            return Foot::default();
        }
        let mut out = trace(&met.parts);
        out.bare = bare(self.taken, &self.ground, &out.rims);
        let line = met.line();
        (out.line, out.grounded) = (line.line, line.grounded);
        out
    }
}

/// Measures where `taken` met the ground. `edges` are its open edges.
pub fn foot(
    level: &Level,
    recipe: &Recipe,
    taken: &Taken,
    edges: &[OpenEdge],
    words: &Words,
) -> Foot {
    let stood = Stood::new(level, taken, words);
    stood.foot(stood.met(recipe, &stood.crossed(), edges))
}

/// The line as points and the links between them, every meeting a point.
struct Net {
    weld: Weld,
    links: Vec<BTreeSet<usize>>,
    /// The shallowest stretch at each point.
    deep: Vec<f32>,
    bridges: BTreeSet<[usize; 2]>,
}

impl Net {
    fn new(parts: &[Part]) -> Net {
        let mut net = Net {
            weld: Weld::new(WELD),
            links: Vec::new(),
            deep: Vec::new(),
            bridges: BTreeSet::new(),
        };
        for (i, part) in parts.iter().enumerate() {
            let [a, b] = part.ends;
            let mut stops = vec![0.0, 1.0];
            for (j, other) in parts.iter().enumerate() {
                if i != j {
                    stops.extend(meetings(part.ends, other.ends));
                }
            }
            stops.sort_by(f32::total_cmp);
            let at: Vec<usize> = stops.iter().map(|t| net.point(lerp(a, b, *t))).collect();
            for pair in at.windows(2) {
                net.link(pair[0], pair[1]);
            }
            for n in at {
                net.deep[n] = net.deep[n].min(part.deep);
            }
        }
        net
    }

    fn point(&mut self, p: Vec3) -> usize {
        let n = self.weld.at(p);
        if n == self.links.len() {
            self.links.push(BTreeSet::new());
            self.deep.push(f32::INFINITY);
        }
        n
    }

    fn link(&mut self, a: usize, b: usize) {
        if a != b {
            self.links[a].insert(b);
            self.links[b].insert(a);
        }
    }

    fn far(&self, a: usize, b: usize) -> f32 {
        length(sub(self.weld.points[a], self.weld.points[b]))
    }

    /// Links loose ends that are close, the closest first.
    fn bridge(&mut self) {
        let ends: Vec<usize> = (0..self.links.len())
            .filter(|n| self.links[*n].len() == 1)
            .collect();
        let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
        for (i, a) in ends.iter().enumerate() {
            for b in &ends[i + 1..] {
                let far = self.far(*a, *b);
                if far <= GAP && !self.links[*a].contains(b) {
                    pairs.push((far, *a, *b));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        for (_, a, b) in pairs {
            if self.links[a].len() == 1 && self.links[b].len() == 1 {
                self.link(a, b);
                self.bridges.insert([a, b]);
            }
        }
    }

    /// Takes off every end that leads nowhere, and says what that was.
    fn prune(&mut self) -> Vec<Loose> {
        let mut off: Vec<[usize; 2]> = Vec::new();
        let mut ends: Vec<usize> = (0..self.links.len())
            .filter(|n| self.links[*n].len() == 1)
            .collect();
        while let Some(n) = ends.pop() {
            let Some(to) = self.links[n].pop_first() else {
                continue;
            };
            self.links[to].remove(&n);
            off.push([n, to]);
            if self.links[to].len() == 1 {
                ends.push(to);
            }
        }
        // Those that hang together are one.
        let mut group: Vec<usize> = (0..self.links.len()).collect();
        let root = |group: &[usize], mut n: usize| {
            while group[n] != n {
                n = group[n];
            }
            n
        };
        for [a, b] in &off {
            let (a, b) = (root(&group, *a), root(&group, *b));
            group[a.max(b)] = a.min(b);
        }
        let mut lengths: BTreeMap<usize, f32> = BTreeMap::new();
        for [a, b] in &off {
            *lengths.entry(root(&group, *a)).or_default() += self.far(*a, *b);
        }
        lengths
            .into_iter()
            .map(|(n, length)| Loose {
                at: self.weld.points[n],
                length,
                why: Why::Open,
            })
            .collect()
    }

    /// The points that hang together with `from`.
    fn reach(&self, from: usize, seen: &mut [bool]) -> Vec<usize> {
        let (mut out, mut next) = (Vec::new(), vec![from]);
        seen[from] = true;
        while let Some(n) = next.pop() {
            out.push(n);
            for to in &self.links[n] {
                if !std::mem::replace(&mut seen[*to], true) {
                    next.push(*to);
                }
            }
        }
        out
    }

    /// The way round the outside, counter-clockwise from above, as closed
    /// ways that pass no point twice.
    fn outside(&self, group: &[usize]) -> Vec<Vec<usize>> {
        let at = |n: usize| self.weld.points[n];
        let first = group.iter().copied().min_by(|a, b| {
            let (a, b) = (at(*a), at(*b));
            a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1]))
        });
        let Some(start) = first else {
            return Vec::new();
        };
        let way = |from: usize, to: usize| {
            let d = sub(at(to), at(from));
            let far = d[0].hypot(d[1]).max(1e-9);
            [d[0] / far, d[1] / far]
        };
        // Coming to a point, the outside is on the right: the first link
        // counter-clockwise from the way back is the outermost.
        let next = |n: usize, back: [f32; 2]| {
            let turn = |to: &usize| {
                let w = way(n, *to);
                let c = back[0] * w[0] + back[1] * w[1];
                let s = back[0] * w[1] - back[1] * w[0];
                // Grows with the angle; the way back itself comes last.
                let turn = if s >= 0.0 { 1.0 - c } else { 3.0 + c };
                if turn < 1e-6 { 4.0 } else { turn }
            };
            self.links[n]
                .iter()
                .copied()
                .min_by(|a, b| turn(a).total_cmp(&turn(b)))
        };
        // Nothing is further that way than the start.
        let Some(first) = next(start, [-1.0, 0.0]) else {
            return Vec::new();
        };
        let most = 2 * group.iter().map(|n| self.links[*n].len()).sum::<usize>();
        let (mut path, mut rings) = (vec![start], Vec::new());
        let (mut n, mut to) = (start, first);
        for _ in 0..most {
            let back = way(to, n);
            n = to;
            if let Some(had) = path.iter().position(|p| *p == n) {
                let ring = path.split_off(had);
                rings.push(ring);
            }
            path.push(n);
            let Some(on) = next(n, back) else { break };
            if n == start && on == first {
                break;
            }
            to = on;
        }
        rings
    }
}

/// How far along `a` a stretch `b` touches or crosses it, seen from above.
fn meetings(a: [Vec3; 2], b: [Vec3; 2]) -> Vec<f32> {
    let run = sub(a[1], a[0]);
    let long = dot(run, run);
    let mut out = Vec::new();
    for p in b {
        let t = dot(sub(p, a[0]), run) / long;
        if t > 0.0 && t < 1.0 && length(sub(p, lerp(a[0], a[1], t))) <= WELD {
            out.push(t);
        }
    }
    let other = sub(b[1], b[0]);
    let whole = run[0] * other[1] - run[1] * other[0];
    if whole.abs() > 1e-9 {
        let d = sub(b[0], a[0]);
        let t = (d[0] * other[1] - d[1] * other[0]) / whole;
        let u = (d[0] * run[1] - d[1] * run[0]) / whole;
        let inside = |t: f32| t > 0.0 && t < 1.0;
        if inside(t) && inside(u) {
            let apart = lerp(a[0], a[1], t)[2] - lerp(b[0], b[1], u)[2];
            if apart.abs() <= WELD {
                out.push(t);
            }
        }
    }
    out
}

/// Twice the area a way round holds, seen from above; counter-clockwise is
/// above zero.
fn twice_round(points: &[Vec3]) -> f32 {
    (0..points.len())
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            a[0] * b[1] - a[1] * b[0]
        })
        .sum()
}

/// Whether a place is inside a way round, seen from above.
fn holds(points: &[Vec3], x: f32, y: f32) -> bool {
    let mut inside = false;
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            inside = !inside;
        }
    }
    inside
}

/// The closed ways round the line, and what is left of it.
fn trace(parts: &[Part]) -> Foot {
    let mut net = Net::new(parts);
    net.bridge();
    let mut out = Foot {
        loose: net.prune(),
        ..Foot::default()
    };
    let mut seen: Vec<bool> = net.links.iter().map(BTreeSet::is_empty).collect();
    for n in 0..net.links.len() {
        if seen[n] {
            continue;
        }
        let group = net.reach(n, &mut seen);
        for ring in net.outside(&group) {
            if ring.len() < 3 {
                continue;
            }
            let points: Vec<Vec3> = ring.iter().map(|n| net.weld.points[*n]).collect();
            let round = (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]]);
            if 0.5 * twice_round(&points) < LEAST {
                out.loose.push(Loose {
                    at: points[0],
                    length: round.map(|[a, b]| net.far(a, b)).sum(),
                    why: Why::Small,
                });
                continue;
            }
            out.rims.push(Rim {
                bridged: round
                    .filter(|[a, b]| net.bridges.contains(&[*a.min(b), *a.max(b)]))
                    .map(|[a, b]| net.far(a, b))
                    .sum(),
                deep: ring
                    .iter()
                    .map(|n| net.deep[*n])
                    .fold(f32::INFINITY, f32::min),
                points: straightened(points),
            });
        }
    }
    // What stood inside another is under its floor.
    let rims = out.rims.clone();
    out.rims.retain(|r| {
        let [x, y, _] = r.points[0];
        !rims.iter().any(|o| o != r && holds(&o.points, x, y))
    });
    out
}

/// Without the points that lie on the line between their neighbours.
fn straightened(mut points: Vec<Vec3>) -> Vec<Vec3> {
    let mut i = 0;
    while points.len() > 3 && i < points.len() {
        let n = points.len();
        let (a, b, c) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
        let run = sub(c, a);
        let t = dot(sub(b, a), run) / dot(run, run).max(1e-12);
        if (0.0..=1.0).contains(&t) && length(sub(b, lerp(a, c, t))) < 1e-3 {
            points.remove(i);
        } else {
            i += 1;
        }
    }
    points
}

/// The square units inside `rims` where someone stood on the ground itself:
/// going up from it, nothing comes first, or a ceiling does.
fn bare(taken: &Taken, ground: &Ground, rims: &[Rim]) -> f32 {
    const STEP: f32 = 0.5;
    let grid = Grid::over(&taken.bounds, STEP, 0.0);
    // By cell: the middle height of each face over it, and whether it faces
    // up.
    let mut over: BTreeMap<usize, Vec<(f32, bool)>> = BTreeMap::new();
    for f in &taken.faces {
        let up = f.face.corners.iter().map(|c| c.normal[2]).sum::<f32>();
        if up.abs() > 0.3 {
            grid.cover(points(&f.face), |cell, low, high| {
                let faces = over.entry(cell).or_default();
                faces.push((0.5 * (low + high), up > 0.0));
            });
        }
    }
    let empty = (0..grid.len()).filter(|cell| {
        let [x, y] = grid.middle(*cell);
        if !rims.iter().any(|r| holds(&r.points, x, y)) {
            return false;
        }
        let Some(z) = ground.heights(x, y).reduce(f32::max) else {
            return false;
        };
        let above = over.get(cell).into_iter().flatten();
        above
            .filter(|(at, _)| *at >= z - ON_GROUND)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .is_none_or(|(at, up)| !up && at - z > CROUCH)
    });
    empty.count() as f32 * STEP * STEP
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{STONE, Sketch, recipe};
    use crate::recipe::Volume;
    use crate::rim::rim;
    use crate::take::take;

    fn stood(level: &Level) -> Foot {
        let all = vec![Volume::Prism {
            prism: vec![[-19.0, -19.0], [19.0, -19.0], [19.0, 19.0], [-19.0, 19.0]],
            from: -9.0,
            to: 9.0,
        }];
        let (recipe, words) = (recipe(all), Words::default());
        let taken = take(level, &recipe, &words);
        let edges = rim(level, &taken, &words);
        foot(level, &recipe, &taken, &edges, &words)
    }

    fn on_ground() -> Sketch {
        let mut s = Sketch::new();
        s.ground([-20.0, -20.0], [20.0, 20.0], 0.0);
        s
    }

    /// Upright, from a unit below the ground.
    fn wall(s: &mut Sketch, a: [f32; 2], b: [f32; 2]) {
        let at = |p: [f32; 2], z: f32| [p[0], p[1], z];
        s.quad([at(a, -1.0), at(b, -1.0), at(b, 3.0), at(a, 3.0)], STONE);
    }

    #[test]
    fn a_building_in_the_ground_has_one_rim() {
        let mut s = on_ground();
        s.cuboid([1.0, 2.0, -1.0], [7.0, 6.0, 3.0], STONE);
        let foot = stood(&s.level());
        assert_eq!((foot.rims.len(), foot.loose.len()), (1, 0), "{foot:?}");
        let rim = &foot.rims[0];
        assert_eq!(rim.points.len(), 4, "{rim:?}");
        assert!((0.5 * twice_round(&rim.points) - 24.0).abs() < 0.01);
        assert!(rim.points.iter().all(|p| p[2].abs() < 1e-4));
        assert!((rim.deep - 1.0).abs() < 1e-3 && rim.bridged == 0.0);
        assert_eq!(foot.bare, 0.0, "it is solid");
    }

    #[test]
    fn walls_that_run_into_each_other_are_one_rim_round_the_outside() {
        let mut s = on_ground();
        s.cuboid([0.0, 0.0, -1.0], [6.0, 4.0, 3.0], STONE);
        s.cuboid([4.0, 1.0, -1.0], [9.0, 3.0, 2.0], STONE);
        s.cuboid([-9.0, -9.0, -1.0], [-6.0, -6.0, 2.0], STONE);
        let foot = stood(&s.level());
        let mut areas: Vec<f32> = foot
            .rims
            .iter()
            .map(|r| 0.5 * twice_round(&r.points))
            .collect();
        areas.sort_by(f32::total_cmp);
        assert_eq!(areas.len(), 2, "{foot:?}");
        assert!(
            (areas[0] - 9.0).abs() < 0.01 && (areas[1] - 30.0).abs() < 0.01,
            "{areas:?}"
        );
    }

    #[test]
    fn a_line_that_does_not_close_is_listed_and_a_small_gap_is_closed() {
        let corners = [[0.0, 0.0], [6.0, 0.0], [6.0, 4.0], [0.0, 4.0]];
        let mut s = on_ground();
        for i in 0..3 {
            wall(&mut s, corners[i], corners[i + 1]);
        }
        let foot = stood(&s.level());
        assert_eq!((foot.rims.len(), foot.loose.len()), (0, 1), "{foot:?}");
        assert!((foot.loose[0].length - 16.0).abs() < 0.01);
        assert_eq!(foot.loose[0].why, Why::Open);

        // The fourth wall stops 0.2 short.
        wall(&mut s, corners[3], [0.0, 0.2]);
        let foot = stood(&s.level());
        assert_eq!((foot.rims.len(), foot.loose.len()), (1, 0), "{foot:?}");
        assert!((foot.rims[0].bridged - 0.2).abs() < 0.01);
    }

    #[test]
    fn a_floor_of_ground_is_measured() {
        let mut s = on_ground();
        s.cuboid([0.0, 0.0, -1.0], [8.0, 8.0, 3.0], STONE);
        // Its ceiling, seen from inside.
        s.quad(
            [
                [1.0, 7.0, 2.5],
                [7.0, 7.0, 2.5],
                [7.0, 1.0, 2.5],
                [1.0, 1.0, 2.5],
            ],
            STONE,
        );
        let foot = stood(&s.level());
        assert!((foot.bare - 36.0).abs() < 7.0, "{}", foot.bare);
    }

    #[test]
    fn the_line_alone_is_the_line_of_the_whole_foot() {
        let mut s = on_ground();
        s.cuboid([1.0, 2.0, -1.0], [7.0, 6.0, 3.0], STONE);
        wall(&mut s, [-9.0, -9.0], [-4.0, -9.0]);
        let (level, words) = (s.level(), Words::default());
        let all = recipe(vec![Volume::Prism {
            prism: vec![[-19.0, -19.0], [19.0, -19.0], [19.0, 19.0], [-19.0, 19.0]],
            from: -9.0,
            to: 9.0,
        }]);
        let taken = take(&level, &all, &words);
        let edges = rim(&level, &taken, &words);
        let whole = foot(&level, &all, &taken, &edges, &words);
        let stood = Stood::new(&level, &taken, &words);
        let line = stood.met(&all, &stood.crossed(), &edges).line();
        assert!(!line.line.is_empty() && line.grounded.contains(&true));
        assert_eq!((&line.line, &line.grounded), (&whole.line, &whole.grounded));
        assert!(line.height().is_some());
        assert_eq!(line.height(), whole.height());
        let each: Vec<bool> = edges.iter().map(|e| stood.grounds(&all, e)).collect();
        assert_eq!(each, whole.grounded);
        // Only the whole has the ways round it.
        assert_eq!((line.rims.len(), whole.rims.len()), (0, 1));

        // Nothing taken stands nowhere.
        let nothing = Taken {
            bounds: EMPTY,
            ..Taken::default()
        };
        assert_eq!(foot(&level, &all, &nothing, &[], &words), Foot::default());
    }

    #[test]
    fn an_edge_the_ground_hides_is_not_left_open() {
        // Four walls with no bottom: the open edges are the lower ones,
        // under the ground, and the upper ones, which are not.
        let mut s = on_ground();
        let corners = [[0.0, 0.0], [6.0, 0.0], [6.0, 4.0], [0.0, 4.0]];
        for i in 0..4 {
            wall(&mut s, corners[i], corners[(i + 1) % 4]);
        }
        let foot = stood(&s.level());
        assert_eq!(foot.grounded.iter().filter(|g| **g).count(), 4);
        assert_eq!(foot.grounded.len(), 8);
    }
}
