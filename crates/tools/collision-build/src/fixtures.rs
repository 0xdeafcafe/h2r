//! Invented shapes, a seeded random source and a brute-force ray, for the
//! tests. Every polygon winds counter-clockwise seen from its open side.

use crate::Polygon;

/// A closed box, solid inside `[lo, hi]`, faces out.
pub fn cube(lo: [f32; 3], hi: [f32; 3]) -> Vec<Polygon> {
    let c = |i: usize| -> [f32; 3] {
        [
            if i & 1 != 0 { hi[0] } else { lo[0] },
            if i & 2 != 0 { hi[1] } else { lo[1] },
            if i & 4 != 0 { hi[2] } else { lo[2] },
        ]
    };
    let q = |is: [usize; 4]| Polygon::new(is.iter().map(|&i| c(i)).collect(), 0);
    vec![
        q([0, 4, 6, 2]), // -x
        q([1, 3, 7, 5]), // +x
        q([0, 1, 5, 4]), // -y
        q([2, 6, 7, 3]), // +y
        q([0, 2, 3, 1]), // -z
        q([4, 5, 7, 6]), // +z
    ]
}

/// The inside of an L-shaped room, open inside, solid outside: the
/// footprint is `[0,4]x[0,2]` and `[0,2]x[2,4]`, from `z = 0` to 3. The
/// floor and ceiling are two convex pieces each (a T-junction at
/// `(0, 2)`).
pub fn l_room() -> Vec<Polygon> {
    let h = 3.0;
    let outline: [[f32; 2]; 6] = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [2.0, 2.0], [2.0, 4.0], [0.0, 4.0]];
    let mut out = Vec::new();
    let floor_a: Vec<[f32; 2]> = vec![[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [2.0, 2.0], [0.0, 2.0]];
    let floor_b: Vec<[f32; 2]> = vec![[0.0, 2.0], [2.0, 2.0], [2.0, 4.0], [0.0, 4.0]];
    for piece in [&floor_a, &floor_b] {
        // Floor faces up (+z): counter-clockwise from above.
        out.push(Polygon::new(piece.iter().map(|p| [p[0], p[1], 0.0]).collect(), 1));
        // Ceiling faces down: the other way round.
        out.push(Polygon::new(piece.iter().rev().map(|p| [p[0], p[1], h]).collect(), 1));
    }
    for i in 0..outline.len() {
        let (p, q) = (outline[i], outline[(i + 1) % outline.len()]);
        // Inside is left of a counter-clockwise outline; this winding's
        // normal points there.
        out.push(Polygon::new(
            vec![[p[0], p[1], 0.0], [p[0], p[1], h], [q[0], q[1], h], [q[0], q[1], 0.0]],
            0,
        ));
    }
    out
}

/// A closed wedge: from `z = 0` at `x = 0` up to `z = 2` at `x = 4`,
/// `y` in `[0, 2]`.
pub fn ramp() -> Vec<Polygon> {
    let a = [0.0, 0.0, 0.0];
    let b = [4.0, 0.0, 0.0];
    let c = [4.0, 2.0, 0.0];
    let d = [0.0, 2.0, 0.0];
    let e = [4.0, 0.0, 2.0];
    let f = [4.0, 2.0, 2.0];
    vec![
        Polygon::new(vec![a, d, c, b], 0), // bottom, down
        Polygon::new(vec![a, e, f, d], 2), // slope, up and back
        Polygon::new(vec![b, c, f, e], 0), // back wall, +x
        Polygon::new(vec![a, b, e], 0),    // side, -y
        Polygon::new(vec![d, f, c], 0),    // side, +y
    ]
}

/// A two-sided square sheet at `z = 1` over `[0, 2]x[0, 2]`, in two
/// triangles and a quad.
pub fn sheet() -> Vec<Polygon> {
    vec![
        Polygon::new(vec![[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0]], 0).two_sided(),
        Polygon::new(vec![[0.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]], 0).two_sided(),
        Polygon::new(vec![[1.0, 0.0, 1.0], [2.0, 0.0, 1.0], [2.0, 2.0, 1.0], [1.0, 2.0, 1.0]], 0)
            .two_sided(),
        Polygon::new(vec![[0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 2.0, 1.0], [0.0, 2.0, 1.0]], 0)
            .two_sided(),
    ]
}

