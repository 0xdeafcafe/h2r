//! 2D trees: the surfaces a reference reaches, partitioned in its plane's
//! projection so the engine's point walk (front when `a*u + b*v - d >= 0`)
//! takes any point of a surface to it.
//!
//! A node's line is an edge of one of its surfaces, facing away from that
//! surface, or with more than [`FEW`] surfaces a line across `u` or `v`
//! where some of them start or end. A surface goes to a side it reaches
//! past [`LINE_EPS`]; one that reaches both goes to both, unsplit (the
//! matcher's polygon test decides). Two convex polygons that do not
//! overlap are separated by an edge line of one of them, so some line
//! always leaves each side with fewer surfaces than the node; when none
//! does, the surfaces overlap and the build is refused. Trees are shared
//! between references naming the same plane, flip and surfaces.
//!
//! The line taken has the fewest surfaces on both sides, then the sides
//! nearest each other in number. With more than [`FEW`] surfaces it is the
//! least of that difference and [`BOTH_COST`] for each surface on both
//! sides: of an uneven floor's many triangles, an edge at the rim leaves
//! none on both sides and takes one away, a node for each.

use std::collections::HashMap;

use tags::collision::{Child2d, Node2d};

use crate::geom::V3;
use crate::prep::Prepared;
use crate::query;
use crate::{Error, Limits, Result};

/// How far past a line a surface must reach to be on that side.
pub(crate) const LINE_EPS: f64 = 1e-4;
/// Candidate lines tried per node before trying every one.
const SAMPLE: usize = 96;
/// Up to this many surfaces a node's line is taken for the fewest on both
/// sides alone: the chain that can make is this long.
const FEW: usize = 16;
/// How much difference between a node's sides one surface on both is worth.
const BOTH_COST: usize = 4;
/// Lines tried across each axis where surfaces start, and as many where
/// they end, evenly over the surfaces.
const ACROSS: usize = 9;

pub(crate) type P2 = [f64; 2];

pub(crate) struct Trees2d<'a> {
    prep: &'a Prepared,
    limits: &'a Limits,
    pub nodes: Vec<Node2d>,
    cache: HashMap<(usize, bool, Vec<u32>), Child2d>,
}

pub(crate) struct Line {
    /// The polygon it is an edge of; no index of one for a line of none.
    pub(crate) owner: usize,
    pub(crate) n: P2,
    pub(crate) d: f64,
}

impl<'a> Trees2d<'a> {
    pub(crate) fn new(prep: &'a Prepared, limits: &'a Limits) -> Self {
        Self {
            prep,
            limits,
            nodes: Vec::new(),
            cache: HashMap::new(),
        }
    }

    /// The root of the tree over `surfaces` (sorted, distinct) on
    /// `plane` seen with `flip`.
    pub(crate) fn get(&mut self, plane: usize, flip: bool, surfaces: Vec<u32>) -> Result<Child2d> {
        let key = (plane, flip, surfaces);
        if let Some(&c) = self.cache.get(&key) {
            return Ok(c);
        }
        let [u, v] = query::axes(self.prep.planes[plane], flip);
        let polys: Vec<(u32, Vec<P2>)> = key
            .2
            .iter()
            .map(|&s| {
                let pts: Vec<P2> = self
                    .prep
                    .ring_points(s as usize)
                    .into_iter()
                    .map(|p: V3| [p[u], p[v]])
                    .collect();
                (s, pts)
            })
            .collect();
        let all: Vec<usize> = (0..polys.len()).collect();
        let root = self.node(&polys, all, 0)?;
        self.cache.insert(key, root);
        Ok(root)
    }

    fn node(&mut self, polys: &[(u32, Vec<P2>)], set: Vec<usize>, depth: usize) -> Result<Child2d> {
        if set.len() == 1 {
            return Ok(Child2d::Surface(polys[set[0]].0 as u16));
        }
        if depth > polys.len() + 1 {
            return Err(Error::Invalid("a 2D tree does not shrink".into()));
        }
        let few = set.len() <= FEW;
        let mut lines = candidates(polys, &set);
        let stride = (lines.len() / SAMPLE).max(1);
        let edges = lines.len();
        if !few {
            lines.extend(across(polys, &set));
        }
        let pick = |lines: &[Line], step: usize| {
            let mut best: Option<((usize, usize), usize, Vec<usize>, Vec<usize>)> = None;
            for (i, l) in (0..edges).step_by(step).chain(edges..lines.len()).map(|i| (i, &lines[i])) {
                let (front, back) = sides(polys, &set, l);
                if front.is_empty() || back.is_empty() || front.len() == set.len() || back.len() == set.len() {
                    continue;
                }
                let both = front.len() + back.len() - set.len();
                let uneven = front.len().abs_diff(back.len());
                let score = if few { (both, uneven) } else { (uneven + BOTH_COST * both, both) };
                if best.as_ref().is_none_or(|b| score < b.0) {
                    best = Some((score, i, front, back));
                }
            }
            best
        };
        let best = pick(&lines, stride).or_else(|| if stride > 1 { pick(&lines, 1) } else { None });
        let Some((_, i, front, back)) = best else {
            let (a, b) = overlapping_pair(polys, &set).unwrap_or((set[0], set[1]));
            return Err(Error::Overlap {
                a: polys[a].0 as usize,
                b: polys[b].0 as usize,
            });
        };
        let at = self.nodes.len();
        self.limits.check("2D node", at + 1)?;
        let l = &lines[i];
        self.nodes.push(Node2d {
            plane: [l.n[0] as f32, l.n[1] as f32, l.d as f32],
            back: Child2d::Surface(0x7fff),
            front: Child2d::Surface(0x7fff),
        });
        let b = self.node(polys, back, depth + 1)?;
        let f = self.node(polys, front, depth + 1)?;
        self.nodes[at].back = b;
        self.nodes[at].front = f;
        Ok(Child2d::Node(at as u16))
    }
}

