//! The 4-wide BVH the compute tracer walks (gpu-lightmaps.md, "The
//! tracer"): the binary SAH tree of [`crate::bvh`] collapsed so that one
//! 64-byte node fetch tests four children.
//!
//! A [`WideNode`] holds the box of its children and, for each child, a box
//! quantised to 8 bits an axis against it. The box's step on an axis is a
//! power of two, so `lo + q * step` is exact in `f32` for `q <= 255`, on
//! the CPU and on the device alike, and a child's box is rounded outward:
//! every triangle under a child is inside the box the walk tests. A looser
//! box only sends the walk into more nodes, never past a hit, so the walk
//! finds what [`crate::bvh::Bvh::closest`] finds.
//!
//! A child is a leaf of one to [`LEAF_MAX`] triangles or another node.
//! The triangles of a leaf are contiguous in [`crate::flat::Scene::tris`],
//! each with its edges from its first corner, as Möller–Trumbore reads them.
use crate::bvh::Node as Bin;
use crate::{Tri, V3};
use bytemuck::{Pod, Zeroable};

/// Children a node holds.
pub const WIDTH: usize = 4;
/// The most triangles under a leaf.
pub const LEAF_MAX: u32 = 4;
/// A child ref that is no child.
pub const EMPTY: u32 = u32::MAX;
/// A child ref's flag on a leaf: bits 28 to 30 are the triangle count, the
/// low 28 bits the first triangle. Any other ref is a node's index.
pub const LEAF: u32 = 1 << 31;
const COUNT_SHIFT: u32 = 28;
const FIRST_MASK: u32 = (1 << COUNT_SHIFT) - 1;
/// Triangles a scene holds under this layout.
pub const MAX_TRIS: usize = 1 << COUNT_SHIFT;
/// Steps a child's quantised box spans at most.
const CELLS: f32 = 255.0;
/// The stack entries a walk may use before the build keeps a node narrow,
/// at least. A walk holds up to three entries a level.
pub const STACK_BUDGET: u32 = 24;

/// A node: 64 bytes, as `trace.wgsl`'s `Node4`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct WideNode {
    /// The corner the children's boxes are quantised from.
    pub lo: [f32; 3],
    /// The biased exponents of the step on x, y and z, a byte each
    /// (`x | y << 8 | z << 16`): the step is `2^(e - 127)`.
    pub scale: u32,
    /// Each child's ref: a leaf, a node's index, or [`EMPTY`].
    pub child: [u32; 4],
    /// Each child's low corner, in steps, a byte an axis (`x | y << 8 | z << 16`).
    pub qlo: [u32; 4],
    /// Each child's high corner, in steps.
    pub qhi: [u32; 4],
}

/// The step on `axis` of a node whose exponents are `scale`.
pub fn step(scale: u32, axis: usize) -> f32 {
    f32::from_bits(((scale >> (8 * axis)) & 0xff) << 23)
}

/// A corner on `axis`: `lo + q * step`, the arithmetic of the device.
fn dequant(lo: f32, q: u32, step: f32) -> f32 {
    lo + q as f32 * step
}

/// Leaf `r`: its first triangle and count.
pub fn leaf(r: u32) -> (u32, u32) {
    (r & FIRST_MASK, (r >> COUNT_SHIFT) & 7)
}

fn leaf_ref(first: u32, count: u32) -> u32 {
    debug_assert!((1..=LEAF_MAX).contains(&count) && first <= FIRST_MASK);
    LEAF | count << COUNT_SHIFT | first
}

impl WideNode {
    /// Child `k`'s box as the walk tests it.
    pub fn child_box(&self, k: usize) -> (V3, V3) {
        let at = |q: u32, a: usize| {
            dequant(self.lo[a], (q >> (8 * a)) & 0xff, step(self.scale, a))
        };
        (
            std::array::from_fn(|a| at(self.qlo[k], a)),
            std::array::from_fn(|a| at(self.qhi[k], a)),
        )
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    /// A binary node, inner.
    Inner(u32),
    /// Triangles `first..first + count` of the order.
    Leaf { first: u32, count: u32 },
}

/// A subtree the collapse has not placed yet: its box, and the stack it
/// takes to walk as the binary tree it is (`height`).
#[derive(Clone, Copy, Debug)]
struct Slot {
    kind: Kind,
    lo: V3,
    hi: V3,
    height: u32,
}

impl Slot {
    fn expandable(&self) -> bool {
        match self.kind {
            Kind::Inner(_) => true,
            Kind::Leaf { count, .. } => count > LEAF_MAX,
        }
    }

