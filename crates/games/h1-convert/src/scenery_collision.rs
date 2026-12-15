//! Placed solid scenery as level collision.
//!
//! The engine never gives scenery a Havok body (`0x001c35f0` returns at
//! `0x001c361c` unless the object type is in mask `0x1883`: biped,
//! vehicle, machine, crate, creature), so a converted Halo 1 rock drawn as
//! a scenery object is walked through. Retail Halo 2 builds its rocks into
//! the structure. So does the conversion: each placed scenery object with
//! a collision model has that collision moved to its placement
//! ([`transformed`]) and merged into the structure's collision BSP
//! ([`merge`]). The rock still draws as its scenery object; its surfaces
//! join the level's, so the structure's MOPP code (built over every
//! structure surface, `mopp::build_structure`) puts them in front of
//! Havok, and the BSP's own tests (bullets, projectiles, a biped's ground
//! checks) find them through the 3D tree.
//!
//! **Moving a BSP.** Points and planes move rigidly. A 2D tree is written
//! in its reference plane's projection (drop the dominant normal axis;
//! [`crate::surface_query::project`]), which a rotation changes, so every
//! 2D line is carried over exactly: a point of the moved plane in the new
//! projection lifts to 3D, moves back to object space and projects the
//! old way, an affine map, so the old line's value is an affine function
//! of the new coordinates. Its sign, and so every walk, is unchanged; the
//! line is renormalised for the engine's distance tests.
//!
//! **Merging.** A BSP's solid space is the union of its solid leaves'
//! cells, so two BSPs are united by putting the piece's tree in place of
//! each of the level's open leaves the piece's solid reaches: inside that
//! leaf's cell, the piece decides; everywhere else the level does. Each
//! such leaf gets its own copy of the piece's tree, cut to the leaf's cell
//! inside the piece's box (a node whose plane misses that cell is left
//! out, its one reached side kept), behind a node for each plane of the
//! box the leaf's region crosses, whose outside keeps that level leaf. So
//! a piece whose tree calls unbounded space solid (an open mesh) cannot
//! reach past its box, and a leaf the box already holds on a side gets no
//! node there.
//!
//! The result is a tree, as a compiled BSP is: no 3D node has
//! two parents. Halo 2's sphere walk (`0x001ddea0`) recurses into both
//! children of every node a sphere straddles and walks a leaf's references
//! each time it arrives, so a subtree shared by many parents is walked once
//! per path. One copy shared by every leaf a piece reaches made Halo PC's
//! wooded levels (Danger Canyon, Timberland, Ice Fields, Death Island) walk
//! up to sixty times the leaves a query touched, and the game thread
//! spent its transfer budget in the volume query
//! (docs/games/h1/notes/multiplayer.md, "2026-12-06").
//!
//! An open leaf of a copy stands in part of its level leaf, so it carries,
//! with its own 2D references, those of that leaf whose surfaces its cell
//! touches, each narrowed to those surfaces ([`narrowed`]): a ray leaving
//! the piece's open space into the level's solid
//! looks its surface up in the leaf it leaves (`0x001dea00`,
//! docs/formats/tags/collision.md, "What the engine does with a BSP"),
//! which tries every reference on the crossed plane and keeps a surface
//! only when the point is on its polygon. Cells are clipped convex
//! polyhedra in `f64`.
//!
//! **Form.** The merge is written over the wide form
//! (`level_geo::wide_bsp::WideBsp`, [`merge_wide`]): a level past a `u16`
//! field merges as it is; a retail level is widened
//! (`wide_bsp::from_tags`) and narrowed back after it ([`narrow`]), each
//! field packed as Halo 2 packs it and one past its `u16` refused by name.
//! Widening and narrowing are exact inverses, so a retail level merges to
//! the bytes it always has.
//!
//! The placed object's bounding centre stays open ([`POCKET`]), so the
//! engine locates the object there as Halo 1 did rather than with a
//! volume search at its bounding radius through the merged forest round
//! it.

use std::collections::HashMap;

use tags::collision::{Bsp, Bsp2dRef, Child2d, LEAF_FIRST_LIMIT, Node2d, Plane};
#[cfg(test)]
use tags::collision::{Child, Leaf, Node3d};

use collision_build::cell::{BREAKABLE, Cell, Malformed, V, dot, pocket_planes, wide};
use level_geo::wide_bsp::{self as wb, WideBsp, WideLeaf, WideNode, WideNode2d, WideRef, WideSurface};
pub use collision_build::cell::{DIRECT_MAX, POCKET};
pub use collision_build::merge::BOX_MARGIN;

use crate::surface_query::{PROJECTION, dominant_axis};
use crate::{Error, Result};

impl From<Malformed> for Error {
    fn from(m: Malformed) -> Self {
        Error::Invalid(m.0)
    }
}

/// A rigid transform `p' = r p + t`, `r` row-major acting on column
/// vectors (as `h1_assets::models::mode::world_transforms` gives a node's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub r: [[f32; 3]; 3],
    pub t: [f32; 3],
}

