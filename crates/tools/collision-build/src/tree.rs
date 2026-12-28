//! The 3D tree, its open leaves and their 2D references.
//!
//! Each node partitions the fragments it is given on one plane.
//! Fragments on that plane stay at the node; the rest go to the side they
//! lie on, split when they straddle. An empty side is solid when a
//! one-sided fragment at the node faces away from it and none faces it;
//! otherwise it is an open leaf.
//!
//! The plane ([`choose`]) keeps the tree shallow, since the game's walks
//! give up 256 nodes down (docs/tools/mesh-edit/modeling.md, "The depth
//! of a tree"):
//!
//! - With at most [`FEW`] fragments: a fragment's own plane, by fewest
//!   splits, then the smaller difference between the sides, then the
//!   lowest plane index. One fragment at least stays at every such node,
//!   so the way down from here is [`FEW`] nodes at most.
//! - With more: the least of the difference between the sides and
//!   [`SPLIT_COST`] for each split, over the fragments' own planes and,
//!   on each axis, the best plane that no fragment lies on
//!   ([`divide`]). On open ground nearly every triangle's plane has all
//!   the rest on one side of it, and on a convex shape every face's has:
//!   only a plane of no surface divides those. The disc's levels have
//!   them too (up to a fifth of the nodes, most of them on an axis).
//!
//! A plane of no surface keeps nothing, so it could not say whether an
//! empty side of it is solid. It is taken only with a whole fragment on
//! each side, so neither side is ever empty. It is never within
//! `PLANE_EPS` of a fragment it would have to keep, so a walk that enters
//! solid does it on a surface's own plane, where the surface is looked up.
//!
//! An open leaf borders, on each plane of its path, the fragments kept at
//! that node and seen from its side (one-sided ones facing it, and
//! two-sided ones) that still have area once clipped to the leaf's side of
//! every plane below the node. It takes one reference per such plane, its
//! flip bit set when the leaf is on the plane's back (the sphere query
//! walks a reference only from that side, collision.md), and a 2D tree
//! over the surfaces of those fragments.
//!
//! Those clips run on the way down: each task carries its ancestors' kept
//! fragments seen from its side ([`Seen`]), already clipped to its region.
//! A node clips them by its plane once, hands each side its part (empty
//! parts dropped) and adds its own kept fragments seen from that side; a
//! leaf reads its sets off what it is handed. Each fragment meets the
//! planes below its node in path order, as a clip per leaf would.
//!
//! A fragment is of a surface or of a splitter (a portal piece,
//! `zones.rs`). Splitter fragments are partitioned like surface ones (kept
//! at the node on their plane, split when they straddle), but they never
//! decide a solid side and give a leaf no reference. While a node's
//! fragments include a surface one, its plane is chosen from the surface
//! fragments alone, scored on them alone, so the surface tree is the one
//! the polygons give without portals and every solid side is decided by a
//! node that keeps a surface. A side holding only splitter fragments is
//! solid, its splitters dropped, when its node's surfaces make it so;
//! otherwise it goes on splitting on the splitters' planes, so no open
//! leaf has portal area inside it.
//!
//! Which side of a plane a fragment is on comes from a box about its
//! corners when the box is clear of the plane ([`geom::Bounds`]), else
//! from its corners.
//!
//! The build runs on an explicit stack, so a deep tree cannot overflow the
//! thread's.

use std::collections::HashMap;

use tags::collision::{Bsp2dRef, Child, Leaf, Node2d, Node3d};

use crate::geom::{self, Bounds, Class, V3};
use crate::prep::Prepared;
use crate::tree2d::Trees2d;
use crate::{Limits, Result, TWO_SIDED};

/// Candidate planes scored per node; more are sampled evenly.
const CANDIDATES: usize = 48;
/// Up to this many fragments a node's plane is chosen for the fewest
/// splits alone: the chain that can make is this long.
const FEW: usize = 24;
/// How much difference between a node's sides one split is worth: a split
/// adds a node, and most often a leaf and its references.
const SPLIT_COST: usize = 4;
/// A plane no surface lies on is a node more, so it has to be better than
/// a surface's plane by one part in this of the fragments.
const FREE_COST: usize = 16;