/// Lines across `u` and across `v` where the set's polygons start and end,
/// [`ACROSS`] of each, belonging to none of them.
fn across(polys: &[(u32, Vec<P2>)], set: &[usize]) -> Vec<Line> {
    let mut out = Vec::new();
    for axis in 0..2 {
        let mut starts = Vec::with_capacity(set.len());
        let mut ends = Vec::with_capacity(set.len());
        for &i in set {
            let of = polys[i].1.iter().map(|p| p[axis]);
            starts.push(of.clone().fold(f64::INFINITY, f64::min));
            ends.push(of.fold(f64::NEG_INFINITY, f64::max));
        }
        let mut n = [0.0; 2];
        n[axis] = 1.0;
        for mut at in [starts, ends] {
            at.sort_unstable_by(f64::total_cmp);
            for k in 1..=ACROSS {
                let d = at[(at.len() - 1) * k / (ACROSS + 1)];
                // As the node holds it.
                out.push(Line { owner: usize::MAX, n, d: f64::from(d as f32) });
            }
        }
    }
    out
}

/// Two polygons of the set that no edge line of either separates: the
/// pair a refused node names. `None` when every pair is separable (the
/// set as a whole still found no line).
fn overlapping_pair(polys: &[(u32, Vec<P2>)], set: &[usize]) -> Option<(usize, usize)> {
    for (k, &a) in set.iter().enumerate() {
        for &b in &set[k + 1..] {
            if !separable(polys, &[a, b]) {
                return Some((a, b));
            }
        }
    }
    None
}

/// Whether an edge line of one of a pair of polygons leaves each on its
/// own side.
pub(crate) fn separable(polys: &[(u32, Vec<P2>)], pair: &[usize; 2]) -> bool {
    candidates(polys, pair).iter().any(|l| {
        let (front, back) = sides(polys, pair, l);
        !front.is_empty() && back.len() == 1
    })
}

/// Every edge line of the set's polygons, each facing away from its own
/// polygon.
pub(crate) fn candidates(polys: &[(u32, Vec<P2>)], set: &[usize]) -> Vec<Line> {
    let mut out = Vec::new();
    for &i in set {
        let pts = &polys[i].1;
        let c = pts.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0], a[1] + p[1]]);
        let c = [c[0] / pts.len() as f64, c[1] / pts.len() as f64];
        for k in 0..pts.len() {
            let (p, q) = (pts[k], pts[(k + 1) % pts.len()]);
            let e = [q[0] - p[0], q[1] - p[1]];
            let len = (e[0] * e[0] + e[1] * e[1]).sqrt();
            if len <= 1e-9 {
                continue;
            }
            let mut n = [e[1] / len, -e[0] / len];
            let mut d = n[0] * p[0] + n[1] * p[1];
            if n[0] * c[0] + n[1] * c[1] - d > 0.0 {
                n = [-n[0], -n[1]];
                d = -d;
            }
            out.push(Line { owner: i, n, d });
        }
    }
    out
}

/// The set's polygons in front of and behind a line; the line's own
/// polygon is behind it.
pub(crate) fn sides(polys: &[(u32, Vec<P2>)], set: &[usize], l: &Line) -> (Vec<usize>, Vec<usize>) {
    let (mut front, mut back) = (Vec::new(), Vec::new());
    for &i in set {
        if i == l.owner {
            back.push(i);
            continue;
        }
        let (lo, hi) = polys[i].1.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            let v = l.n[0] * p[0] + l.n[1] * p[1] - l.d;
            (lo.min(v), hi.max(v))
        });
        let f = hi > LINE_EPS;
        let b = lo < -LINE_EPS || !f;
        if f {
            front.push(i);
        }
        if b {
            back.push(i);
        }
    }
    (front, back)
}
