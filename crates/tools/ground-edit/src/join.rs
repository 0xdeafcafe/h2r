//! Joins: where the ground stops at a mesh piece, a cave's mouth or a
//! building's floor, and meets it corner for corner.
//!
//! A join is the piece's open rim, seen from above. The cells it covers or
//! crosses are taken out of the sheet, and a strip of triangles fills the
//! gap between the sheet's edge and the rim, using the rim's own corners and
//! the sheet's own samples, so there is no crack on either side. The strip
//! is worked out when it is asked for, so it follows later strokes.
//!
//! A cave dug in the ground ([`crate::cave`]) has a join a mouth, which it
//! makes and takes away itself. A structure from a library is placed the same
//! way: the placer moves the rim it measured to where the piece stands,
//! applies one [`crate::Op::Join`] a rim, and draws and collides with
//! [`Ground::strips`] beside the piece's own triangles.

use std::collections::BTreeMap;

use mesh_edit::Falloff;
use serde::{Deserialize, Serialize};

use crate::cave::is_mouth;
use crate::outline::{Outline, area, cross, meet, sub};
use crate::sheet::{Bits, CELL, Draft, Ground, Z_UNITS};
use crate::{Result, bad, within};

/// The ground's edge at a mesh piece: one closed rim. A piece that meets the
/// ground along several has a join for each.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Join {
    /// Joining again under the same name moves the join. Ground the first one
    /// eased stays as it was left.
    pub id: String,
    /// The piece's open rim, corner by corner, either way round.
    pub outline: Vec<[f32; 3]>,
    /// How far the ground round the rim eases to its height, in world units.
    /// At 0 only the strip bends.
    #[serde(default)]
    pub blend: f32,
}

/// The triangles between the ground and one join.
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub id: String,
    /// The ground's samples round the gap, then the piece's corners.
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Counter-clockwise seen from above.
    pub triangles: Vec<[u16; 3]>,
}

/// The cells a join takes out: a box of cells with one clear cell all round.
struct Mask {
    first: [i64; 2],
    size: [usize; 2],
    on: Vec<bool>,
}

impl Join {
    fn rim(&self) -> Result<Outline> {
        let o = Outline::new("join", self.outline.iter().map(|p| [f64::from(p[0]), f64::from(p[1])]).collect())?;
        for p in &self.outline {
            within("join height", p[2], -4_096.0, 4_096.0)?;
        }
        Ok(o)
    }

    /// Whether ops that remake whole areas leave the ground at `p` alone: what
    /// the join took, eased to its rim, and a little round it for the strip.
    fn keeps(&self, rim: &Outline, p: [f64; 2]) -> bool {
        let round = f64::from(self.blend) + 2.0 * CELL;
        let (lo, hi) = rim.bounds();
        (0..2).all(|a| p[a] >= lo[a] - round && p[a] <= hi[a] + round) && rim.depth(p) >= -round
    }

    /// The ground with this join on it.
    pub(crate) fn draft(&self, base: &Ground) -> Result<Draft> {
        let blend = within("join blend", self.blend, 0.0, 64.0)?;
        if self.id.is_empty() || is_mouth(&self.id) {
            return Err(bad("join", "it needs a name, and not one a cave's mouth has"));
        }
        let rim = self.rim()?;
        let mut joins: Vec<Join> = base.joins().iter().filter(|j| j.id != self.id).cloned().collect();
        meets(base, &joins, self)?;
        joins.push(self.clone());
        let mut out = Draft { joins: Some(joins), ..Draft::default() };
        if blend > 0.0 {
            let (lo, hi) = rim.bounds();
            for [c, r] in base.samples_in(lo.map(|v| v - blend), hi.map(|v| v + blend)) {
                out.visited += 1;
                let p = base.place(c, r);
                let near = rim.nearest(p);
                let w = if rim.inside(p) { 1.0 } else { f64::from(Falloff::Smooth.weight((near.distance / blend) as f32)) };
                if w > 0.0 {
                    let end = |k: usize| f64::from(self.outline[k % self.outline.len()][2]);
                    let (a, b) = (end(near.edge), end(near.edge + 1));
                    let (h, z) = (f64::from(base.height(c, r)), (a + (b - a) * near.along) * Z_UNITS);
                    out.heights.push((base.sample_index(c, r) as u32, (h + (z - h) * w).round() as i32));
                }
            }
        }
        Ok(out)
    }
}

