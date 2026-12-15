//! The volume search `0x1dde10` on a decoded BSP: its sphere walk
//! `0x1ddea0`, the plane-tree walk `0x1de220` and the surface test
//! `0x1de2c0` (docs/engine/sim-collision/collision-queries.md, "Volume
//! search"), over 32-bit ids.
//!
//! The bridge's register-level ports walk a guest BSP. This walks a wide
//! one (docs/engine/wide-geometry.md, "The entries on a wide BSP"), which
//! has no guest bytes behind it: the lists it returns are the ones those
//! ports write for the guest decode of the same records, in the same order
//! and with the same counts, and every float operation is the lifted
//! code's, operand for operand.
//!
//! A pane (a surface with the breakable flag) is tested against the
//! guest's mask the caller passes ([`PaneMask`]), as `0x1de2c0` tests it
//! (docs/engine/wide-geometry.md, "Glass"). What a wide BSP does not have,
//! it does not read: the guest's 2D child `0xffff`, which the guest walk
//! takes as surface `0x7fff`; a decoded none ([`NONE`]) lists nothing.
use super::boundary::SURFACE;
use super::{
    BAD, BAD_CHILD, BAD_PLANE, Bsp, LEAF, MAX_DEPTH, NONE, Node, Ref, SURFACE_BREAKABLE, Surface, WideEdge,
    WideVertex, pick,
};
use crate::{Bail, GuestRead};

/// The breakable mask a volume search reads, as `0x1dde10`'s caller passes
/// it: `count` in `cx`, the mask words' address in `edx`. A surface with
/// the breakable flag whose index is below `count` (both as `i16`) and
/// whose bit is clear in the words at `mask` is a broken pane, and
/// `0x1de2c0` lists nothing of it.
#[derive(Clone, Copy)]
pub struct PaneMask<'a> {
    pub g: &'a dyn GuestRead,
    pub mask: u32,
    pub count: u16,
}

impl PaneMask<'_> {
    /// Whether `surface` is a broken pane: its mask word read as the guest
    /// reads it, `[mask + 4 * (index >> 5)]`.
    pub fn broken(&self, surface: &Surface) -> Result<bool, Bail> {
        if surface.flags & SURFACE_BREAKABLE == 0 || i16::from(surface.breakable) >= self.count as i16 {
            return Ok(false);
        }
        let b = u32::from(surface.breakable);
        let word = self.g.u32(self.mask.wrapping_add(4 * (b >> 5)))?;
        Ok(word & (1 << (b & 31)) == 0)
    }
}
use crate::queries::sphere::Sphere;
use sim_core::det::Fp;
use std::cmp::Ordering;

/// Entries each list keeps, as the guest's 256-entry lists do: past it a
/// surface, edge or vertex still counts as a hit, and a leaf is dropped.
pub const MAX_LISTED: usize = 256;
/// Planes the sphere walk records on one path. The guest's record has no
/// bound check: entry 128 lands on the search frame's axis and mode
/// words, so a BSP keeps every path to 128 straddled nodes; past that the
/// search is [`Bail::Depth`].
pub const MAX_RECORDED: usize = 128;

/// What the search collects, by the leaf mode its caller picks
/// (collision-queries.md, "Volume search", the mode table).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Leaves, surfaces, edges and vertices (mode 0).
    All,
    /// The first open leaf, no 2D reference (mode 1, the object locator).
    FirstLeaf,
    /// Every open leaf, no 2D reference (mode 2, the volume query's
    /// cluster pass).
    AllLeaves,
}

/// The search's four lists, as the guest's result holds them: `+0`
/// surfaces, `+0x404` edges, `+0x808` vertices, `+0xc0c` leaves.
/// Surfaces, edges and vertices keep their first [`MAX_LISTED`] distinct
/// ids; leaves keep their first [`MAX_LISTED`] in walk order, duplicates
/// included.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub surfaces: Vec<u32>,
    pub edges: Vec<u32>,
    pub vertices: Vec<u32>,
    pub leaves: Vec<u32>,
}

impl Found {
    /// The search's EAX: a surface, edge or vertex is listed.
    pub fn any(&self) -> bool {
        !(self.surfaces.is_empty() && self.edges.is_empty() && self.vertices.is_empty())
    }
}

/// The guest's insert: a listed id is not listed again, and a full list
/// takes nothing.
fn insert(list: &mut Vec<u32>, id: u32) {
    if !list.contains(&id) && list.len() < MAX_LISTED {
        list.push(id);
    }
}

