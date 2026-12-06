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
//! (docs/tools/h1/notes/multiplayer.md, "2026-12-06").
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
//! The placed object's bounding centre stays open ([`POCKET`]), so the
//! engine locates the object there as Halo 1 did rather than with a
//! volume search at its bounding radius through the merged forest round
//! it.

use std::collections::HashMap;

use tags::collision::{Bsp, Bsp2dRef, Child, Child2d, LEAF_FIRST_LIMIT, Leaf, Node2d, Node3d, Plane};

use crate::surface_query::{PROJECTION, dominant_axis};
use crate::{Error, Result};

/// A rigid transform `p' = r p + t`, `r` row-major acting on column
/// vectors (as `h1_assets::models::mode::world_transforms` gives a node's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub r: [[f32; 3]; 3],
    pub t: [f32; 3],
}

type V = [f64; 3];

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn wide(v: [f32; 3]) -> V {
    v.map(f64::from)
}

fn mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

impl Pose {
    pub const IDENTITY: Self = Self {
        r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        t: [0.0; 3],
    };

    /// A scenario placement's: position, and yaw, pitch and roll in
    /// radians as `Rz(yaw) · Ry(−pitch) · Rx(roll)` (forward `+x`, pitch
    /// tips it up, roll turns `+y` up), the rotation the placement record
    /// (`+0x14`) is drawn with (docs/live/live-server/art/live-art.md, checked on the disc
    /// by retail machines landing on their levels). A converted Halo 1
    /// scenery placement keeps Halo 1's three angles there.
    pub fn placement(position: [f32; 3], [yaw, pitch, roll]: [f32; 3]) -> Self {
        let (sy, cy) = f64::from(yaw).sin_cos();
        let (sp, cp) = f64::from(pitch).sin_cos();
        let (sr, cr) = f64::from(roll).sin_cos();
        let rz = [[cy, -sy, 0.0], [sy, cy, 0.0], [0.0, 0.0, 1.0]];
        let ry = [[cp, 0.0, -sp], [0.0, 1.0, 0.0], [sp, 0.0, cp]];
        let rx = [[1.0, 0.0, 0.0], [0.0, cr, -sr], [0.0, sr, cr]];
        let r = mul(mul(rz, ry), rx);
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
/// The surface "none" (`0xffff` as a 2D child).
const NO_SURFACE: u16 = 0x7fff;
/// Surface flag bit 3: tested against the breakable-surface mask.
const BREAKABLE: u8 = 0x8;
/// How far a piece's gate box stands off its vertices (world units).
pub const BOX_MARGIN: f32 = 0.05;
/// Slack for a cell touching a plane (world units). Generous: a reference
/// carried into a cell it doesn't border costs a lookup, one missing
/// lets a ray through the level.
const TOUCH: f64 = 1e-2;
/// Slack for clipping cells.
const EPS: f64 = 1e-7;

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

/// A convex cell: its faces, each a convex polygon, and the half-spaces
/// it was cut from (inside where `n . p - d >= 0`).
#[derive(Clone, Debug)]
struct Cell {
    faces: Vec<Vec<V>>,
    bounds: Vec<(V, f64)>,
}

impl Cell {
    fn cube(lo: V, hi: V) -> Self {
        let c = |i: usize| -> V {
            [
                if i & 1 != 0 { hi[0] } else { lo[0] },
                if i & 2 != 0 { hi[1] } else { lo[1] },
                if i & 4 != 0 { hi[2] } else { lo[2] },
            ]
        };
        let f = |is: [usize; 4]| is.iter().map(|&i| c(i)).collect::<Vec<_>>();
        let mut bounds = Vec::new();
        for a in 0..3 {
            let mut n = [0.0; 3];
            n[a] = 1.0;
            bounds.push((n, lo[a]));
            n[a] = -1.0;
            bounds.push((n, -hi[a]));
        }
        Self {
            bounds,
            faces: vec![
                f([0, 2, 6, 4]),
                f([1, 5, 7, 3]),
                f([0, 4, 5, 1]),
                f([2, 3, 7, 6]),
                f([0, 1, 3, 2]),
                f([4, 6, 7, 5]),
            ],
        }
    }

    fn is_empty(&self) -> bool {
        self.faces.len() < 4
    }

    fn vertices(&self) -> impl Iterator<Item = &V> {
        self.faces.iter().flatten()
    }

    /// The part on `n . p - d`'s front (`front`) or back.
    fn clip(&self, n: V, d: f64, front: bool) -> Self {
        let s = if front { 1.0 } else { -1.0 };
        let dist = |p: V| s * (dot(n, p) - d);
        let mut faces = Vec::new();
        let mut cut: Vec<V> = Vec::new();
        for f in &self.faces {
            let mut kept = Vec::new();
            for i in 0..f.len() {
                let (a, b) = (f[i], f[(i + 1) % f.len()]);
                let (da, db) = (dist(a), dist(b));
                if da >= -EPS {
                    kept.push(a);
                    if da <= EPS {
                        cut.push(a);
                    }
                }
                if (da > EPS && db < -EPS) || (da < -EPS && db > EPS) {
                    let t = da / (da - db);
                    let p = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
                    kept.push(p);
                    cut.push(p);
                }
            }
            if kept.len() >= 3 {
                faces.push(kept);
            }
        }
        let mut bounds = self.bounds.clone();
        bounds.push((n.map(|v| s * v), s * d));
        if faces.is_empty() {
            return Self { faces, bounds };
        }
        // The cap: the cut points in order round their centre.
        if cut.len() >= 3 {
            let c: V =
                std::array::from_fn(|k| cut.iter().map(|p| p[k]).sum::<f64>() / cut.len() as f64);
            let any = if n[0].abs() < 0.9 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            let u = cross(n, any);
            let w = cross(n, u);
            let angle = |p: &V| {
                let q = [p[0] - c[0], p[1] - c[1], p[2] - c[2]];
                dot(q, w).atan2(dot(q, u))
            };
            cut.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
            cut.dedup_by(|a, b| (0..3).all(|k| (a[k] - b[k]).abs() <= 1e-9));
            if cut.len() >= 3 {
                faces.push(cut);
            }
        }
        Self { faces, bounds }
    }

    /// Whether the convex polygon `poly` reaches the cell (within
    /// [`TOUCH`]): what is left of it after every half-space the cell was
    /// cut from.
    fn touches_polygon(&self, poly: &[V]) -> bool {
        let mut p = poly.to_vec();
        for &(n, d) in &self.bounds {
            let dist = |q: V| dot(n, q) - d + TOUCH;
            let mut kept = Vec::with_capacity(p.len() + 1);
            for i in 0..p.len() {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                let (da, db) = (dist(a), dist(b));
                if da >= 0.0 {
                    kept.push(a);
                }
                if (da >= 0.0) != (db >= 0.0) {
                    let t = da / (da - db);
                    kept.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t));
                }
            }
            if kept.is_empty() {
                return false;
            }
            p = kept;
        }
        !p.is_empty()
    }