fn mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

impl Pose {
    pub const IDENTITY: Self = Self {
        r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        t: [0.0; 3],
    };

    /// Scenario placement angles at +0x14. The game turns the object's
    /// axes by yaw, then pitch, then roll. With column vectors that is
    /// `Rx(roll) · Ry(−pitch) · Rz(yaw)`. The live forward and up vectors
    /// of pitched and rolled a50 scenery distinguish the order.
    pub fn placement(position: [f32; 3], [yaw, pitch, roll]: [f32; 3]) -> Self {
        let (sy, cy) = f64::from(yaw).sin_cos();
        let (sp, cp) = f64::from(pitch).sin_cos();
        let (sr, cr) = f64::from(roll).sin_cos();
        let rz = [[cy, -sy, 0.0], [sy, cy, 0.0], [0.0, 0.0, 1.0]];
        let ry = [[cp, 0.0, -sp], [0.0, 1.0, 0.0], [sp, 0.0, cp]];
        let rx = [[1.0, 0.0, 0.0], [0.0, cr, -sr], [0.0, sr, cr]];
        let r = mul(mul(rx, ry), rz);
        Self {
            r: r.map(|row| row.map(|v| v as f32)),
            t: position,
        }
    }

    fn r64(&self) -> [[f64; 3]; 3] {
        self.r.map(wide)
    }

    /// `self` after `inner`: `p ↦ self(inner(p))`.
    pub fn then(&self, inner: &Pose) -> Pose {
        let r = mul(self.r64(), inner.r64());
        let t = self.point(inner.t);
        Pose {
            r: r.map(|row| row.map(|v| v as f32)),
            t: t.map(|v| v as f32),
        }
    }

    fn vector(&self, v: [f32; 3]) -> V {
        let r = self.r64();
        let v = wide(v);
        std::array::from_fn(|a| dot(r[a], v))
    }

    /// `p` moved.
    pub fn point(&self, p: [f32; 3]) -> V {
        let v = self.vector(p);
        std::array::from_fn(|a| v[a] + f64::from(self.t[a]))
    }

    /// World point `p` back in object space (`r` is a rotation).
    fn inverse_point(&self, p: V) -> V {
        let r = self.r64();
        let d: V = std::array::from_fn(|a| p[a] - f64::from(self.t[a]));
        std::array::from_fn(|a| (0..3).map(|k| r[k][a] * d[k]).sum())
    }
}

/// The two axes of `plane`'s 2D projection with `flip`, and the dropped
/// one (the engine's table, [`PROJECTION`]).
fn axes(n: V, flip: bool) -> (usize, usize, usize) {
    let n32 = n.map(|v| v as f32);
    let k = dominant_axis(n32);
    let sign = (n32[k] > 0.0) != flip;
    let [u, v] = PROJECTION[k][usize::from(sign)];
    (u, v, k)
}

/// A 2D line carried from `old` (object space) to `new` (world): the map
/// from the new projection to the old is affine, so the old line's value
/// is too.
struct Carry {
    pose: Pose,
    old: (usize, usize),
    new: (usize, usize, usize),
    normal: V,
    d: f64,
}

impl Carry {
    fn line(&self, l: [f32; 3]) -> Result<[f32; 3]> {
        let (nu, nv, nk) = self.new;
        let value = |u: f64, v: f64| {
            let mut x = [0.0; 3];
            x[nu] = u;
            x[nv] = v;
            x[nk] = (self.d - self.normal[nu] * u - self.normal[nv] * v) / self.normal[nk];
            let o = self.pose.inverse_point(x);
            f64::from(l[0]) * o[self.old.0] + f64::from(l[1]) * o[self.old.1] - f64::from(l[2])
        };
        let c0 = value(0.0, 0.0);
        let (a, b) = (value(1.0, 0.0) - c0, value(0.0, 1.0) - c0);
        let len = (a * a + b * b).sqrt();
        if !(len.is_finite() && len > 1e-9) {
            return Err(Error::Invalid("a 2D line collapses when its BSP is moved"));
        }
        Ok([(a / len) as f32, (b / len) as f32, (-c0 / len) as f32])
    }
}