/// The planes of no surface a tree has taken, by axis and distance, at
/// the end of the plane list.
type Free = HashMap<(usize, u32), usize>;

#[derive(Clone, Debug)]
struct Frag {
    /// A surface index, or a portal piece index when `splitter`.
    surface: u32,
    splitter: bool,
    /// The surface's or the portal piece's plane.
    plane: usize,
    pts: Vec<V3>,
    bounds: Bounds,
}

impl Frag {
    fn new(surface: u32, splitter: bool, plane: usize, pts: Vec<V3>) -> Self {
        let bounds = Bounds::of(&pts);
        Self {
            surface,
            splitter,
            plane,
            pts,
            bounds,
        }
    }

    /// Where the fragment goes at a node on `plane` (`n . p = d`): kept on
    /// its own plane, else by its corners.
    fn class(&self, plane: usize, n: V3, d: f64) -> Class {
        if self.plane == plane {
            Class::On
        } else {
            self.bounds.class(&self.pts, n, d)
        }
    }
}

/// What a node kept, for `zones.rs`: its surface fragments with the side
/// they face, and its splitter fragments (portal piece, points), each
/// clipped by its ancestors only.
#[derive(Clone, Debug, Default)]
pub(crate) struct Kept {
    pub surfaces: Vec<(Vec<V3>, Facing)>,
    pub splitters: Vec<(u32, Vec<V3>)>,
}

/// The side of a node's plane a kept surface fragment is open to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Facing {
    Front,
    Back,
    Both,
}

struct NodeRec {
    plane: usize,
    back: Child,
    front: Child,
    kept: Vec<(Frag, Facing)>,
    splitters: Vec<Frag>,
}

/// A surface fragment an ancestor kept, seen from the task's side of that
/// ancestor, clipped by the planes between the ancestor and the task.
struct Seen {
    node: usize,
    /// The task's side of `node`.
    side: bool,
    surface: u32,
    pts: Vec<V3>,
    bounds: Bounds,
    /// A clip to a side every corner is past gives `pts` back unchanged.
    settled: bool,
}

impl Seen {
    fn clipped(&self, pts: Vec<V3>) -> Self {
        Self {
            node: self.node,
            side: self.side,
            surface: self.surface,
            bounds: Bounds::of(&pts),
            settled: geom::settled_cut(&pts),
            pts,
        }
    }
}

struct Task {
    frags: Vec<Frag>,
    parent: Option<(usize, bool)>,
    /// The ancestors' kept fragments seen from this task's region, in
    /// path order.
    seen: Vec<Seen>,
}

/// One reference an open leaf takes: the node, the leaf's side of it and
/// the surfaces (sorted, distinct) it borders there.
type LeafSet = (usize, bool, Vec<u32>);

pub(crate) struct Tree {
    pub nodes: Vec<Node3d>,
    pub leaves: Vec<Leaf>,
    pub refs: Vec<Bsp2dRef>,
    pub nodes_2d: Vec<Node2d>,
    /// Per node, what it kept.
    pub kept: Vec<Kept>,
}

