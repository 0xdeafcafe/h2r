//! The site builder's solids: convex polyhedra made by clipping, and what
//! each part kind makes of them (`director.site`; docs/apps/studio/director.md,
//! "Sites"). Everything here is in world units, in f64, until the wire.

use forge_shapes::noise::{Stream, hash};
use serde::{Deserialize, Serialize};

use crate::director::terrain::Ground;

/// A point or a vector.
type V = [f64; 3];

/// Tolerance for which side of a plane a point is on.
const EPS: f64 = 1.0e-7;
/// Corners closer than this are one corner.
const MERGE: f64 = 1.0e-6;
/// The floor slab's top above the lowest ground under a room.
pub const FLOOR_TOP: f64 = 0.03;
/// Roof and platform slab thickness of a room and a tower.
const SLAB: f64 = 0.1;
/// A tower's parapet: height and thickness; its leg: a side.
const PARAPET_H: f64 = 0.35;
const PARAPET_T: f64 = 0.08;
const LEG: f64 = 0.2;
/// The gap a tower's parapet leaves at its south-east corner.
const GAP: f64 = 0.7;
/// The most doors a room has.
pub const MAX_DOORS: usize = 8;
/// The most faces a rock has, and the fewest.
pub const ROCK_FACES: (usize, usize) = (8, 14);
/// The least area (wu²) a rock's face keeps: a cut that would shave off
/// less leaves a sliver with no use as collision, and is not made.
const ROCK_FACE_AREA: f64 = 1.0e-3;
/// Local coordinates stay within this many wu of the site's origin.
const LOCAL: f32 = 1000.0;

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V, s: f64) -> V {
    [a[0] * s, a[1] * s, a[2] * s]
}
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
fn norm(a: V) -> V {
    let l = dot(a, a).sqrt();
    if l > 0.0 { mul(a, 1.0 / l) } else { a }
}
fn lerp(a: V, b: V, t: f64) -> V {
    add(a, mul(sub(b, a), t))
}

/// A closed convex polyhedron: faces as rings wound counter-clockwise seen
/// from outside.
#[derive(Clone, Debug)]
pub struct Poly {
    pub faces: Vec<Vec<V>>,
}

impl Poly {
    /// A box centred at `c`, turned `yaw` about z, with half sizes `half`
    /// along its own x, y and z.
    pub fn cuboid(c: V, yaw: f64, half: V) -> Poly {
        let (s, k) = yaw.sin_cos();
        let axes = [[k, s, 0.0], [-s, k, 0.0], [0.0, 0.0, 1.0]];
        let mut faces = Vec::with_capacity(6);
        for a in 0..3 {
            let (u, v) = ((a + 1) % 3, (a + 2) % 3);
            for sign in [1.0, -1.0] {
                let corner = |p: f64, q: f64| {
                    let at = add(c, mul(axes[a], sign * half[a]));
                    add(add(at, mul(axes[u], p * half[u])), mul(axes[v], q * half[v]))
                };
                let mut ring = vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
                if sign < 0.0 {
                    ring.reverse();
                }
                faces.push(ring);
            }
        }
        Poly { faces }
    }

    /// What is left on the side of the plane `n . p = d` that `n` points
    /// away from, closed with a face on the plane; `None` when nothing is.
    pub fn clip(&self, n: V, d: f64) -> Option<Poly> {
        let mut faces: Vec<Vec<V>> = Vec::new();
        let mut cut: Vec<V> = Vec::new();
        let mut flush = false;
        for f in &self.faces {
            let m = f.len();
            let mut out: Vec<V> = Vec::new();
            for i in 0..m {
                let (a, b) = (f[i], f[(i + 1) % m]);
                let (da, db) = (dot(n, a) - d, dot(n, b) - d);
                if da <= EPS {
                    out.push(a);
                    if da >= -EPS {
                        push_unique(&mut cut, a);
                    }
                }
                if (da < -EPS && db > EPS) || (da > EPS && db < -EPS) {
                    let p = lerp(a, b, da / (da - db));
                    out.push(p);
                    push_unique(&mut cut, p);
                }
            }
            let out = tidy(out);
            if out.len() >= 3 {
                if out.iter().all(|p| (dot(n, *p) - d).abs() <= EPS) {
                    flush = true;
                }
                faces.push(out);
            }
        }
        if faces.len() < 3 {
            return None;
        }
        if !flush && cut.len() >= 3 {
            faces.push(cap(cut, n));
        }
        Some(Poly { faces })
    }