    /// Whether `p` is in the cell: on each half-space's inside, as the
    /// engine's point walk takes a node's front at `d >= 0`.
    fn contains(&self, p: V) -> bool {
        !self.is_empty() && self.bounds.iter().all(|&(n, d)| dot(n, p) - d >= -EPS)
    }

    /// Whether the cell reaches the plane `n . p - d = 0`.
    fn touches(&self, n: V, d: f64) -> bool {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in self.vertices() {
            let v = dot(n, *p) - d;
            lo = lo.min(v);
            hi = hi.max(v);
        }
        lo <= TOUCH && hi >= -TOUCH
    }
}

/// One of the level's open leaves the piece's box reaches: the node and
/// side holding it, and every plane on its path with the side taken and
/// whether it cuts the box.
struct Slot {
    node: usize,
    front: bool,
    leaf: usize,
    path: Vec<Step>,
}

/// A plane on a slot's path: normal, distance, the side taken, and whether
/// it cuts the piece's box.
#[derive(Clone, Copy)]
struct Step {
    normal: V,
    d: f64,
    front: bool,
    cuts: bool,
}

fn plane_of(b: &Bsp, i: usize) -> Result<(V, f64)> {
    let p = b
        .planes
        .get(i)
        .ok_or(Error::Invalid("a node names no plane"))?;
    Ok((wide([p.0[0], p.0[1], p.0[2]]), f64::from(p.0[3])))
}

