//! **Zones**: clusters (rooms) from portal polygons
//! (docs/tools/mesh-edit/modeling.md, "The collision compiler").
//!
//! [`build_zoned`] compiles polygons with portal polygons as splitters
//! (`prep.rs`, `tree.rs`), so no open leaf has portal area inside it, then:
//!
//! 1. **Links.** The box is the bounds of the surface points grown by 10% plus
//!    1.0. For each node, a quad on its plane covering the box, clipped
//!    by every ancestor's plane to the node's side (its cross-section),
//!    goes down the front subtree, splitting at each plane, then each
//!    piece down the back subtree, so each piece has a front and a back
//!    leaf. A piece on a descendant's plane goes to both sides. Of a piece
//!    between two open leaves, what the node's surface fragments do not
//!    cover is open; the parts of it under a splitter fragment the node
//!    kept are a portal link, and what is left after the splitters is an
//!    open link. A part counts only when it is wide ([`MIN_AREA`],
//!    [`MIN_WIDTH`]), so a hairline gap joins nothing.
//!
//!    Each piece with an open leaf on at least one side also adds, per
//!    one-sided surface fragment the node kept, the area of the piece
//!    under it: to `facing` of the leaf on the side it faces and to
//!    `behind` of the leaf on the other side. A leaf sees a surface's back
//!    only inside a solid, so a cluster mostly `behind` is a pocket.
//! 2. **Clusters.** Leaves joined by open links are one cluster; clusters
//!    are numbered by their lowest leaf.
//! 3. **Portals.** Each input portal gives one [`ZonePortal`] per distinct
//!    pair (cluster behind the node's plane, cluster in front) its portal
//!    links join with two different clusters; one that joins none is idle.
//! 4. **Leaks.** [`Zoned::idle_why`] says why an idle portal joins
//!    nothing: it has no portal link ([`Idle::Solid`]), or the space
//!    meets round it, and the fewest open links from the leaf in front of
//!    one of its links to the leaf behind it is the route ([`Leak`]).
//!
//! With no portals every leaf is in cluster 0. Everything is in input
//! order, so the result depends only on the input.

use std::collections::BTreeMap;

use tags::collision::{Bsp, Child};

use crate::disjoint::{self, Shape};
use crate::geom::{self, Bounds, Class, V3};
use crate::prep::Prepared;
use crate::tree::{Facing, Kept};
use crate::tree2d;
use crate::{Compiled, Error, Options, Polygon, Result, compile, query};

/// Least area of a part that links two leaves (square world units).
pub const MIN_AREA: f64 = 1e-4;
/// Least area over perimeter of a part that links two leaves: about half
/// its width (world units).
pub const MIN_WIDTH: f64 = 5e-3;

/// One input portal between two clusters.
#[derive(Clone, Debug, PartialEq)]
pub struct ZonePortal {
    /// The input portal.
    pub source: usize,
    /// Index into `compiled.bsp.planes`: the plane of the node that kept
    /// the portal.
    pub plane: u32,
    /// The cluster behind that plane, then the one in front of it.
    pub clusters: [u16; 2],
    /// The input polygon, welded.
    pub points: Vec<[f32; 3]>,
}

/// A compiled BSP with its clusters and portals.
#[derive(Clone, Debug, PartialEq)]
pub struct Zoned {
    pub compiled: Compiled,
    /// Per BSP leaf, its cluster.
    pub leaf_cluster: Vec<u16>,
    pub clusters: usize,
    pub portals: Vec<ZonePortal>,
    /// Input portals that join no two clusters.
    pub idle: Vec<usize>,
    /// Per cluster, the area of one-sided surfaces its leaves see the
    /// front of on their cross-section pieces (empty with no portals).
    pub facing: Vec<f64>,
    /// Per cluster, the area of one-sided surfaces its leaves see the back
    /// of: open space seen from behind, inside a solid.
    pub behind: Vec<f64>,
    /// Every open link, in the order `links` finds them (empty with no
    /// portals).
    pub open_links: Vec<OpenLink>,
    /// Every portal link, in the order `links` finds them.
    pub portal_links: Vec<PortalCross>,
    /// Per input portal, its polygon welded, as [`ZonePortal::points`]
    /// (empty with no portals).
    pub portal_points: Vec<Vec<[f32; 3]>>,
}

/// Open space between two leaves across one node's plane.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenLink {
    /// The leaf in front of the node's plane, then the one behind.
    pub leaves: [usize; 2],
    /// The middle of its widest part.
    pub centre: [f32; 3],
    /// Its widest part's area over perimeter: about half the gap's width,
    /// the measure [`MIN_WIDTH`] uses.
    pub width: f32,
}

/// Part of an input portal between two leaves across one node's plane.
#[derive(Clone, Debug, PartialEq)]
pub struct PortalCross {
    /// The input portal.
    pub source: usize,
    /// The leaf in front of the node's plane.
    pub front: usize,
    /// The leaf behind it.
    pub back: usize,
    /// The middle of the part, its wide pieces weighted by area.
    pub centre: [f32; 3],
    /// Index into `compiled.bsp.planes`: the plane of the node that kept
    /// the part, as [`ZonePortal::plane`].
    pub plane: u32,
}