    fn area(&self) -> f32 {
        let d: V3 = std::array::from_fn(|k| (self.hi[k] - self.lo[k]).max(0.0));
        2.0 * (d[0] * d[1] + d[1] * d[2] + d[2] * d[0])
    }
}

struct Collapse<'a> {
    tris: &'a [Tri],
    bin: &'a [Bin],
    order: &'a [u32],
    /// Per binary node: the entries a walk of it as a binary tree holds.
    height: Vec<u32>,
    out: Vec<WideNode>,
}

/// Entries the walk's stack must hold, for a leaf of `count` triangles.
fn leaf_height(count: u32) -> u32 {
    // A leaf over the limit becomes a node of two.
    if count > LEAF_MAX { 2 } else { 1 }
}

impl Collapse<'_> {
    fn slot(&self, i: u32) -> Slot {
        let n = &self.bin[i as usize];
        Slot {
            kind: if n.count > 0 {
                Kind::Leaf {
                    first: n.first,
                    count: n.count,
                }
            } else {
                Kind::Inner(i)
            },
            lo: n.lo,
            hi: n.hi,
            height: self.height[i as usize],
        }
    }

    fn leaf_slot(&self, first: u32, count: u32) -> Slot {
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for k in first..first + count {
            for p in self.tris[self.order[k as usize] as usize].p {
                for a in 0..3 {
                    lo[a] = lo[a].min(p[a]);
                    hi[a] = hi[a].max(p[a]);
                }
            }
        }
        Slot {
            kind: Kind::Leaf { first, count },
            lo,
            hi,
            height: leaf_height(count),
        }
    }

    /// The two halves of an expandable slot.
    fn split(&self, s: &Slot) -> [Slot; 2] {
        match s.kind {
            Kind::Inner(i) => {
                let n = &self.bin[i as usize];
                [self.slot(n.first), self.slot(n.second)]
            }
            Kind::Leaf { first, count } => {
                let a = count / 2;
                [
                    self.leaf_slot(first, a),
                    self.leaf_slot(first + a, count - a),
                ]
            }
        }
    }

    /// The children of the node that holds `s`'s halves: the largest
    /// expandable slot is split while there is room and while the walk's
    /// stack, `budget` entries, still holds the node.
    fn gather(&self, s: Slot, budget: u32) -> Vec<Slot> {
        let mut slots = self.split(&s).to_vec();
        while slots.len() < WIDTH {
            let Some((i, _)) = slots
                .iter()
                .enumerate()
                .filter(|(_, x)| x.expandable())
                .max_by(|(_, a), (_, b)| a.area().total_cmp(&b.area()))
            else {
                break;
            };
            let [a, b] = self.split(&slots[i]);
            let mut next = slots.clone();
            next[i] = a;
            next.push(b);
            let tallest = next.iter().map(|x| x.height).max().unwrap_or(1);
            if next.len() as u32 - 1 + tallest > budget {
                break;
            }
            slots = next;
        }
        slots
    }

    /// `s` as a child ref and the stack it takes to walk.
    fn emit(&mut self, s: Slot, budget: u32) -> (u32, u32) {
        if let Kind::Leaf { first, count } = s.kind {
            if count <= LEAF_MAX {
                return (leaf_ref(first, count), 1);
            }
        }
        let slots = self.gather(s, budget);
        self.node(&slots, budget)
    }

    /// A node over `slots`: its index and the stack it takes to walk. Its
    /// children are placed after it.
    fn node(&mut self, slots: &[Slot], budget: u32) -> (u32, u32) {
        let at = self.out.len();
        self.out.push(WideNode::default());
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for s in slots {
            for a in 0..3 {
                lo[a] = lo[a].min(s.lo[a]);
                hi[a] = hi[a].max(s.hi[a]);
            }
        }
        let exps: [u32; 3] = std::array::from_fn(|a| exponent(lo[a], hi[a]));
        let mut node = WideNode {
            lo,
            scale: exps[0] | exps[1] << 8 | exps[2] << 16,
            child: [EMPTY; 4],
            qlo: [0; 4],
            qhi: [0; 4],
        };
        let steps: [f32; 3] = std::array::from_fn(|a| step(node.scale, a));
        let pushed = slots.len() as u32 - 1;
        let mut need = 1;
        for (k, s) in slots.iter().enumerate() {
            let (qlo, qhi) = quantise(lo, steps, s.lo, s.hi);
            node.qlo[k] = pack(qlo);
            node.qhi[k] = pack(qhi);
            let (r, n) = self.emit(*s, budget - pushed);
            node.child[k] = r;
            need = need.max(n);
        }
        self.out[at] = node;
        (at as u32, pushed + need)
    }
}

