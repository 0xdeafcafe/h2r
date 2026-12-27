//! The ground as triangles, for the built level: few where it is even, many
//! where it bends, and never more than the budget.
//!
//! Each block is two right-angled triangles, each cut in half at the middle
//! of its long side, and again, down to half a cell. A sample is *kept* when
//! the ground leaves the straight line between the long side's ends there by
//! more than the tolerance, or a finer kept sample needs it. Every cut is
//! decided by its sample alone, and the two triangles at a long side share
//! the sample, in one block or two; so there are no cracks inside a block or
//! between blocks.
//!
//! How much a sample matters is one number, so meeting a budget is a sort:
//! the tolerance rises to the first at which the count fits.
//!
//! The same triangles are drawn ([`BlockMesh`]) and walked on
//! ([`Built::polygons`]), so a bullet hits what is seen.

use std::sync::Arc;

use collision_build::{Limits, Polygon};

use crate::cave::Lining;
use crate::join::Strip;
use crate::sheet::{BlockId, CELL, CELLS, Ground, SAMPLES, Z_UNITS};
use crate::{Error, Result, bad, within};

/// The most triangles a ground may have: a level's collision holds this many
/// surfaces. It also bounds the other counts: `n` triangles have at most `n`
/// planes and `2n` edges, and both are inside [`Limits::HALO2`].
pub const MOST_TRIANGLES: usize = Limits::HALO2.surfaces;

/// What a build may spend.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    /// At most this many triangles, the strips at joins and the caves' rock
    /// counted. Buildings
    /// and brushes share the level's [`MOST_TRIANGLES`], and the collision
    /// compiler splits some surfaces, so the default leaves half.
    pub triangles: usize,
    /// How far, in world units, a sample may be left off the straight line
    /// between its neighbours.
    pub tolerance: f32,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget { triangles: 16_000, tolerance: 0.03 }
    }
}

/// One block's triangles.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockMesh {
    pub block: BlockId,
    pub positions: Vec<[f32; 3]>,
    /// From the full sheet, so light runs over a block's edge and does not
    /// change with the budget.
    pub normals: Vec<[f32; 3]>,
    /// The sheet's sample each vertex is.
    pub samples: Vec<[usize; 2]>,
    /// Counter-clockwise seen from above.
    pub triangles: Vec<[u16; 3]>,
}

/// The whole ground as triangles.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    /// Every block, row by row. One that is all hole is empty.
    pub blocks: Vec<BlockMesh>,
    pub strips: Vec<Strip>,
    /// The rock of each cave.
    pub linings: Vec<Arc<Lining>>,
    /// The tolerance used: the one asked for, or the smallest that fits.
    pub tolerance: f32,
    /// The furthest any sample is from the triangle over it, in world units.
    pub worst: f32,
}

/// How much a sample that must be kept matters.
const MUST: i32 = i32::MAX;
/// How much one asked for matters: as much as a bend a unit high.
const ASKED: i32 = 2 * Z_UNITS as i32;

impl Built {
    pub fn count(&self) -> usize {
        self.blocks.iter().map(|b| b.triangles.len()).sum::<usize>()
            + self.strips.iter().map(|s| s.triangles.len()).sum::<usize>()
            + self.linings.iter().map(|l| l.faces.len()).sum::<usize>()
    }

    /// Each triangle's corners: the blocks' in order, then the strips', then
    /// the caves'.
    pub fn faces(&self) -> impl Iterator<Item = [[f32; 3]; 3]> + '_ {
        let blocks = self.blocks.iter().map(|b| (&b.positions, &b.triangles));
        let strips = self.strips.iter().map(|s| (&s.positions, &s.triangles));
        let ground = blocks.chain(strips).flat_map(|(p, t)| t.iter().map(move |t| t.map(|i| p[usize::from(i)])));
        ground.chain(self.linings.iter().flat_map(|l| l.faces.iter().map(|t| t.map(|c| c.0))))
    }

    /// The same triangles for the collision compiler. `material` gives each
    /// one's index in the level's material list from its middle:
    /// [`Ground::material_at`] says which of the ground's own it is most.
    pub fn polygons(&self, material: impl Fn([f32; 3]) -> u16) -> Vec<Polygon> {
        self.faces()
            .map(|f| {
                let middle = [0, 1, 2].map(|k| (f[0][k] + f[1][k] + f[2][k]) / 3.0);
                Polygon::new(f.to_vec(), material(middle))
            })
            .collect()
    }
}

