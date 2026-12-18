//! Terrain patches: height grids the whole collision query and the Havok
//! live-face path consult beside the extra hulls
//! ([`crate::hulls`], [`crate::live_faces`]; docs/engine/sim-collision/terrain-patches.md).
//!
//! A patch is a [`Grid`]: 65 x 65 height samples 0.5 wu apart over a 32 wu
//! lattice cell. Every cell is two triangles split one way ([`Grid::triangles`]),
//! so a ray, a box query and a drawn mesh agree. The editor's agent API
//! publishes the grids ([`publish`]); the readers take a [`Set`] ([`current`])
//! and call the pure queries ([`height`], [`segment`], [`in_box`], [`along`],
//! [`face`]). Each [`Section`] owns the indexed surface and a binary space
//! partition. Keys stay `(slot, generation, cell, triangle)` across compaction.
//!
//! Not retail and not bit-exact: float maths, run only when a set is
//! published, so a game with none answers every query as it did.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::hulls::HullHit;
use crate::live_faces::Face;

mod section;
pub use section::{Leaf, Section};

/// A patch's side, in world units: one lattice cell.
pub const SIZE: f32 = 32.0;
/// Grid cells along a side.
pub const CELLS: usize = 64;
/// Height samples along a side.
pub const SAMPLES: usize = 65;
/// A grid cell's side, in world units.
pub const CELL: f32 = 0.5;
/// Height units in a world unit.
pub const Z_UNITS: f32 = 512.0;
/// Patches held at once: the key's slot is 8 bits.
pub const MAX_PATCHES: usize = 256;

/// The key's generation is 7 bits.
const GENERATION_MASK: u8 = 0x7f;
/// Slack on the triangle's edges, in cell units, so a ray on a shared edge hits.
const EDGE: f64 = 1e-9;
/// Slack on a z range test, in world units.
const Z_SLACK: f64 = 1e-6;

/// A key as the bridge builds it: slot, generation, cell `r * 64 + c`,
/// triangle (0, or the whole quad of a planar cell; 1).
pub type PatchKey = (u8, u8, u16, u8);

/// One patch: heights, holes and where it sits.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// The lattice cell: world x `32 * at[0]`.., y `32 * at[1]`..
    pub at: [i32; 2],
    /// A whole count of 1/512 wu added to every height.
    pub z0: i32,
    /// `r * 65 + c`, `c` along +x, `r` along +y.
    pub heights: Vec<u16>,
    /// Row `r`, bit `c`: 1 means no ground in that cell.
    pub holes: [u64; 64],
    /// The lowest and highest height.
    pub min: u16,
    pub max: u16,
}

impl Grid {
    /// A grid, or why the heights are not 4,225 samples.
    pub fn new(at: [i32; 2], z0: i32, heights: Vec<u16>, holes: [u64; 64]) -> Result<Grid, String> {
        if heights.len() != SAMPLES * SAMPLES {
            return Err(format!("heights hold {} samples, a patch holds {}", heights.len(), SAMPLES * SAMPLES));
        }
        let min = heights.iter().copied().min().unwrap_or(0);
        let max = heights.iter().copied().max().unwrap_or(0);
        Ok(Grid { at, z0, heights, holes, min, max })
    }

    fn h(&self, c: usize, r: usize) -> i32 {
        i32::from(self.heights[r * SAMPLES + c])
    }

    fn zf(&self, h: i32) -> f32 {
        (self.z0 + h) as f32 / Z_UNITS
    }

    /// The height at sample `(c, r)`, in world units.
    pub fn z(&self, c: usize, r: usize) -> f32 {
        self.zf(self.h(c, r))
    }

    /// Whether grid cell `(c, r)` has no ground.
    pub fn hole(&self, c: usize, r: usize) -> bool {
        (self.holes[r] >> c) & 1 == 1
    }

    /// Whether the cell's four corners lie in one plane (exact, in integers).
    pub fn planar(&self, c: usize, r: usize) -> bool {
        self.h(c, r) + self.h(c + 1, r + 1) == self.h(c + 1, r) + self.h(c, r + 1)
    }