/// Checks that `join` lies on the ground, that a strip fits round it, and
/// that it takes nothing one of `others` does.
pub(crate) fn meets(base: &Ground, others: &[Join], join: &Join) -> Result<()> {
    let rim = join.rim()?;
    let mine = Mask::of(base, &rim).ok_or_else(|| bad("join", "the outline leaves the ground"))?;
    strip(base, join, &rim, &mine)?;
    let taken: Vec<usize> = mine.cells(base).collect();
    for other in others {
        let theirs = other.rim().ok().and_then(|o| Mask::of(base, &o));
        if theirs.is_some_and(|m| m.cells(base).any(|i| taken.binary_search(&i).is_ok())) {
            return Err(bad("join", format!("it overlaps the join \"{}\"", other.id)));
        }
    }
    Ok(())
}

/// The ground with join `id` taken off: the sheet is whole again there.
pub(crate) fn unjoin(base: &Ground, id: &str) -> Result<Draft> {
    if is_mouth(id) {
        return Err(bad("join", format!("\"{id}\" is a cave's mouth: fill in the cave")));
    }
    let joins: Vec<Join> = base.joins().iter().filter(|j| j.id != id).cloned().collect();
    if joins.len() == base.joins().len() {
        return Err(bad("join", format!("there is no join \"{id}\"")));
    }
    Ok(Draft { joins: Some(joins), ..Draft::default() })
}

/// The cells every join of `ground` takes out.
pub(crate) fn covered(ground: &Ground, joins: &[Join]) -> Bits {
    let [w, h] = ground.cells();
    let mut out = Bits::new(w * h);
    // Each was checked when it was made.
    for mask in joins.iter().filter_map(|j| Mask::of(ground, &j.rim().ok()?)) {
        for i in mask.cells(ground) {
            out.set(i, true);
        }
    }
    out
}

/// Whether some join, or the roof of a cave, keeps the ground at a place as
/// it is.
pub(crate) fn keeper(ground: &Ground) -> impl Fn([f64; 2]) -> bool + '_ {
    let rims: Vec<_> = ground.joins().iter().filter_map(|j| Some((j, j.rim().ok()?))).collect();
    let over_cave = ground.over_cave();
    move |p| over_cave(p) || rims.iter().any(|(j, rim)| j.keeps(rim, p))
}

impl Ground {
    /// The strip between the ground and each join, in the order they were
    /// made.
    pub fn strips(&self) -> Result<Vec<Strip>> {
        self.joins()
            .iter()
            .map(|j| {
                let rim = j.rim()?;
                let mask = Mask::of(self, &rim).ok_or_else(|| bad("join", "the outline leaves the ground"))?;
                strip(self, j, &rim, &mask)
            })
            .collect()
    }
}

impl Mask {
    /// The cells `rim` covers, crosses or touches; `None` when one is off the
    /// sheet. What is left outside is one piece that meets itself only along
    /// whole edges: a cell the rim walls in, or one that touches the rest by
    /// a corner, is taken too.
    fn of(ground: &Ground, rim: &Outline) -> Option<Mask> {
        let (o, n) = (ground.origin(), ground.cells());
        // From here on, one unit is one cell.
        let local = Outline(rim.0.iter().map(|p| [0, 1].map(|a| (p[a] - o[a]) / CELL)).collect());
        let (lo, hi) = local.bounds();
        if (0..2).any(|a| lo[a] < 1.0 || hi[a] >= n[a] as f64) {
            return None;
        }
        let first = [0, 1].map(|a| lo[a].floor() as i64 - 2);
        let size = [0, 1].map(|a| (hi[a].floor() as i64 + 2 - first[a]) as usize);
        let mut m = Mask { first, size, on: vec![false; size[0] * size[1]] };
        for e in 0..local.0.len() {
            let (a, b) = local.edge(e);
            let span = |k: usize| {
                let (lo, hi) = (a[k].min(b[k]).floor() as i64 - 1, a[k].max(b[k]).floor() as i64);
                (lo - first[k]) as usize..=(hi - first[k]) as usize
            };
            for y in span(1) {
                for x in span(0) {
                    if crosses(a, b, m.corner(x, y)) {
                        m.on[y * size[0] + x] = true;
                    }
                }
            }
        }
        for y in 1..size[1] - 1 {
            for x in 1..size[0] - 1 {
                let i = y * size[0] + x;
                if !m.on[i] {
                    m.on[i] = local.inside(m.corner(x, y).map(|v| v + 0.5));
                }
            }
        }
        while m.close_corners() | m.close_islands() {}
        Some(m)
    }