/// Cells of a box level: `CELL` apart on a grid in x and y, two layers in z.
const CELL: f32 = 5.0;

/// A level of `count` boxes from `seed`: one per cell of a grid `CELL`
/// apart (two layers), each turned about z and tilted about x by its own
/// angles and of its own size (half sizes 0.4 to 1.2, so it never leaves
/// its cell), every seventh a two-sided tilted sheet instead, on a floor
/// facing up under them all. No two polygons overlap.
pub fn boxes(seed: u64, count: usize) -> Vec<Polygon> {
    let mut rng = Rng(seed);
    let side = ((count as f64 / 2.0).sqrt().ceil() as usize).max(1);
    let mut out = Vec::new();
    for i in 0..count {
        let (x, y, z) = (i % side, (i / side) % side, i / (side * side));
        let centre = [x as f32 * CELL, y as f32 * CELL, z as f32 * CELL];
        let half = [rng.range(0.4, 1.2), rng.range(0.4, 1.2), rng.range(0.4, 1.2)];
        let (turn, tilt) = (rng.range(-3.1, 3.1), rng.range(-0.5, 0.5));
        let place = |p: [f32; 3]| -> [f32; 3] {
            let (s, c) = tilt.sin_cos();
            let p = [p[0], p[1] * c - p[2] * s, p[1] * s + p[2] * c];
            let (s, c) = turn.sin_cos();
            let p = [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]];
            [p[0] + centre[0], p[1] + centre[1], p[2] + centre[2]]
        };
        if i % 7 == 6 {
            let sheet = [[-half[0], -half[1], 0.0], [half[0], -half[1], 0.0], [half[0], half[1], 0.0], [-half[0], half[1], 0.0]];
            out.push(Polygon::new(sheet.iter().map(|&p| place(p)).collect(), 0).two_sided());
            continue;
        }
        for mut poly in cube(half.map(|h| -h), half) {
            poly.points = poly.points.iter().map(|&p| place(p)).collect();
            out.push(poly);
        }
    }
    let far = side as f32 * CELL;
    out.push(Polygon::new(
        vec![[-CELL, -CELL, -CELL / 2.0], [far, -CELL, -CELL / 2.0], [far, far, -CELL / 2.0], [-CELL, far, -CELL / 2.0]],
        0,
    ));
    out
}

/// Portal quads across a [`boxes`] level of `count`: one on each plane
/// between two columns of cells, through the first layer.
pub fn box_portals(count: usize) -> Vec<Vec<[f32; 3]>> {
    let side = ((count as f64 / 2.0).sqrt().ceil() as usize).max(1);
    let far = side as f32 * CELL;
    (1..side)
        .map(|x| {
            let at = (x as f32 - 0.5) * CELL;
            vec![[at, -CELL, -CELL / 2.0], [at, far, -CELL / 2.0], [at, far, CELL / 2.0], [at, -CELL, CELL / 2.0]]
        })
        .collect()
}

/// The two triangles of each square of a sheet of `across` by `along`
/// corners, facing up when `across` runs along x and `along` along y.
pub fn grid(across: usize, along: usize, at: impl Fn(usize, usize) -> [f32; 3]) -> Vec<Polygon> {
    let mut out = Vec::new();
    for i in 0..across - 1 {
        for j in 0..along - 1 {
            let q = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            out.push(Polygon::new(vec![q[0], q[1], q[2]], 0));
            out.push(Polygon::new(vec![q[0], q[2], q[3]], 0));
        }
    }
    out
}

/// The height of uneven ground at corner `(i, j)`: long hills, short ones
/// across them and a roughness of its own to each corner.
fn uneven(i: usize, j: usize) -> f32 {
    let (x, y) = (i as f32, j as f32);
    let rough = Rng((i * 7919 + j) as u64).range(-0.25, 0.25);
    3.0 * (x * 0.21).sin() * (y * 0.17).cos() + 1.2 * (x * 0.53 + y * 0.41).sin() + rough
}