    /// The world position of sample `(c, r)`.
    pub fn corner(&self, c: usize, r: usize) -> [f32; 3] {
        [SIZE * self.at[0] as f32 + CELL * c as f32, SIZE * self.at[1] as f32 + CELL * r as f32, self.z(c, r)]
    }

    /// The cell's two triangles, counter-clockwise seen from above:
    /// `p00 p10 p11` and `p00 p11 p01`.
    pub fn triangles(&self, c: usize, r: usize) -> [[[f32; 3]; 3]; 2] {
        let (p00, p10, p11, p01) = (self.corner(c, r), self.corner(c + 1, r), self.corner(c + 1, r + 1), self.corner(c, r + 1));
        [[p00, p10, p11], [p00, p11, p01]]
    }

    /// The patch's box.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let (x, y) = (SIZE * self.at[0] as f32, SIZE * self.at[1] as f32);
        ([x, y, self.zf(i32::from(self.min))], [x + SIZE, y + SIZE, self.zf(i32::from(self.max))])
    }

    /// The lowest and highest of the cell's four heights, in world units.
    fn cell_z(&self, c: usize, r: usize) -> (f64, f64) {
        let hs = [self.h(c, r), self.h(c + 1, r), self.h(c, r + 1), self.h(c + 1, r + 1)];
        let (lo, hi) = (hs.iter().min().copied().unwrap_or(0), hs.iter().max().copied().unwrap_or(0));
        (f64::from(self.zf(lo)), f64::from(self.zf(hi)))
    }
}

/// The patches at one moment: the lattice, a slot a patch and each slot's
/// generation. Immutable; [`Set::with`] makes the next one.
#[derive(Clone, Debug)]
pub struct Set {
    lattice: HashMap<[i32; 2], u8>,
    sections: Vec<Option<Arc<Section>>>,
    generations: [u8; MAX_PATCHES],
    lo: [i32; 2],
    hi: [i32; 2],
}

impl Default for Set {
    fn default() -> Set {
        Set::new()
    }
}

impl Set {
    /// No patches, every generation 0.
    pub fn new() -> Set {
        Set {
            lattice: HashMap::new(),
            sections: vec![None; MAX_PATCHES],
            generations: [0; MAX_PATCHES],
            lo: [0, 0],
            hi: [0, 0],
        }
    }

    /// Patches held.
    pub fn len(&self) -> usize {
        self.lattice.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lattice.is_empty()
    }

    /// The grid in `slot`.
    pub fn grid(&self, slot: u8) -> Option<&Arc<Grid>> {
        self.section(slot).map(|s| &s.grid)
    }

    /// The indexed geometry and BSP installed in this slot.
    pub fn section(&self, slot: u8) -> Option<&Arc<Section>> {
        self.sections[usize::from(slot)].as_ref()
    }

    /// The slot of the patch at lattice cell `at`.
    pub fn slot_at(&self, at: [i32; 2]) -> Option<u8> {
        self.lattice.get(&at).copied()
    }

    /// The slot's generation: what a key must carry to be live.
    pub fn generation(&self, slot: u8) -> u8 {
        self.generations[usize::from(slot)]
    }