/// The tree over `p`. The planes it takes that no surface lies on go at
/// the end of `p`'s list, so every plane there keeps its index.
pub(crate) fn build(p: &mut Prepared, limits: &Limits) -> Result<Tree> {
    let frags: Vec<Frag> = (0..p.surfaces.len())
        .map(|s| Frag::new(s as u32, false, p.surfaces[s].plane, p.ring_points(s)))
        .chain(
            p.portals
                .iter()
                .enumerate()
                .map(|(i, portal)| Frag::new(i as u32, true, portal.plane, portal.pts.clone())),
        )
        .collect();
    let mut nodes: Vec<NodeRec> = Vec::new();
    // Each open leaf's references, in path order.
    let mut open: Vec<Vec<LeafSet>> = Vec::new();
    let mut stack = vec![Task {
        frags,
        parent: None,
        seen: Vec::new(),
    }];
    let mut free = Free::new();
    while let Some(task) = stack.pop() {
        let plane = choose(p, &mut free, limits, &task.frags);
        let (n, d) = p.plane64(plane);
        let (mut front, mut back, mut kept) = (Vec::new(), Vec::new(), Vec::new());
        let mut splitters = Vec::new();
        for f in task.frags {
            // A fragment's own plane always keeps it, and a plane of no
            // surface has a whole one on each side: either way both sides
            // have fewer fragments than the node, so the build ends.
            match f.class(plane, n, d) {
                Class::On => {
                    if f.splitter {
                        splitters.push(f);
                    } else {
                        let facing = facing(p, f.surface as usize, n);
                        kept.push((f, facing));
                    }
                }
                Class::Front => front.push(f),
                Class::Back => back.push(f),
                Class::Split => {
                    let (a, b) = geom::split(&f.pts, n, d);
                    if geom::area(&a) > geom::AREA_EPS {
                        front.push(Frag::new(f.surface, f.splitter, f.plane, a));
                    }
                    if geom::area(&b) > geom::AREA_EPS {
                        back.push(Frag::new(f.surface, f.splitter, f.plane, b));
                    }
                }
            }
        }
        let at = nodes.len();
        limits.check("3D node", at + 1)?;
        if let Some((parent, side)) = task.parent {
            let slot = &mut nodes[parent];
            if side {
                slot.front = Child::Node(at as u32);
            } else {
                slot.back = Child::Node(at as u32);
            }
        }
        let mut rec = NodeRec {
            plane,
            back: Child::None,
            front: Child::None,
            kept,
            splitters,
        };
        // A side with splitters only is one the polygons alone leave
        // empty here: solid or open by this node's surfaces, as an empty
        // side is. An open one splits on its splitters.
        let solid = [&back, &front].map(|list| list.iter().all(|f| f.splitter));
        let solid = [
            solid[0] && solid_side(&rec.kept, false),
            solid[1] && solid_side(&rec.kept, true),
        ];
        let mut seen = carry(task.seen, n, d, [!solid[0], !solid[1]]);
        for side in [false, true] {
            if solid[usize::from(side)] {
                continue;
            }
            for (f, facing) in &rec.kept {
                if sees(p, f.surface as usize, *facing, n, side) {
                    seen[usize::from(side)].push(Seen {
                        node: at,
                        side,
                        surface: f.surface,
                        pts: f.pts.clone(),
                        bounds: f.bounds,
                        settled: geom::settled(&f.pts),
                    });
                }
            }
        }
        let [seen_back, seen_front] = seen;
        for (side, list, seen) in [(false, back, seen_back), (true, front, seen_front)] {
            let solid = solid[usize::from(side)];
            if list.is_empty() || solid {
                let child = if solid {
                    Child::None
                } else {
                    limits.check("leaf", open.len() + 1)?;
                    open.push(leaf_sets(&seen));
                    Child::Leaf((open.len() - 1) as u32)
                };
                if side {
                    rec.front = child;
                } else {
                    rec.back = child;
                }
            } else {
                stack.push(Task {
                    frags: list,
                    parent: Some((at, side)),
                    seen,
                });
            }
        }
        nodes.push(rec);
    }

    let p: &Prepared = p;
    let mut trees = Trees2d::new(p, limits);
    let mut leaves = Vec::with_capacity(open.len());
    let mut refs: Vec<Bsp2dRef> = Vec::new();
    for sets in open {
        let first = refs.len();
        let mut flags = 0u8;
        for (node, side, set) in sets {
            let plane = nodes[node].plane;
            if set
                .iter()
                .any(|&s| p.surfaces[s as usize].flags & TWO_SIDED != 0)
            {
                flags |= 1;
            }
            let root = trees.get(plane, !side, set)?;
            limits.check("2D reference", refs.len() + 1)?;
            refs.push(Bsp2dRef {
                plane: plane as u16 | if side { 0 } else { 0x8000 },
                node: root.raw(),
            });
        }
        let count = refs.len() - first;
        limits.check("leaf 2D reference", count)?;
        leaves.push(Leaf {
            flags,
            ref_count: count as u8,
            first_ref: if count == 0 { 0xffff } else { first as u32 },
        });
    }
    Ok(Tree {
        nodes: nodes
            .iter()
            .map(|n| Node3d {
                plane: n.plane as u16,
                back: n.back,
                front: n.front,
            })
            .collect(),
        leaves,
        refs,
        nodes_2d: trees.nodes,
        kept: nodes
            .into_iter()
            .map(|n| Kept {
                surfaces: n.kept.into_iter().map(|(f, facing)| (f.pts, facing)).collect(),
                splitters: n.splitters.into_iter().map(|f| (f.surface, f.pts)).collect(),
            })
            .collect(),
    })
}