    /// One `[nx, ny, nz, d]` an outward face, `n . p = d`, coplanar faces once.
    pub fn planes(&self) -> Vec<[f64; 4]> {
        let mut out: Vec<[f64; 4]> = Vec::new();
        for f in &self.faces {
            let (n, d) = plane_of(f);
            let same = |p: &[f64; 4]| dot([p[0], p[1], p[2]], n) > 1.0 - 1.0e-9 && (p[3] - d).abs() < 1.0e-6;
            if !out.iter().any(same) {
                out.push([n[0], n[1], n[2], d]);
            }
        }
        out
    }

    pub fn points(&self) -> impl Iterator<Item = V> + '_ {
        self.faces.iter().flatten().copied()
    }
}

fn push_unique(into: &mut Vec<V>, p: V) {
    if !into.iter().any(|q| dot(sub(*q, p), sub(*q, p)) < MERGE * MERGE) {
        into.push(p);
    }
}

/// A ring without repeated corners.
fn tidy(ring: Vec<V>) -> Vec<V> {
    let mut out: Vec<V> = Vec::with_capacity(ring.len());
    for p in ring {
        if out.last().is_none_or(|q| dot(sub(*q, p), sub(*q, p)) >= MERGE * MERGE) {
            out.push(p);
        }
    }
    while out.len() > 1 && dot(sub(out[0], out[out.len() - 1]), sub(out[0], out[out.len() - 1])) < MERGE * MERGE {
        out.pop();
    }
    out
}

/// The corners on a cutting plane as a ring wound counter-clockwise seen
/// from the side `n` points to.
fn cap(points: Vec<V>, n: V) -> Vec<V> {
    let c = mul(points.iter().fold([0.0; 3], |a, p| add(a, *p)), 1.0 / points.len() as f64);
    let a = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let e1 = norm(sub(a, mul(n, dot(a, n))));
    let e2 = cross(n, e1);
    let mut keyed: Vec<(f64, V)> = points
        .into_iter()
        .map(|p| {
            let r = sub(p, c);
            (dot(r, e2).atan2(dot(r, e1)), p)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    keyed.into_iter().map(|(_, p)| p).collect()
}

/// The outward unit normal of a ring and `n . p` on it (Newell's method).
pub fn plane_of(ring: &[V]) -> (V, f64) {
    let mut n = [0.0; 3];
    for i in 0..ring.len() {
        n = add(n, cross(ring[i], ring[(i + 1) % ring.len()]));
    }
    let n = norm(n);
    let c = mul(ring.iter().fold([0.0; 3], |a, p| add(a, *p)), 1.0 / ring.len() as f64);
    (n, dot(n, c))
}

/// What a solid is made of: the spec's material roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Wall,
    Floor,
    Trim,
    Rock,
}

#[derive(Clone, Debug)]
pub struct Solid {
    pub poly: Poly,
    pub role: Role,
}

/// The site's place in the world.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub at: [f64; 2],
    pub yaw: f64,
}

impl Frame {
    /// A site-local `(x, y)` in the world.
    pub fn world(&self, p: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.yaw.sin_cos();
        [self.at[0] + p[0] * c - p[1] * s, self.at[1] + p[0] * s + p[1] * c]
    }
}

/// A rectangle on the ground: centre, turn and half sizes, in the world.
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub c: [f64; 2],
    pub yaw: f64,
    pub hx: f64,
    pub hy: f64,
}

impl Rect {
    /// A point of the rectangle's own frame in the world.
    pub fn pt(&self, x: f64, y: f64) -> [f64; 2] {
        let (s, c) = self.yaw.sin_cos();
        [self.c[0] + x * c - y * s, self.c[1] + x * s + y * c]
    }

    /// The part `x0..x1` by `y0..y1` of its own frame.
    pub fn cut(&self, x0: f64, x1: f64, y0: f64, y1: f64) -> Rect {
        Rect {
            c: self.pt((x0 + x1) / 2.0, (y0 + y1) / 2.0),
            yaw: self.yaw,
            hx: (x1 - x0) / 2.0,
            hy: (y1 - y0) / 2.0,
        }
    }