/// `bsp` moved by `pose`: vertices and planes moved, every reference's 2D
/// tree carried into its plane's new projection (a tree reached from two
/// planes or flips is copied for each).
pub fn transformed(bsp: &Bsp, pose: &Pose) -> Result<Bsp> {
    let mut out = bsp.clone();
    for v in &mut out.vertices {
        v.point = pose.point(v.point).map(|c| c as f32);
    }
    for p in &mut out.planes {
        let [x, y, z, d] = p.0;
        // Renormalised: a model's default pose is rotations of stored
        // quaternions, unit only to their precision.
        let n = pose.vector([x, y, z]);
        let len = dot(n, n).sqrt();
        let n = if len > 0.0 { n.map(|c| c / len) } else { n };
        let d = f64::from(d) + dot(n, wide(pose.t));
        *p = Plane([n[0] as f32, n[1] as f32, n[2] as f32, d as f32]);
    }
    out.nodes_2d.clear();
    let mut done: HashMap<(u16, u16), u16> = HashMap::new();
    for r in &mut out.refs {
        let Child2d::Node(root) = r.target() else {
            continue;
        };
        let plane = usize::from(r.plane & 0x7fff);
        let flip = r.plane & 0x8000 != 0;
        let (Some(old), Some(new)) = (bsp.planes.get(plane), out.planes.get(plane)) else {
            return Err(Error::Invalid("a 2D reference names no plane"));
        };
        let key = (root, r.plane);
        let at = match done.get(&key) {
            Some(&at) => at,
            None => {
                let (ou, ov, _) = axes(wide([old.0[0], old.0[1], old.0[2]]), flip);
                let n = wide([new.0[0], new.0[1], new.0[2]]);
                let carry = Carry {
                    pose: *pose,
                    old: (ou, ov),
                    new: axes(n, flip),
                    normal: n,
                    d: f64::from(new.0[3]),
                };
                let at = carry_2d(bsp, root, &carry, &mut out.nodes_2d, 0)?;
                done.insert(key, at);
                at
            }
        };
        r.node = Child2d::Node(at).raw();
    }
    Ok(out)
}

/// Copies the 2D subtree at `node` of `src` into `out`, each line carried.
fn carry_2d(
    src: &Bsp,
    node: u16,
    carry: &Carry,
    out: &mut Vec<Node2d>,
    depth: usize,
) -> Result<u16> {
    if depth > src.nodes_2d.len() {
        return Err(Error::Invalid("a 2D tree has a cycle"));
    }
    let n = *src
        .nodes_2d
        .get(usize::from(node))
        .ok_or(Error::Invalid("a 2D child names no node"))?;
    let at = out.len();
    if at > MAX_FLAGGED {
        return Err(too_big("2D node", at));
    }
    out.push(Node2d {
        plane: carry.line(n.plane)?,
        back: n.back,
        front: n.front,
    });
    let mut kid = |c: Child2d| -> Result<Child2d> {
        Ok(match c {
            Child2d::Node(k) => Child2d::Node(carry_2d(src, k, carry, out, depth + 1)?),
            s => s,
        })
    };
    let back = kid(n.back)?;
    let front = kid(n.front)?;
    out[at].back = back;
    out[at].front = front;
    Ok(at as u16)
}

/// Largest index a flagged `u16` holds (bit 15 is the flag).
const MAX_FLAGGED: usize = 0x7fff;
/// Largest index a plain `u16` holds (`0xffff` is none).
const MAX_INDEX: usize = 0xfffe;
/// Largest 3D node or leaf index (24-bit children, bit 23 the leaf flag).
const MAX_CHILD: usize = 0x7f_ffff;

fn too_big(what: &'static str, value: usize) -> Error {
    Error::TooBig {
        what,
        value: value as u32,
        max: match what {
            "2D node" | "plane" | "surface" => MAX_FLAGGED as u32,
            "3D node" | "leaf" => MAX_CHILD as u32,
            "2D reference" => LEAF_FIRST_LIMIT - 1,
            _ => MAX_INDEX as u32,
        },
    }
}

/// What [`merge`] added.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Merged {
    /// For each leaf added, in order, the level leaf whose space it stands
    /// in (its cluster is that leaf's).
    pub stand_ins: Vec<usize>,
    /// Level leaves the piece was put in.
    pub slots: usize,
}

/// Index offsets of the piece's blocks in the merged BSP.
#[derive(Clone, Copy)]
struct Base {
    planes: u32,
    nodes_2d: u32,
    surfaces: u32,
    edges: u32,
    vertices: u32,
}

/// A 2D child moved by the piece's offsets: a node or a surface; none
/// (the tag form's "no surface") stays none.
fn shift_2d(c: u32, b: Base) -> u32 {
    if c == wb::NONE {
        c
    } else if c & wb::SURFACE != 0 {
        wb::SURFACE | ((c & !wb::SURFACE) + b.surfaces)
    } else {
        c + b.nodes_2d
    }
}

fn shift(v: u32, by: u32) -> u32 {
    if v == wb::NONE { v } else { v + by }
}

/// A 3D child of the wide form.
#[derive(Clone, Copy)]
enum Kid {
    Solid,
    Node(usize),
    Leaf(usize),
}

fn kid(c: u32) -> Kid {
    if c == wb::NONE {
        Kid::Solid
    } else if c & wb::LEAF != 0 {
        Kid::Leaf((c & (wb::LEAF - 1)) as usize)
    } else {
        Kid::Node(c as usize)
    }
}

fn plane_bits(p: Plane) -> [u32; 4] {
    p.0.map(f32::to_bits)
}