/// Why an input portal joins no two clusters.
#[derive(Clone, Debug, PartialEq)]
pub enum Idle {
    /// It has no portal link: it lies in solid, or every part of it
    /// between two open leaves is under [`MIN_AREA`] or [`MIN_WIDTH`].
    Solid,
    /// The space meets round it.
    Leak(Leak),
}

/// The fewest-links route through open space from one side of an idle
/// portal to the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Leak {
    /// The portal link's centre, each open link's centre in order, then
    /// the portal link's centre again.
    pub path: Vec<[f32; 3]>,
    /// Open links on the route.
    pub links: usize,
    /// The least [`OpenLink::width`] on the route.
    pub narrowest: f32,
    /// The centre of that link (the first on a tie).
    pub at: [f32; 3],
    /// The widest way round: over every route from one side to the other,
    /// the greatest least [`OpenLink::width`], taken over the portal's links
    /// as the least of them. With the links under this width or at it
    /// left out, the portal joins two clusters.
    pub widest: f32,
    /// The centre of the link of that width.
    pub widest_at: [f32; 3],
}

impl Zoned {
    /// Why input portal `source` joins no two clusters; `None` when it
    /// joins two (or is not an input portal).
    ///
    /// For each of its portal links in turn, a breadth-first search over
    /// the open links from the leaf in front to the leaf behind, each
    /// leaf's neighbours taken by lower leaf then lower link index; the
    /// route with the fewest links is kept, the first on a tie. The result
    /// depends only on the input.
    pub fn idle_why(&self, source: usize) -> Option<Idle> {
        if !self.idle.contains(&source) {
            return None;
        }
        Tracer::new(self).why(self, source)
    }

    /// [`Zoned::idle_why`] for every idle portal, in `idle` order, with
    /// one neighbour table for all of them.
    pub fn idle_whys(&self) -> Vec<(usize, Idle)> {
        if self.idle.is_empty() {
            return Vec::new();
        }
        let tracer = Tracer::new(self);
        self.idle
            .iter()
            .filter_map(|&s| tracer.why(self, s).map(|w| (s, w)))
            .collect()
    }

    /// The cluster of the leaf `p` is in; `None` in solid.
    pub fn cluster_at(&self, p: [f32; 3]) -> Option<u16> {
        query::locate(&self.compiled.bsp, p).and_then(|l| self.leaf_cluster.get(l).copied())
    }

    /// The area of the convex polygon `points` in each cluster, in cluster
    /// order: the polygon goes down the BSP as `descend` sends it, a
    /// piece on a node's plane to the side `normal` points to. Pieces in
    /// solid are dropped.
    pub fn areas(&self, points: &[[f32; 3]], normal: [f32; 3]) -> Vec<(u16, f64)> {
        let mut sum: BTreeMap<u16, f64> = BTreeMap::new();
        self.descend(points, normal, |l, a| {
            if let Some(&k) = self.leaf_cluster.get(l) {
                *sum.entry(k).or_insert(0.0) += a;
            }
        });
        sum.into_iter().filter(|(_, a)| *a > 0.0).collect()
    }

    /// [`Zoned::areas`] by BSP leaf: the area of the convex polygon
    /// `points` in each open leaf, in leaf order.
    pub fn leaf_areas(&self, points: &[[f32; 3]], normal: [f32; 3]) -> Vec<(usize, f64)> {
        let mut sum: BTreeMap<usize, f64> = BTreeMap::new();
        self.descend(points, normal, |l, a| *sum.entry(l).or_insert(0.0) += a);
        sum.into_iter().filter(|(_, a)| *a > 0.0).collect()
    }

    /// Sends the convex polygon `points` down the BSP and calls `found`
    /// with each leaf a piece ends in and the piece's area: a piece on a
    /// node's plane goes to the side `normal` points to, a piece in solid
    /// is dropped.
    fn descend(&self, points: &[[f32; 3]], normal: [f32; 3], mut found: impl FnMut(usize, f64)) {
        let bsp = &self.compiled.bsp;
        let normal = geom::wide(normal);
        let root = if !bsp.nodes.is_empty() {
            Child::Node(0)
        } else if !bsp.leaves.is_empty() {
            Child::Leaf(0)
        } else {
            Child::None
        };
        let mut stack = vec![(root, points.iter().map(|p| geom::wide(*p)).collect::<Vec<V3>>())];
        while let Some((c, poly)) = stack.pop() {
            match c {
                Child::None => {}
                Child::Leaf(l) => found(l as usize, geom::area(&poly)),
                Child::Node(k) => {
                    let Some(node) = bsp.nodes.get(k as usize) else { continue };
                    let Some(p) = bsp.planes.get(usize::from(node.plane)) else { continue };
                    let [x, y, z, d] = p.0;
                    let (n, d) = (geom::wide([x, y, z]), f64::from(d));
                    let (lo, hi) = geom::extent(&poly, n, d);
                    if lo >= -geom::PLANE_EPS && hi <= geom::PLANE_EPS {
                        let side = if geom::dot(normal, n) >= 0.0 { node.front } else { node.back };
                        stack.push((side, poly));
                    } else if lo >= -geom::PLANE_EPS {
                        stack.push((node.front, poly));
                    } else if hi <= geom::PLANE_EPS {
                        stack.push((node.back, poly));
                    } else {
                        let (a, b) = geom::split(&poly, n, d);
                        if geom::area(&b) > geom::AREA_EPS {
                            stack.push((node.back, b));
                        }
                        if geom::area(&a) > geom::AREA_EPS {
                            stack.push((node.front, a));
                        }
                    }
                }
            }
        }
    }
}