/// `seen` clipped by `n . p = d` to the back (`[0]`) and the front
/// (`[1]`) where `go` asks, each in order, empty parts dropped. One that
/// the box puts past the plane on one side is empty on the other, and is
/// itself on that side when settled.
fn carry(seen: Vec<Seen>, n: V3, d: f64, go: [bool; 2]) -> [Vec<Seen>; 2] {
    let mut out: [Vec<Seen>; 2] = [Vec::new(), Vec::new()];
    if !go[0] && !go[1] {
        return out;
    }
    for s in seen {
        match s.bounds.side(n, d) {
            Some(side) => {
                let k = usize::from(side);
                if !go[k] {
                    continue;
                }
                if s.settled {
                    out[k].push(s);
                } else {
                    let pts = geom::clip(&s.pts, n, d, side);
                    if !pts.is_empty() {
                        out[k].push(s.clipped(pts));
                    }
                }
            }
            None => {
                if go[0] && go[1] {
                    let (a, b) = geom::split(&s.pts, n, d);
                    if !b.is_empty() {
                        out[0].push(s.clipped(b));
                    }
                    if !a.is_empty() {
                        out[1].push(s.clipped(a));
                    }
                } else {
                    let side = go[1];
                    let pts = geom::clip(&s.pts, n, d, side);
                    if !pts.is_empty() {
                        out[usize::from(side)].push(s.clipped(pts));
                    }
                }
            }
        }
    }
    out
}

/// An open leaf's references from what it is handed: per node in path
/// order, the surfaces whose fragments still have area, when there are
/// any.
fn leaf_sets(seen: &[Seen]) -> Vec<LeafSet> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < seen.len() {
        let (node, side) = (seen[i].node, seen[i].side);
        let mut set: Vec<u32> = Vec::new();
        while i < seen.len() && seen[i].node == node {
            let s = &seen[i];
            if !set.contains(&s.surface) && geom::area(&s.pts) > geom::AREA_EPS {
                set.push(s.surface);
            }
            i += 1;
        }
        if !set.is_empty() {
            set.sort_unstable();
            out.push((node, side, set));
        }
    }
    out
}

/// Which side of a node's plane (normal `n`) a surface is seen from.
fn facing(p: &Prepared, s: usize, n: V3) -> Facing {
    if p.surfaces[s].flags & TWO_SIDED != 0 {
        Facing::Both
    } else if geom::dot(p.open_normal(s), n) >= 0.0 {
        Facing::Front
    } else {
        Facing::Back
    }
}

/// Whether surface `s`, which faces `facing` at a node of normal `n`, is
/// seen from the node's front (`side`) or its back. One of two that lie back
/// to back is seen from its own open side, and a wall under them not at all.
fn sees(p: &Prepared, s: usize, facing: Facing, n: V3, side: bool) -> bool {
    if p.surfaces[s].covered {
        return false;
    }
    match facing {
        Facing::Front => side,
        Facing::Back => !side,
        Facing::Both => !p.surfaces[s].backed || (geom::dot(p.open_normal(s), n) >= 0.0) == side,
    }
}

/// An empty side is solid when a one-sided fragment at the node faces away
/// from it and none faces it.
fn solid_side(kept: &[(Frag, Facing)], front: bool) -> bool {
    let (this, other) = if front {
        (Facing::Front, Facing::Back)
    } else {
        (Facing::Back, Facing::Front)
    };
    kept.iter().any(|(_, f)| *f == other) && !kept.iter().any(|(_, f)| *f == this)
}