fn slots(level: &Bsp, lo: V, hi: V) -> Result<Vec<Slot>> {
    let mut out = Vec::new();
    let mut path = Vec::new();
    if !level.nodes.is_empty() {
        walk(level, 0, lo, hi, &mut path, &mut out, 0)?;
    }
    Ok(out)
}

fn walk(
    level: &Bsp,
    node: usize,
    lo: V,
    hi: V,
    path: &mut Vec<Step>,
    out: &mut Vec<Slot>,
    depth: usize,
) -> Result<()> {
    if depth > level.nodes.len() {
        return Err(Error::Invalid("the level's 3D tree has a cycle"));
    }
    let n = level
        .nodes
        .get(node)
        .ok_or(Error::Invalid("a 3D child names no node"))?;
    let (normal, d) = plane_of(level, usize::from(n.plane))?;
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
    for (front, child) in [(false, n.back), (true, n.front)] {
        let reaches = if front { max >= 0.0 } else { min < 0.0 };
        if !reaches {
            continue;
        }
        let cuts = min < 0.0 && max >= 0.0;
        path.push(Step { normal, d, front, cuts });
        match child {
            Child::None => {}
            Child::Leaf(l) => out.push(Slot {
                node,
                front,
                leaf: l as usize,
                path: path.clone(),
            }),
            Child::Node(k) => walk(level, k as usize, lo, hi, path, out, depth + 1)?,
        }
        path.pop();
    }
    Ok(())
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
    planes: usize,
    nodes_2d: usize,
    surfaces: usize,
    edges: usize,
    vertices: usize,
}

fn shift_flagged(v: u16, by: usize) -> u16 {
    (v & 0x8000) | ((usize::from(v & 0x7fff) + by) as u16)
}

fn shift_2d(c: Child2d, b: Base) -> Child2d {
    match c {
        Child2d::Node(n) => Child2d::Node((usize::from(n) + b.nodes_2d) as u16),
        Child2d::Surface(NO_SURFACE) => Child2d::Surface(NO_SURFACE),
        Child2d::Surface(s) => Child2d::Surface((usize::from(s) + b.surfaces) as u16),
    }
}

fn shift(v: u16, by: usize) -> u16 {
    if v == u16::MAX {
        v
    } else {
        (usize::from(v) + by) as u16
    }
}

/// Where each reference stands in the merged block, to find a leaf's run
/// already written. A leaf reads only its run (`first`, `count`), so leaves
/// with the same references share one copy, and a run may start inside the
/// tail of the block.
struct Runs {
    at: HashMap<(u16, u16), Vec<usize>>,
}

