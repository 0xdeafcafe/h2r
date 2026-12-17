//! An axial BSP over one grid's solid triangles. Splitting on cell borders
//! keeps a cell and its diagonal together. The global index stream stays in
//! sample order even when a leaf disappears or splits are pruned.
use super::{CELL, CELLS, Grid, SAMPLES, Z_SLACK, z_misses};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, Weak};

const SIDE: usize = 8;
const ACROSS: usize = CELLS / SIDE;
const MISSING: u16 = u16::MAX;
const _: () =
    assert!(ACROSS * ACROSS <= u64::BITS as usize && 2 * CELLS * CELLS < MISSING as usize);

/// A nonempty leaf, bounded by the solid triangle vertices it contains.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leaf {
    pub min: [f32; 3],
    pub max: [f32; 3],
    first: [usize; 2],
}

impl Leaf {
    fn bit(&self) -> u64 {
        1 << (self.first[1] / SIDE * ACROSS + self.first[0] / SIDE)
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Split {
        axis: usize,
        plane: f32,
        low: usize,
        high: usize,
    },
    Leaf(usize),
}

#[derive(Clone, Copy, Debug)]
struct Node {
    min: [f32; 3],
    max: [f32; 3],
    kind: Kind,
}

/// A section holds the exact grid whose allocation is the cache key.
/// Published sets, staged edits and renderers can all pin the same section.
#[derive(Debug)]
pub struct Section {
    pub(super) grid: Arc<Grid>,
    positions: Vec<[f32; 3]>,
    triangles: Vec<[u16; 3]>,
    first: Vec<u16>,
    leaves: Vec<Leaf>,
    // Children precede their parent. The root is last, absent for all holes.
    nodes: Vec<Node>,
}

impl Grid {
    /// Compile once while any consumer holds the result. The cache owns no
    /// mesh or grid. One live section pins its source, so an address reused
    /// after retirement cannot identify an older mesh.
    pub fn section(self: &Arc<Self>) -> Arc<Section> {
        static CACHE: LazyLock<Mutex<HashMap<usize, Weak<Section>>>> =
            LazyLock::new(Default::default);
        let id = Arc::as_ptr(self) as usize;
        let cache = || CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(section) = cache().get(&id).and_then(Weak::upgrade) {
            return section;
        }
        // Never hold the cache lock while constructing or visiting a BSP.
        let built = Arc::new(Section::build(self));
        let mut held = cache();
        if let Some(section) = held.get(&id).and_then(Weak::upgrade) {
            return section;
        }
        if held.len() >= 2 * super::MAX_PATCHES && held.len() % super::MAX_PATCHES == 0 {
            held.retain(|_, entry| entry.strong_count() != 0);
        }
        held.insert(id, Arc::downgrade(&built));
        built
    }
}

impl Section {
    fn build(grid: &Arc<Grid>) -> Self {
        let positions = (0..SAMPLES * SAMPLES)
            .map(|i| grid.corner(i % SAMPLES, i / SAMPLES))
            .collect();
        let mut first = vec![MISSING; CELLS * CELLS];
        let holes: usize = grid.holes.iter().map(|row| row.count_ones() as usize).sum();
        let mut triangles = Vec::with_capacity((CELLS * CELLS - holes) * 2);
        for (i, start) in first.iter_mut().enumerate() {
            let (c, r) = (i % CELLS, i / CELLS);
            if grid.hole(c, r) {
                continue;
            }
            *start = triangles.len() as u16;
            let a = (r * SAMPLES + c) as u16;
            let b = a + SAMPLES as u16;
            triangles.extend([[a, a + 1, b + 1], [a, b + 1, b]]);
        }
        let mut section = Self {
            grid: Arc::clone(grid),
            positions,
            triangles,
            first,
            leaves: Vec::with_capacity(ACROSS * ACROSS),
            nodes: Vec::with_capacity(2 * ACROSS * ACROSS - 1),
        };
        section.partition([0, 0], [CELLS, CELLS]);
        section
    }

    fn partition(&mut self, lo: [usize; 2], hi: [usize; 2]) -> Option<usize> {
        let axis = usize::from(hi[1] - lo[1] > hi[0] - lo[0]);
        let node = if hi[axis] - lo[axis] > SIDE {
            let mid = (lo[axis] + hi[axis]) / 2;
            let (mut end, mut start) = (hi, lo);
            end[axis] = mid;
            start[axis] = mid;
            let children = (self.partition(lo, end), self.partition(start, hi));
            let (Some(low), Some(high)) = children else {
                return children.0.or(children.1);
            };
            let (a, b) = (self.nodes[low], self.nodes[high]);
            let plane = self.positions[0][axis] + CELL * mid as f32;
            Node {
                min: std::array::from_fn(|k| a.min[k].min(b.min[k])),
                max: std::array::from_fn(|k| a.max[k].max(b.max[k])),
                kind: Kind::Split {
                    axis,
                    plane,
                    low,
                    high,
                },
            }
        } else {
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for r in lo[1]..hi[1] {
                for c in lo[0]..hi[0] {
                    if self.first[r * CELLS + c] == MISSING {
                        continue;
                    }
                    let a = r * SAMPLES + c;
                    for p in [a, a + 1, a + SAMPLES, a + SAMPLES + 1] {
                        for k in 0..3 {
                            min[k] = min[k].min(self.positions[p][k]);
                            max[k] = max[k].max(self.positions[p][k]);
                        }
                    }
                }
            }
            if min[0] > max[0] {
                return None;
            }
            let index = self.leaves.len();
            self.leaves.push(Leaf {
                min,
                max,
                first: lo,
            });
            Node {
                min,
                max,
                kind: Kind::Leaf(index),
            }
        };
        let index = self.nodes.len();
        self.nodes.push(node);
        Some(index)
    }