impl Ground {
    /// The ground as triangles under `budget`. Refused when the edges of
    /// holes and joins, which are kept exact, alone need more.
    pub fn triangles(&self, budget: &Budget) -> Result<Built> {
        self.triangles_keeping(budget, &[])
    }

    /// [`Self::triangles`] with a corner at each of the samples `keep`, by
    /// their places in the sheet's rows, while the budget allows it.
    pub fn triangles_keeping(&self, budget: &Budget, keep: &[usize]) -> Result<Built> {
        within("tolerance", budget.tolerance, 0.0, 1_024.0)?;
        if budget.triangles > MOST_TRIANGLES {
            let why = format!("{} triangles; a level holds {MOST_TRIANGLES}", budget.triangles);
            return Err(bad("budget", why));
        }
        let strips = self.strips()?;
        let linings: Vec<Arc<Lining>> = self.caves().iter().map(|c| c.lining.clone()).collect();
        let rock = linings.iter().map(|l| l.faces.len()).sum::<usize>();
        let fixed = 2 * self.blocks()[0] * self.blocks()[1] + strips.iter().map(|s| s.triangles.len()).sum::<usize>() + rock;
        let matters = self.matters(keep);
        // Differences are held doubled, so they stay whole numbers.
        let asked = (f64::from(budget.tolerance) * Z_UNITS * 2.0).floor() as i32;
        let limit = self.fit(&matters, asked, fixed, budget.triangles)?;
        let (mut blocks, mut worst) = (Vec::new(), 0.0f64);
        for id in self.block_ids() {
            let (mesh, off) = self.block_mesh(id, &matters, limit);
            blocks.push(mesh);
            worst = worst.max(off);
        }
        let tolerance = if limit == asked { budget.tolerance } else { (f64::from(limit) / (Z_UNITS * 2.0)) as f32 };
        Ok(Built { blocks, strips, linings, tolerance, worst: (worst / Z_UNITS) as f32 })
    }

    /// How much each sample matters: twice its distance from the middle of
    /// the long side it cuts, in height units, or the most of any sample that
    /// needs it, if more. So a sample is never kept without those it needs.
    fn matters(&self, keep: &[usize]) -> Vec<i32> {
        let [w, h] = self.cells();
        let cols = self.columns();
        let at = |x: usize, y: usize| y * cols + x;
        let mut m = vec![0i32; cols * self.rows()];
        for &i in keep {
            m[i] = ASKED;
        }
        // The edge of a hole is drawn cell for cell.
        for r in 0..h {
            for c in 0..w {
                let ground = |x: usize, y: usize| x < w && y < h && !self.bare(x, y);
                if self.bare(c, r)
                    && (ground(c + 1, r) || ground(c, r + 1) || (c > 0 && ground(c - 1, r)) || (r > 0 && ground(c, r - 1)))
                {
                    for i in [at(c, r), at(c + 1, r), at(c, r + 1), at(c + 1, r + 1)] {
                        m[i] = MUST;
                    }
                }
            }
        }
        let bend = |p: [usize; 2], a: [usize; 2], b: [usize; 2]| {
            (2 * self.height(p[0], p[1]) - self.height(a[0], a[1]) - self.height(b[0], b[1])).abs()
        };
        let mut side = 2;
        while side <= CELLS {
            let half = side / 2;
            // The middles of the sides of squares of `side` cells. Each needs
            // the middles of the squares either side of it.
            for y in (0..=h).step_by(half) {
                let upright = (y / half) % 2 == 1;
                let first = if upright { 0 } else { half };
                for x in (first..=w).step_by(side) {
                    let (a, b) = if upright { ([x, y - half], [x, y + half]) } else { ([x - half, y], [x + half, y]) };
                    let v = m[at(x, y)].max(bend([x, y], a, b));
                    m[at(x, y)] = v;
                    let needs = if upright {
                        [(x > 0).then(|| at(x - half, y)), (x < w).then(|| at(x + half, y))]
                    } else {
                        [(y > 0).then(|| at(x, y - half)), (y < h).then(|| at(x, y + half))]
                    };
                    for i in needs.into_iter().flatten() {
                        m[i] = m[i].max(v);
                    }
                }
            }
            // The middles of the squares. Each cuts one diagonal, and needs
            // the two corners that are not on it.
            for y in (half..h).step_by(side) {
                for x in (half..w).step_by(side) {
                    let (ends, others) = diagonal(x - half, y - half, side);
                    let v = m[at(x, y)].max(bend([x, y], ends[0], ends[1]));
                    m[at(x, y)] = v;
                    if side < CELLS {
                        for [cx, cy] in others {
                            m[at(cx, cy)] = m[at(cx, cy)].max(v);
                        }
                    }
                }
            }
            side *= 2;
        }
        m
    }