/// Each leaf's neighbours across open links, for the leak search.
struct Tracer {
    /// Per leaf, (neighbour leaf, open link index), in that order.
    next: Vec<Vec<(usize, usize)>>,
    /// The same over the links of a widest spanning forest (the open
    /// links by width, widest first, each kept when it joins two trees):
    /// the one route between two leaves in it has the greatest least
    /// width of any route.
    tree: Vec<Vec<(usize, usize)>>,
}

impl Tracer {
    fn new(z: &Zoned) -> Self {
        let leaves = z.leaf_cluster.len();
        let mut next = vec![Vec::new(); leaves];
        for (i, l) in z.open_links.iter().enumerate() {
            let [a, b] = l.leaves;
            if a == b || a >= leaves || b >= leaves {
                continue;
            }
            next[a].push((b, i));
            next[b].push((a, i));
        }
        for n in &mut next {
            n.sort_unstable();
        }
        let mut order: Vec<usize> = (0..z.open_links.len()).collect();
        order.sort_by(|&a, &b| z.open_links[b].width.total_cmp(&z.open_links[a].width).then(a.cmp(&b)));
        let mut sets = Sets::new(leaves);
        let mut tree = vec![Vec::new(); leaves];
        for i in order {
            let [a, b] = z.open_links[i].leaves;
            if a >= leaves || b >= leaves || sets.find(a) == sets.find(b) {
                continue;
            }
            sets.union(a, b);
            tree[a].push((b, i));
            tree[b].push((a, i));
        }
        Self { next, tree }
    }

    /// The open link of least width on the forest's route from one leaf
    /// to another (the last on a tie); `None` with no route.
    fn bottleneck(&self, z: &Zoned, from: usize, to: usize) -> Option<usize> {
        if from == to || from >= self.tree.len() || to >= self.tree.len() {
            return None;
        }
        // Per leaf reached: the leaf it was reached from and the link.
        let mut came: std::collections::HashMap<usize, (usize, usize)> = std::collections::HashMap::new();
        came.insert(from, (from, usize::MAX));
        let mut stack = vec![from];
        while let Some(leaf) = stack.pop() {
            if leaf == to {
                break;
            }
            for &(n, i) in &self.tree[leaf] {
                if let std::collections::hash_map::Entry::Vacant(e) = came.entry(n) {
                    e.insert((leaf, i));
                    stack.push(n);
                }
            }
        }
        let mut at = to;
        let mut least: Option<usize> = None;
        while at != from {
            let &(prev, link) = came.get(&at)?;
            if least.is_none_or(|l| z.open_links[link].width <= z.open_links[l].width) {
                least = Some(link);
            }
            at = prev;
        }
        least
    }

    /// Why `source` joins nothing; `None` when some portal link of it has
    /// no route (it then joins two clusters).
    fn why(&self, z: &Zoned, source: usize) -> Option<Idle> {
        let mut best: Option<Leak> = None;
        let mut any = false;
        // The link whose widest way round is narrowest: its width closes
        // the portal.
        let mut closes: Option<usize> = None;
        for p in z.portal_links.iter().filter(|p| p.source == source) {
            any = true;
            if let Some(i) = self.bottleneck(z, p.front, p.back)
                && closes.is_none_or(|c| z.open_links[i].width < z.open_links[c].width)
            {
                closes = Some(i);
            }
            let fewer_than = best.as_ref().map(|b| b.links);
            let Some(route) = self.route(p.front, p.back, fewer_than) else { continue };
            let mut path = Vec::with_capacity(route.len() + 2);
            path.push(p.centre);
            let (mut narrowest, mut at) = (f32::INFINITY, p.centre);
            for &i in &route {
                let l = &z.open_links[i];
                path.push(l.centre);
                if l.width < narrowest {
                    narrowest = l.width;
                    at = l.centre;
                }
            }
            path.push(p.centre);
            best = Some(Leak {
                path,
                links: route.len(),
                narrowest,
                at,
                widest: narrowest,
                widest_at: at,
            });
        }
        if let (Some(leak), Some(i)) = (best.as_mut(), closes) {
            leak.widest = z.open_links[i].width;
            leak.widest_at = z.open_links[i].centre;
        }
        match best {
            Some(leak) => Some(Idle::Leak(leak)),
            None if !any => Some(Idle::Solid),
            None => None,
        }
    }