    pub fn solid(&self, z0: f64, z1: f64, role: Role) -> Solid {
        Solid {
            poly: Poly::cuboid([self.c[0], self.c[1], (z0 + z1) / 2.0], self.yaw, [self.hx, self.hy, (z1 - z0) / 2.0]),
            role,
        }
    }
}

/// Where the ground is: a read of the game's, or none (every height 0).
#[derive(Clone, Copy)]
pub struct Probe<'a>(pub Option<&'a Ground>);

impl Probe<'_> {
    /// The lowest ground under `r`, over a grid of about 1 wu.
    pub fn lowest(&self, r: &Rect) -> Result<f64, String> {
        let Some(g) = self.0 else { return Ok(0.0) };
        let nu = ((2.0 * r.hx).ceil() as usize).max(1) + 1;
        let nv = ((2.0 * r.hy).ceil() as usize).max(1) + 1;
        let mut low: Option<f64> = None;
        for i in 0..nu {
            for j in 0..nv {
                let x = -r.hx + 2.0 * r.hx * i as f64 / (nu - 1) as f64;
                let y = -r.hy + 2.0 * r.hy * j as f64 / (nv - 1) as f64;
                let p = r.pt(x, y);
                if let Some(z) = g.sample(p[0] as f32, p[1] as f32) {
                    low = Some(low.map_or(f64::from(z), |l| l.min(f64::from(z))));
                }
            }
        }
        low.ok_or_else(|| "the ground read has no ground under it".to_owned())
    }

    /// The ground at a point.
    pub fn at(&self, p: [f64; 2]) -> Result<f64, String> {
        let Some(g) = self.0 else { return Ok(0.0) };
        g.sample(p[0] as f32, p[1] as f32)
            .map(f64::from)
            .ok_or_else(|| "the ground read has no ground at its centre".to_owned())
    }
}

/// What a part is built with.
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub frame: Frame,
    /// How far a base goes under the ground.
    pub sink: f64,
    pub seed: u32,
    pub probe: Probe<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    N,
    E,
    S,
    W,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Door {
    pub side: Side,
    /// Along the side, from its middle, as a part of its length.
    #[serde(default)]
    pub offset: f32,
    #[serde(default = "door_width")]
    pub width: f32,
    /// Default 0.95 wu, or the room's height less 0.1.
    #[serde(default)]
    pub height: Option<f32>,
}

fn thick() -> f32 {
    0.15
}
fn slab_thick() -> f32 {
    0.1
}
fn door_width() -> f32 {
    0.7
}
fn cover_height() -> f32 {
    0.4
}
fn room_height() -> f32 {
    1.3
}
fn yes() -> bool {
    true
}