/// The axis `0x00120850` and the matcher pick for `normal`: the largest
/// of `|x|`, `|y|`, `|z|`, z over y over x on a tie.
pub fn dominant_axis(normal: [u32; 3]) -> usize {
    pick(normal, 0).axis
}

struct Walk<'a> {
    bsp: &'a Bsp,
    edges: &'a [WideEdge],
    vertices: &'a [WideVertex],
    fp: &'a mut Fp,
    center: [u32; 3],
    radius: u32,
    mode: Mode,
    /// The caller's breakable mask; none tests no pane.
    panes: Option<PaneMask<'a>>,
    /// The recorded planes: the plane index and whether it is recorded
    /// flipped (the guest's `plane | 0xffff8000`).
    planes: Vec<(u32, bool)>,
    found: Found,
}

/// A projected point and the projection row it was made under.
#[derive(Clone, Copy)]
struct Projected {
    row: usize,
    u: u32,
    v: u32,
}

impl Bsp {
    /// The volume search of a sphere at `center` (`x, y, z` bits) with
    /// `radius`, from node 0, as `0x1dde10` lists it: `edges` and
    /// `vertices` are the BSP's own (a wide BSP keeps them beside its
    /// columns, `wide_level::WideEdges`). Runs in the caller's `fp`
    /// ([`Fp::for_guest`] gathers the guest's flags); an operand the
    /// guest would fault on is [`Bail::Float`], an index out of range or
    /// a ring that does not close [`Bail::Data`]. No pane counts as broken;
    /// a caller that passes a mask searches with [`Bsp::volume_search_masked`].
    pub fn volume_search(
        &self,
        edges: &[WideEdge],
        vertices: &[WideVertex],
        fp: &mut Fp,
        center: [u32; 3],
        radius: u32,
        mode: Mode,
    ) -> Result<Found, Bail> {
        self.volume_search_masked(edges, vertices, fp, center, radius, mode, None)
    }

    /// [`Bsp::volume_search`] under the caller's breakable mask: a broken
    /// pane lists nothing, as on a guest BSP. A mask word that does not
    /// read is the guest reader's fault.
    #[allow(clippy::too_many_arguments)]
    pub fn volume_search_masked(
        &self,
        edges: &[WideEdge],
        vertices: &[WideVertex],
        fp: &mut Fp,
        center: [u32; 3],
        radius: u32,
        mode: Mode,
        panes: Option<PaneMask<'_>>,
    ) -> Result<Found, Bail> {
        let mut walk = Walk {
            bsp: self,
            edges,
            vertices,
            fp,
            center,
            radius,
            mode,
            panes,
            planes: Vec::new(),
            found: Found::default(),
        };
        walk.tree(0, 0)?;
        if !walk.fp.exact() {
            return Err(Bail::Float);
        }
        Ok(walk.found)
    }
}