    /// The 65 by 65 samples, in row order, including unreferenced samples.
    pub fn positions(&self) -> &[[f32; 3]] {
        &self.positions
    }

    /// Two upward triangles per solid cell, in row order. The first index
    /// of either triangle is the cell's lower-left sample.
    pub fn triangles(&self) -> &[[u16; 3]] {
        &self.triangles
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn leaves(&self) -> &[Leaf] {
        &self.leaves
    }

    /// Bounds of the indexed surface, excluding samples used only by holes.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        self.nodes.last().map(|n| (n.min, n.max))
    }

    pub fn leaf_triangles(&self, leaf: &Leaf) -> impl Iterator<Item = [u16; 3]> + '_ {
        let [x, y] = leaf.first;
        (y..y + SIDE)
            .flat_map(move |r| (x..x + SIDE).flat_map(move |c| self.indices(c, r).iter().copied()))
    }

    fn indices(&self, c: usize, r: usize) -> &[[u16; 3]] {
        let start = self.first[r * CELLS + c];
        if start == MISSING {
            &[]
        } else {
            &self.triangles[usize::from(start)..usize::from(start) + 2]
        }
    }

    pub(super) fn cell(&self, c: usize, r: usize) -> Option<[[[f32; 3]; 3]; 2]> {
        let &[a, b] = self.indices(c, r) else {
            return None;
        };
        Some([a, b].map(|tri| tri.map(|i| self.positions[usize::from(i)])))
    }

    /// Reject a whole subtree when its bounds fail a visibility or box test.
    pub fn visit_leaves(
        &self,
        intersects: impl FnMut([f32; 3], [f32; 3]) -> bool,
        mut visit: impl FnMut(&Leaf),
    ) {
        self.visit(intersects, |leaf| {
            visit(leaf);
            false
        });
    }

    /// True at the first accepted leaf, for a renderer drawing whole sections.
    pub fn any_visible(&self, intersects: impl FnMut([f32; 3], [f32; 3]) -> bool) -> bool {
        self.visit(intersects, |_| true)
    }

    fn visit(
        &self,
        mut accept: impl FnMut([f32; 3], [f32; 3]) -> bool,
        mut stop: impl FnMut(&Leaf) -> bool,
    ) -> bool {
        // Postorder storage makes each subtree contiguous. Descend right
        // first, then left. A failed bound jumps over every descendant.
        let mut i = self.nodes.len();
        while i != 0 {
            i -= 1;
            let node = &self.nodes[i];
            if !accept(node.min, node.max) {
                while let Kind::Split { low, .. } = self.nodes[i].kind {
                    i = low;
                }
            } else if let Kind::Leaf(leaf) = node.kind
                && stop(&self.leaves[leaf])
            {
                return true;
            }
        }
        false
    }

    pub(super) fn region(&self, min: [f64; 3], max: [f64; 3]) -> Candidates {
        let mut mask = 0;
        self.visit_leaves(
            |lo, hi| {
                (0..3).all(|k| {
                    f64::from(lo[k]) <= max[k] + Z_SLACK && f64::from(hi[k]) >= min[k] - Z_SLACK
                })
            },
            |leaf| mask |= leaf.bit(),
        );
        Candidates(mask)
    }

    pub(super) fn ray(&self, start: [f64; 3], delta: [f64; 3], a: f64, b: f64) -> Candidates {
        let mut mask = 0;
        if let Some(root) = self.nodes.len().checked_sub(1) {
            self.cast(root, start, delta, a, b, &mut mask);
        }
        Candidates(mask)
    }

    fn cast(&self, index: usize, s: [f64; 3], d: [f64; 3], a: f64, b: f64, mask: &mut u64) {
        let node = &self.nodes[index];
        if z_misses(
            s[2],
            d[2],
            a,
            b,
            f64::from(node.min[2]),
            f64::from(node.max[2]),
        ) {
            return;
        }
        match node.kind {
            Kind::Leaf(leaf) => *mask |= self.leaves[leaf].bit(),
            Kind::Split {
                axis,
                plane,
                low,
                high,
            } => {
                let split = f64::from(plane);
                let (p, v) = (s[axis], d[axis]);
                if v == 0. {
                    let child = if p < split { low } else { high };
                    self.cast(child, s, d, a, b, mask);
                } else {
                    let t = (split - p) / v;
                    let (near, far) = if v > 0. { (low, high) } else { (high, low) };
                    if a <= t {
                        self.cast(near, s, d, a, b.min(t), mask);
                    }
                    if b >= t {
                        self.cast(far, s, d, a.max(t), b, mask);
                    }
                }
            }
        }
    }
}

/// Candidate leaf bits are spatial, independent of node order. Visiting
/// surviving cells in their original order preserves edge ties and caps.
#[derive(Clone, Copy)]
pub(super) struct Candidates(u64);

impl Candidates {
    pub(super) fn empty(self) -> bool {
        self.0 == 0
    }

    pub(super) fn contains(self, c: usize, r: usize) -> bool {
        self.0 & (1 << (r / SIDE * ACROSS + c / SIDE)) != 0
    }

    /// Iterate only surviving column runs, in the order of the live keys.
    pub(super) fn columns(self, r: usize, c0: usize, c1: usize) -> impl Iterator<Item = usize> {
        let row = self.0 >> (r / SIDE * ACROSS);
        (c0 / SIDE..=c1 / SIDE)
            .filter(move |&i| row & (1 << i) != 0)
            .flat_map(move |i| c0.max(i * SIDE)..(c1 + 1).min((i + 1) * SIDE))
    }
}