/// A field of hills of `side` by `side` corners a unit apart, about the
/// origin. No two of its triangles share a plane.
pub fn hills(side: usize) -> Vec<Polygon> {
    let half = side as f32 / 2.0;
    grid(side, side, |i, j| [i as f32 - half, j as f32 - half, uneven(i, j)])
}

/// [`hills`] with a cliff along the middle, 14 units high: its top stands
/// two units out over its foot.
pub fn cliff(side: usize) -> Vec<Polygon> {
    let half = side as f32 / 2.0;
    grid(side, side, |i, j| {
        let (back, up) = if i > side / 2 { (3.0, 14.0) } else { (0.0, 0.0) };
        [i as f32 - half - back, j as f32 - half, uneven(i, j) + up]
    })
}

/// One round hill of `side` by `side` corners: all of it lies behind each
/// of its planes.
pub fn dome(side: usize) -> Vec<Polygon> {
    let half = (side / 2) as f32;
    grid(side, side, |i, j| {
        let (x, y) = (i as f32 - half, j as f32 - half);
        [x, y, -(x * x + y * y) / 40.0]
    })
}

/// A winding cave of `long` rings of 24 corners with rough walls, closed
/// at both ends: open inside, solid outside.
pub fn cave(long: usize) -> Vec<Polygon> {
    const ROUND: usize = 24;
    let half = long as f32 / 2.0;
    let middle = |i: usize| [i as f32 - half, 6.0 * (i as f32 * 0.12).sin(), 2.0 * (i as f32 * 0.2).sin()];
    let wall = |i: usize, a: usize| {
        let a = a % ROUND;
        let turn = std::f32::consts::TAU * a as f32 / ROUND as f32;
        let r = 4.0 + 0.5 * (i as f32 * 0.7 + a as f32).sin() + Rng((i * 131 + a) as u64).range(-0.4, 0.4);
        let m = middle(i);
        [m[0], m[1] + r * turn.cos(), m[2] + r * turn.sin()]
    };
    let mut out = grid(long, ROUND + 1, wall);
    for a in 0..ROUND {
        out.push(Polygon::new(vec![middle(0), wall(0, a), wall(0, a + 1)], 0));
        out.push(Polygon::new(vec![middle(long - 1), wall(long - 1, a + 1), wall(long - 1, a)], 0));
    }
    out
}

/// A ruin on [`hills`]: a flat stone floor in one plane, walls with a
/// doorway, two rows of round pillars, a stair and slabs over some of them.
/// Its pieces are closed and stand a little apart.
pub fn ruin() -> Vec<Polygon> {
    const GAP: f32 = 0.03;
    let mut out = hills(49);
    for p in &mut out {
        p.points.iter_mut().for_each(|c| c[2] -= 8.0);
    }
    // The floor: a slab, its top 24 by 24 flags.
    let top = 0.0;
    out.extend(cube([-12.0, -12.0, top - 0.5], [12.0, 12.0, top]).into_iter().take(5));
    for x in 0..24 {
        for y in 0..24 {
            let (x, y) = (x as f32 - 12.0, y as f32 - 12.0);
            out.push(Polygon::new(vec![[x, y, top], [x + 1.0, y, top], [x + 1.0, y + 1.0, top], [x, y + 1.0, top]], 1));
        }
    }
    let mut stand = |lo: [f32; 3], hi: [f32; 3]| out.extend(cube(lo, hi));
    let (low, high) = (top + GAP, 5.0);
    stand([-11.0, -11.0, low], [11.0, -10.0, high]);
    stand([-11.0, 10.0, low], [-1.5, 11.0, high]);
    stand([1.5, 10.0, low], [11.0, 11.0, high]);
    stand([-11.0, -9.9, low], [-10.0, 9.9, high]);
    for step in 0..8 {
        let at = step as f32;
        stand([7.0, at * 0.6 - 5.0, low + at * 0.4], [9.0, at * 0.6 - 4.45, low + at * 0.4 + 0.35]);
    }
    for (i, x) in [-6.0f32, -2.0, 2.0, 6.0].into_iter().enumerate() {
        for y in [-6.0f32, 6.0] {
            out.extend(pillar([x, y], 0.6, [low, high - GAP]));
            if i % 2 == 0 {
                let y = y + if y < 0.0 { -0.8 } else { 0.8 };
                out.extend(cube([x - 0.9, y - 1.7, high + GAP], [x + 4.9, y + 1.7, high + 0.5]));
            }
        }
    }
    out
}