/// How a plane parts fragments.
#[derive(Clone, Copy, Default)]
struct Parts {
    /// Fragments the node would keep.
    on: usize,
    /// Fragments wholly on each side.
    front: usize,
    back: usize,
    splits: usize,
}

impl Parts {
    /// `frags` against `n . p = d`, which is `plane` of the list.
    fn of(frags: &[&Frag], plane: usize, n: V3, d: f64) -> Self {
        let mut out = Self::default();
        for f in frags {
            match f.class(plane, n, d) {
                Class::On => out.on += 1,
                Class::Front => out.front += 1,
                Class::Back => out.back += 1,
                Class::Split => out.splits += 1,
            }
        }
        out
    }

    /// The difference between the sides, a split fragment being on both.
    fn uneven(&self) -> usize {
        self.front.abs_diff(self.back)
    }

    fn cost(&self) -> usize {
        self.uneven() + SPLIT_COST * self.splits
    }

    /// Whether a plane of no surface may divide so: a whole fragment on
    /// each side, and none it would keep.
    fn divides(&self) -> bool {
        self.on == 0 && self.front > 0 && self.back > 0
    }
}

/// The splitting plane for `frags`, over the surface fragments when there
/// are any, else over the splitter ones: the module docs say by what. A
/// plane of no surface goes on `p`'s list when it is taken.
fn choose(p: &mut Prepared, free: &mut Free, limits: &Limits, frags: &[Frag]) -> usize {
    let surfaces = frags.iter().any(|f| !f.splitter);
    let frags: Vec<&Frag> = frags.iter().filter(|f| f.splitter != surfaces).collect();
    let few = frags.len() <= FEW;
    let mut best = (usize::MAX, usize::MAX, usize::MAX);
    for plane in own_planes(&frags) {
        let (n, d) = p.plane64(plane);
        let parts = Parts::of(&frags, plane, n, d);
        let score = if few {
            (parts.splits, parts.uneven(), plane)
        } else {
            (parts.cost(), parts.splits, plane)
        };
        best = best.min(score);
    }
    if few {
        return best.2;
    }
    let mut dividing = None;
    for axis in 0..3 {
        let Some(at) = divide(&frags, axis) else { continue };
        // With the list full, only planes that are on it already.
        if p.planes.len() >= limits.planes && !free.contains_key(&(axis, at.to_bits())) {
            continue;
        }
        let parts = Parts::of(&frags, usize::MAX, axis_normal(axis), f64::from(at));
        let cost = parts.cost() + frags.len() / FREE_COST;
        if parts.divides() && cost < best.0 {
            best = (cost, parts.splits, usize::MAX);
            dividing = Some((axis, at));
        }
    }
    let Some((axis, at)) = dividing else { return best.2 };
    *free.entry((axis, at.to_bits())).or_insert_with(|| {
        let [x, y, z] = axis_normal(axis).map(|c| c as f32);
        p.planes.push([x, y, z, at]);
        p.planes.len() - 1
    })
}

/// The fragments' own planes in order, [`CANDIDATES`] of them at most.
fn own_planes(frags: &[&Frag]) -> Vec<usize> {
    let mut planes: Vec<usize> = frags.iter().map(|f| f.plane).collect();
    planes.sort_unstable();
    planes.dedup();
    if planes.len() <= CANDIDATES {
        return planes;
    }
    let step = planes.len() as f64 / CANDIDATES as f64;
    (0..CANDIDATES).map(|i| planes[(i as f64 * step) as usize]).collect()
}

fn axis_normal(axis: usize) -> V3 {
    let mut n = [0.0; 3];
    n[axis] = 1.0;
    n
}