/// The wide form's cell helpers: [`collision_build::cell`]'s `plane_of`,
/// `slots`, `surfaces_2d`, `polygon` and `narrowed` over a
/// [`WideBsp`], with the same rules.
mod cells {
    use collision_build::cell::{Cell, DIRECT_MAX, Malformed, Slot, Step, V, dot, wide};
    use level_geo::wide_bsp::{self as wb, WideBsp, WideRef};

    use super::{Kid, kid};

    type Result<T> = std::result::Result<T, Malformed>;

    pub fn plane_of(b: &WideBsp, i: usize) -> Result<(V, f64)> {
        let p = b.planes.get(i).ok_or(Malformed("a node names no plane"))?.map(f32::from_bits);
        Ok((wide([p[0], p[1], p[2]]), f64::from(p[3])))
    }

    pub fn slots(level: &WideBsp, lo: V, hi: V) -> Result<Vec<Slot>> {
        let mut out = Vec::new();
        let mut path = Vec::new();
        if !level.nodes.is_empty() {
            walk(level, 0, lo, hi, &mut path, &mut out, 0)?;
        }
        Ok(out)
    }

    fn walk(level: &WideBsp, node: usize, lo: V, hi: V, path: &mut Vec<Step>, out: &mut Vec<Slot>, depth: usize) -> Result<()> {
        if depth > level.nodes.len() {
            return Err(Malformed("the level's 3D tree has a cycle"));
        }
        let n = level.nodes.get(node).ok_or(Malformed("a 3D child names no node"))?;
        let (normal, d) = plane_of(level, n.plane as usize)?;
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        for i in 0..8 {
            let c = [
                if i & 1 != 0 { hi[0] } else { lo[0] },
                if i & 2 != 0 { hi[1] } else { lo[1] },
                if i & 4 != 0 { hi[2] } else { lo[2] },
            ];
            let v = dot(normal, c) - d;
            min = min.min(v);
            max = max.max(v);
        }
        for (front, child) in [(false, n.child[0]), (true, n.child[1])] {
            let reaches = if front { max >= 0.0 } else { min < 0.0 };
            if !reaches {
                continue;
            }
            let cuts = min < 0.0 && max >= 0.0;
            path.push(Step { normal, d, front, cuts });
            match kid(child) {
                Kid::Solid => {}
                Kid::Leaf(l) => out.push(Slot { node, front, leaf: l, path: path.clone() }),
                Kid::Node(k) => walk(level, k, lo, hi, path, out, depth + 1)?,
            }
            path.pop();
        }
        Ok(())
    }

    /// The surfaces the 2D subtree `c` reaches (none left out), bounded
    /// by the 2D node count.
    pub fn surfaces_2d(bsp: &WideBsp, c: u32, out: &mut Vec<u32>) -> Result<()> {
        let mut stack = vec![c];
        let mut steps = 0usize;
        while let Some(c) = stack.pop() {
            if c == wb::NONE {
                continue;
            }
            if c & wb::SURFACE != 0 {
                let s = c & !wb::SURFACE;
                if !out.contains(&s) {
                    out.push(s);
                }
                continue;
            }
            steps += 1;
            if steps > bsp.nodes_2d.len() {
                return Err(Malformed("a 2D tree has a cycle"));
            }
            let n = bsp.nodes_2d.get(c as usize).ok_or(Malformed("a 2D child names no node"))?;
            stack.push(n.child[1]);
            stack.push(n.child[0]);
        }
        Ok(())
    }

    /// Surface `s` as a polygon: its ring by the engine's rule
    /// (`tags::collision::Bsp::surface_ring`).
    pub fn polygon(bsp: &WideBsp, s: u32) -> Vec<V> {
        let mut ring = Vec::new();
        let Some(surface) = bsp.surfaces.get(s as usize) else { return ring };
        let (first, mut e) = (surface.first_edge, surface.first_edge);
        for _ in 0..=bsp.edges.len() {
            let Some(edge) = bsp.edges.get(e as usize) else { break };
            let right = edge.surface[1] == s;
            let v = edge.vertex[usize::from(right)] as usize;
            let v = v.min(bsp.vertices.len().saturating_sub(1));
            if let Some(p) = bsp.vertices.get(v) {
                ring.push(wide(p.point.map(f32::from_bits)));
            }
            e = edge.edge[usize::from(right)];
            if e == first {
                break;
            }
        }
        ring
    }

    /// `collision_build::cell::narrowed` over the wide form.
    pub fn narrowed(bsp: &WideBsp, r: WideRef, cell: &Cell, out: &mut Vec<WideRef>) -> Result<()> {
        let (n, d) = plane_of(bsp, r.plane as usize)?;
        if !cell.touches(n, d) {
            return Ok(());
        }
        let mut all = Vec::new();
        surfaces_2d(bsp, r.node, &mut all)?;
        let reached: Vec<u32> = all.iter().copied().filter(|&s| cell.touches_polygon(&polygon(bsp, s))).collect();
        let mut push = |r: WideRef| {
            if !out.contains(&r) {
                out.push(r);
            }
        };
        if reached.is_empty() {
            return Ok(());
        }
        if reached.len() == all.len() || reached.len() > DIRECT_MAX {
            push(r);
        } else {
            for s in reached {
                push(WideRef { node: wb::SURFACE | s, ..r });
            }
        }
        Ok(())
    }
}