    /// The open links of the fewest-links route from leaf `from` to leaf
    /// `to`, breadth first with each leaf's neighbours in order; `None`
    /// with no route of at least one link and under `fewer_than` links.
    fn route(&self, from: usize, to: usize, fewer_than: Option<usize>) -> Option<Vec<usize>> {
        use std::collections::{HashMap, VecDeque};
        if from == to || from >= self.next.len() || to >= self.next.len() {
            return None;
        }
        // Per leaf reached: the leaf it was reached from, the link, and
        // its depth in links.
        let mut came: HashMap<usize, (usize, usize, usize)> = HashMap::new();
        came.insert(from, (from, usize::MAX, 0));
        let mut queue = VecDeque::from([from]);
        while let Some(leaf) = queue.pop_front() {
            let depth = came[&leaf].2 + 1;
            if fewer_than.is_some_and(|f| depth >= f) {
                return None;
            }
            for &(n, i) in &self.next[leaf] {
                if came.contains_key(&n) {
                    continue;
                }
                came.insert(n, (leaf, i, depth));
                if n == to {
                    let mut out = Vec::with_capacity(depth);
                    let mut at = to;
                    while at != from {
                        let (prev, link, _) = came[&at];
                        out.push(link);
                        at = prev;
                    }
                    out.reverse();
                    return Some(out);
                }
                queue.push_back(n);
            }
        }
        None
    }
}

/// Compiles `polygons` with `portals` as splitters and finds each leaf's
/// cluster and the clusters each portal joins.
pub fn build_zoned(polygons: &[Polygon], portals: &[Vec<[f32; 3]>], opts: &Options) -> Result<Zoned> {
    let (compiled, prep, kept) = compile(polygons, portals, opts)?;
    let leaves = compiled.bsp.leaves.len();
    if portals.is_empty() {
        return Ok(Zoned {
            compiled,
            leaf_cluster: vec![0; leaves],
            clusters: usize::from(leaves > 0),
            portals: Vec::new(),
            idle: Vec::new(),
            facing: Vec::new(),
            behind: Vec::new(),
            open_links: Vec::new(),
            portal_links: Vec::new(),
            portal_points: Vec::new(),
        });
    }

    let found = links(&compiled.bsp, &prep, &kept);

    let mut sets = Sets::new(leaves);
    for &(a, b) in &found.open {
        sets.union(a, b);
    }
    let mut label = vec![u32::MAX; leaves];
    let mut leaf_cluster = Vec::with_capacity(leaves);
    let mut clusters = 0usize;
    for leaf in 0..leaves {
        let root = sets.find(leaf);
        if label[root] == u32::MAX {
            label[root] = clusters as u32;
            clusters += 1;
        }
        leaf_cluster.push(label[root]);
    }
    if clusters > 0x1_0000 {
        return Err(Error::TooBig {
            what: "cluster",
            value: clusters,
            max: 0x1_0000,
        });
    }
    let leaf_cluster: Vec<u16> = leaf_cluster.into_iter().map(|c| c as u16).collect();
    let mut facing = vec![0.0; clusters];
    let mut behind = vec![0.0; clusters];
    for (leaf, &c) in leaf_cluster.iter().enumerate() {
        facing[usize::from(c)] += found.facing[leaf];
        behind[usize::from(c)] += found.behind[leaf];
    }

    // Per input portal, its distinct (behind, in front) pairs and planes.
    let mut pairs: Vec<Vec<([u16; 2], u32)>> = vec![Vec::new(); portals.len()];
    for link in &found.portal {
        let pair = [leaf_cluster[link.back], leaf_cluster[link.front]];
        if pair[0] == pair[1] {
            continue;
        }
        let list = &mut pairs[link.source];
        if !list.iter().any(|(p, _)| *p == pair) {
            list.push((pair, link.plane));
        }
    }
    let mut out = Vec::new();
    let mut idle = Vec::new();
    for (source, list) in pairs.into_iter().enumerate() {
        if list.is_empty() {
            idle.push(source);
        }
        for (pair, plane) in list {
            out.push(ZonePortal {
                source,
                plane,
                clusters: pair,
                points: prep.portal_points[source].clone(),
            });
        }
    }
    let narrow = |p: V3| p.map(|c| c as f32);
    let open_links = found
        .open
        .iter()
        .zip(&found.open_at)
        .map(|(&(front, back), &(centre, width))| OpenLink {
            leaves: [front, back],
            centre: narrow(centre),
            width: width as f32,
        })
        .collect();
    let portal_links = found
        .portal
        .iter()
        .zip(&found.portal_at)
        .map(|(l, &centre)| PortalCross {
            source: l.source,
            front: l.front,
            back: l.back,
            centre: narrow(centre),
            plane: l.plane,
        })
        .collect();
    Ok(Zoned {
        compiled,
        leaf_cluster,
        clusters,
        portals: out,
        idle,
        facing,
        behind,
        open_links,
        portal_links,
        portal_points: prep.portal_points,
    })
}

struct PortalLink {
    plane: u32,
    front: usize,
    back: usize,
    source: usize,
}