    /// Every held patch's slot, ascending.
    pub fn slots(&self) -> impl Iterator<Item = u8> + '_ {
        (0..MAX_PATCHES).filter(|&s| self.sections[s].is_some()).map(|s| s as u8)
    }

    /// The set after `grids` replace this one's. A cell keeps its slot; the
    /// same `Arc` keeps the generation, another `Arc` bumps it, a cell that
    /// went frees the slot and bumps it. A new cell takes the lowest free slot.
    /// The first grid for a lattice cell wins; grids past [`MAX_PATCHES`] are dropped.
    pub fn with(&self, grids: &[Arc<Grid>]) -> Set {
        let mut wanted: Vec<&Arc<Grid>> = Vec::new();
        let mut seen: HashSet<[i32; 2]> = HashSet::new();
        for g in grids {
            if seen.insert(g.at) {
                wanted.push(g);
            }
        }
        let mut next = Set::new();
        next.generations = self.generations;
        let mut fresh: Vec<&Arc<Grid>> = Vec::new();
        for g in &wanted {
            match self.lattice.get(&g.at) {
                Some(&slot) => {
                    let s = usize::from(slot);
                    if self.grid(slot).is_some_and(|old| Arc::ptr_eq(old, g)) {
                        next.sections[s] = self.sections[s].clone();
                    } else {
                        next.generations[s] = next.generations[s].wrapping_add(1) & GENERATION_MASK;
                        next.sections[s] = Some(g.section());
                    }
                    next.lattice.insert(g.at, slot);
                }
                None => fresh.push(g),
            }
        }
        for (s, old) in self.sections.iter().enumerate() {
            if old.is_some() && next.sections[s].is_none() {
                next.generations[s] = next.generations[s].wrapping_add(1) & GENERATION_MASK;
            }
        }
        let free: Vec<usize> = (0..MAX_PATCHES).filter(|&s| next.sections[s].is_none()).collect();
        let mut free = free.into_iter();
        for g in fresh {
            let Some(s) = free.next() else { break };
            next.sections[s] = Some(g.section());
            next.lattice.insert(g.at, s as u8);
        }
        let mut cells = next.lattice.keys();
        if let Some(&first) = cells.next() {
            let (mut lo, mut hi) = (first, first);
            for c in cells {
                for a in 0..2 {
                    lo[a] = lo[a].min(c[a]);
                    hi[a] = hi[a].max(c[a]);
                }
            }
            next.lo = lo;
            next.hi = hi;
        }
        next
    }

    /// The slots of the patches whose lattice cell meets the xy range.
    fn slots_in(&self, min: [f64; 2], max: [f64; 2]) -> Vec<u8> {
        if self.is_empty() {
            return Vec::new();
        }
        if min == max {
            return lattice_candidates(min).find_map(|at| self.slot_at(at)).into_iter().collect();
        }
        let size = f64::from(SIZE);
        let range = |a: usize| {
            // A retired neighbour can leave the preceding patch's high
            // edge as the only support for a box starting on the seam.
            let lo = ((min[a] / size).ceil() - 1.).max(f64::from(self.lo[a])) as i64;
            let hi = ((max[a] / size).floor().min(f64::from(self.hi[a]))) as i64;
            (lo, hi)
        };
        let ((i0, i1), (j0, j1)) = (range(0), range(1));
        if i1 < i0 || j1 < j0 {
            return Vec::new();
        }
        let area = (i1 - i0 + 1) as u64 * (j1 - j0 + 1) as u64;
        let mut out: Vec<u8> = if area > self.len() as u64 {
            self.slots()
                .filter(|&s| {
                    let at = self.grid(s).map_or([0, 0], |g| g.at);
                    (i0..=i1).contains(&i64::from(at[0])) && (j0..=j1).contains(&i64::from(at[1]))
                })
                .collect()
        } else {
            let mut v = Vec::new();
            for j in j0..=j1 {
                for i in i0..=i1 {
                    if let Some(&s) = self.lattice.get(&[i as i32, j as i32]) {
                        v.push(s);
                    }
                }
            }
            v
        };
        if min.iter().any(|v| v % size == 0.) {
            out.retain(|&slot| {
                let Some(grid) = self.grid(slot) else { return false };
                let edge = [0, 1].map(|a| min[a] == (f64::from(grid.at[a]) + 1.) * size);
                if edge == [false; 2] {
                    return true;
                }
                let owner = [0, 1].map(|a| grid.at[a].saturating_add(i32::from(edge[a])));
                neighbours(owner, edge).find_map(|at| self.slot_at(at)) == Some(slot)
            });
        }
        out.sort_unstable();
        out
    }
}

static CURRENT: Mutex<Option<Arc<Set>>> = Mutex::new(None);
static ANY: AtomicBool = AtomicBool::new(false);
static REGISTERED: AtomicBool = AtomicBool::new(false);