/// Where across `axis` to divide `frags` with a plane none of them lies
/// on: the least [`Parts::cost`] over every end of a fragment (where a
/// grid's triangles meet, so none is split) and the middle between each
/// two ends (between walls that lie on theirs). `None` when no such plane
/// has a whole fragment on each side.
fn divide(frags: &[&Frag], axis: usize) -> Option<f32> {
    let eps = geom::PLANE_EPS;
    let count = frags.len();
    let spans: Vec<[f64; 2]> = frags.iter().map(|f| f.bounds.span(axis)).collect();
    let sorted = |mut v: Vec<f64>| {
        v.sort_unstable_by(f64::total_cmp);
        v
    };
    let starts = sorted(spans.iter().map(|s| s[0]).collect());
    let ends = sorted(spans.iter().map(|s| s[1]).collect());
    // Those that lie across the axis: a plane near one would keep it.
    let flat = sorted(
        spans
            .iter()
            .filter(|s| s[1] - s[0] <= 2.0 * eps)
            .map(|s| (s[0] + s[1]) / 2.0)
            .collect(),
    );
    let mut cuts = sorted(spans.iter().flatten().copied().collect());
    cuts.dedup();
    let middles: Vec<f64> = cuts
        .windows(2)
        .filter(|w| w[1] - w[0] > 8.0 * eps)
        .map(|w| (w[0] + w[1]) / 2.0)
        .collect();
    cuts.extend(middles);
    let (mut started, mut ended, mut near) = (0, 0, 0);
    let mut best: Option<(usize, f32)> = None;
    for cut in sorted(cuts) {
        // The plane is written with an `f32`, so it is weighed as one.
        let at = cut as f32;
        let cut = f64::from(at);
        while started < count && starts[started] < cut - eps {
            started += 1;
        }
        while ended < count && ends[ended] <= cut + eps {
            ended += 1;
        }
        while near < flat.len() && flat[near] < cut - 2.0 * eps {
            near += 1;
        }
        let (front, back) = (count - started, ended);
        let keeps = flat.get(near).is_some_and(|f| *f <= cut + 2.0 * eps);
        if front == 0 || back == 0 || front + back > count || keeps {
            continue;
        }
        let parts = Parts {
            on: 0,
            front,
            back,
            splits: count - front - back,
        };
        if best.is_none_or(|(cost, _)| parts.cost() < cost) {
            best = Some((parts.cost(), at));
        }
    }
    best.map(|(_, at)| at)
}

/// The build as it was before the leaf sets were clipped on the way down
/// and sides read off boxes: a clip per leaf per kept fragment per plane
/// below it. The tests hold [`build`] to it.
#[cfg(test)]
pub(crate) mod reference {
    use tags::collision::{Bsp2dRef, Child, Leaf, Node3d};

    use super::{Facing, Free, Kept, Tree};
    use crate::geom::{self, V3, reference::{clip, split}};
    use crate::prep::Prepared;
    use crate::tree2d::Trees2d;
    use crate::{Limits, Result, TWO_SIDED};

    #[derive(Clone, Debug)]
    struct Frag {
        /// A surface index, or a portal piece index when `splitter`.
        surface: u32,
        splitter: bool,
        pts: Vec<V3>,
    }

    impl Frag {
        fn plane(&self, p: &Prepared) -> usize {
            if self.splitter {
                p.portals[self.surface as usize].plane
            } else {
                p.surfaces[self.surface as usize].plane
            }
        }
    }

    struct NodeRec {
        plane: usize,
        back: Child,
        front: Child,
        kept: Vec<(Frag, Facing)>,
        splitters: Vec<Frag>,
    }

    struct Task {
        frags: Vec<Frag>,
        parent: Option<(usize, bool)>,
        path: Vec<(usize, bool)>,
    }