    /// The tolerance to use, doubled height units: `asked`, or the smallest
    /// at which `fixed` triangles and the kept samples' fit in `budget`.
    fn fit(&self, matters: &[i32], asked: i32, fixed: usize, budget: usize) -> Result<i32> {
        let (cols, [w, h]) = (self.columns(), self.cells());
        let refuse = |needs: usize| Error::OverBudget { needs, budget, costly: self.costly(matters) };
        if fixed > budget {
            return Err(refuse(fixed));
        }
        // Keeping a sample cuts the triangle on each side of it in two.
        let mut kept: Vec<(i32, u8)> = matters
            .iter()
            .enumerate()
            .filter(|&(i, &m)| m > asked && !((i % cols) % CELLS == 0 && (i / cols) % CELLS == 0))
            .map(|(i, &m)| {
                let (x, y) = (i % cols, i / cols);
                (m, if x == 0 || y == 0 || x == w || y == h { 1 } else { 2 })
            })
            .collect();
        let total = |k: &[(i32, u8)]| k.iter().map(|&(_, n)| usize::from(n)).sum::<usize>();
        if fixed + total(&kept) <= budget {
            return Ok(asked);
        }
        kept.sort_unstable_by(|a, b| b.cmp(a));
        let mut count = fixed;
        for same in kept.chunk_by(|a, b| a.0 == b.0) {
            count += total(same);
            if count > budget {
                // Leaving these out, and all that matter less, fits.
                return if same[0].0 == MUST { Err(refuse(count)) } else { Ok(same[0].0) };
            }
        }
        Ok(asked)
    }

    /// The blocks with the most samples that must be kept, worst first.
    fn costly(&self, matters: &[i32]) -> Vec<BlockId> {
        let cols = self.columns();
        let mut blocks: Vec<(usize, BlockId)> = self
            .block_ids()
            .map(|[i, j]| {
                let rows = j * CELLS..(j + 1) * CELLS;
                let n = rows.map(|r| (0..CELLS).filter(|c| matters[r * cols + i * CELLS + c] == MUST).count()).sum::<usize>();
                (n, [i, j])
            })
            .filter(|b| b.0 > 0)
            .collect();
        blocks.sort_by(|a, b| b.0.cmp(&a.0));
        blocks.into_iter().take(4).map(|b| b.1).collect()
    }