impl Walk<'_> {
    /// Only the object locator stops: after a child, once a leaf is listed.
    fn stopped(&self) -> bool {
        self.mode == Mode::FirstLeaf && !self.found.leaves.is_empty()
    }

    /// `0x1ddea0` on child word `word`.
    fn tree(&mut self, word: u32, depth: u32) -> Result<(), Bail> {
        if depth > MAX_DEPTH {
            return Err(Bail::Depth);
        }
        if word & LEAF != 0 {
            return self.leaf(word);
        }
        let n = *self.bsp.nodes.get(word as usize).ok_or(Bail::Data)?;
        if n.bad & BAD_PLANE != 0 {
            return Err(Bail::Data);
        }
        // `0x1ddebc`: ((cz*nz + cy*ny) + nx*cx) - d.
        let [nx, ny, nz, d] = n.plane;
        let [cx, cy, cz] = self.center;
        let fp = &mut *self.fp;
        let z = fp.mul(cz, nz);
        let y = fp.mul(cy, ny);
        let zy = fp.add(z, y);
        let x = fp.mul(nx, cx);
        let dot = fp.add(zy, x);
        let dist = fp.sub(dot, d);
        // `comiss radius, dist; jbe`, then `comiss dist, 0 - radius; jbe`.
        let over = fp.comiss(self.radius, dist) == Some(Ordering::Greater);
        let negated = fp.sub(0, self.radius);
        let past_back = fp.comiss(dist, negated) == Some(Ordering::Greater);
        if !past_back {
            return self.child(&n, 0, depth);
        }
        if !over {
            return self.child(&n, 1, depth);
        }
        if self.planes.len() >= MAX_RECORDED {
            return Err(Bail::Depth);
        }
        // Both sides: the plane recorded flipped for the child at `+2`,
        // then unflipped for the child at `+5`.
        self.planes.push((n.plane_index, true));
        self.child(&n, 0, depth)?;
        if self.stopped() {
            return Ok(());
        }
        if let Some(last) = self.planes.last_mut() {
            *last = (n.plane_index, false);
        }
        self.child(&n, 1, depth)?;
        if self.stopped() {
            return Ok(());
        }
        self.planes.pop();
        Ok(())
    }

    fn child(&mut self, n: &Node, side: usize, depth: u32) -> Result<(), Bail> {
        if n.bad & BAD_CHILD[side] != 0 {
            return Err(Bail::Data);
        }
        self.tree(n.child[side], depth + 1)
    }

    /// `0x1de026`: list the leaf, then walk each 2D reference whose plane
    /// is recorded, in order.
    fn leaf(&mut self, word: u32) -> Result<(), Bail> {
        if word == NONE {
            return Ok(());
        }
        let index = word & 0x7f_ffff;
        let leaf = *self.bsp.leaves.get(index as usize).ok_or(Bail::Data)?;
        if self.found.leaves.len() < MAX_LISTED {
            self.found.leaves.push(index);
        }
        if self.mode != Mode::All {
            return Ok(());
        }
        let first = leaf.first();
        for r in first..first + u32::from(leaf.ref_count) {
            let reference = *self.bsp.refs.get(r as usize).ok_or(Bail::Data)?;
            if self.planes.contains(&(reference.plane, reference.flipped())) {
                self.matched(&reference)?;
            }
        }
        Ok(())
    }

    /// `0x1de0b4`: the reference's plane picks the projection; the centre
    /// projected onto the plane is the 2D walk's point.
    fn matched(&mut self, reference: &Ref) -> Result<(), Bail> {
        let plane = *self.bsp.planes.get(reference.plane as usize).ok_or(Bail::Data)?;
        let [nx, ny, nz, d] = plane;
        let axis = dominant_axis([nx, ny, nz]);
        let fp = &mut *self.fp;
        let positive = fp.comiss(plane[axis], 0) == Some(Ordering::Greater);
        let row = 2 * axis + usize::from(positive != reference.flipped());
        let [cx, cy, cz] = self.center;
        let z = fp.mul(cz, nz);
        let y = fp.mul(cy, ny);
        let zy = fp.add(z, y);
        let x = fp.mul(cx, nx);
        let dot = fp.add(zy, x);
        let dist = fp.sub(dot, d);
        let negated = fp.sub(0, dist);
        let px = fp.mul(negated, nx);
        let px = fp.add(px, cx);
        let py = fp.mul(negated, ny);
        let py = fp.add(py, cy);
        let pz = fp.mul(nz, negated);
        let pz = fp.add(pz, cz);
        let [u, v] = self.axes(row)?;
        let p = [px, py, pz];
        self.walk_2d(reference.node, Projected { row, u: p[u], v: p[v] }, 0)
    }

    /// The `u` and `v` axes of projection row `row`.
    fn axes(&self, row: usize) -> Result<[usize; 2], Bail> {
        match self.bsp.projection.get(row) {
            Some(&[u, v]) if u != BAD && v != BAD => Ok([usize::from(u), usize::from(v)]),
            _ => Err(Bail::Data),
        }
    }

    /// `0x1de220`: the front child by recursion, the back by iteration.
    fn walk_2d(&mut self, mut word: u32, at: Projected, mut depth: u32) -> Result<(), Bail> {
        loop {
            if depth > MAX_DEPTH {
                return Err(Bail::Depth);
            }
            if word == NONE {
                return Ok(());
            }
            if word & SURFACE != 0 {
                return self.surface(word & !SURFACE, at);
            }
            let n = *self.bsp.nodes_2d.get(word as usize).ok_or(Bail::Data)?;
            let fp = &mut *self.fp;
            let bv = fp.mul(n.b, at.v);
            let ua = fp.mul(at.u, n.a);
            let sum = fp.add(bv, ua);
            let offset = fp.sub(sum, n.d);
            let at_least = |o: Option<Ordering>| matches!(o, Some(Ordering::Greater | Ordering::Equal));
            let front = at_least(fp.comiss(self.radius, offset));
            let negated = fp.sub(0, self.radius);
            let back = at_least(fp.comiss(offset, negated));
            if front {
                self.walk_2d(n.child[0], at, depth + 1)?;
            }
            if !back {
                return Ok(());
            }
            word = n.child[1];
            depth += 1;
        }
    }

    fn edge(&self, index: u32) -> Result<WideEdge, Bail> {
        self.edges.get(index as usize).copied().ok_or(Bail::Data)
    }

    fn point(&self, vertex: u32) -> Result<[u32; 3], Bail> {
        self.vertices.get(vertex as usize).map(|v| v.point).ok_or(Bail::Data)
    }

    /// The ring of `surface` from its first edge, as the guest walks it:
    /// an edge whose right surface is this one gives its end vertex and its
    /// reverse link, any other its start and its forward link. Each step
    /// is `(edge index, edge, side)`.
    fn ring(&self, surface: u32, first: u32) -> Result<Vec<(u32, WideEdge, usize)>, Bail> {
        let mut out = Vec::new();
        let mut index = first;
        loop {
            let e = self.edge(index)?;
            let side = usize::from(e.surface[1] == surface);
            out.push((index, e, side));
            index = e.edge[side];
            if index == first {
                return Ok(out);
            }
            if out.len() > self.edges.len() {
                return Err(Bail::Data);
            }
        }
    }

    /// `0x1de2c0`: vertices within the radius, then edges the sphere
    /// meets, each listed; the surface is listed when either pass hit or
    /// the projected centre is inside its ring.
    fn surface(&mut self, surface: u32, at: Projected) -> Result<(), Bail> {
        let s = *self.bsp.surfaces.get(surface as usize).ok_or(Bail::Data)?;
        if let Some(panes) = self.panes {
            if panes.broken(&s)? {
                return Ok(());
            }
        }
        let first = s.first_edge;
        let ring = self.ring(surface, first)?;
        let [cx, cy, cz] = self.center;
        let radius_squared = self.fp.mul(self.radius, self.radius);
        let mut hit = false;
        for &(_, e, side) in &ring {
            let id = e.vertex[side];
            let p = self.point(id)?;
            let fp = &mut *self.fp;
            // movss, movhps: x and then y, z in the high half.
            let delta = fp.sub4([p[0], 0, p[1], p[2]], [cx, 0, cy, cz]);
            let [x2, _, y2, z2] = fp.mul4(delta, delta);
            let xy = fp.add(x2, y2);
            let distance = fp.add(xy, z2);
            if matches!(fp.comiss(radius_squared, distance), Some(Ordering::Greater | Ordering::Equal)) {
                insert(&mut self.found.vertices, id);
                hit = true;
            }
        }
        let sphere = Sphere {
            center: self.center,
            radius: self.radius,
        };
        for &(index, e, side) in &ring {
            let a = self.point(e.vertex[side])?;
            let b = self.point(e.vertex[side ^ 1])?;
            let fp = &mut *self.fp;
            let delta = [fp.sub(b[0], a[0]), fp.sub(b[1], a[1]), fp.sub(b[2], a[2])];
            // The pretest `0x11e5e0`, as the object queries run it.
            let offset = sphere.offset_with(fp, a)?;
            if offset.contains_start() || offset.sweep_with(fp, delta)?.hit() {
                insert(&mut self.found.edges, index);
                hit = true;
            }
        }
        if hit || self.inside(&ring, at)? {
            insert(&mut self.found.surfaces, surface);
        }
        Ok(())
    }

    /// `0x1de4e4`: the projected centre is on or inside every edge.
    fn inside(&mut self, ring: &[(u32, WideEdge, usize)], at: Projected) -> Result<bool, Bail> {
        let [u, v] = self.axes(at.row)?;
        for &(_, e, side) in ring {
            let a = self.point(e.vertex[side])?;
            let b = self.point(e.vertex[side ^ 1])?;
            let fp = &mut *self.fp;
            let ax = fp.sub(a[u], at.u);
            let ay = fp.sub(a[v], at.v);
            let by = fp.sub(b[v], at.v);
            let bx = fp.sub(b[u], at.u);
            let left = fp.mul(by, ax);
            let right = fp.mul(ay, bx);
            let cross = fp.sub(left, right);
            if fp.comiss(0, cross) == Some(Ordering::Greater) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