    /// How deep the tree over `p`'s surfaces is when every node takes the
    /// plane with the fewest splits, however many fragments it has.
    pub(crate) fn fewest_splits_depth(p: &Prepared) -> usize {
        let frags: Vec<super::Frag> = (0..p.surfaces.len())
            .map(|s| super::Frag::new(s as u32, false, p.surfaces[s].plane, p.ring_points(s)))
            .collect();
        let mut deepest = 0;
        let mut stack = vec![(frags, 1)];
        while let Some((frags, depth)) = stack.pop() {
            deepest = deepest.max(depth);
            let all: Vec<&super::Frag> = frags.iter().collect();
            let score = |plane: usize| {
                let (n, d) = p.plane64(plane);
                let parts = super::Parts::of(&all, plane, n, d);
                (parts.splits, parts.uneven(), plane)
            };
            let taken = super::own_planes(&all).into_iter().map(score).min();
            let Some((_, _, plane)) = taken else { continue };
            let (n, d) = p.plane64(plane);
            let (mut front, mut back) = (Vec::new(), Vec::new());
            for f in frags {
                match f.class(plane, n, d) {
                    geom::Class::On => {}
                    geom::Class::Front => front.push(f),
                    geom::Class::Back => back.push(f),
                    geom::Class::Split => {
                        let (a, b) = geom::split(&f.pts, n, d);
                        for (side, pts) in [(&mut front, a), (&mut back, b)] {
                            if geom::area(&pts) > geom::AREA_EPS {
                                side.push(super::Frag::new(f.surface, false, f.plane, pts));
                            }
                        }
                    }
                }
            }
            stack.extend([front, back].into_iter().filter(|side| !side.is_empty()).map(|side| (side, depth + 1)));
        }
        deepest
    }

    pub(crate) fn build(p: &mut Prepared, limits: &Limits) -> Result<Tree> {
        let mut free = Free::new();
        let frags: Vec<Frag> = (0..p.surfaces.len())
            .map(|s| Frag {
                surface: s as u32,
                splitter: false,
                pts: p.ring_points(s),
            })
            .chain(p.portals.iter().enumerate().map(|(i, portal)| Frag {
                surface: i as u32,
                splitter: true,
                pts: portal.pts.clone(),
            }))
            .collect();
        let mut nodes: Vec<NodeRec> = Vec::new();
        // Each open leaf's path: (node, front side).
        let mut open: Vec<Vec<(usize, bool)>> = Vec::new();
        let mut stack = vec![Task {
            frags,
            parent: None,
            path: Vec::new(),
        }];
        while let Some(task) = stack.pop() {
            let plane = choose(p, &mut free, limits, &task.frags);
            let (n, d) = p.plane64(plane);
            let (mut front, mut back, mut kept) = (Vec::new(), Vec::new(), Vec::new());
            let mut splitters = Vec::new();
            for f in task.frags {
                let (lo, hi) = geom::extent(&f.pts, n, d);
                let own = f.plane(p) == plane;
                if own || (lo >= -geom::PLANE_EPS && hi <= geom::PLANE_EPS) {
                    if f.splitter {
                        splitters.push(f);
                    } else {
                        let facing = facing(p, f.surface as usize, n);
                        kept.push((f, facing));
                    }
                } else if lo >= -geom::PLANE_EPS {
                    front.push(f);
                } else if hi <= geom::PLANE_EPS {
                    back.push(f);
                } else {
                    let (a, b) = split(&f.pts, n, d);
                    if geom::area(&a) > geom::AREA_EPS {
                        front.push(Frag {
                            surface: f.surface,
                            splitter: f.splitter,
                            pts: a,
                        });
                    }
                    if geom::area(&b) > geom::AREA_EPS {
                        back.push(Frag {
                            surface: f.surface,
                            splitter: f.splitter,
                            pts: b,
                        });
                    }
                }
            }
            let at = nodes.len();
            limits.check("3D node", at + 1)?;
            if let Some((parent, side)) = task.parent {
                let slot = &mut nodes[parent];
                if side {
                    slot.front = Child::Node(at as u32);
                } else {
                    slot.back = Child::Node(at as u32);
                }
            }
            let mut rec = NodeRec {
                plane,
                back: Child::None,
                front: Child::None,
                kept,
                splitters,
            };
            for (side, list) in [(false, back), (true, front)] {
                let mut path = task.path.clone();
                path.push((at, side));
                let surfaceless = list.iter().all(|f| f.splitter);
                // A side with splitters only is one the polygons alone leave
                // empty here: solid or open by this node's surfaces, as an
                // empty side is. An open one splits on its splitters.
                let solid = surfaceless && solid_side(&rec.kept, side);
                if list.is_empty() || solid {
                    let child = if solid {
                        Child::None
                    } else {
                        limits.check("leaf", open.len() + 1)?;
                        open.push(path);
                        Child::Leaf((open.len() - 1) as u32)
                    };
                    if side {
                        rec.front = child;
                    } else {
                        rec.back = child;
                    }
                } else {
                    stack.push(Task {
                        frags: list,
                        parent: Some((at, side)),
                        path,
                    });
                }
            }
            nodes.push(rec);
        }

        let p: &Prepared = p;
        let mut trees = Trees2d::new(p, limits);
        let mut leaves = Vec::with_capacity(open.len());
        let mut refs: Vec<Bsp2dRef> = Vec::new();
        for path in &open {
            let first = refs.len();
            let mut flags = 0u8;
            for (i, &(node, side)) in path.iter().enumerate() {
                let rec = &nodes[node];
                let want = if side { Facing::Front } else { Facing::Back };
                let mut set: Vec<u32> = Vec::new();
                for (f, facing) in &rec.kept {
                    if *facing != want && *facing != Facing::Both {
                        continue;
                    }
                    if set.contains(&f.surface) {
                        continue;
                    }
                    let mut pts = f.pts.clone();
                    for &(below, below_side) in &path[i + 1..] {
                        let (n, d) = p.plane64(nodes[below].plane);
                        pts = clip(&pts, n, d, below_side);
                        if pts.is_empty() {
                            break;
                        }
                    }
                    if geom::area(&pts) > geom::AREA_EPS {
                        set.push(f.surface);
                    }
                }
                if set.is_empty() {
                    continue;
                }
                set.sort_unstable();
                if set
                    .iter()
                    .any(|&s| p.surfaces[s as usize].flags & TWO_SIDED != 0)
                {
                    flags |= 1;
                }
                let root = trees.get(rec.plane, !side, set)?;
                limits.check("2D reference", refs.len() + 1)?;
                refs.push(Bsp2dRef {
                    plane: rec.plane as u16 | if side { 0 } else { 0x8000 },
                    node: root.raw(),
                });
            }
            let count = refs.len() - first;
            limits.check("leaf 2D reference", count)?;
            leaves.push(Leaf {
                flags,
                ref_count: count as u8,
                first_ref: if count == 0 { 0xffff } else { first as u32 },
            });
        }
        Ok(Tree {
            nodes: nodes
                .iter()
                .map(|n| Node3d {
                    plane: n.plane as u16,
                    back: n.back,
                    front: n.front,
                })
                .collect(),
            leaves,
            refs,
            nodes_2d: trees.nodes,
            kept: nodes
                .into_iter()
                .map(|n| Kept {
                    surfaces: n.kept.into_iter().map(|(f, facing)| (f.pts, facing)).collect(),
                    splitters: n.splitters.into_iter().map(|f| (f.surface, f.pts)).collect(),
                })
                .collect(),
        })
    }