fn pack(q: [u32; 3]) -> u32 {
    q[0] | q[1] << 8 | q[2] << 16
}

/// The biased exponent of a step on an axis spanning `lo..hi`: the least
/// power of two with `lo + 255 * step >= hi`, as the device computes it.
fn exponent(lo: f32, hi: f32) -> u32 {
    let ext = hi - lo;
    let mut e = if ext > 0.0 {
        let bits = (ext / CELLS).to_bits();
        (bits >> 23) + u32::from(bits & 0x7f_ffff != 0)
    } else {
        1
    };
    e = e.clamp(1, 254);
    while e < 254 && dequant(lo, 255, f32::from_bits(e << 23)) < hi {
        e += 1;
    }
    e
}

/// A box's corners in steps from `lo`, rounded outward so that the box
/// the device rebuilds (`lo + q * step`) holds the box.
fn quantise(lo: V3, steps: [f32; 3], blo: V3, bhi: V3) -> ([u32; 3], [u32; 3]) {
    let (mut ql, mut qh) = ([0u32; 3], [0u32; 3]);
    for a in 0..3 {
        let s = steps[a];
        let mut l = (((blo[a] - lo[a]) / s).floor().clamp(0.0, CELLS)) as u32;
        while l > 0 && dequant(lo[a], l, s) > blo[a] {
            l -= 1;
        }
        let mut h = (((bhi[a] - lo[a]) / s).ceil().clamp(0.0, CELLS)) as u32;
        while h < 255 && dequant(lo[a], h, s) < bhi[a] {
            h += 1;
        }
        ql[a] = l;
        qh[a] = h;
    }
    (ql, qh)
}