    /// One block's triangles, and how far the worst sample is off them, in
    /// height units.
    fn block_mesh(&self, block: BlockId, matters: &[i32], limit: i32) -> (BlockMesh, f64) {
        let cols = self.columns();
        let origin = block.map(|v| v * CELLS);
        let mut mesh =
            BlockMesh { block, positions: vec![], normals: vec![], samples: vec![], triangles: vec![] };
        let mut index = vec![u16::MAX; SAMPLES * SAMPLES];
        let mut worst = 0.0f64;
        let (ends, others) = diagonal(origin[0], origin[1], CELLS);
        // The right angle first, then the long side, counter-clockwise.
        // `others[0]` is the corner to the right of the way from `ends[0]`.
        let mut open = vec![[others[1], ends[0], ends[1]], [others[0], ends[1], ends[0]]];
        while let Some([apex, a, b]) = open.pop() {
            let (sx, sy) = (a[0] + b[0], a[1] + b[1]);
            let middle = [sx / 2, sy / 2];
            if sx % 2 == 0 && sy % 2 == 0 && matters[middle[1] * cols + middle[0]] > limit {
                open.push([middle, b, apex]);
                open.push([middle, apex, a]);
                continue;
            }
            // A point inside the triangle, never on its edge: the edge of a
            // hole is always an edge of triangles, so one cell speaks for
            // all the triangle covers.
            let inner = |k: usize| (0.5 * apex[k] as f64 + 0.3 * a[k] as f64 + 0.2 * b[k] as f64).floor() as usize;
            if self.bare(inner(0), inner(1)) {
                continue;
            }
            worst = worst.max(self.off([apex, a, b]));
            let corners = [apex, a, b].map(|[c, r]| {
                let slot = &mut index[(r - origin[1]) * SAMPLES + c - origin[0]];
                if *slot == u16::MAX {
                    *slot = mesh.positions.len() as u16;
                    let p = self.place(c, r);
                    mesh.positions.push([p[0] as f32, p[1] as f32, self.z(c, r)]);
                    mesh.normals.push(self.normal(c, r));
                    mesh.samples.push([c, r]);
                }
                *slot
            });
            mesh.triangles.push(corners);
        }
        (mesh, worst)
    }

    /// How far the furthest sample under a triangle is from it, in height
    /// units.
    fn off(&self, t: [[usize; 2]; 3]) -> f64 {
        let p = t.map(|v| v.map(|k| k as i64));
        let h = t.map(|[c, r]| i64::from(self.height(c, r)));
        let turn = |a: [i64; 2], b: [i64; 2], q: [i64; 2]| (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]);
        let whole = turn(p[0], p[1], p[2]);
        let bounds = |k: usize| (t.iter().map(|v| v[k]).min().unwrap_or(0), t.iter().map(|v| v[k]).max().unwrap_or(0));
        let ((c0, c1), (r0, r1)) = (bounds(0), bounds(1));
        let mut worst = 0;
        for r in r0..=r1 {
            for c in c0..=c1 {
                let q = [c as i64, r as i64];
                let (u, v, w) = (turn(p[1], p[2], q), turn(p[2], p[0], q), turn(p[0], p[1], q));
                if u >= 0 && v >= 0 && w >= 0 {
                    worst = worst.max((u * h[0] + v * h[1] + w * h[2] - whole * i64::from(self.height(c, r))).abs());
                }
            }
        }
        worst as f64 / whole as f64
    }

    /// The unit normal at sample `(c, r)`, from the samples either side.
    pub fn normal(&self, c: usize, r: usize) -> [f32; 3] {
        let (west, east) = (c.saturating_sub(1), (c + 1).min(self.columns() - 1));
        let (south, north) = (r.saturating_sub(1), (r + 1).min(self.rows() - 1));
        let rise = |a: i32, b: i32, n: usize| f64::from(b - a) / (n as f64 * CELL * Z_UNITS);
        let x = -rise(self.height(west, r), self.height(east, r), east - west);
        let y = -rise(self.height(c, south), self.height(c, north), north - south);
        let len = (x * x + y * y + 1.0).sqrt();
        [x / len, y / len, 1.0 / len].map(|v| v as f32)
    }
}

/// Which diagonal the square of `side` cells at `(x, y)` is cut along: its
/// ends, and the other two corners, the one to the right of the way between
/// the ends first. Neighbouring squares take turns, which is what makes four
/// small squares the halves' halves of the one they fill.
fn diagonal(x: usize, y: usize, side: usize) -> ([[usize; 2]; 2], [[usize; 2]; 2]) {
    let (e, n) = (x + side, y + side);
    if (x / side + y / side) % 2 == 0 {
        ([[x, y], [e, n]], [[e, y], [x, n]])
    } else {
        ([[e, y], [x, n]], [[e, n], [x, y]])
    }
}