    /// Which side of a node's plane (normal `n`) a surface is seen from.
    fn facing(p: &Prepared, s: usize, n: V3) -> Facing {
        if p.surfaces[s].flags & TWO_SIDED != 0 {
            Facing::Both
        } else if geom::dot(p.open_normal(s), n) >= 0.0 {
            Facing::Front
        } else {
            Facing::Back
        }
    }

    /// An empty side is solid when a one-sided fragment at the node faces away
    /// from it and none faces it.
    fn solid_side(kept: &[(Frag, Facing)], front: bool) -> bool {
        let (this, other) = if front {
            (Facing::Front, Facing::Back)
        } else {
            (Facing::Back, Facing::Front)
        };
        kept.iter().any(|(_, f)| *f == other) && !kept.iter().any(|(_, f)| *f == this)
    }

    /// The plane the build takes for the same fragments. Which plane divides
    /// best is not what the two builds differ in, so it is chosen in one place.
    fn choose(p: &mut Prepared, free: &mut Free, limits: &Limits, frags: &[Frag]) -> usize {
        let frags: Vec<super::Frag> =
            frags.iter().map(|f| super::Frag::new(f.surface, f.splitter, f.plane(p), f.pts.clone())).collect();
        super::choose(p, free, limits, &frags)
    }
}