/// A closed eight sided pillar about `at`.
fn pillar(at: [f32; 2], r: f32, [lo, hi]: [f32; 2]) -> Vec<Polygon> {
    let ring = |z: f32| -> Vec<[f32; 3]> {
        (0..8)
            .map(|k| {
                let turn = std::f32::consts::TAU * (k as f32 + 0.3) / 8.0;
                [at[0] + r * turn.cos(), at[1] + r * turn.sin(), z]
            })
            .collect()
    };
    let (foot, head) = (ring(lo), ring(hi));
    let mut out: Vec<Polygon> = (0..8)
        .map(|k| {
            let l = (k + 1) % 8;
            Polygon::new(vec![foot[k], foot[l], head[l], head[k]], 2)
        })
        .collect();
    out.push(Polygon::new(foot.iter().rev().copied().collect(), 2));
    out.push(Polygon::new(head, 2));
    out
}

/// A seeded generator (SplitMix64).
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `[lo, hi)`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let u = (self.next() >> 40) as f32 / (1u64 << 24) as f32;
        lo + (hi - lo) * u
    }

    pub fn point(&mut self, lo: [f32; 3], hi: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|a| self.range(lo[a], hi[a]))
    }
}

/// What a brute-force ray found.
#[derive(Debug, PartialEq)]
pub enum Brute {
    /// First hit: fraction along the segment and the polygon.
    Hit(f64, usize),
    Clear,
    /// Too near an edge, a corner or a plane to call.
    Unsure,
}

type V = [f64; 3];

fn wide(p: [f32; 3]) -> V {
    p.map(f64::from)
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// How close to an edge, corner or plane a segment may pass and still be
/// called.
pub const MARGIN: f64 = 2e-3;

/// The first polygon the segment `a`-`b` meets from its open side (or
/// either side when two-sided), as the engine's projectile test reports.
pub fn brute(polys: &[Polygon], a: [f32; 3], b: [f32; 3]) -> Brute {
    let (a, b) = (wide(a), wide(b));
    let mut best: Option<(f64, usize)> = None;
    for (i, poly) in polys.iter().enumerate() {
        let pts: Vec<V> = poly.points.iter().map(|&p| wide(p)).collect();
        let mut nv = [0.0; 3];
        for k in 0..pts.len() {
            let c = cross(pts[k], pts[(k + 1) % pts.len()]);
            nv = [nv[0] + c[0], nv[1] + c[1], nv[2] + c[2]];
        }
        let l = dot(nv, nv).sqrt();
        let n = nv.map(|c| c / l);
        let d = dot(n, pts[0]);
        let (da, db) = (dot(n, a) - d, dot(n, b) - d);
        if da.abs() < MARGIN || db.abs() < MARGIN {
            // An end on the plane: the walks' sides are a matter of
            // rounding there.
            if (da.signum() != db.signum()) || da.abs() < MARGIN && db.abs() < MARGIN {
                return Brute::Unsure;
            }
            continue;
        }
        let crosses = if poly.flags & crate::TWO_SIDED != 0 {
            (da > 0.0) != (db > 0.0)
        } else {
            da > 0.0 && db < 0.0
        };
        if !crosses {
            continue;
        }
        let t = da / (da - db);
        let p: V = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
        // Signed distance inside every edge (positive inside).
        let mut inside = f64::INFINITY;
        for k in 0..pts.len() {
            let (e0, e1) = (pts[k], pts[(k + 1) % pts.len()]);
            let e = sub(e1, e0);
            let el = dot(e, e).sqrt();
            let inward = cross(n, e).map(|c| c / el);
            inside = inside.min(dot(inward, sub(p, e0)));
        }
        if inside.abs() < MARGIN {
            return Brute::Unsure;
        }
        if inside > 0.0 && best.is_none_or(|(bt, _)| t < bt) {
            best = Some((t, i));
        }
    }
    match best {
        Some((t, i)) => Brute::Hit(t, i),
        None => Brute::Clear,
    }
}