/// A piece of a site. Sizes are wu; `at` is local to the site (x right, y
/// forward, before the site's yaw); heights are above the ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Part {
    Wall { from: [f32; 2], to: [f32; 2], height: f32, #[serde(default = "thick")] thick: f32 },
    Cover {
        at: [f32; 2],
        #[serde(default)]
        yaw_deg: f32,
        length: f32,
        #[serde(default = "cover_height")]
        height: f32,
        #[serde(default = "thick")]
        thick: f32,
    },
    Slab { at: [f32; 2], size: [f32; 2], z: f32, #[serde(default = "slab_thick")] thick: f32 },
    Room {
        at: [f32; 2],
        #[serde(default)]
        yaw_deg: f32,
        size: [f32; 2],
        #[serde(default = "room_height")]
        height: f32,
        #[serde(default = "thick")]
        wall: f32,
        #[serde(default)]
        doors: Vec<Door>,
        #[serde(default = "yes")]
        roof: bool,
        #[serde(default = "yes")]
        floor: bool,
    },
    Ramp { from: [f32; 3], to: [f32; 3], width: f32 },
    Tower { at: [f32; 2], size: [f32; 2], height: f32, #[serde(default = "yes")] legs: bool },
    Rocks { at: [f32; 2], radius: f32, count: u32, size: [f32; 2] },
}

fn num(what: &str, v: f32, lo: f32, hi: f32) -> Result<(), String> {
    if !v.is_finite() {
        return Err(format!("{what}: must be a finite number"));
    }
    if v < lo || v > hi {
        return Err(format!("{what}: {v} is outside {lo} to {hi}"));
    }
    Ok(())
}

fn pos(what: &str, p: [f32; 2]) -> Result<(), String> {
    p.iter().try_for_each(|v| num(what, *v, -LOCAL, LOCAL))
}

/// A door's span along its side, and its height, in wu.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub a: f64,
    pub b: f64,
    pub h: f64,
}

/// The doors of a room by side (n, e, s, w), sorted along each, each inside
/// its wall with 0.3 wu to spare and 0.3 wu from the next.
fn door_plan(size: [f32; 2], wall: f32, height: f32, doors: &[Door]) -> Result<[Vec<Span>; 4], String> {
    let (w, d, t) = (f64::from(size[0]), f64::from(size[1]), f64::from(wall));
    let mut by: [Vec<Span>; 4] = Default::default();
    for (i, door) in doors.iter().enumerate() {
        let name = |f: &str| format!("doors[{i}].{f}");
        num(&name("offset"), door.offset, -0.5, 0.5)?;
        num(&name("width"), door.width, 0.5, 8.0)?;
        let top = height - 0.1;
        let h = door.height.unwrap_or(top.min(0.95));
        num(&name("height"), h, 0.8, top)?;
        let (k, len, lo, hi) = match door.side {
            Side::N => (0, w, -w / 2.0, w / 2.0),
            Side::E => (1, d, -d / 2.0 + t, d / 2.0 - t),
            Side::S => (2, w, -w / 2.0, w / 2.0),
            Side::W => (3, d, -d / 2.0 + t, d / 2.0 - t),
        };
        let c = f64::from(door.offset) * len;
        let half = f64::from(door.width) / 2.0;
        if c - half < lo + 0.1 || c + half > hi - 0.1 {
            return Err(format!("doors[{i}]: does not fit inside its wall; narrow it or move its offset"));
        }
        by[k].push(Span { a: c - half, b: c + half, h: f64::from(h) });
    }
    for (k, side) in by.iter_mut().enumerate() {
        side.sort_by(|x, y| x.a.total_cmp(&y.a));
        if side.windows(2).any(|p| p[1].a < p[0].b + 0.1) {
            return Err(format!("doors: two on side {} are closer than 0.1 wu", ["n", "e", "s", "w"][k]));
        }
    }
    Ok(by)
}

impl Part {
    pub fn name(&self) -> &'static str {
        match self {
            Part::Wall { .. } => "wall",
            Part::Cover { .. } => "cover",
            Part::Slab { .. } => "slab",
            Part::Room { .. } => "room",
            Part::Ramp { .. } => "ramp",
            Part::Tower { .. } => "tower",
            Part::Rocks { .. } => "rocks",
        }
    }

    /// Why this part cannot be built, if it cannot.
    pub fn check(&self) -> Result<(), String> {
        match self {
            Part::Wall { from, to, height, thick } => {
                pos("from", *from)?;
                pos("to", *to)?;
                num("height", *height, 0.2, 12.0)?;
                num("thick", *thick, 0.1, 2.0)?;
                if (to[0] - from[0]).hypot(to[1] - from[1]) < 0.2 {
                    return Err("from and to: at least 0.2 wu apart".to_owned());
                }
            }
            Part::Cover { at, yaw_deg, length, height, thick } => {
                pos("at", *at)?;
                num("yaw_deg", *yaw_deg, -3600.0, 3600.0)?;
                num("length", *length, 0.5, 8.0)?;
                num("height", *height, 0.25, 1.6)?;
                num("thick", *thick, 0.1, 2.0)?;
            }
            Part::Slab { at, size, z, thick } => {
                pos("at", *at)?;
                size.iter().try_for_each(|v| num("size", *v, 0.5, 40.0))?;
                num("z", *z, 0.0, 30.0)?;
                num("thick", *thick, 0.05, 2.0)?;
            }
            Part::Room { at, yaw_deg, size, height, wall, doors, .. } => {
                pos("at", *at)?;
                num("yaw_deg", *yaw_deg, -3600.0, 3600.0)?;
                size.iter().try_for_each(|v| num("size", *v, 2.0, 40.0))?;
                num("height", *height, 1.0, 8.0)?;
                num("wall", *wall, 0.1, 2.0)?;
                if *wall > size[0].min(size[1]) / 4.0 {
                    return Err("wall: at most a quarter of the room's smaller side".to_owned());
                }
                if doors.len() > MAX_DOORS {
                    return Err(format!("doors: {} is over the most a room has, {MAX_DOORS}", doors.len()));
                }
                door_plan(*size, *wall, *height, doors)?;
            }
            Part::Ramp { from, to, width } => {
                from.iter().chain(to).try_for_each(|v| num("from and to", *v, -LOCAL, LOCAL))?;
                num("from z", from[2], -5.0, 30.0)?;
                num("to z", to[2], -5.0, 30.0)?;
                num("width", *width, 0.6, 10.0)?;
                let run = (to[0] - from[0]).hypot(to[1] - from[1]);
                if !(0.5..=80.0).contains(&run) {
                    return Err(format!("from and to: {run} wu apart in x and y, outside 0.5 to 80"));
                }
            }
            Part::Tower { at, size, height, .. } => {
                pos("at", *at)?;
                size.iter().try_for_each(|v| num("size", *v, 1.2, 20.0))?;
                num("height", *height, 1.0, 14.0)?;
            }
            Part::Rocks { at, radius, count, size } => {
                pos("at", *at)?;
                num("radius", *radius, 1.0, 40.0)?;
                if !(1..=24).contains(count) {
                    return Err(format!("count: {count} is outside 1 to 24"));
                }
                size.iter().try_for_each(|v| num("size", *v, 0.2, 6.0))?;
                if size[0] > size[1] {
                    return Err("size: [min, max] with min at most max".to_owned());
                }
            }
        }
        Ok(())
    }
}