struct Links {
    /// Leaves joined by open space.
    open: Vec<(usize, usize)>,
    /// Per open link, its widest part's centre and area over perimeter
    /// (`links` only; the reference leaves it empty).
    open_at: Vec<(V3, f64)>,
    portal: Vec<PortalLink>,
    /// Per portal link, the area-weighted centre of its wide parts.
    portal_at: Vec<V3>,
    /// Per leaf, the area of one-sided surfaces it sees the front of.
    facing: Vec<f64>,
    /// Per leaf, the area of one-sided surfaces it sees the back of.
    behind: Vec<f64>,
}

/// Every link between two open leaves, by node, and what each open leaf
/// sees of the one-sided surfaces on its cross-section pieces.
fn links(bsp: &Bsp, prep: &Prepared, kept: &[Kept]) -> Links {
    let leaves = bsp.leaves.len();
    let mut out = Links {
        open: Vec::new(),
        open_at: Vec::new(),
        portal: Vec::new(),
        portal_at: Vec::new(),
        facing: vec![0.0; leaves],
        behind: vec![0.0; leaves],
    };
    if bsp.nodes.is_empty() {
        return out;
    }
    let (centre, radius) = bounds(prep);

    // Each node reached from the root: its parent and side of it, `None`
    // for the root.
    let mut up: Vec<Option<Option<(usize, bool)>>> = vec![None; bsp.nodes.len()];
    let mut stack = vec![(0usize, None)];
    while let Some((node, from)) = stack.pop() {
        if up[node].is_some() {
            continue;
        }
        let n = bsp.nodes[node];
        for (front, c) in [(false, n.back), (true, n.front)] {
            if let Child::Node(k) = c {
                stack.push((k as usize, Some((node, front))));
            }
        }
        up[node] = Some(from);
    }

    let mut path: Vec<(usize, bool)> = Vec::new();
    let mut spare: Vec<V3> = Vec::new();
    for node in 0..bsp.nodes.len() {
        let Some(mut from) = up[node] else { continue };
        // Its ancestors, root first: (node, front side).
        path.clear();
        while let Some((a, side)) = from {
            path.push((a, side));
            from = up[a].flatten();
        }
        path.reverse();
        let rec = bsp.nodes[node];
        let (n, d) = prep.plane64(usize::from(rec.plane));
        let w = cross_section(bsp, prep, &path, quad(n, d, centre, radius), &mut spare);
        if geom::area(&w) <= geom::AREA_EPS {
            continue;
        }
        let here = &kept[node];
        let shape = |pts: &Vec<V3>| Shape {
            points: pts.clone(),
            n,
            d,
            two_sided: false,
        };
        let surfaces: Vec<(Shape, Facing)> = here.surfaces.iter().map(|(pts, f)| (shape(pts), *f)).collect();
        let splitters: Vec<(usize, Shape)> = here
            .splitters
            .iter()
            .map(|(piece, pts)| (prep.portals[*piece as usize].source, shape(pts)))
            .collect();
        let sided = surfaces.iter().any(|(_, f)| *f != Facing::Both);
        for (piece, front) in descend(bsp, prep, rec.front, w) {
            if front.is_none() && !sided {
                continue;
            }
            for (part, back) in descend(bsp, prep, rec.back, piece) {
                // Who sees each one-sided fragment's front and who its back.
                for (k, f) in &surfaces {
                    let (seen, behind) = match f {
                        Facing::Front => (front, back),
                        Facing::Back => (back, front),
                        Facing::Both => continue,
                    };
                    if seen.is_none() && behind.is_none() {
                        continue;
                    }
                    let a = geom::area(&inside(&part, k));
                    if a <= geom::AREA_EPS {
                        continue;
                    }
                    if let Some(l) = seen {
                        out.facing[l] += a;
                    }
                    if let Some(l) = behind {
                        out.behind[l] += a;
                    }
                }
                let (Some(front), Some(back)) = (front, back) else { continue };
                let mut rest = vec![part];
                for (k, _) in &surfaces {
                    rest = rest.iter().flat_map(|r| disjoint::cut(r, k)).collect();
                    if rest.is_empty() {
                        break;
                    }
                }
                for (source, k) in &splitters {
                    if rest.is_empty() {
                        break;
                    }
                    let under: Vec<Vec<V3>> = rest.iter().map(|r| inside(r, k)).filter(|p| wide(p)).collect();
                    if !under.is_empty() {
                        out.portal.push(PortalLink {
                            plane: u32::from(rec.plane),
                            front,
                            back,
                            source: *source,
                        });
                        out.portal_at.push(weighted_centre(&under));
                    }
                    rest = rest.iter().flat_map(|r| disjoint::cut(r, k)).collect();
                }
                if let Some(at) = widest(&rest) {
                    out.open.push((front, back));
                    out.open_at.push(at);
                }
            }
        }
    }
    out
}

/// The centre and area over perimeter of the widest wide part of
/// `parts`, the first on a tie; `None` when none is wide.
fn widest(parts: &[Vec<V3>]) -> Option<(V3, f64)> {
    let mut best: Option<(V3, f64)> = None;
    for p in parts.iter().filter(|p| wide(p)) {
        let w = width(p);
        if best.is_none_or(|(_, b)| w > b) {
            best = Some((geom::centroid(p), w));
        }
    }
    best
}