/// A leaf reference as [`Runs`] keys it.
trait RunRef: Copy + PartialEq {
    fn key(&self) -> (u32, u32);
}

impl RunRef for Bsp2dRef {
    fn key(&self) -> (u32, u32) {
        (self.plane.into(), self.node.into())
    }
}

impl RunRef for WideRef {
    fn key(&self) -> (u32, u32) {
        (self.plane | u32::from(self.flip) << 31, self.node)
    }
}

/// Where each reference stands in the merged block, to find a leaf's run
/// already written. A leaf reads only its run (`first`, `count`), so leaves
/// with the same references share one copy, and a run may start inside the
/// tail of the block.
struct Runs {
    at: HashMap<(u32, u32), Vec<usize>>,
}

impl Runs {
    fn new<R: RunRef>(refs: &[R]) -> Self {
        let mut at: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for (i, r) in refs.iter().enumerate() {
            at.entry(r.key()).or_default().push(i);
        }
        Self { at }
    }

    /// The first index of a run holding one of `orders` (the same
    /// references, each order as good to the engine): one already in
    /// `refs` if there is, else appended after the longest tail of `refs`
    /// that begins one. A run may start past 65,535: the leaf carries the
    /// start's bits 16 to 22 in its flags byte (`tags::collision::Leaf`,
    /// docs/formats/tags/collision.md, "Wide leaves"), which every engine
    /// reader of a leaf's first reference takes (`0x001ddea0` and
    /// `0x001de6d0` run natively).
    fn place<R: RunRef>(&mut self, refs: &mut Vec<R>, orders: &[Vec<R>]) -> Result<u32> {
        for list in orders {
            let Some(head) = list.first() else {
                continue;
            };
            if let Some(starts) = self.at.get(&head.key()) {
                if let Some(&s) = starts.iter().find(|&&s| refs.get(s..s + list.len()) == Some(&list[..])) {
                    return Ok(s as u32);
                }
            }
        }
        let overlap = |list: &[R]| {
            (1..list.len().min(refs.len()) + 1).rev().find(|&k| refs[refs.len() - k..] == list[..k]).unwrap_or(0)
        };
        let (list, k) = orders
            .iter()
            .map(|l| (l, overlap(l)))
            .max_by_key(|&(_, k)| k)
            .ok_or(Error::Invalid("a leaf's run has no order"))?;
        let start = refs.len() - k;
        if start >= LEAF_FIRST_LIMIT as usize {
            return Err(too_big("2D reference", start));
        }
        for r in &list[k..] {
            self.at.entry(r.key()).or_default().push(refs.len());
            refs.push(*r);
        }
        Ok(start as u32)
    }
}

/// A child of a copy being cut: indices into [`Cut`]'s own lists until the
/// copy is kept and appended.
#[derive(Clone, Copy)]
enum Part {
    Solid,
    Node(usize),
    Leaf(usize),
}

/// One copy of a piece's tree cut to one level leaf's cell: the nodes
/// whose planes cut that cell, the piece leaves it reaches (with the level
/// leaf's references their cells touch), and whether the piece's solid is
/// there at all.
struct Cut<'a> {
    level: &'a WideBsp,
    piece: &'a WideBsp,
    base: Base,
    host: usize,
    /// Plane (the piece's), back, front.
    nodes: Vec<(u32, Part, Part)>,
    leaves: Vec<CutLeaf>,
    solid: bool,
    /// The point to hollow ([`Pocket`]) and the first of its six planes,
    /// relative to the piece's first; cleared once hollowed.
    pocket: Option<(V, u32)>,
}

struct CutLeaf {
    /// The host's references, narrowed to the cell (`cells::narrowed`).
    carried: Vec<WideRef>,
    /// The piece leaf's own, narrowed to the cell and moved to the merged
    /// blocks.
    own: Vec<WideRef>,
    /// The piece leaf's flag.
    flags: u8,
    host_flag: u8,
}