/// Replaces the grids ([`Set::with`] over the set now, so slots and
/// generations carry). An empty list clears the set.
pub fn publish(grids: Vec<Arc<Grid>>) {
    crate::live_floor::clear();
    let mut held = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    let previous = held.clone().unwrap_or_default();
    let next = previous.with(&grids);
    let any = !next.is_empty();
    // An empty set stays held, so a slot keeps its generation across a clear.
    *held = Some(Arc::new(next));
    ANY.store(any, Ordering::Release);
}

/// The set now, or none.
pub fn current() -> Option<Arc<Set>> {
    if !ANY.load(Ordering::Acquire) {
        return None;
    }
    // A clear can finish between the fast check and acquiring the lock.
    // Its empty generation ledger is private to the next publisher.
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|s| !s.is_empty()).cloned()
}

/// Whether a set is published: one atomic load.
pub fn any() -> bool {
    ANY.load(Ordering::Acquire)
}

/// The collision world's installer says it reads the set.
pub fn register() {
    REGISTERED.store(true, Ordering::Release);
}

/// Whether anything reads the set ([`register`] ran).
pub fn registered() -> bool {
    REGISTERED.load(Ordering::Acquire)
}

/// The ground at one point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub z: f32,
    /// The triangle's unit normal, up.
    pub normal: [f32; 3],
    /// The grid cell `[c, r]`.
    pub cell: [usize; 2],
    /// The cell has no ground (`z` and `normal` are the triangle's anyway).
    pub hole: bool,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn wide(p: [f32; 3]) -> [f64; 3] {
    [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]
}

/// The unit normal of a counter-clockwise triangle.
fn normal_of(tri: &[[f32; 3]; 3]) -> [f64; 3] {
    let (a, b, c) = (wide(tri[0]), wide(tri[1]), wide(tri[2]));
    let (u, v) = (sub(b, a), sub(c, a));
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let len = dot(n, n).sqrt();
    [n[0] / len, n[1] / len, n[2] / len]
}

// Prefer the positive side, then west, south and southwest, only along
// axes lying exactly on a seam. An installed hole still owns its edge.
fn neighbours(at: [i32; 2], edge: [bool; 2]) -> impl Iterator<Item = [i32; 2]> {
    let [x, y] = at;
    let west = x.checked_sub(1).filter(|_| edge[0]);
    let south = y.checked_sub(1).filter(|_| edge[1]);
    [Some(at), west.map(|i| [i, y]), south.map(|j| [x, j]), west.zip(south).map(|(i, j)| [i, j])]
        .into_iter().flatten()
}

/// Candidate patches at an exact point in ownership order. Stop at the
/// first installed grid, even if its cell is a hole.
pub fn lattice_candidates([x, y]: [f64; 2]) -> impl Iterator<Item = [i32; 2]> {
    let size = f64::from(SIZE);
    let at = [x, y].map(|v| (v / size).floor() as i32);
    neighbours(at, [x % size == 0., y % size == 0.])
}

fn patch_at(set: &Set, x: f64, y: f64) -> Option<(&Section, usize, usize, f64, f64)> {
    let size = f64::from(SIZE);
    if !(x.abs() <= 1e9 * size && y.abs() <= 1e9 * size) { return None; }
    let slot = lattice_candidates([x, y]).find_map(|at| set.slot_at(at))?;
    let section = set.section(slot)?;
    let [i, j] = section.grid.at.map(f64::from);
    let cell = f64::from(CELL);
    let (lx, ly) = ((x - i * size) / cell, (y - j * size) / cell);
    let c = (lx.floor() as usize).min(CELLS - 1);
    let r = (ly.floor() as usize).min(CELLS - 1);
    Some((section, c, r, lx - c as f64, ly - r as f64))
}