    fn corner(&self, x: usize, y: usize) -> [f64; 2] {
        [(self.first[0] + x as i64) as f64, (self.first[1] + y as i64) as f64]
    }

    /// Takes the cells beside two taken ones that touch at a corner only.
    fn close_corners(&mut self) -> bool {
        let w = self.size[0];
        let mut any = false;
        for y in 0..self.size[1] - 1 {
            for x in 0..w - 1 {
                let four = [y * w + x, y * w + x + 1, (y + 1) * w + x, (y + 1) * w + x + 1];
                let [sw, se, nw, ne] = four.map(|i| self.on[i]);
                if (sw && ne && !se && !nw) || (se && nw && !sw && !ne) {
                    four.iter().for_each(|&i| self.on[i] = true);
                    any = true;
                }
            }
        }
        any
    }

    /// Takes the cells that cannot be reached from outside.
    fn close_islands(&mut self) -> bool {
        let [w, h] = self.size;
        let mut out = self.on.clone();
        out[0] = true;
        let mut open = vec![0usize];
        while let Some(i) = open.pop() {
            let (x, y) = (i % w, i / w);
            let next = [(x > 0).then(|| i - 1), (x + 1 < w).then_some(i + 1), (y > 0).then(|| i - w), (y + 1 < h).then_some(i + w)];
            for k in next.into_iter().flatten() {
                if !out[k] {
                    out[k] = true;
                    open.push(k);
                }
            }
        }
        // What the flood and the mask both missed is walled in.
        let mut any = false;
        for (on, reached) in self.on.iter_mut().zip(out) {
            if !reached {
                *on = true;
                any = true;
            }
        }
        any
    }

    /// The taken cells, as the sheet numbers them, ascending.
    fn cells<'a>(&'a self, ground: &'a Ground) -> impl Iterator<Item = usize> + 'a {
        let w = self.size[0];
        (0..self.on.len()).filter(|&i| self.on[i]).map(move |i| {
            let (x, y) = (self.first[0] + (i % w) as i64, self.first[1] + (i / w) as i64);
            ground.cell_index(x as usize, y as usize)
        })
    }

    /// The samples round the taken cells, counter-clockwise.
    fn rim(&self) -> Option<Vec<[usize; 2]>> {
        let [w, h] = self.size;
        let on = |x: usize, y: usize| self.on[y * w + x];
        let mut next: BTreeMap<[usize; 2], [usize; 2]> = BTreeMap::new();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                if !on(x, y) {
                    continue;
                }
                let sides = [
                    (on(x, y - 1), [x, y], [x + 1, y]),
                    (on(x + 1, y), [x + 1, y], [x + 1, y + 1]),
                    (on(x, y + 1), [x + 1, y + 1], [x, y + 1]),
                    (on(x - 1, y), [x, y + 1], [x, y]),
                ];
                for (_, a, b) in sides.into_iter().filter(|s| !s.0) {
                    next.insert(a, b);
                }
            }
        }
        let start = *next.keys().next()?;
        let mut ring = vec![start];
        let mut at = *next.get(&start)?;
        while at != start && ring.len() <= next.len() {
            ring.push(at);
            at = *next.get(&at)?;
        }
        (ring.len() == next.len())
            .then(|| ring.iter().map(|p| [0, 1].map(|a| (self.first[a] + p[a] as i64) as usize)).collect())
    }
}

/// Whether segment `ab` meets the unit square whose low corner is `lo`.
fn crosses(a: [f64; 2], b: [f64; 2], lo: [f64; 2]) -> bool {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for k in 0..2 {
        let d = b[k] - a[k];
        if d == 0.0 {
            if a[k] < lo[k] || a[k] > lo[k] + 1.0 {
                return false;
            }
        } else {
            let (u, v) = ((lo[k] - a[k]) / d, (lo[k] + 1.0 - a[k]) / d);
            t0 = t0.max(u.min(v));
            t1 = t1.min(u.max(v));
        }
    }
    // A touch counts, so the strip is never without width.
    t0 <= t1 + 1e-9
}