impl Cut<'_> {
    /// The piece's subtree `c` over `cell`. A node whose plane leaves
    /// `cell` on one side is not copied: only that side is.
    fn walk(&mut self, c: u32, cell: &Cell, depth: usize) -> Result<Part> {
        if depth > self.piece.nodes.len() {
            return Err(Error::Invalid("a piece's 3D tree has a cycle"));
        }
        match kid(c) {
            Kid::Solid => {
                self.solid = true;
                match self.pocket {
                    Some((p, first)) if cell.contains(p) => {
                        self.pocket = None;
                        Ok(self.hollow(first))
                    }
                    _ => Ok(Part::Solid),
                }
            }
            Kid::Leaf(l) => self.leaf(l, cell),
            Kid::Node(n) => {
                let src = *self.piece.nodes.get(n).ok_or(Error::Invalid("a piece's 3D child names no node"))?;
                let (normal, d) = cells::plane_of(self.piece, src.plane as usize)?;
                let back = cell.clip(normal, d, false);
                let front = cell.clip(normal, d, true);
                match (back.is_empty(), front.is_empty()) {
                    (false, false) => {
                        let at = self.nodes.len();
                        self.nodes.push((src.plane, Part::Solid, Part::Solid));
                        let b = self.walk(src.child[0], &back, depth + 1)?;
                        let f = self.walk(src.child[1], &front, depth + 1)?;
                        self.nodes[at] = (src.plane, b, f);
                        Ok(Part::Node(at))
                    }
                    (false, true) => self.walk(src.child[0], &back, depth + 1),
                    // On the plane within the clip's slack, or wholly in
                    // front: the engine takes the front at `d >= 0`.
                    _ => self.walk(src.child[1], cell, depth + 1),
                }
            }
        }
    }

    /// The pocket's six planes as a chain of nodes, each one's front solid,
    /// ending in an open leaf with no references ([`Pocket`]).
    fn hollow(&mut self, first: u32) -> Part {
        self.leaves.push(CutLeaf { carried: Vec::new(), own: Vec::new(), flags: 0, host_flag: 0 });
        let mut inside = Part::Leaf(self.leaves.len() - 1);
        for k in (0..6).rev() {
            self.nodes.push((first + k, inside, Part::Solid));
            inside = Part::Node(self.nodes.len() - 1);
        }
        inside
    }

    /// Piece leaf `l` reached over `cell`: its own references and the
    /// host's, each narrowed to `cell` (`cells::narrowed`).
    fn leaf(&mut self, l: usize, cell: &Cell) -> Result<Part> {
        let src = *self.piece.leaves.get(l).ok_or(Error::Invalid("a piece's leaf is missing"))?;
        let h = *self.level.leaves.get(self.host).ok_or(Error::Invalid("a level leaf is missing"))?;
        let mut leaf = CutLeaf { carried: Vec::new(), own: Vec::new(), flags: src.flag, host_flag: 0 };
        if h.ref_count != 0 {
            let first = h.first_ref as usize;
            let refs = self
                .level
                .refs
                .get(first..first + usize::from(h.ref_count))
                .ok_or(Error::Invalid("a level leaf's references run past the block"))?;
            for &r in refs {
                cells::narrowed(self.level, r, cell, &mut leaf.carried)?;
            }
            if !leaf.carried.is_empty() {
                leaf.host_flag = h.flag & 1;
            }
        }
        if src.ref_count != 0 {
            let first = src.first_ref as usize;
            let refs = self
                .piece
                .refs
                .get(first..first + usize::from(src.ref_count))
                .ok_or(Error::Invalid("a piece leaf's references run past the block"))?;
            let mut own = Vec::new();
            for &r in refs {
                cells::narrowed(self.piece, r, cell, &mut own)?;
            }
            let b = self.base;
            leaf.own = own.into_iter().map(|r| WideRef { plane: r.plane + b.planes, flip: r.flip, node: shift_2d(r.node, b) }).collect();
        }
        self.leaves.push(leaf);
        Ok(Part::Leaf(self.leaves.len() - 1))
    }
}

/// Merges `piece` (in the level's space) into `level`: its planes, 2D
/// nodes, surfaces (material `material`, no breakable surface), edges and
/// vertices appended, and in place of each open leaf of the level that the
/// piece's solid reaches, a node for each plane of the piece's box that
/// leaf's region crosses, whose outside keeps that leaf and whose inside
/// is a copy of the piece's tree cut to that leaf's cell ([`Cut`]). A copy's open leaves carry the references
/// of their level leaf whose planes their cells touch (the matcher tries
/// each reference on the crossed plane and keeps a surface only when the
/// point is on its polygon, so one a leaf doesn't border costs a lookup,
/// no false hit). Each copied leaf's references (carried and its own) are
/// one run of the block, shared with any leaf whose run holds the same
/// ones ([`Runs`]), so the piece's block is not appended whole. Nothing
/// changes when the piece's solid reaches no open leaf, or when it fails
/// (an index past what Halo 2's packed fields hold).
///
/// The merge runs over the wide form ([`merge_wide`]); `level` is widened
/// for it and narrowed back ([`level_geo::wide_bsp::to_tags`]), a field
/// past its `u16` refused by name.
pub fn merge(level: &mut Bsp, piece: &Bsp, material: u16) -> Result<Merged> {
    merge_materials(level, piece, |_| material, None)
}