/// The ground at `(x, y)`. A far edge belongs to the next patch while
/// present, or to the remaining patch when its neighbour retires.
pub fn height(set: &Set, x: f32, y: f32) -> Option<Point> {
    let (section, c, r, u, v) = patch_at(set, f64::from(x), f64::from(y))?;
    let grid = &section.grid;
    let tri = usize::from(u < v);
    // The editor can inspect a hole's interpolated height and normal even
    // though its triangles are absent from the compiled surface.
    let tris = section.cell(c, r).unwrap_or_else(|| grid.triangles(c, r));
    let (h00, h10, h01, h11) = (grid.h(c, r), grid.h(c + 1, r), grid.h(c, r + 1), grid.h(c + 1, r + 1));
    let hz = if tri == 0 {
        f64::from(h00) + u * f64::from(h10 - h00) + v * f64::from(h11 - h10)
    } else {
        f64::from(h00) + u * f64::from(h11 - h01) + v * f64::from(h01 - h00)
    };
    let z = ((f64::from(grid.z0) + hz) / f64::from(Z_UNITS)) as f32;
    let n = normal_of(&tris[tri]);
    Some(Point { z, normal: [n[0] as f32, n[1] as f32, n[2] as f32], cell: [c, r], hole: grid.hole(c, r) })
}

/// Visits the cells of side `cell` (origin `origin`) the track `start + t * d`,
/// `t` in `0..=t_max`, crosses, in order, with the `t` it enters and leaves
/// each. Stops at the first `Some` the visitor returns.
fn walk<T>(
    origin: [f64; 2],
    cell: f64,
    start: [f64; 2],
    d: [f64; 2],
    t_max: f64,
    mut visit: impl FnMut([i64; 2], f64, f64) -> Option<T>,
) -> Option<T> {
    let p = [(start[0] - origin[0]) / cell, (start[1] - origin[1]) / cell];
    let v = [d[0] / cell, d[1] / cell];
    let mut ix = [p[0].floor() as i64, p[1].floor() as i64];
    let mut t = 0.0f64;
    loop {
        let mut next = [f64::INFINITY; 2];
        for a in 0..2 {
            if v[a] > 0.0 {
                next[a] = ((ix[a] + 1) as f64 - p[a]) / v[a];
            } else if v[a] < 0.0 {
                next[a] = (ix[a] as f64 - p[a]) / v[a];
            }
        }
        let exit = next[0].min(next[1]).min(t_max).max(t);
        if let Some(found) = visit(ix, t, exit) {
            return Some(found);
        }
        if exit >= t_max {
            return None;
        }
        for a in 0..2 {
            if next[a] <= exit {
                ix[a] += if v[a] > 0.0 { 1 } else { -1 };
            }
        }
        t = exit;
    }
}

/// The part of `t` in `lo..=hi` where `s + t * d` lies in `[a, b]` along one axis.
fn slab(s: f64, d: f64, a: f64, b: f64, lo: f64, hi: f64) -> Option<(f64, f64)> {
    if d == 0.0 {
        return (a <= s && s <= b).then_some((lo, hi));
    }
    let (t0, t1) = ((a - s) / d, (b - s) / d);
    let (t0, t1) = (t0.min(t1).max(lo), t0.max(t1).min(hi));
    (t0 <= t1).then_some((t0, t1))
}

/// Whether `lo..=hi` along z, for `t` in `a..=b` of the track, misses `zlo..=zhi`.
fn z_misses(s_z: f64, d_z: f64, a: f64, b: f64, zlo: f64, zhi: f64) -> bool {
    let (za, zb) = (s_z + d_z * a, s_z + d_z * b);
    za.max(zb) < zlo - Z_SLACK || za.min(zb) > zhi + Z_SLACK
}