/// The wide nodes of the binary tree `bin` over `order` (root first, as
/// `Bvh::parts` gives them), and the entries a walk's stack holds at most.
/// Empty for no nodes.
pub(crate) fn build(tris: &[Tri], bin: &[Bin], order: &[u32]) -> (Vec<WideNode>, u32) {
    assert!(tris.len() <= MAX_TRIS, "under 268 M triangles");
    if bin.is_empty() {
        return (Vec::new(), 1);
    }
    // Children come after their parents: heights from the last node up.
    let mut height = vec![0u32; bin.len()];
    for (i, n) in bin.iter().enumerate().rev() {
        height[i] = if n.count > 0 {
            leaf_height(n.count)
        } else {
            1 + height[n.first as usize].max(height[n.second as usize])
        };
    }
    let mut c = Collapse {
        tris,
        bin,
        order,
        height,
        out: Vec::with_capacity(bin.len() / 2 + 1),
    };
    let root = c.slot(0);
    let budget = root.height.max(STACK_BUDGET);
    let slots = if root.expandable() {
        c.gather(root, budget)
    } else {
        vec![root]
    };
    let (at, need) = c.node(&slots, budget);
    debug_assert_eq!(at, 0);
    (c.out, need)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bvh::Bvh;
    use crate::flat::{Record, Scene};
    use crate::mask::Masks;
    use crate::{rays, rooms};

    #[test]
    fn a_node_is_64_bytes_and_a_leaf_ref_round_trips() {
        assert_eq!(std::mem::size_of::<WideNode>(), 64);
        assert_eq!(std::mem::align_of::<WideNode>(), 4);
        assert_eq!(leaf(leaf_ref(12_345, 3)), (12_345, 3));
        assert_eq!(leaf(leaf_ref(FIRST_MASK, 4)), (FIRST_MASK, 4));
        // No leaf ref is the empty ref: the count of EMPTY is 7.
        assert_eq!(leaf(EMPTY).1, 7);
        assert!(LEAF_MAX < 7);
    }

    /// The steps are exact powers of two, and the corners the device
    /// rebuilds hold what was quantised, in the arithmetic it uses.
    #[test]
    fn a_quantised_box_holds_its_box() {
        let lo = [-3.7f32, 0.1, 1e4];
        let hi = [12.9f32, 0.1, 1e4 + 3.3];
        let exps: [u32; 3] = std::array::from_fn(|a| exponent(lo[a], hi[a]));
        let scale = exps[0] | exps[1] << 8 | exps[2] << 16;
        let steps: [f32; 3] = std::array::from_fn(|a| step(scale, a));
        for a in 0..3 {
            assert!(dequant(lo[a], 255, steps[a]) >= hi[a], "axis {a}");
            assert_eq!(steps[a].to_bits() & 0x7f_ffff, 0, "a power of two");
        }
        for (blo, bhi) in [
            (lo, hi),
            ([0.0, 0.1, 1e4 + 1.0], [5.5, 0.1, 1e4 + 2.2]),
            ([12.9, 0.1, 1e4 + 3.3], [12.9, 0.1, 1e4 + 3.3]),
        ] {
            let (ql, qh) = quantise(lo, steps, blo, bhi);
            for a in 0..3 {
                assert!(dequant(lo[a], ql[a], steps[a]) <= blo[a], "{a} low");
                assert!(dequant(lo[a], qh[a], steps[a]) >= bhi[a], "{a} high");
            }
        }
    }

    /// Every triangle is inside the box of every node it is under, as the
    /// walk tests it, and each node's refs are leaves of at most four or
    /// nodes after it.
    #[test]
    fn every_triangle_is_inside_its_quantised_boxes() {
        let level = rooms::level([4, 3], 3, 11);
        let bvh = Bvh::new(&level.tris);
        let scene = Scene::new(&level.tris, &bvh, &Masks::new(&level.coverage));
        assert_eq!(scene.wide.len() * 64, std::mem::size_of_val(scene.wide.as_slice()));
        let mut seen = vec![0u32; scene.tris.len()];
        // (node, the boxes of the children it is under, root first).
        let mut stack = vec![(0usize, Vec::<(V3, V3)>::new())];
        while let Some((i, above)) = stack.pop() {
            let n = &scene.wide[i];
            let mut kids = 0;
            for k in 0..WIDTH {
                let r = n.child[k];
                if r == EMPTY {
                    continue;
                }
                kids += 1;
                let (blo, bhi) = n.child_box(k);
                let mut here = above.clone();
                here.push((blo, bhi));
                if r & LEAF != 0 {
                    let (first, count) = leaf(r);
                    assert!((1..=LEAF_MAX).contains(&count));
                    for t in first..first + count {
                        seen[t as usize] += 1;
                        let tri = &level.tris[scene.tris[t as usize].index as usize];
                        for (blo, bhi) in &here {
                            for p in tri.p {
                                for a in 0..3 {
                                    assert!(blo[a] <= p[a] && p[a] <= bhi[a], "tri {t} axis {a}");
                                }
                            }
                        }
                    }
                } else {
                    assert!(r as usize > i && (r as usize) < scene.wide.len());
                    stack.push((r as usize, here));
                }
            }
            assert!(kids >= 1);
        }
        assert!(seen.iter().all(|&n| n == 1), "every triangle in one leaf");
    }

    /// The walk's stack holds what the build says it takes, and the build
    /// keeps the wide tree no taller than the binary one.
    #[test]
    fn the_stack_bound_covers_the_binary_depth() {
        let level = rooms::level([8, 6], 4, 21);
        let bvh = Bvh::new(&level.tris);
        let scene = Scene::new(&level.tris, &bvh, &Masks::new(&level.coverage));
        assert!(scene.stack >= 1);
        assert!(scene.stack <= (bvh.depth() as u32 + 2).max(STACK_BUDGET));
        assert!(scene.wide.len() < scene.nodes.len(), "wider is fewer");
        // A walk of many rays through `closest_wide` checks its stack
        // against the bound (a debug assertion there).
        for r in rays::proof(&level.tris, 5_000, 3) {
            scene.closest_wide(&r);
        }
    }

    /// The wide walk hits what the binary walk and `Bvh::closest` hit on
    /// rays through the invented rooms (grates, leaves and ghost panels),
    /// and again after a hit. Its boxes are looser, so a ray that grazes a
    /// box's edge, where the exact box misses it by rounding, may meet a
    /// hit the exact walk passed: at most one ray in 10,000, never a
    /// farther hit.
    #[test]
    fn the_wide_walk_hits_what_the_binary_walk_hits() {
        let level = rooms::level([4, 3], 3, 11);
        let masks = Masks::new(&level.coverage);
        let bvh = Bvh::new(&level.tris);
        let scene = Scene::new(&level.tris, &bvh, &masks);
        let rays = rays::proof(&level.tris, 100_000, 5);
        let (mut hits, mut parted) = (0, 0);
        let mut check = |wide: Record, binary: Record, at: &crate::flat::Ray| {
            if wide == binary {
                return;
            }
            parted += 1;
            let nearer = wide.hit().is_some_and(|w| binary.hit().is_none_or(|b| w.t <= b.t));
            assert!(nearer, "{at:?}: {wide:?} against {binary:?}");
        };
        for r in &rays {
            let binary = scene.closest(r);
            let wide = scene.closest_wide(r);
            check(wide, binary, r);
            let cpu = bvh.closest(&level.tris, &masks, r.origin, r.dir, r.limit);
            hits += cpu.is_some() as usize;
            if let Some(h) = cpu {
                let on = r.after(h.t);
                check(scene.closest_wide(&on), scene.closest(&on), &on);
            }
        }
        assert!(parted <= rays.len() / 10_000, "{parted} of {} part", rays.len());
        assert!(hits > rays.len() * 9 / 10, "{hits} of {} hit", rays.len());
    }

    #[test]
    fn small_and_empty_scenes_walk() {
        // One triangle: the root is a node of one leaf.
        let one = [Tri {
            p: [[-5.0, -5.0, 1.0], [5.0, -5.0, 1.0], [0.0, 5.0, 1.0]],
            uv: [[0.0; 2]; 3],
            material: 0,
            cluster: 0,
        }];
        let scene = Scene::new(&one, &Bvh::new(&one), &Masks::solid(1));
        assert_eq!(scene.wide.len(), 1);
        let ray = crate::flat::Ray::new([0.1, 0.2, 0.0], [0.0, 0.0, 1.0], 10.0);
        let hit = scene.closest_wide(&ray).hit().expect("hits the sheet");
        assert!((hit.t - 1.0).abs() < 1e-6);
        // Eight triangles in one binary leaf split in two leaves of four.
        let eight: Vec<Tri> = (0..8)
            .map(|i| Tri {
                p: [[-5.0, -5.0, 1.0 + i as f32], [5.0, -5.0, 1.0 + i as f32], [0.0, 5.0, 1.0 + i as f32]],
                ..one[0]
            })
            .collect();
        let scene = Scene::new(&eight, &Bvh::new(&eight), &Masks::solid(1));
        for r in [ray, ray.after(1.0), ray.after(5.5)] {
            assert_eq!(scene.closest_wide(&r), scene.closest(&r));
        }
        let none = Scene::new(&[], &Bvh::new(&[]), &Masks::default());
        assert!(none.wide.is_empty());
        assert_eq!(none.closest_wide(&ray), Record::MISS);
    }
}