/// [`merge`] with the piece's surface materials through `material` and a
/// pocket ([`merge_wide`]), on Halo 2's `u16` form: widened, merged and
/// narrowed back.
pub(crate) fn merge_materials(
    level: &mut Bsp,
    piece: &Bsp,
    material: impl Fn(u16) -> u16,
    pocket: Option<[f32; 3]>,
) -> Result<Merged> {
    let mut wide = wb::from_tags(level);
    let merged = merge_wide(&mut wide, piece, material, pocket)?;
    if merged.slots == 0 {
        return Ok(merged);
    }
    *level = narrow(&wide, level.unknown_00)?;
    Ok(merged)
}

/// The merged wide level in Halo 2's `u16` form: a field past its `u16`
/// is [`Error::TooBig`] naming it.
pub(crate) fn narrow(wide: &WideBsp, unknown_00: u32) -> Result<Bsp> {
    wb::to_tags(wide, unknown_00).map_err(|n| too_big(n.field, usize::try_from(n.value).unwrap_or(usize::MAX)))
}

/// [`merge`] over the wide form, keeping the piece's surface materials
/// through `material` (the caller resolves the source palette), and with
/// `pocket`, the placed object's bounding-sphere centre in the level's
/// space. A wide level keeps every index in 32 bits; the limits left are
/// the form's own (24-bit children, a leaf's 23-bit first reference and
/// 8-bit count).
///
/// **Pocket.** The engine finds an object's location (`0x000bf510`) by the
/// structure leaf at its bounding centre, and only when that is solid with
/// the volume search at its bounding radius, which on a merged forest
/// tests thousands of surfaces per object (`collision::sphere_walk`). A
/// rock or tree's centre is inside its own collision. In Halo 1 it never
/// was: the object's collision is not the structure's, so its location is
/// the open space it stands in. So where the piece's solid holds `pocket`,
/// the copy keeps a cube of side `2 * POCKET` around it open: six nodes
/// whose fronts are solid and an open leaf with no references standing in
/// the copy's level leaf (its cluster). A ray reaches it only through the
/// piece's surface, where it has already hit; the volume search finds
/// nothing in it.
pub fn merge_wide(
    level: &mut WideBsp,
    piece: &Bsp,
    material: impl Fn(u16) -> u16,
    pocket: Option<[f32; 3]>,
) -> Result<Merged> {
    if piece.nodes.is_empty() || piece.surfaces.is_empty() || piece.vertices.is_empty() {
        return Ok(Merged::default());
    }
    crate::collision::check_bounds(piece)?;
    let piece = &wb::from_tags(piece);
    let count = |n: usize| n as u32;
    let base = Base {
        planes: count(level.planes.len()),
        nodes_2d: count(level.nodes_2d.len()),
        surfaces: count(level.surfaces.len()),
        edges: count(level.edges.len()),
        vertices: count(level.vertices.len()),
    };
    let gate = base.planes + count(piece.planes.len());
    let mut out = level.clone();
    out.planes.extend_from_slice(&piece.planes);
    out.nodes_2d.extend(piece.nodes_2d.iter().map(|n| WideNode2d { plane: n.plane, child: n.child.map(|c| shift_2d(c, base)) }));
    out.surfaces.extend(piece.surfaces.iter().map(|s| WideSurface {
        plane: s.plane + base.planes,
        // The tag form's `0xffff` first edge stays, as it did there.
        first_edge: if s.first_edge == u32::from(u16::MAX) { s.first_edge } else { s.first_edge + base.edges },
        flags: s.flags & !BREAKABLE,
        breakable: 0xff,
        material: material(s.material),
        ..*s
    }));
    out.edges.extend(piece.edges.iter().map(|e| wb::WideEdge {
        vertex: e.vertex.map(|v| shift(v, base.vertices)),
        edge: e.edge.map(|v| shift(v, base.edges)),
        surface: e.surface.map(|v| shift(v, base.surfaces)),
    }));
    out.vertices.extend(piece.vertices.iter().map(|v| wb::WideVertex { point: v.point, edge: v.edge.wrapping_add(base.edges) }));
    // The gate box: inside is every plane's back.
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &piece.vertices {
        for a in 0..3 {
            lo[a] = lo[a].min(f64::from(f32::from_bits(v.point[a])));
            hi[a] = hi[a].max(f64::from(f32::from_bits(v.point[a])));
        }
    }
    let m = f64::from(BOX_MARGIN);
    let (lo, hi): (V, V) = (lo.map(|v| v - m), hi.map(|v| v + m));
    for a in 0..3 {
        let mut n = [0.0f32; 3];
        n[a] = 1.0;
        out.planes.push(plane_bits(Plane([n[0], n[1], n[2], hi[a] as f32])));
        n[a] = -1.0;
        out.planes.push(plane_bits(Plane([n[0], n[1], n[2], -lo[a] as f32])));
    }
    // The pocket's six planes after the box's, inside each one's back.
    let pocket = pocket.map(|c| {
        out.planes.extend(pocket_planes(c).map(plane_bits));
        (wide(c), count(piece.planes.len()) + 6)
    });

    let mut merged = Merged::default();
    let mut runs = Runs::new(&out.refs);
    // Space past everything, so a level leaf's own region is a bounded cell.
    let world = {
        let (mut wlo, mut whi) = (lo, hi);
        for v in &level.vertices {
            for a in 0..3 {
                wlo[a] = wlo[a].min(f64::from(f32::from_bits(v.point[a])));
                whi[a] = whi[a].max(f64::from(f32::from_bits(v.point[a])));
            }
        }
        let pad = (0..3).map(|a| whi[a] - wlo[a]).fold(1.0, f64::max);
        Cell::cube(wlo.map(|v| v - pad), whi.map(|v| v + pad))
    };
    // The six box planes, inside each one's back (pushed above).
    let faces: Vec<(V, f64)> = (0..6)
        .map(|k| {
            let mut n = [0.0; 3];
            n[k / 2] = if k % 2 == 0 { 1.0 } else { -1.0 };
            (n, if k % 2 == 0 { hi[k / 2] } else { -lo[k / 2] })
        })
        .collect();
    for slot in cells::slots(&*level, lo, hi)? {
        let mut cell = Cell::cube(lo, hi);
        for s in slot.path.iter().filter(|s| s.cuts) {
            cell = cell.clip(s.normal, s.d, s.front);
        }
        if cell.is_empty() {
            continue;
        }
        let mut cut = Cut { level: &*level, piece, base, host: slot.leaf, nodes: Vec::new(), leaves: Vec::new(), solid: false, pocket };
        let root = cut.walk(0, &cell, 0)?;
        if !cut.solid {
            continue;
        }
        // The box planes the level leaf's region crosses: only those gate
        // it (outside keeps the leaf). A region that lies inside the box
        // on a side needs no gate there, so pieces that overlap don't
        // split a leaf's region more than their boxes do.
        let mut region = world.clone();
        for s in &slot.path {
            region = region.clip(s.normal, s.d, s.front);
        }
        let mut gated = Vec::new();
        for (k, &(n, d)) in faces.iter().enumerate() {
            if !region.clip(n, d, true).is_empty() {
                gated.push(k as u32);
            }
            region = region.clip(n, d, false);
        }

        // The gate nodes, then the copy's nodes; its leaves after the
        // leaves so far.
        let gates = out.nodes.len();
        let (n0, l0) = (gates + gated.len(), out.leaves.len());
        if n0 + cut.nodes.len() > MAX_CHILD + 1 {
            return Err(too_big("3D node", n0 + cut.nodes.len()));
        }
        if l0 + cut.leaves.len() > MAX_CHILD + 1 {
            return Err(too_big("leaf", l0 + cut.leaves.len()));
        }
        let child = |p: Part| match p {
            Part::Solid => wb::NONE,
            Part::Node(k) => (n0 + k) as u32,
            Part::Leaf(j) => wb::leaf_child((l0 + j) as u32),
        };
        for (i, &k) in gated.iter().enumerate() {
            let back = if i + 1 < gated.len() { (gates + i + 1) as u32 } else { child(root) };
            out.nodes.push(WideNode { plane: gate + k, child: [back, wb::leaf_child(slot.leaf as u32)] });
        }
        for &(plane, back, front) in &cut.nodes {
            out.nodes.push(WideNode { plane: plane + base.planes, child: [child(back), child(front)] });
        }
        for leaf in &cut.leaves {
            let (carried, own) = (&leaf.carried, &leaf.own);
            let count = carried.len() + own.len();
            let count = u8::try_from(count).map_err(|_| Error::TooBig {
                what: "leaf 2D reference count",
                value: count as u32,
                max: 0xff,
            })?;
            // The level's references and the piece's lie on different
            // planes (the piece's are appended), and the matcher keeps only
            // those on the crossed plane, so either order of the two groups
            // finds the same surface.
            let orders: Vec<Vec<WideRef>> = match (carried.is_empty(), own.is_empty()) {
                (_, true) => vec![carried.clone()],
                (true, false) => vec![own.clone()],
                (false, false) => vec![
                    carried.iter().chain(own).copied().collect(),
                    own.iter().chain(carried).copied().collect(),
                ],
            };
            let first_ref = if count == 0 { 0xffff } else { runs.place(&mut out.refs, &orders)? };
            out.leaves.push(WideLeaf { flag: leaf.flags | leaf.host_flag, ref_count: count, first_ref });
            merged.stand_ins.push(slot.leaf);
        }
        let entry = if gated.is_empty() { child(root) } else { gates as u32 };
        out.nodes[slot.node].child[usize::from(slot.front)] = entry;
        merged.slots += 1;
    }
    if merged.slots == 0 {
        return Ok(Merged::default());
    }
    *level = out;
    Ok(merged)
}

#[cfg(test)]
#[path = "scenery_collision_tests.rs"]
mod tests;