/// The first triangle of the cell the segment crosses from above.
fn cell_hit(section: &Section, c: usize, r: usize, s: [f64; 3], d: [f64; 3], limit: f64) -> Option<(f64, [f32; 4])> {
    let tris = section.cell(c, r)?;
    let p00 = wide(tris[0][0]);
    let mut best: Option<(f64, [f32; 4])> = None;
    for (k, tri) in tris.iter().enumerate() {
        let n = normal_of(tri);
        let slope = dot(n, d);
        if slope >= 0.0 {
            continue;
        }
        let a = wide(tri[0]);
        let plane_d = dot(n, a);
        let t = (plane_d - dot(n, s)) / slope;
        if t.is_nan() || t < 0.0 || t >= limit {
            continue;
        }
        let u = (s[0] + d[0] * t - p00[0]) / f64::from(CELL);
        let v = (s[1] + d[1] * t - p00[1]) / f64::from(CELL);
        let inside = if k == 0 {
            v >= -EDGE && u <= 1.0 + EDGE && u - v >= -EDGE
        } else {
            u >= -EDGE && v <= 1.0 + EDGE && v - u >= -EDGE
        };
        if inside && best.is_none_or(|(bt, _)| t < bt) {
            best = Some((t, [n[0] as f32, n[1] as f32, n[2] as f32, plane_d as f32]));
        }
    }
    best
}

/// Where the segment `start + t * delta`, `t` in `0..limit`, first crosses a
/// patch from above: the fraction and the triangle's plane, `[nx, ny, nz, d]`
/// with `n . p = d`, facing up. A segment from below, or inside a hole,
/// hits nothing. Two levels: the lattice cells the xy track crosses, then the
/// grid cells inside a patch, in order along the track.
pub fn segment(set: &Set, start: [f32; 3], delta: [f32; 3], limit: f32) -> Option<HullHit> {
    segment_indexed(set, start, delta, limit).map(|(_, hit)| hit)
}

/// The winning cell, including the lattice cell at a shared edge.
pub fn segment_indexed(set: &Set, start: [f32; 3], delta: [f32; 3], limit: f32) -> Option<([i32; 2], HullHit)> {
    if set.is_empty() || limit.is_nan() || limit <= 0.0 || delta == [0.0; 3] {
        return None;
    }
    let (s, d, limit) = (wide(start), wide(delta), f64::from(limit));
    let size = f64::from(SIZE);
    let box_lo = [f64::from(set.lo[0]) * size, f64::from(set.lo[1]) * size];
    let box_hi = [f64::from(set.hi[0] + 1) * size, f64::from(set.hi[1] + 1) * size];
    let (t0, t1) = slab(s[0], d[0], box_lo[0], box_hi[0], 0.0, limit)?;
    let (t0, t1) = slab(s[1], d[1], box_lo[1], box_hi[1], t0, t1)?;
    let from = [s[0] + d[0] * t0, s[1] + d[1] * t0];
    walk([0.0; 2], size, from, [d[0], d[1]], t1 - t0, |lat, la, lb| {
        let (i, j) = (i32::try_from(lat[0]).ok()?, i32::try_from(lat[1]).ok()?);
        let edge = [0, 1].map(|k| d[k] == 0. && s[k] == lat[k] as f64 * size);
        let slot = neighbours([i, j], edge).find_map(|at| set.slot_at(at))?;
        let section = set.section(slot)?;
        let grid = &section.grid;
        let (ta, tb) = (t0 + la, t0 + lb);
        let candidates = section.ray(s, d, ta, tb);
        if candidates.empty() {
            return None;
        }
        let (gmin, _) = grid.bounds();
        let origin = [f64::from(gmin[0]), f64::from(gmin[1])];
        let inner = [s[0] + d[0] * ta, s[1] + d[1] * ta];
        walk(origin, f64::from(CELL), inner, [d[0], d[1]], tb - ta, |cell, ca, cb| {
            let c = if grid.at[0] == i { usize::try_from(cell[0]).ok()? } else { CELLS - 1 };
            let r = if grid.at[1] == j { usize::try_from(cell[1]).ok()? } else { CELLS - 1 };
            if c >= CELLS || r >= CELLS || !candidates.contains(c, r) || grid.hole(c, r) {
                return None;
            }
            let (zlo, zhi) = grid.cell_z(c, r);
            if z_misses(s[2], d[2], ta + ca, ta + cb, zlo, zhi) {
                return None;
            }
            let (t, plane) = cell_hit(section, c, r, s, d, limit)?;
            Some((grid.at, HullHit { fraction: t as f32, plane }))
        })
    })
}