impl Runs {
    fn new(refs: &[Bsp2dRef]) -> Self {
        let mut at: HashMap<(u16, u16), Vec<usize>> = HashMap::new();
        for (i, r) in refs.iter().enumerate() {
            at.entry((r.plane, r.node)).or_default().push(i);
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
    fn place(&mut self, refs: &mut Vec<Bsp2dRef>, orders: &[Vec<Bsp2dRef>]) -> Result<u32> {
        for list in orders {
            let Some(head) = list.first() else {
                continue;
            };
            if let Some(starts) = self.at.get(&(head.plane, head.node)) {
                if let Some(&s) = starts
                    .iter()
                    .find(|&&s| refs.get(s..s + list.len()) == Some(&list[..]))
                {
                    return Ok(s as u32);
                }
            }
        }
        let overlap = |list: &[Bsp2dRef]| {
            (1..list.len().min(refs.len()) + 1)
                .rev()
                .find(|&k| refs[refs.len() - k..] == list[..k])
                .unwrap_or(0)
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
            self.at.entry((r.plane, r.node)).or_default().push(refs.len());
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
    level: &'a Bsp,
    piece: &'a Bsp,
    base: Base,
    host: usize,
    nodes: Vec<(u16, Part, Part)>,
    leaves: Vec<CutLeaf>,
    solid: bool,
    /// The point to hollow ([`Pocket`]) and the first of its six planes,
    /// relative to the piece's first; cleared once hollowed.
    pocket: Option<(V, u16)>,
}

struct CutLeaf {
    /// The host's references, narrowed to the cell ([`narrowed`]).
    carried: Vec<Bsp2dRef>,
    /// The piece leaf's own, narrowed to the cell and moved to the merged
    /// blocks.
    own: Vec<Bsp2dRef>,
    /// The piece leaf's flags.
    flags: u8,
    host_flag: u8,
}

/// Most surfaces a reference narrowed to a cell names one by one, a
/// reference each (`node` bit 15 set: a surface, as a quarter of retail's
/// references are). More keep the 2D tree.
pub const DIRECT_MAX: usize = 8;

/// The surfaces the 2D subtree `c` of `bsp` reaches ([`NO_SURFACE`] left
/// out). Bounded by the 2D node count, so a looping tree ends.
fn surfaces_2d(bsp: &Bsp, c: Child2d, out: &mut Vec<u16>) -> Result<()> {
    let mut stack = vec![c];
    let mut steps = 0usize;
    while let Some(c) = stack.pop() {
        match c {
            Child2d::Surface(NO_SURFACE) => {}
            Child2d::Surface(s) => {
                if !out.contains(&s) {
                    out.push(s);
                }
            }
            Child2d::Node(n) => {
                steps += 1;
                if steps > bsp.nodes_2d.len() {
                    return Err(Error::Invalid("a 2D tree has a cycle"));
                }
                let n = bsp
                    .nodes_2d
                    .get(usize::from(n))
                    .ok_or(Error::Invalid("a 2D child names no node"))?;
                stack.push(n.front);
                stack.push(n.back);
            }
        }
    }
    Ok(())
}

/// Surface `s` of `bsp` as a polygon (its ring, by the engine's rule).
fn polygon(bsp: &Bsp, s: u16) -> Vec<V> {
    bsp.surface_ring(usize::from(s))
        .into_iter()
        .filter_map(|v| bsp.vertices.get(v).map(|v| wide(v.point)))
        .collect()
}

/// Reference `r` of `bsp` as a leaf whose cell is `cell` needs it, pushed
/// to `out`: nothing when the cell misses its plane or every surface it
/// reaches; itself when the cell reaches all of them (or more than
/// [`DIRECT_MAX`]); else one reference straight to each surface the cell
/// reaches.
///
/// Halo 2's sphere walk (`0x001ddea0`) tests every surface a matched
/// reference reaches within the sphere, once per leaf that holds it, and
/// keeps no record of the surfaces it has tested. A reference whose 2D
/// tree spans a level leaf's whole floor, carried into every leaf of every
/// piece standing on that floor, had one radius-7.7 sphere on Timberland
/// test one floor surface 143 times (docs/tools/h1/notes/multiplayer.md,
/// "2026-12-06"). The ray matcher (`0x001dea00`) keeps a surface only when
/// the crossing point is on its polygon, and a crossing out of the cell is
/// on the cell, so the surfaces left out are ones it never keeps there.
fn narrowed(bsp: &Bsp, r: Bsp2dRef, cell: &Cell, out: &mut Vec<Bsp2dRef>) -> Result<()> {
    let (n, d) = plane_of(bsp, usize::from(r.plane & 0x7fff))?;
    if !cell.touches(n, d) {
        return Ok(());
    }
    let mut all = Vec::new();
    surfaces_2d(bsp, r.target(), &mut all)?;
    let reached: Vec<u16> = all
        .iter()
        .copied()
        .filter(|&s| cell.touches_polygon(&polygon(bsp, s)))
        .collect();
    let mut push = |r: Bsp2dRef| {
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
            push(Bsp2dRef { plane: r.plane, node: Child2d::Surface(s).raw() });
        }
    }
    Ok(())
}

impl Cut<'_> {
    /// The piece's subtree `c` over `cell`. A node whose plane leaves
    /// `cell` on one side is not copied: only that side is.
    fn walk(&mut self, c: Child, cell: &Cell, depth: usize) -> Result<Part> {
        if depth > self.piece.nodes.len() {
            return Err(Error::Invalid("a piece's 3D tree has a cycle"));
        }
        match c {
            Child::None => {
                self.solid = true;
                match self.pocket {
                    Some((p, first)) if cell.contains(p) => {
                        self.pocket = None;
                        Ok(self.hollow(first))
                    }
                    _ => Ok(Part::Solid),
                }
            }
            Child::Leaf(l) => self.leaf(l as usize, cell),
            Child::Node(n) => {
                let src = *self
                    .piece
                    .nodes
                    .get(n as usize)
                    .ok_or(Error::Invalid("a piece's 3D child names no node"))?;
                let (normal, d) = plane_of(self.piece, usize::from(src.plane))?;
                let back = cell.clip(normal, d, false);
                let front = cell.clip(normal, d, true);
                match (back.is_empty(), front.is_empty()) {
                    (false, false) => {
                        let at = self.nodes.len();
                        self.nodes.push((src.plane, Part::Solid, Part::Solid));
                        let b = self.walk(src.back, &back, depth + 1)?;
                        let f = self.walk(src.front, &front, depth + 1)?;
                        self.nodes[at] = (src.plane, b, f);
                        Ok(Part::Node(at))
                    }
                    (false, true) => self.walk(src.back, &back, depth + 1),
                    // On the plane within the clip's slack, or wholly in
                    // front: the engine takes the front at `d >= 0`.
                    _ => self.walk(src.front, cell, depth + 1),
                }
            }
        }
    }

    /// The pocket's six planes as a chain of nodes, each one's front solid,
    /// ending in an open leaf with no references ([`Pocket`]).
    fn hollow(&mut self, first: u16) -> Part {
        self.leaves.push(CutLeaf { carried: Vec::new(), own: Vec::new(), flags: 0, host_flag: 0 });
        let mut inside = Part::Leaf(self.leaves.len() - 1);
        for k in (0..6).rev() {
            self.nodes.push((first + k, inside, Part::Solid));
            inside = Part::Node(self.nodes.len() - 1);
        }
        inside
    }

    /// Piece leaf `l` reached over `cell`: its own references and the
    /// host's, each narrowed to `cell` ([`narrowed`]).
    fn leaf(&mut self, l: usize, cell: &Cell) -> Result<Part> {
        let src = *self
            .piece
            .leaves
            .get(l)
            .ok_or(Error::Invalid("a piece's leaf is missing"))?;
        let h = *self
            .level
            .leaves
            .get(self.host)
            .ok_or(Error::Invalid("a level leaf is missing"))?;
        let mut leaf =
            CutLeaf { carried: Vec::new(), own: Vec::new(), flags: src.flags, host_flag: 0 };
        if h.ref_count != 0 {
            let first = h.first_ref as usize;
            let refs = self
                .level
                .refs
                .get(first..first + usize::from(h.ref_count))
                .ok_or(Error::Invalid("a level leaf's references run past the block"))?;
            for &r in refs {
                narrowed(self.level, r, cell, &mut leaf.carried)?;
            }
            if !leaf.carried.is_empty() {
                leaf.host_flag = h.flags & 1;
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
                narrowed(self.piece, r, cell, &mut own)?;
            }
            let b = self.base;
            leaf.own = own
                .into_iter()
                .map(|r| Bsp2dRef {
                    plane: shift_flagged(r.plane, b.planes),
                    node: if r.node == u16::MAX { r.node } else { shift_2d(r.target(), b).raw() },
                })
                .collect();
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
pub fn merge(level: &mut Bsp, piece: &Bsp, material: u16) -> Result<Merged> {
    merge_materials(level, piece, |_| material, None)
}

/// Half the side of the open cube [`merge_materials`] leaves at a placed
/// object's bounding centre when the piece's solid holds it (world units).
pub const POCKET: f32 = 0.05;

/// [`merge`], keeping the piece's surface materials through `material`
/// (the caller resolves the source palette), and with `pocket`, the placed
/// object's bounding-sphere centre in the level's space.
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
pub(crate) fn merge_materials(
    level: &mut Bsp,
    piece: &Bsp,
    material: impl Fn(u16) -> u16,
    pocket: Option<[f32; 3]>,
) -> Result<Merged> {
    if piece.nodes.is_empty() || piece.surfaces.is_empty() || piece.vertices.is_empty() {
        return Ok(Merged::default());
    }
    crate::collision::check_bounds(piece)?;
    let base = Base {
        planes: level.planes.len(),
        nodes_2d: level.nodes_2d.len(),
        surfaces: level.surfaces.len(),
        edges: level.edges.len(),
        vertices: level.vertices.len(),
    };
    let gate = base.planes + piece.planes.len();
    for (what, n, max) in [
        ("plane", gate + 12, MAX_FLAGGED + 1),
        (
            "2D node",
            base.nodes_2d + piece.nodes_2d.len(),
            MAX_FLAGGED + 1,
        ),
        // 0x7fff is the 2D tree's "no surface".
        ("surface", base.surfaces + piece.surfaces.len(), MAX_FLAGGED),
        ("edge", base.edges + piece.edges.len(), MAX_INDEX + 1),
        (
            "vertex",
            base.vertices + piece.vertices.len(),
            MAX_INDEX + 1,
        ),
    ] {
        if n > max {
            return Err(too_big(what, n));
        }
    }
    let mut out = level.clone();
    out.planes.extend_from_slice(&piece.planes);
    out.nodes_2d.extend(piece.nodes_2d.iter().map(|n| Node2d {
        plane: n.plane,
        back: shift_2d(n.back, base),
        front: shift_2d(n.front, base),
    }));
    out.surfaces.extend(piece.surfaces.iter().map(|s| {
        let mut s = *s;
        s.plane = shift_flagged(s.plane, base.planes);
        s.first_edge = shift(s.first_edge, base.edges);
        s.flags &= !BREAKABLE;
        s.breakable_surface = 0xff;
        s.material = material(s.material);
        s
    }));
    out.edges.extend(piece.edges.iter().map(|e| {
        let mut e = *e;
        e.start_vertex = shift(e.start_vertex, base.vertices);
        e.end_vertex = shift(e.end_vertex, base.vertices);
        e.forward_edge = shift(e.forward_edge, base.edges);
        e.reverse_edge = shift(e.reverse_edge, base.edges);
        e.left_surface = shift(e.left_surface, base.surfaces);
        e.right_surface = shift(e.right_surface, base.surfaces);
        e
    }));
    out.vertices.extend(piece.vertices.iter().map(|v| {
        let mut v = *v;
        v.edge = v.edge.wrapping_add(base.edges as u32);
        v
    }));
    // The gate box: inside is every plane's back.
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in &piece.vertices {
        for a in 0..3 {
            lo[a] = lo[a].min(f64::from(v.point[a]));
            hi[a] = hi[a].max(f64::from(v.point[a]));
        }
    }
    let m = f64::from(BOX_MARGIN);
    let (lo, hi): (V, V) = (lo.map(|v| v - m), hi.map(|v| v + m));
    for a in 0..3 {
        let mut n = [0.0f32; 3];
        n[a] = 1.0;
        out.planes.push(Plane([n[0], n[1], n[2], hi[a] as f32]));
        n[a] = -1.0;
        out.planes.push(Plane([n[0], n[1], n[2], -lo[a] as f32]));
    }
    // The pocket's six planes after the box's, inside each one's back.
    let pocket = pocket.map(|c| {
        for a in 0..3 {
            let mut n = [0.0f32; 3];
            n[a] = 1.0;
            out.planes.push(Plane([n[0], n[1], n[2], c[a] + POCKET]));
            n[a] = -1.0;
            out.planes.push(Plane([n[0], n[1], n[2], -(c[a] - POCKET)]));
        }
        (wide(c), (piece.planes.len() + 6) as u16)
    });

    let mut merged = Merged::default();
    let mut runs = Runs::new(&out.refs);
    // Space past everything, so a level leaf's own region is a bounded cell.
    let world = {
        let (mut wlo, mut whi) = (lo, hi);
        for v in &level.vertices {
            for a in 0..3 {
                wlo[a] = wlo[a].min(f64::from(v.point[a]));
                whi[a] = whi[a].max(f64::from(v.point[a]));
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
    for slot in slots(&*level, lo, hi)? {
        let mut cell = Cell::cube(lo, hi);
        for s in slot.path.iter().filter(|s| s.cuts) {
            cell = cell.clip(s.normal, s.d, s.front);
        }
        if cell.is_empty() {
            continue;
        }
        let mut cut = Cut {
            level: &*level,
            piece,
            base,
            host: slot.leaf,
            nodes: Vec::new(),
            leaves: Vec::new(),
            solid: false,
            pocket,
        };
        let root = cut.walk(Child::Node(0), &cell, 0)?;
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
                gated.push(k);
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
            Part::Solid => Child::None,
            Part::Node(k) => Child::Node((n0 + k) as u32),
            Part::Leaf(j) => Child::Leaf((l0 + j) as u32),
        };
        for (i, &k) in gated.iter().enumerate() {
            out.nodes.push(Node3d {
                plane: (gate + k) as u16,
                back: if i + 1 < gated.len() { Child::Node((gates + i + 1) as u32) } else { child(root) },
                front: Child::Leaf(slot.leaf as u32),
            });
        }
        for &(plane, back, front) in &cut.nodes {
            out.nodes.push(Node3d {
                plane: (usize::from(plane) + base.planes) as u16,
                back: child(back),
                front: child(front),
            });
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
            let orders: Vec<Vec<Bsp2dRef>> = match (carried.is_empty(), own.is_empty()) {
                (_, true) => vec![carried.clone()],
                (true, false) => vec![own.clone()],
                (false, false) => vec![
                    carried.iter().chain(own).copied().collect(),
                    own.iter().chain(carried).copied().collect(),
                ],
            };
            let first_ref = if count == 0 { 0xffff } else { runs.place(&mut out.refs, &orders)? };
            out.leaves.push(Leaf {
                flags: leaf.flags | leaf.host_flag,
                ref_count: count,
                first_ref,
            });
            merged.stand_ins.push(slot.leaf);
        }
        let entry = if gated.is_empty() { child(root) } else { Child::Node(gates as u32) };
        let parent = &mut out.nodes[slot.node];
        if slot.front {
            parent.front = entry;
        } else {
            parent.back = entry;
        }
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
