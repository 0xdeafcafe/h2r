//! The cells and cuts a merged copy of a solid is built from, shared by the
//! two merges of a solid into a level's collision BSP:
//! [`crate::merge`] (Studio's append, indices kept) and
//! `h1_convert::scenery_collision` (the converter's, runs shared).
//!
//! - [`Cell`]: a clipped convex polyhedron in `f64`, the region of space a
//!   level leaf or a piece of a copy stands for.
//! - [`slots`]: the open leaves of a level a box reaches, each with the
//!   planes on its path.
//! - [`narrowed`]: a leaf reference cut down to the surfaces its cell
//!   reaches. Halo 2's sphere walk (`0x001ddea0`) tests every surface a
//!   matched reference reaches once per leaf that holds it and keeps no
//!   record of those it has tested, and caps at 128 planes, so a copy leaf
//!   that carried its level leaf's whole floor tree made one search test one
//!   floor surface 143 times (docs/games/h1/notes/multiplayer.md,
//!   "2026-12-06").
//! - [`pocket_planes`]: the six planes of the open cube a copy keeps at a
//!   placed object's bounding centre. The engine finds an object's location
//!   (`0x000bf510`) by the structure leaf at that centre, and with the
//!   volume search at its bounding radius only when the leaf is solid.

use std::fmt;

use tags::collision::{Bsp, Bsp2dRef, Child, Child2d, Plane};

/// A malformed tree: what the cut found wrong, for the caller to word as its
/// own error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed(pub &'static str);

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

type Result<T> = std::result::Result<T, Malformed>;

pub type V = [f64; 3];

pub fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn wide(v: [f32; 3]) -> V {
    v.map(f64::from)
}

/// Half the side of the open cube a copy keeps at a placed object's bounding
/// centre when the piece's solid holds it (world units).
pub const POCKET: f32 = 0.05;

/// The six planes of the pocket cube round `c`, each one's back the inside,
/// in the order +x, -x, +y, -y, +z, -z.
pub fn pocket_planes(c: [f32; 3]) -> [Plane; 6] {
    std::array::from_fn(|k| {
        let a = k / 2;
        let mut n = [0.0f32; 3];
        if k % 2 == 0 {
            n[a] = 1.0;
            Plane([n[0], n[1], n[2], c[a] + POCKET])
        } else {
            n[a] = -1.0;
            Plane([n[0], n[1], n[2], -(c[a] - POCKET)])
        }
    })
}

/// The surface "none" (`0xffff` as a 2D child).
pub const NO_SURFACE: u16 = 0x7fff;
/// Surface flag bit 3: tested against the breakable-surface mask.
pub const BREAKABLE: u8 = 0x8;
/// Slack for a cell touching a plane (world units). Generous: a reference
/// carried into a cell it doesn't border costs a lookup, one missing
/// lets a ray through the level.
pub const TOUCH: f64 = 1e-2;
/// Slack for clipping cells.
pub const EPS: f64 = 1e-7;

/// A convex cell: its faces, each a convex polygon, and the half-spaces
/// it was cut from (inside where `n . p - d >= 0`).
#[derive(Clone, Debug)]
pub struct Cell {
    faces: Vec<Vec<V>>,
    bounds: Vec<(V, f64)>,
}

impl Cell {
    pub fn cube(lo: V, hi: V) -> Self {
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

    pub fn is_empty(&self) -> bool {
        self.faces.len() < 4
    }

    fn vertices(&self) -> impl Iterator<Item = &V> {
        self.faces.iter().flatten()
    }

    /// The part on `n . p - d`'s front (`front`) or back.
    pub fn clip(&self, n: V, d: f64, front: bool) -> Self {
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
    pub fn touches_polygon(&self, poly: &[V]) -> bool {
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
    pub fn contains(&self, p: V) -> bool {
        !self.is_empty() && self.bounds.iter().all(|&(n, d)| dot(n, p) - d >= -EPS)
    }

    /// Whether the cell reaches the plane `n . p - d = 0`.
    pub fn touches(&self, n: V, d: f64) -> bool {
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
pub struct Slot {
    pub node: usize,
    pub front: bool,
    pub leaf: usize,
    pub path: Vec<Step>,
}

/// A plane on a slot's path: normal, distance, the side taken, and whether
/// it cuts the piece's box.
#[derive(Clone, Copy)]
pub struct Step {
    pub normal: V,
    pub d: f64,
    pub front: bool,
    pub cuts: bool,
}

pub fn plane_of(b: &Bsp, i: usize) -> Result<(V, f64)> {
    let p = b
        .planes
        .get(i)
        .ok_or(Malformed("a node names no plane"))?;
    Ok((wide([p.0[0], p.0[1], p.0[2]]), f64::from(p.0[3])))
}

pub fn slots(level: &Bsp, lo: V, hi: V) -> Result<Vec<Slot>> {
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
        return Err(Malformed("the level's 3D tree has a cycle"));
    }
    let n = level
        .nodes
        .get(node)
        .ok_or(Malformed("a 3D child names no node"))?;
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

/// Most surfaces a reference narrowed to a cell names one by one, a
/// reference each (`node` bit 15 set: a surface, as a quarter of retail's
/// references are). More keep the 2D tree.
pub const DIRECT_MAX: usize = 8;

/// The surfaces the 2D subtree `c` of `bsp` reaches ([`NO_SURFACE`] left
/// out). Bounded by the 2D node count, so a looping tree ends.
pub fn surfaces_2d(bsp: &Bsp, c: Child2d, out: &mut Vec<u16>) -> Result<()> {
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
                    return Err(Malformed("a 2D tree has a cycle"));
                }
                let n = bsp
                    .nodes_2d
                    .get(usize::from(n))
                    .ok_or(Malformed("a 2D child names no node"))?;
                stack.push(n.front);
                stack.push(n.back);
            }
        }
    }
    Ok(())
}

/// Surface `s` of `bsp` as a polygon (its ring, by the engine's rule).
pub fn polygon(bsp: &Bsp, s: u16) -> Vec<V> {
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
/// test one floor surface 143 times (docs/games/h1/notes/multiplayer.md,
/// "2026-12-06"). The ray matcher (`0x001dea00`) keeps a surface only when
/// the crossing point is on its polygon, and a crossing out of the cell is
/// on the cell, so the surfaces left out are ones it never keeps there.
pub fn narrowed(bsp: &Bsp, r: Bsp2dRef, cell: &Cell, out: &mut Vec<Bsp2dRef>) -> Result<()> {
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