/// Collects the keys of cells; a planar cell is one key.
struct Sink<'a> {
    out: &'a mut Vec<PatchKey>,
    start: usize,
    cap: usize,
    clipped: usize,
}

impl Sink<'_> {
    fn cell(&mut self, slot: u8, generation: u8, grid: &Grid, c: usize, r: usize) {
        let keys = if grid.planar(c, r) { 1 } else { 2 };
        for triangle in 0..keys {
            if self.out.len() - self.start < self.cap {
                self.out.push((slot, generation, (r * CELLS + c) as u16, triangle));
            } else {
                self.clipped += 1;
            }
        }
    }

    /// Sorts what this call added and returns the count it dropped.
    fn finish(self) -> usize {
        self.out[self.start..].sort_unstable();
        self.clipped
    }
}

/// The grid cells `lo..=hi` of one axis, in grid cells of the patch at `origin`.
fn cell_range(lo: f64, hi: f64, origin: f64) -> Option<(usize, usize)> {
    let cell = f64::from(CELL);
    let (a, b) = (((lo - origin) / cell).floor(), ((hi - origin) / cell).floor());
    if b < 0.0 || lo > origin + f64::from(SIZE) {
        return None;
    }
    Some(((a as usize).min(CELLS - 1), (b as usize).min(CELLS - 1)))
}

/// Appends the keys of the cells the box `min..max` meets to `out`: skips
/// holes, a patch or cell whose z range misses the box, and returns how many
/// keys it dropped past `cap` (this call's, the first found are kept). The
/// keys this call adds are ascending (slot, generation, cell, triangle), the
/// order of the live key.
pub fn in_box(set: &Set, min: [f32; 3], max: [f32; 3], cap: usize, out: &mut Vec<PatchKey>) -> usize {
    let mut sink = Sink { start: out.len(), out, cap, clipped: 0 };
    let (bmin, bmax) = (wide(min), wide(max));
    for slot in set.slots_in([bmin[0], bmin[1]], [bmax[0], bmax[1]]) {
        let Some(section) = set.section(slot) else { continue };
        let candidates = section.region(bmin, bmax);
        if candidates.empty() {
            continue;
        }
        let grid = &section.grid;
        let (gmin, _) = grid.bounds();
        let (Some((c0, c1)), Some((r0, r1))) =
            (cell_range(bmin[0], bmax[0], f64::from(gmin[0])), cell_range(bmin[1], bmax[1], f64::from(gmin[1])))
        else {
            continue;
        };
        let generation = set.generation(slot);
        for r in r0..=r1 {
            for c in candidates.columns(r, c0, c1) {
                if grid.hole(c, r) {
                    continue;
                }
                let (zlo, zhi) = grid.cell_z(c, r);
                if zhi < bmin[2] - Z_SLACK || zlo > bmax[2] + Z_SLACK {
                    continue;
                }
                sink.cell(slot, generation, grid, c, r);
            }
        }
    }
    sink.finish()
}