fn f(v: f32) -> f64 {
    f64::from(v)
}

/// The solids of part `ix`, grounded by `ctx`.
pub fn solids(part: &Part, ix: usize, ctx: &Ctx<'_>) -> Result<Vec<Solid>, String> {
    let sink = ctx.sink;
    let fr = ctx.frame;
    let mut out = Vec::new();
    match part {
        Part::Wall { from, to, height, thick } => {
            let a = fr.world([f(from[0]), f(from[1])]);
            let b = fr.world([f(to[0]), f(to[1])]);
            let r = Rect {
                c: [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
                yaw: (b[1] - a[1]).atan2(b[0] - a[0]),
                hx: (b[0] - a[0]).hypot(b[1] - a[1]) / 2.0,
                hy: f(*thick) / 2.0,
            };
            let g = ctx.probe.lowest(&r)?;
            out.push(r.solid(g - sink, g + f(*height), Role::Wall));
        }
        Part::Cover { at, yaw_deg, length, height, thick } => {
            let r = Rect {
                c: fr.world([f(at[0]), f(at[1])]),
                yaw: fr.yaw + f(*yaw_deg).to_radians(),
                hx: f(*length) / 2.0,
                hy: f(*thick) / 2.0,
            };
            let g = ctx.probe.lowest(&r)?;
            out.push(r.solid(g - sink, g + f(*height), Role::Wall));
        }
        Part::Slab { at, size, z, thick } => {
            let r = Rect { c: fr.world([f(at[0]), f(at[1])]), yaw: fr.yaw, hx: f(size[0]) / 2.0, hy: f(size[1]) / 2.0 };
            let top = ctx.probe.at(r.c)? + f(*z);
            out.push(r.solid(top - f(*thick), top, Role::Floor));
        }
        Part::Room { at, yaw_deg, size, height, wall, doors, roof, floor } => {
            room(ctx, [f(at[0]), f(at[1])], f(*yaw_deg), *size, *height, *wall, doors, *roof, *floor, &mut out)?;
        }
        Part::Ramp { from, to, width } => ramp(ctx, *from, *to, *width, &mut out)?,
        Part::Tower { at, size, height, legs } => tower(ctx, [f(at[0]), f(at[1])], *size, *height, *legs, &mut out)?,
        Part::Rocks { at, radius, count, size } => {
            rocks(ctx, ix, [f(at[0]), f(at[1])], f(*radius), *count, [f(size[0]), f(size[1])], &mut out)?;
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn room(
    ctx: &Ctx<'_>,
    at: [f64; 2],
    yaw_deg: f64,
    size: [f32; 2],
    height: f32,
    wall: f32,
    doors: &[Door],
    roof: bool,
    floor: bool,
    out: &mut Vec<Solid>,
) -> Result<(), String> {
    let (w, d, t, top) = (f(size[0]), f(size[1]), f(wall), f(height));
    let outer = Rect { c: ctx.frame.world(at), yaw: ctx.frame.yaw + yaw_deg.to_radians(), hx: w / 2.0, hy: d / 2.0 };
    let g = ctx.probe.lowest(&outer)?;
    let (z0, z1) = (g - ctx.sink, g + top);
    let plan = door_plan(size, wall, height, doors)?;
    if floor {
        out.push(outer.solid(z0, g + FLOOR_TOP, Role::Floor));
    }
    // Each side: its run along the wall, and the piece `a..b` of it as a
    // rectangle (n, e, s, w).
    let piece = |k: usize, a: f64, b: f64| match k {
        0 => outer.cut(a, b, d / 2.0 - t, d / 2.0),
        1 => outer.cut(w / 2.0 - t, w / 2.0, a, b),
        2 => outer.cut(a, b, -d / 2.0, -d / 2.0 + t),
        _ => outer.cut(-w / 2.0, -w / 2.0 + t, a, b),
    };
    let runs = [(-w / 2.0, w / 2.0), (-d / 2.0 + t, d / 2.0 - t), (-w / 2.0, w / 2.0), (-d / 2.0 + t, d / 2.0 - t)];
    for (k, (lo, hi)) in runs.iter().enumerate() {
        let mut cursor = *lo;
        for span in &plan[k] {
            if span.a - cursor > 0.05 {
                out.push(piece(k, cursor, span.a).solid(z0, z1, Role::Wall));
            }
            out.push(piece(k, span.a, span.b).solid(g + span.h, z1, Role::Trim));
            cursor = span.b;
        }
        if hi - cursor > 0.05 {
            out.push(piece(k, cursor, *hi).solid(z0, z1, Role::Wall));
        }
    }
    if roof {
        out.push(outer.solid(z1, z1 + SLAB, Role::Floor));
    }
    Ok(())
}

fn ramp(ctx: &Ctx<'_>, from: [f32; 3], to: [f32; 3], width: f32, out: &mut Vec<Solid>) -> Result<(), String> {
    let a = ctx.frame.world([f(from[0]), f(from[1])]);
    let b = ctx.frame.world([f(to[0]), f(to[1])]);
    let run = (b[0] - a[0]).hypot(b[1] - a[1]);
    let yaw = (b[1] - a[1]).atan2(b[0] - a[0]);
    let r = Rect { c: [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], yaw, hx: run / 2.0, hy: f(width) / 2.0 };
    let g = ctx.probe.lowest(&r)?;
    let base = ctx.probe.at(a)?;
    let (zf, zt) = (base + f(from[2]), base + f(to[2]));
    let bottom = g - ctx.sink;
    if zf.min(zt) < bottom + 0.05 {
        return Err("its low end is not 0.05 wu above where its base sinks; raise its z".to_owned());
    }
    let top = zf.max(zt) + 0.3;
    let block = r.solid(bottom, top, Role::Floor).poly;
    // The slope's plane: z = zf + (zt - zf) * s / run along the ramp.
    let slope = (zt - zf) / run;
    let (ux, uy) = (yaw.cos(), yaw.sin());
    let n = norm([-slope * ux, -slope * uy, 1.0]);
    let d = dot(n, [a[0], a[1], zf]);
    let poly = block.clip(n, d).ok_or_else(|| "the slope leaves nothing of the ramp".to_owned())?;
    out.push(Solid { poly, role: Role::Floor });
    Ok(())
}

fn tower(ctx: &Ctx<'_>, at: [f64; 2], size: [f32; 2], height: f32, legs: bool, out: &mut Vec<Solid>) -> Result<(), String> {
    let (w, d, top) = (f(size[0]), f(size[1]), f(height));
    let r = Rect { c: ctx.frame.world(at), yaw: ctx.frame.yaw, hx: w / 2.0, hy: d / 2.0 };
    let g = ctx.probe.lowest(&r)?;
    let (z0, deck) = (g - ctx.sink, g + top);
    out.push(r.solid(deck - SLAB, deck, Role::Floor));
    if legs {
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let (x, y) = (sx * (w / 2.0 - LEG / 2.0), sy * (d / 2.0 - LEG / 2.0));
            out.push(r.cut(x - LEG / 2.0, x + LEG / 2.0, y - LEG / 2.0, y + LEG / 2.0).solid(z0, deck - SLAB, Role::Trim));
        }
    } else {
        out.push(r.solid(z0, deck - SLAB, Role::Trim));
    }
    // The parapet: north and west whole, south and east stopping short of
    // the south-east corner, which is the way up.
    let (t, rim) = (PARAPET_T, deck + PARAPET_H);
    let (x0, x1, y0, y1) = (-w / 2.0, w / 2.0, -d / 2.0, d / 2.0);
    for (a, b, c, e) in [
        (x0, x1, y1 - t, y1),
        (x0, x0 + t, y0, y1 - t),
        (x0 + t, x1 - GAP, y0, y0 + t),
        (x1 - t, x1, y0 + GAP, y1 - t),
    ] {
        out.push(r.cut(a, b, c, e).solid(deck, rim, Role::Trim));
    }
    Ok(())
}

fn rocks(ctx: &Ctx<'_>, ix: usize, at: [f64; 2], radius: f64, count: u32, size: [f64; 2], out: &mut Vec<Solid>) -> Result<(), String> {
    let centre = ctx.frame.world(at);
    for k in 0..count {
        let mut st = Stream::new(hash(ctx.seed, ix as i32, k as i32, 0x726b));
        let mut u = |lo: f64, hi: f64| lo + (hi - lo) * f64::from(st.unit());
        let reach = radius * u(0.0, 1.0).sqrt();
        let a = u(0.0, std::f64::consts::TAU);
        let p = [centre[0] + reach * a.cos(), centre[1] + reach * a.sin()];
        let s = u(size[0], size[1]);
        let (hx, hy, h) = (s * 0.5 * u(0.7, 1.2), s * 0.5 * u(0.7, 1.2), s * u(0.5, 1.0));
        let yaw = u(0.0, std::f64::consts::TAU);
        let sunk = u(0.2, 0.4);
        let rect = Rect { c: p, yaw, hx, hy };
        let g = ctx.probe.lowest(&rect).map_err(|e| format!("rock {k}: {e}"))?;
        let mid = [p[0], p[1], g - sunk * h + h / 2.0];
        let mut poly = Poly::cuboid(mid, yaw, [hx, hy, h / 2.0]);
        let (sy, cy) = yaw.sin_cos();
        let axes = [[cy, sy, 0.0], [-sy, cy, 0.0], [0.0, 0.0, 1.0]];
        let half = [hx, hy, h / 2.0];
        let target = ROCK_FACES.0 + (u(0.0, 1.0) * (ROCK_FACES.1 - ROCK_FACES.0 + 1) as f64) as usize;
        let target = target.min(ROCK_FACES.1);
        let cut_by = |poly: &mut Poly, local: V, depth: f64| {
            let l = norm(local);
            let n = norm(add(add(mul(axes[0], l[0]), mul(axes[1], l[1])), mul(axes[2], l[2])));
            let support: f64 = (0..3).map(|i| l[i].abs() * half[i]).sum();
            if let Some(q) = poly.clip(n, dot(n, mid) + support * depth)
                && q.faces.len() <= ROCK_FACES.1
                && q.faces.iter().all(|f| area(f) >= ROCK_FACE_AREA)
            {
                *poly = q;
            }
        };
        for _ in 0..60 {
            if poly.faces.len() >= target {
                break;
            }
            let local = [u(0.35, 1.0) * sign(u(-1.0, 1.0)), u(0.35, 1.0) * sign(u(-1.0, 1.0)), u(0.35, 1.0)];
            cut_by(&mut poly, local, u(0.55, 0.9));
        }
        for corner in 0..4 {
            if poly.faces.len() >= ROCK_FACES.0 {
                break;
            }
            let c = |bit: usize, half: f64| if corner >> bit & 1 == 1 { half } else { -half };
            cut_by(&mut poly, [c(0, hx), c(1, hy), h / 2.0], 0.8);
        }
        out.push(Solid { poly, role: Role::Rock });
    }
    Ok(())
}

/// A planar ring's area (Newell).
fn area(ring: &[V]) -> f64 {
    let n = (0..ring.len()).fold([0.0; 3], |s, i| add(s, cross(ring[i], ring[(i + 1) % ring.len()])));
    dot(n, n).sqrt() / 2.0
}

fn sign(v: f64) -> f64 {
    if v < 0.0 { -1.0 } else { 1.0 }
}