/// The centre of `parts`, each part's centroid weighted by its area.
fn weighted_centre(parts: &[Vec<V3>]) -> V3 {
    let mut sum = [0.0; 3];
    let mut total = 0.0;
    for p in parts {
        let a = geom::area(p);
        let c = geom::centroid(p);
        for (s, c) in sum.iter_mut().zip(c) {
            *s += c * a;
        }
        total += a;
    }
    if total > 0.0 {
        sum.map(|s| s / total)
    } else {
        parts.first().map_or([0.0; 3], |p| geom::centroid(p))
    }
}

/// A part's area over perimeter: about half its width.
fn width(p: &[V3]) -> f64 {
    let perimeter: f64 = (0..p.len())
        .map(|i| geom::len(geom::sub(p[(i + 1) % p.len()], p[i])))
        .sum();
    if perimeter > 0.0 { geom::area(p) / perimeter } else { 0.0 }
}

/// `w` clipped by each node of `path` to its side, root first, stopping
/// when empty. A clip the box puts `w` wholly past is skipped when `w` is
/// settled (it gives `w` back) and empties `w` when on the other side;
/// `spare` is the other buffer of the clips.
fn cross_section(bsp: &Bsp, prep: &Prepared, path: &[(usize, bool)], mut w: Vec<V3>, spare: &mut Vec<V3>) -> Vec<V3> {
    let mut bounds = Bounds::of(&w);
    let mut settled = geom::settled(&w);
    for &(a, side) in path {
        let (an, ad) = prep.plane64(usize::from(bsp.nodes[a].plane));
        match bounds.side(an, ad) {
            Some(past) if past != side => {
                w.clear();
                break;
            }
            Some(_) if settled => continue,
            _ => {
                geom::clip_into(&w, an, ad, side, spare);
                std::mem::swap(&mut w, spare);
                if w.is_empty() {
                    break;
                }
                bounds = Bounds::of(&w);
                settled = geom::settled_cut(&w);
            }
        }
    }
    w
}

/// The box's centre and half diagonal: the bounds of the surface points
/// (not the portals', so a portal larger than the level covers a node's
/// whole cross-section), grown by 10% plus 1.0 on each side.
fn bounds(prep: &Prepared) -> (V3, f64) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &prep.points {
        let p = geom::wide(*p);
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    for a in 0..3 {
        let grow = (hi[a] - lo[a]) * 0.1 + 1.0;
        lo[a] -= grow;
        hi[a] += grow;
    }
    let centre = std::array::from_fn(|a| (lo[a] + hi[a]) / 2.0);
    (centre, geom::len(geom::sub(hi, lo)) / 2.0)
}

/// A square on `n . p = d` of half side `r` about the point nearest `c`.
fn quad(n: V3, d: f64, c: V3, r: f64) -> Vec<V3> {
    let off = geom::dot(n, c) - d;
    let o: V3 = std::array::from_fn(|k| c[k] - n[k] * off);
    let m = n.map(f64::abs);
    let a = if m[0] <= m[1] && m[0] <= m[2] {
        [1.0, 0.0, 0.0]
    } else if m[1] <= m[2] {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let u = geom::cross(n, a);
    let ul = geom::len(u);
    let u = u.map(|k| k / ul);
    let v = geom::cross(n, u);
    [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
        .iter()
        .map(|&(su, sv)| std::array::from_fn(|k| o[k] + r * (su * u[k] + sv * v[k])))
        .collect()
}

/// `poly` sent down the tree from `root`: each piece with its open leaf,
/// `None` in solid. A piece on a node's plane goes to both sides. Each
/// piece carries a box about its corners, so most nodes' sides come from
/// the box (`Bounds::class`).
fn descend(bsp: &Bsp, prep: &Prepared, root: Child, poly: Vec<V3>) -> Vec<(Vec<V3>, Option<usize>)> {
    let mut out = Vec::new();
    let bounds = Bounds::of(&poly);
    let mut stack = vec![(root, poly, bounds)];
    while let Some((c, poly, bounds)) = stack.pop() {
        match c {
            Child::None => out.push((poly, None)),
            Child::Leaf(l) => out.push((poly, Some(l as usize))),
            Child::Node(k) => {
                let node = bsp.nodes[k as usize];
                let (n, d) = prep.plane64(usize::from(node.plane));
                match bounds.class(&poly, n, d) {
                    Class::On => {
                        stack.push((node.back, poly.clone(), bounds));
                        stack.push((node.front, poly, bounds));
                    }
                    Class::Front => stack.push((node.front, poly, bounds)),
                    Class::Back => stack.push((node.back, poly, bounds)),
                    Class::Split => {
                        let (a, b) = geom::split(&poly, n, d);
                        if geom::area(&b) > geom::AREA_EPS {
                            let bb = Bounds::of(&b);
                            stack.push((node.back, b, bb));
                        }
                        if geom::area(&a) > geom::AREA_EPS {
                            let ba = Bounds::of(&a);
                            stack.push((node.front, a, ba));
                        }
                    }
                }
            }
        }
    }
    out
}

/// The part of `p` under `k` (both on `k`'s plane), cut by `k`'s edge
/// lines in the plane's projection as `disjoint::cut` cuts.
fn inside(p: &[V3], k: &Shape) -> Vec<V3> {
    let m = k.n.map(f64::abs);
    let w = if m[0] >= m[1] && m[0] >= m[2] {
        0
    } else if m[1] >= m[2] {
        1
    } else {
        2
    };
    let (u, v) = ((w + 1) % 3, (w + 2) % 3);
    let polys = [(0u32, k.points.iter().map(|q| [q[u], q[v]]).collect::<Vec<_>>())];
    let mut rest = p.to_vec();
    let mut spare = Vec::with_capacity(rest.len() + 2);
    for line in tree2d::candidates(&polys, &[0]) {
        let mut plane = [0.0; 3];
        plane[u] = line.n[0];
        plane[v] = line.n[1];
        geom::clip_into(&rest, plane, line.d, false, &mut spare);
        std::mem::swap(&mut rest, &mut spare);
        if rest.is_empty() {
            break;
        }
    }
    rest
}

/// Whether a part is wide enough to link two leaves.
fn wide(p: &[V3]) -> bool {
    let area = geom::area(p);
    if area <= MIN_AREA {
        return false;
    }
    let perimeter: f64 = (0..p.len())
        .map(|i| geom::len(geom::sub(p[(i + 1) % p.len()], p[i])))
        .sum();
    perimeter > 0.0 && area / perimeter > MIN_WIDTH
}

/// Disjoint sets over leaves.
struct Sets(Vec<usize>);

impl Sets {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            // The lower root stays, so a set's root is its lowest leaf.
            let (lo, hi) = (a.min(b), a.max(b));
            self.0[hi] = lo;
        }
    }
}