/// Appends the keys of the cells within `radius` of the track `from..to` to
/// `out`, the same way as [`in_box`] (holes and z ranges skipped, `cap` and the
/// returned count, ascending): the grid walk of a ray, a row at a time, not the
/// ray's whole box.
pub fn along(set: &Set, from: [f32; 3], to: [f32; 3], radius: f32, cap: usize, out: &mut Vec<PatchKey>) -> usize {
    let mut sink = Sink { start: out.len(), out, cap, clipped: 0 };
    let (a, b, radius) = (wide(from), wide(to), f64::from(radius.max(0.0)));
    let d = sub(b, a);
    let cell = f64::from(CELL);
    let (xlo, xhi) = (a[0].min(b[0]) - radius, a[0].max(b[0]) + radius);
    let (ylo, yhi) = (a[1].min(b[1]) - radius, a[1].max(b[1]) + radius);
    let (zlo, zhi) = (a[2].min(b[2]) - radius, a[2].max(b[2]) + radius);
    for slot in set.slots_in([xlo, ylo], [xhi, yhi]) {
        let Some(section) = set.section(slot) else { continue };
        let candidates = section.region([xlo, ylo, zlo], [xhi, yhi, zhi]);
        if candidates.empty() {
            continue;
        }
        let grid = &section.grid;
        let (gmin, _) = grid.bounds();
        let Some((r0, r1)) = cell_range(ylo, yhi, f64::from(gmin[1])) else { continue };
        let generation = set.generation(slot);
        for r in r0..=r1 {
            let row_lo = f64::from(gmin[1]) + cell * r as f64 - radius;
            let row_hi = row_lo + cell + 2.0 * radius;
            let Some((ta, tb)) = slab(a[1], d[1], row_lo, row_hi, 0.0, 1.0) else { continue };
            let (xa, xb) = (a[0] + d[0] * ta, a[0] + d[0] * tb);
            let Some((c0, c1)) = cell_range(xa.min(xb) - radius, xa.max(xb) + radius, f64::from(gmin[0])) else {
                continue;
            };
            let (za, zb) = (a[2] + d[2] * ta, a[2] + d[2] * tb);
            let (rz_lo, rz_hi) = (za.min(zb) - radius, za.max(zb) + radius);
            for c in candidates.columns(r, c0, c1) {
                if grid.hole(c, r) {
                    continue;
                }
                let (clo, chi) = grid.cell_z(c, r);
                if chi < rz_lo - Z_SLACK || clo > rz_hi + Z_SLACK {
                    continue;
                }
                sink.cell(slot, generation, grid, c, r);
            }
        }
    }
    sink.finish()
}

/// The face a key names: a planar cell's whole quad (4 corners, triangle 0),
/// or one triangle (3 corners). Counter-clockwise seen from above, the plane
/// facing up. `None` when the generation is not the slot's, the slot or cell is
/// empty, the cell is a hole, or the triangle is the second of a planar cell.
pub fn face(set: &Set, slot: u8, generation: u8, cell: u16, triangle: u8) -> Option<Face> {
    let mut out = Face::empty();
    face_into(set, slot, generation, cell, triangle, &mut out).then_some(out)
}

/// Whether [`face`] answers a face for the key, building none.
pub fn is_face(set: &Set, slot: u8, generation: u8, cell: u16, triangle: u8) -> bool {
    cell_of(set, slot, generation, cell, triangle).is_some()
}

/// The section's cell and whether it is planar, when [`face`] answers one.
fn cell_of(set: &Set, slot: u8, generation: u8, cell: u16, triangle: u8) -> Option<([[[f32; 3]; 3]; 2], bool)> {
    let section = set.section(slot)?;
    let grid = &section.grid;
    if set.generation(slot) != generation || triangle > 1 || usize::from(cell) >= CELLS * CELLS {
        return None;
    }
    let (c, r) = (usize::from(cell) % CELLS, usize::from(cell) / CELLS);
    let tris = section.cell(c, r)?;
    let planar = grid.planar(c, r);
    if planar && triangle == 1 {
        return None;
    }
    Some((tris, planar))
}

/// [`face`] into `out`, reusing its ring's allocation: `false`, with `out`
/// unspecified, where [`face`] answers `None`.
pub fn face_into(set: &Set, slot: u8, generation: u8, cell: u16, triangle: u8, out: &mut Face) -> bool {
    let Some((tris, planar)) = cell_of(set, slot, generation, cell, triangle) else {
        return false;
    };
    out.ring.clear();
    if planar {
        out.ring.extend_from_slice(&[tris[0][0], tris[0][1], tris[0][2], tris[1][2]]);
    } else {
        out.ring.extend_from_slice(&tris[usize::from(triangle)]);
    }
    let ring = &out.ring;
    let n = normal_of(&tris[usize::from(triangle)]);
    let d = dot(n, wide(ring[0]));
    let (mut lo, mut hi) = (ring[0], ring[0]);
    for p in ring {
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    out.plane = [n[0] as f32, n[1] as f32, n[2] as f32, d as f32];
    out.min = lo;
    out.max = hi;
    true
}

#[cfg(test)]
mod tests;