fn strip(ground: &Ground, join: &Join, rim: &Outline, mask: &Mask) -> Result<Strip> {
    let failed = || bad("join", format!("no strip fits between the ground and \"{}\"", join.id));
    let edge = mask.rim().ok_or_else(failed)?;
    let n = edge.len();
    let mut positions: Vec<[f32; 3]> = edge
        .iter()
        .map(|&[c, r]| {
            let p = ground.place(c, r);
            [p[0] as f32, p[1] as f32, ground.z(c, r)]
        })
        .collect();
    positions.extend_from_slice(&join.outline);
    if positions.len() > usize::from(u16::MAX) {
        return Err(failed());
    }
    let flat: Vec<[f64; 2]> = positions.iter().map(|p| [f64::from(p[0]), f64::from(p[1])]).collect();
    // The gap is the ground's edge, counter-clockwise, less the piece's rim,
    // clockwise.
    let mut inner: Vec<usize> = (n..positions.len()).collect();
    if rim.area() > 0.0 {
        inner.reverse();
    }
    let outer: Vec<usize> = (0..n).collect();
    let ring = bridge(&flat, &outer, &inner).ok_or_else(failed)?;
    let triangles: Vec<[u16; 3]> =
        fill(&flat, ring).ok_or_else(failed)?.into_iter().map(|t| t.map(|i| i as u16)).collect();

    // The ground's own normals along its edge, so the light runs on; the
    // strip's along the piece.
    let mut normals = vec![[0.0f64; 3]; positions.len()];
    for t in &triangles {
        let [a, b, c] = t.map(|i| positions[usize::from(i)].map(f64::from));
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let face = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for &i in t {
            for k in 0..3 {
                normals[usize::from(i)][k] += face[k];
            }
        }
    }
    let unit = |v: [f64; 3]| {
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
        v.map(|x| (x / len) as f32)
    };
    let mut normals: Vec<[f32; 3]> = normals.into_iter().map(unit).collect();
    for (normal, &[c, r]) in normals.iter_mut().zip(&edge) {
        *normal = ground.normal(c, r);
    }
    Ok(Strip { id: join.id.clone(), positions, normals, triangles })
}

/// Cuts from the outer ring to the inner one along the shortest line nothing
/// is in the way of, which makes the two one ring.
fn bridge(p: &[[f64; 2]], outer: &[usize], inner: &[usize]) -> Option<Vec<usize>> {
    let mut pairs: Vec<(f64, usize, usize)> = Vec::with_capacity(outer.len() * inner.len());
    for (i, &a) in outer.iter().enumerate() {
        for (j, &b) in inner.iter().enumerate() {
            let d = sub(p[a], p[b]);
            pairs.push((d[0] * d[0] + d[1] * d[1], i, j));
        }
    }
    pairs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let clear = |a: usize, b: usize| {
        [outer, inner].iter().all(|ring| {
            (0..ring.len()).all(|k| {
                let (c, d) = (ring[k], ring[(k + 1) % ring.len()]);
                [a, b].contains(&c) || [a, b].contains(&d) || !meet(p[a], p[b], p[c], p[d])
            })
        })
    };
    let &(_, i, j) = pairs.iter().find(|&&(_, i, j)| clear(outer[i], inner[j]))?;
    let round = |ring: &[usize], k: usize| (0..=ring.len()).map(|s| ring[(k + s) % ring.len()]).collect::<Vec<_>>();
    let mut ring = round(outer, i);
    ring.extend(round(inner, j));
    Some(ring)
}

/// Triangles filling a counter-clockwise ring, cutting off the corner with
/// the shortest far side first, which keeps them compact.
fn fill(p: &[[f64; 2]], mut ring: Vec<usize>) -> Option<Vec<[usize; 3]>> {
    let turn = |a: usize, b: usize, c: usize| cross(sub(p[b], p[a]), sub(p[c], p[b]));
    let mut out = Vec::with_capacity(ring.len());
    while ring.len() > 3 {
        let n = ring.len();
        let corner = |k: usize| [ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]];
        let mut ears: Vec<(f64, usize)> = (0..n)
            .filter_map(|k| {
                let [a, b, c] = corner(k);
                let d = sub(p[c], p[a]);
                (turn(a, b, c) > 1e-9).then_some((d[0] * d[0] + d[1] * d[1], k))
            })
            .collect();
        ears.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let &(_, k) = ears.iter().find(|&&(_, k)| {
            let [a, b, c] = corner(k);
            ring.iter().all(|&q| {
                let same = [a, b, c].iter().any(|&i| p[i] == p[q]);
                same || turn(a, b, q) < 0.0 || turn(b, c, q) < 0.0 || turn(c, a, q) < 0.0
            })
        })?;
        out.push(corner(k));
        ring.remove(k);
    }
    let [a, b, c] = [ring[0], ring[1], ring[2]];
    if area(&[p[a], p[b], p[c]]) <= 0.0 {
        return None;
    }
    out.push([a, b, c]);
    Some(out)
}