/// Compiles `polygons` with `portals` and asserts [`links`] finds what
/// the reference finds, every area to the bit.
#[cfg(test)]
pub(crate) fn assert_links_match_reference(polygons: &[Polygon], portals: &[Vec<[f32; 3]>]) {
    let (compiled, prep, kept) = compile(polygons, portals, &Options::default()).expect("compiles");
    let got = links(&compiled.bsp, &prep, &kept);
    let want = reference::links(&compiled.bsp, &prep, &kept);
    assert_eq!(got.open, want.open);
    assert_eq!(got.open_at.len(), got.open.len());
    assert_eq!(got.portal_at.len(), got.portal.len());
    let portal = |l: &Links| -> Vec<(u32, usize, usize, usize)> {
        l.portal.iter().map(|p| (p.plane, p.front, p.back, p.source)).collect()
    };
    assert_eq!(portal(&got), portal(&want));
    let bits = |v: &[f64]| -> Vec<u64> { v.iter().map(|x| x.to_bits()).collect() };
    assert_eq!(bits(&got.facing), bits(&want.facing));
    assert_eq!(bits(&got.behind), bits(&want.behind));
}

/// The links as they were before the cross-sections were clipped through
/// reused buffers and pieces sent down by their boxes, over the reference
/// clip: the tests hold [`links`] to them.
#[cfg(test)]
mod reference {
    use tags::collision::{Bsp, Child};

    use super::{Links, PortalLink, bounds, quad, wide};
    use crate::disjoint::{self, Shape};
    use crate::geom::{self, V3, reference::{clip, split}};
    use crate::prep::Prepared;
    use crate::tree::{Facing, Kept};
    use crate::tree2d;

    /// Every link between two open leaves, by node, and what each open leaf
    /// sees of the one-sided surfaces on its cross-section pieces.
    pub(super) fn links(bsp: &Bsp, prep: &Prepared, kept: &[Kept]) -> Links {
        let leaves = bsp.leaves.len();
        let mut out = Links {
            open: Vec::new(),
            open_at: Vec::new(),
            portal: Vec::new(),
            portal_at: Vec::new(),
            facing: vec![0.0; leaves],
            behind: vec![0.0; leaves],
        };
        if bsp.nodes.is_empty() {
            return out;
        }
        let (centre, radius) = bounds(prep);

        // Each node's ancestors: (node, front side).
        let mut paths: Vec<Option<Vec<(usize, bool)>>> = vec![None; bsp.nodes.len()];
        let mut stack = vec![(0usize, Vec::new())];
        while let Some((node, path)) = stack.pop() {
            if paths[node].is_some() {
                continue;
            }
            let n = bsp.nodes[node];
            for (front, c) in [(false, n.back), (true, n.front)] {
                if let Child::Node(k) = c {
                    let mut p = path.clone();
                    p.push((node, front));
                    stack.push((k as usize, p));
                }
            }
            paths[node] = Some(path);
        }

        for (node, path) in paths.iter().enumerate() {
            let Some(path) = path else { continue };
            let rec = bsp.nodes[node];
            let (n, d) = prep.plane64(usize::from(rec.plane));
            let mut w = quad(n, d, centre, radius);
            for &(a, side) in path {
                let (an, ad) = prep.plane64(usize::from(bsp.nodes[a].plane));
                w = clip(&w, an, ad, side);
                if w.is_empty() {
                    break;
                }
            }
            if geom::area(&w) <= geom::AREA_EPS {
                continue;
            }
            let here = &kept[node];
            let shape = |pts: &Vec<V3>| Shape {
                points: pts.clone(),
                n,
                d,
                two_sided: false,
            };
            let surfaces: Vec<(Shape, Facing)> = here.surfaces.iter().map(|(pts, f)| (shape(pts), *f)).collect();
            let splitters: Vec<(usize, Shape)> = here
                .splitters
                .iter()
                .map(|(piece, pts)| (prep.portals[*piece as usize].source, shape(pts)))
                .collect();
            let sided = surfaces.iter().any(|(_, f)| *f != Facing::Both);
            for (piece, front) in descend(bsp, prep, rec.front, w) {
                if front.is_none() && !sided {
                    continue;
                }
                for (part, back) in descend(bsp, prep, rec.back, piece) {
                    // Who sees each one-sided fragment's front and who its back.
                    for (k, f) in &surfaces {
                        let (seen, behind) = match f {
                            Facing::Front => (front, back),
                            Facing::Back => (back, front),
                            Facing::Both => continue,
                        };
                        if seen.is_none() && behind.is_none() {
                            continue;
                        }
                        let a = geom::area(&inside(&part, k));
                        if a <= geom::AREA_EPS {
                            continue;
                        }
                        if let Some(l) = seen {
                            out.facing[l] += a;
                        }
                        if let Some(l) = behind {
                            out.behind[l] += a;
                        }
                    }
                    let (Some(front), Some(back)) = (front, back) else { continue };
                    let mut rest = vec![part];
                    for (k, _) in &surfaces {
                        rest = rest.iter().flat_map(|r| disjoint::cut(r, k)).collect();
                        if rest.is_empty() {
                            break;
                        }
                    }
                    for (source, k) in &splitters {
                        if rest.is_empty() {
                            break;
                        }
                        if rest.iter().any(|r| wide(&inside(r, k))) {
                            out.portal.push(PortalLink {
                                plane: u32::from(rec.plane),
                                front,
                                back,
                                source: *source,
                            });
                        }
                        rest = rest.iter().flat_map(|r| disjoint::cut(r, k)).collect();
                    }
                    if rest.iter().any(|r| wide(r)) {
                        out.open.push((front, back));
                    }
                }
            }
        }
        out
    }

    /// `poly` sent down the tree from `root`: each piece with its open leaf,
    /// `None` in solid. A piece on a node's plane goes to both sides.
    fn descend(bsp: &Bsp, prep: &Prepared, root: Child, poly: Vec<V3>) -> Vec<(Vec<V3>, Option<usize>)> {
        let mut out = Vec::new();
        let mut stack = vec![(root, poly)];
        while let Some((c, poly)) = stack.pop() {
            match c {
                Child::None => out.push((poly, None)),
                Child::Leaf(l) => out.push((poly, Some(l as usize))),
                Child::Node(k) => {
                    let node = bsp.nodes[k as usize];
                    let (n, d) = prep.plane64(usize::from(node.plane));
                    let (lo, hi) = geom::extent(&poly, n, d);
                    if lo >= -geom::PLANE_EPS && hi <= geom::PLANE_EPS {
                        stack.push((node.back, poly.clone()));
                        stack.push((node.front, poly));
                    } else if lo >= -geom::PLANE_EPS {
                        stack.push((node.front, poly));
                    } else if hi <= geom::PLANE_EPS {
                        stack.push((node.back, poly));
                    } else {
                        let (a, b) = split(&poly, n, d);
                        if geom::area(&b) > geom::AREA_EPS {
                            stack.push((node.back, b));
                        }
                        if geom::area(&a) > geom::AREA_EPS {
                            stack.push((node.front, a));
                        }
                    }
                }
            }
        }
        out
    }

    /// The part of `p` under `k` (both on `k`'s plane), cut by `k`'s edge
    /// lines in the plane's projection as `disjoint::cut` cuts.
    fn inside(p: &[V3], k: &Shape) -> Vec<V3> {
        let m = k.n.map(f64::abs);
        let w = if m[0] >= m[1] && m[0] >= m[2] {
            0
        } else if m[1] >= m[2] {
            1
        } else {
            2
        };
        let (u, v) = ((w + 1) % 3, (w + 2) % 3);
        let polys = [(0u32, k.points.iter().map(|q| [q[u], q[v]]).collect::<Vec<_>>())];
        let mut rest = p.to_vec();
        for line in tree2d::candidates(&polys, &[0]) {
            let mut plane = [0.0; 3];
            plane[u] = line.n[0];
            plane[v] = line.n[1];
            rest = clip(&rest, plane, line.d, false);
            if rest.is_empty() {
                break;
            }
        }
        rest
    }
}
