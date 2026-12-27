//! Faces to fragments (docs/tools/building-kit/building-pieces.md, "Cutting"): the
//! level's triangles joined over their shared edges, not across a valley,
//! a material change or a room opening; then flights of steps joined, the
//! back of a niche joined to its wall, and patches too small to use joined
//! to the neighbour they share the most edge with.
//!
//! An object built into the level is the artists' own piece and stays
//! whole.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::geom::{self, EMPTY, Vec2, Vec3, cross, dot, length, scale, sub};
use crate::pieces::Skipped;
use crate::structure::{MaterialKind, Part, Structure};

/// The measures the cut goes by, in world units (about 3 m each).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Settings {
    /// Two faces folding into a valley are one surface while the cosine
    /// between their normals is at least this (about 35 degrees). A ridge
    /// never cuts.
    pub crease_cos: f32,
    /// A patch under this area...
    pub min_area: f32,
    /// ...or no longer than this joins a neighbour.
    pub min_span: f32,
    /// A patch sharing this much of its rim with one wall is that wall's
    /// (the back of a niche).
    pub enclosed: f32,
    /// A step's rise, lowest and highest.
    pub step_rise: [f32; 2],
    /// A step's largest area; more is a landing.
    pub step_area: f32,
    /// How many steps make a flight.
    pub steps: usize,
    /// Rock and ground longer than this is terrain, not a piece.
    pub max_ground: f32,
    /// How far off a doorway's polygon an edge may lie and be the
    /// doorway's.
    pub on_opening: f32,
    /// How far a point of an edge may lie off a straight line and the edge
    /// still count as straight there.
    pub straight: f32,
    /// The rim is split in two edges where it turns at least this much (a
    /// cosine, about 40 degrees)...
    pub corner_cos: f32,
    /// ...judged over this much of it on both sides, so a broken edge stays
    /// one edge. With less than that to judge by, it must turn 60 degrees.
    pub corner_look: f32,
    /// Corners stand at least this far apart.
    pub corner_run: f32,
    /// Shorter edges are not measured.
    pub min_edge: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            crease_cos: 0.82,
            min_area: 0.35,
            min_span: 0.6,
            enclosed: 0.7,
            step_rise: [0.04, 0.45],
            step_area: 6.0,
            steps: 3,
            max_ground: 16.0,
            on_opening: 0.12,
            straight: 0.15,
            corner_cos: 0.77,
            corner_look: 1.0,
            corner_run: 0.4,
            min_edge: 0.3,
        }
    }
}

/// A triangle, its corners counter-clockwise seen from the side it shows.
#[derive(Clone, Debug)]
pub(crate) struct Tri {
    pub v: [u32; 3],
    pub uv: [Vec2; 3],
    pub normal: Vec3,
    pub area: f32,
    /// The face of the structure it is.
    pub source: u32,
    /// Which corner of that face each of `v` is.
    pub order: [usize; 3],
    pub material: u16,
    pub kind: MaterialKind,
    pub part: Part,
    /// The edge from each corner to the next, into [`Soup::edges`].
    pub edges: [u32; 3],
}

/// An edge and the triangles on it.
#[derive(Clone, Debug)]
pub(crate) struct Shared {
    pub ends: [u32; 2],
    pub length: f32,
    first: u32,
    count: u32,
}

/// The level's triangles, corners welded by exact position (as
/// `mesh_edit::seal` welds them, across rooms).
pub(crate) struct Soup {
    pub positions: Vec<Vec3>,
    pub tris: Vec<Tri>,
    pub edges: Vec<Shared>,
    on: Vec<u32>,
}

impl Soup {
    /// The triangles of `structure` that are drawn, solid and not flat.
    /// Every face's material must be one of the structure's.
    pub fn new(structure: &Structure, skipped: &mut Skipped) -> Soup {
        let mut welded: BTreeMap<[u32; 3], u32> = BTreeMap::new();
        let mut positions: Vec<Vec3> = Vec::new();
        let mut tris = Vec::with_capacity(structure.faces.len());
        for (i, face) in structure.faces.iter().enumerate() {
            let kind = structure.materials[usize::from(face.material)].kind;
            if kind == MaterialKind::Clear {
                skipped.clear += 1;
                continue;
            }
            if kind == MaterialKind::Dressing {
                skipped.dressing += 1;
                continue;
            }
            let p = face.corners.map(|c| c.position);
            let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            let twice = length(n);
            if !twice.is_finite() || !(twice > 1e-8) {
                skipped.flat += 1;
                continue;
            }
            let shown = face
                .corners
                .iter()
                .fold([0.0; 3], |a, c| geom::add(a, c.normal));
            let back = dot(n, shown) < 0.0;
            let (order, sign) = if back {
                ([0, 2, 1], -1.0)
            } else {
                ([0, 1, 2], 1.0)
            };
            let v = order.map(|k| {
                // +0.0 and -0.0 are one place.
                let key = p[k].map(|x| if x == 0.0 { 0 } else { x.to_bits() });
                *welded.entry(key).or_insert_with(|| {
                    positions.push(p[k]);
                    positions.len() as u32 - 1
                })
            });
            tris.push(Tri {
                v,
                uv: order.map(|k| face.corners[k].uv),
                normal: scale(n, sign / twice),
                area: 0.5 * twice,
                source: i as u32,
                order,
                material: face.material,
                kind,
                part: face.part,
                edges: [0; 3],
            });
        }
        let mut rows: Vec<(u32, u32, u32, u8)> = Vec::with_capacity(3 * tris.len());
        for (t, tri) in tris.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (tri.v[k], tri.v[(k + 1) % 3]);
                rows.push((a.min(b), a.max(b), t as u32, k as u8));
            }
        }
        rows.sort_unstable();
        let mut edges: Vec<Shared> = Vec::new();
        let mut on = Vec::with_capacity(rows.len());
        for (a, b, t, k) in rows {
            if edges.last().is_none_or(|e| e.ends != [a, b]) {
                let length = length(sub(positions[b as usize], positions[a as usize]));
                edges.push(Shared {
                    ends: [a, b],
                    length,
                    first: on.len() as u32,
                    count: 0,
                });
            }
            let e = edges.len() - 1;
            edges[e].count += 1;
            on.push(t);
            tris[t as usize].edges[usize::from(k)] = e as u32;
        }
        Soup {
            positions,
            tris,
            edges,
            on,
        }
    }

    /// The triangles on an edge, in order.
    pub fn on(&self, edge: u32) -> &[u32] {
        let e = &self.edges[edge as usize];
        &self.on[e.first as usize..(e.first + e.count) as usize]
    }

    /// Whether going from `f` to `g` over an edge folds into a valley: the
    /// corner of `g` off the edge stands in front of `f`.
    pub fn valley(&self, f: u32, g: u32) -> bool {
        let (f, g) = (&self.tris[f as usize], &self.tris[g as usize]);
        let on = self.positions[f.v[0] as usize];
        g.v.iter()
            .filter(|v| !f.v.contains(v))
            .any(|&v| dot(f.normal, sub(self.positions[v as usize], on)) > 0.0)
    }
}

/// Sets of triangles, each named by its lowest.
pub(crate) struct Sets(Vec<u32>);

impl Sets {
    pub fn new(n: usize) -> Sets {
        Sets((0..n as u32).collect())
    }

    pub fn of(&mut self, mut x: u32) -> u32 {
        while self.0[x as usize] != x {
            let up = self.0[self.0[x as usize] as usize];
            self.0[x as usize] = up;
            x = up;
        }
        x
    }

    /// The joined set's name.
    pub fn join(&mut self, a: u32, b: u32) -> u32 {
        let (a, b) = (self.of(a), self.of(b));
        let (keep, gone) = (a.min(b), a.max(b));
        self.0[gone as usize] = keep;
        keep
    }
}

/// How a set of triangles measures up.
#[derive(Copy, Clone, Debug)]
struct Shape {
    area: f32,
    up: f32,
    side: f32,
    natural: f32,
    bounds: [Vec3; 2],
}

impl Shape {
    const NONE: Shape = Shape {
        area: 0.0,
        up: 0.0,
        side: 0.0,
        natural: 0.0,
        bounds: EMPTY,
    };

    fn take(&mut self, other: &Shape) {
        self.area += other.area;
        self.up += other.up;
        self.side += other.side;
        self.natural += other.natural;
        geom::grow(&mut self.bounds, other.bounds[0]);
        geom::grow(&mut self.bounds, other.bounds[1]);
    }

    fn is_natural(&self) -> bool {
        self.natural > 0.5 * self.area
    }

    fn is_side(&self) -> bool {
        self.side > 0.5 * self.area
    }

    fn is_small(&self, s: &Settings) -> bool {
        let size = geom::extent(&self.bounds);
        self.area < s.min_area || length(size) < s.min_span
    }
}

/// The level cut up.
pub(crate) struct Cut {
    /// Per triangle, its fragment: fragments are numbered in the order of
    /// their first triangles.
    pub owner: Vec<u32>,
    pub count: usize,
    /// Per triangle: part of a flight of steps.
    pub step: Vec<bool>,
    /// Per triangle: part of a glowing strip.
    pub strip: Vec<bool>,
    pub joined: Joined,
    pub tees: Tees,
}

/// Patches joined back to a neighbour after the cut.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Joined {
    /// Steps to their flights.
    pub steps: usize,
    /// Backs of niches to their walls.
    pub niches: usize,
    /// Patches too small to use.
    pub small: usize,
}

/// T-junctions: where one face's edge runs along part of another's without
/// the same corners. The level is whole there and its triangles do not say
/// so.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize)]
pub struct Tees {
    /// Edges of rooms with one face on them. Without any there can be no
    /// T-junction: every corner of the level is shared.
    pub single: usize,
    /// Pairs of edges.
    pub edges: usize,
    pub length: f32,
    /// Pairs of fragments that only a T-junction cuts apart: no valley, no
    /// change of material and no room opening between them.
    pub cuts: usize,
    pub cut_length: f32,
}

pub(crate) fn cut(soup: &Soup, s: &Settings) -> Cut {
    let n = soup.tris.len();
    let mut sets = Sets::new(n);
    let mut objects: BTreeMap<u32, u32> = BTreeMap::new();
    for (t, tri) in soup.tris.iter().enumerate() {
        if let Part::Object(o) = tri.part {
            let first = *objects.entry(o).or_insert(t as u32);
            sets.join(first, t as u32);
        }
    }
    for e in 0..soup.edges.len() as u32 {
        let on = soup.on(e);
        for (i, &f) in on.iter().enumerate() {
            for &g in &on[i + 1..] {
                if surface(soup, on, f, g, s) {
                    sets.join(f, g);
                }
            }
        }
    }
    let strip = strips(soup);
    let (step, steps) = flights(soup, &mut sets, s);
    let joined = Joined {
        steps,
        niches: niches(soup, &mut sets, s),
        small: patches(soup, &mut sets, s),
    };

    let mut number: BTreeMap<u32, u32> = BTreeMap::new();
    let owner: Vec<u32> = (0..n as u32)
        .map(|t| {
            let next = number.len() as u32;
            *number.entry(sets.of(t)).or_insert(next)
        })
        .collect();
    let tees = tees(soup, &owner, s);
    Cut {
        owner,
        joined,
        tees,
        count: number.len(),
        step,
        strip,
    }
}

/// Whether two triangles on one edge are one surface.
fn surface(soup: &Soup, on: &[u32], f: u32, g: u32, s: &Settings) -> bool {
    let (a, b) = (&soup.tris[f as usize], &soup.tris[g as usize]);
    if a.part != b.part || a.material != b.material {
        return false;
    }
    if dot(a.normal, b.normal) >= s.crease_cos {
        return true;
    }
    // Three or more faces on an edge say nothing of which two are one
    // surface, so there only a smooth pair joins.
    let same = on
        .iter()
        .filter(|&&t| soup.tris[t as usize].part == a.part)
        .count();
    same == 2 && !soup.valley(f, g)
}

fn shapes(soup: &Soup, sets: &mut Sets) -> Vec<Shape> {
    let mut out = vec![Shape::NONE; soup.tris.len()];
    for (t, tri) in soup.tris.iter().enumerate() {
        let mut bounds = EMPTY;
        for v in tri.v {
            geom::grow(&mut bounds, soup.positions[v as usize]);
        }
        let part = |is: bool| if is { tri.area } else { 0.0 };
        out[sets.of(t as u32) as usize].take(&Shape {
            area: tri.area,
            up: part(tri.normal[2] > 0.5),
            side: part(tri.normal[2].abs() <= 0.5),
            natural: part(tri.kind == MaterialKind::Natural),
            bounds,
        });
    }
    out
}

/// Glowing patches long for their width: strips, which no building uses.
/// A lamp's face is about as wide as it is long.
fn strips(soup: &Soup) -> Vec<bool> {
    let glows = |t: u32| soup.tris[t as usize].kind == MaterialKind::Light;
    let mut sets = Sets::new(soup.tris.len());
    for e in 0..soup.edges.len() as u32 {
        let lit: Vec<u32> = soup.on(e).iter().copied().filter(|&t| glows(t)).collect();
        for pair in lit.windows(2) {
            sets.join(pair[0], pair[1]);
        }
    }
    let shapes = shapes(soup, &mut sets);
    (0..soup.tris.len() as u32)
        .map(|t| {
            let shape = &shapes[sets.of(t) as usize];
            let long = length(geom::extent(&shape.bounds));
            glows(t) && long >= 1.5 && long * long >= 6.0 * shape.area
        })
        .collect()
}

/// Joins each flight of steps, cut to single steps by the valleys between
/// them. Says which triangles are in one, and how many steps joined.
fn flights(soup: &Soup, sets: &mut Sets, s: &Settings) -> (Vec<bool>, usize) {
    let shapes = shapes(soup, sets);
    let is_step = |r: u32| {
        let (shape, tri) = (&shapes[r as usize], &soup.tris[r as usize]);
        matches!(tri.part, Part::Room(_))
            && shape.area <= s.step_area
            && geom::extent(&shape.bounds)[2] <= s.step_rise[1]
            && shape.up >= 0.3 * shape.area
            && shape.side >= 0.08 * shape.area
    };
    let mut flights = Sets::new(soup.tris.len());
    let mut steps: BTreeSet<u32> = BTreeSet::new();
    for e in 0..soup.edges.len() as u32 {
        let on: Vec<u32> = soup.on(e).iter().map(|&t| sets.of(t)).collect();
        for (i, &f) in on.iter().enumerate() {
            for &g in &on[i + 1..] {
                if f == g
                    || soup.tris[f as usize].part != soup.tris[g as usize].part
                    || !is_step(f)
                    || !is_step(g)
                {
                    continue;
                }
                let rise =
                    (shapes[f as usize].bounds[1][2] - shapes[g as usize].bounds[1][2]).abs();
                if (s.step_rise[0]..=s.step_rise[1]).contains(&rise) {
                    flights.join(f, g);
                    steps.extend([f, g]);
                }
            }
        }
    }
    let mut found: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &r in &steps {
        found.entry(flights.of(r)).or_default().push(r);
    }
    let mut whole: BTreeSet<u32> = BTreeSet::new();
    let mut joined = 0;
    for flight in found.values().filter(|f| f.len() >= s.steps) {
        let mut name = flight[0];
        for &r in flight {
            name = sets.join(name, r);
        }
        whole.insert(name);
        joined += flight.len() - 1;
    }
    let step = (0..soup.tris.len() as u32)
        .map(|t| whole.contains(&sets.of(t)))
        .collect();
    (step, joined)
}

/// Per set, the sets of the same room it touches and how much edge they
/// share; and the length of its whole rim.
fn neighbours(soup: &Soup, sets: &mut Sets) -> (Vec<BTreeMap<u32, f32>>, Vec<f32>) {
    let n = soup.tris.len();
    let (mut near, mut rim) = (vec![BTreeMap::new(); n], vec![0.0; n]);
    for (e, edge) in soup.edges.iter().enumerate() {
        let on = soup.on(e as u32);
        let roots: BTreeSet<u32> = on.iter().map(|&t| sets.of(t)).collect();
        if roots.len() == 1 && on.len() > 1 {
            continue;
        }
        for &r in &roots {
            rim[r as usize] += edge.length;
            for &o in &roots {
                if o != r && soup.tris[o as usize].part == soup.tris[r as usize].part {
                    *near[r as usize].entry(o).or_insert(0.0) += edge.length;
                }
            }
        }
    }
    (near, rim)
}

/// Joins an upright patch to the wall that surrounds it, and counts them.
fn niches(soup: &Soup, sets: &mut Sets, s: &Settings) -> usize {
    let mut joined = 0;
    let shapes = shapes(soup, sets);
    let (near, rim) = neighbours(soup, sets);
    for (r, near) in near.iter().enumerate() {
        let me = &shapes[r];
        if !(me.area > 0.0) || !me.is_side() {
            continue;
        }
        let wall = near.iter().find(|&(&o, &shared)| {
            let o = &shapes[o as usize];
            shared >= s.enclosed * rim[r]
                && o.area > me.area
                && o.is_side()
                && o.is_natural() == me.is_natural()
        });
        if let Some((&o, _)) = wall {
            sets.join(r as u32, o);
            joined += 1;
        }
    }
    joined
}

/// Joins every patch too small to use, the smallest first, to the
/// neighbour of its own room it shares the most edge with: stone to stone
/// before stone to rock. Counts them.
fn patches(soup: &Soup, sets: &mut Sets, s: &Settings) -> usize {
    let mut joined = 0;
    let mut shapes = shapes(soup, sets);
    let (mut near, _) = neighbours(soup, sets);
    let mut queue: BTreeSet<(u32, u32)> = shapes
        .iter()
        .enumerate()
        .filter(|(_, shape)| shape.area > 0.0 && shape.is_small(s))
        .map(|(r, shape)| (shape.area.to_bits(), r as u32))
        .collect();
    while let Some((bits, r)) = queue.pop_first() {
        if sets.of(r) != r || shapes[r as usize].area.to_bits() != bits {
            continue;
        }
        let natural = shapes[r as usize].is_natural();
        let best = near[r as usize]
            .iter()
            .map(|(&o, &shared)| (shapes[o as usize].is_natural() == natural, shared, o))
            .max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(b.2.cmp(&a.2)));
        let Some((_, _, o)) = best else { continue };
        joined += 1;
        let keep = sets.join(r, o);
        let gone = if keep == r { o } else { r };
        let shape = shapes[gone as usize];
        shapes[keep as usize].take(&shape);
        for (k, shared) in std::mem::take(&mut near[gone as usize]) {
            near[k as usize].remove(&gone);
            if k != keep {
                *near[k as usize].entry(keep).or_insert(0.0) += shared;
                *near[keep as usize].entry(k).or_insert(0.0) += shared;
            }
        }
        if shapes[keep as usize].is_small(s) {
            queue.insert((shapes[keep as usize].area.to_bits(), keep));
        }
    }
    joined
}

/// How far a corner may lie off an edge and be on it, and the shortest
/// stretch two edges must run together.
const ON_EDGE: f32 = 0.005;
const TOGETHER: f32 = 0.02;

/// Counts the T-junctions: of the rooms' edges with one face, those that
/// lie on the same line of the level, within a tolerance, and overlap. One
/// of the two then has a corner inside the other, which is what is looked
/// for.
fn tees(soup: &Soup, owner: &[u32], s: &Settings) -> Tees {
    let cell = |p: Vec3| p.map(|x| x.floor() as i32);
    let face = |e: u32| soup.on(e)[0];
    let part = |e: u32| soup.tris[face(e) as usize].part;
    let lonely: Vec<u32> = (0..soup.edges.len() as u32)
        .filter(|&e| soup.on(e).len() == 1 && matches!(part(e), Part::Room(_)))
        .collect();
    let mut from: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &e in &lonely {
        for v in soup.edges[e as usize].ends {
            from.entry(v).or_default().push(e);
        }
    }
    let mut corners: BTreeMap<[i32; 3], Vec<u32>> = BTreeMap::new();
    for &v in from.keys() {
        let at = cell(soup.positions[v as usize]);
        corners.entry(at).or_default().push(v);
    }

    let mut pairs: BTreeMap<(u32, u32), f32> = BTreeMap::new();
    for &e in &lonely {
        let edge = &soup.edges[e as usize];
        let [a, b] = edge.ends.map(|v| soup.positions[v as usize]);
        let (d, long) = (sub(b, a), edge.length);
        let way = scale(d, 1.0 / long);
        // How far along the edge a point is, and how far off its line.
        let place = |p: Vec3| {
            let t = dot(sub(p, a), way);
            (t, length(sub(p, geom::add(a, scale(way, t)))))
        };
        // The cells it runs through, a unit of it at a time.
        let mut cells: BTreeSet<[i32; 3]> = BTreeSet::new();
        let runs = (long.ceil() as usize).max(1);
        for k in 0..runs {
            let mut near = EMPTY;
            for f in [k, k + 1] {
                let p = geom::add(a, scale(d, f as f32 / runs as f32));
                geom::grow(&mut near, p.map(|x| x - ON_EDGE));
                geom::grow(&mut near, p.map(|x| x + ON_EDGE));
            }
            let (low, high) = (cell(near[0]), cell(near[1]));
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        cells.insert([x, y, z]);
                    }
                }
            }
        }
        for &v in cells.iter().filter_map(|c| corners.get(c)).flatten() {
            let (t, off) = place(soup.positions[v as usize]);
            if off > ON_EDGE || t <= ON_EDGE || t >= long - ON_EDGE {
                continue;
            }
            for &f in &from[&v] {
                let ends = soup.edges[f as usize].ends;
                let other = if ends[0] == v { ends[1] } else { ends[0] };
                let (u, off) = place(soup.positions[other as usize]);
                let together = t.max(u).min(long) - t.min(u).max(0.0);
                if f != e && off <= ON_EDGE && together > TOGETHER {
                    pairs.insert((e.min(f), e.max(f)), together);
                }
            }
        }
    }

    let mut cuts: BTreeMap<(u32, u32), f32> = BTreeMap::new();
    for (&(e, f), &together) in &pairs {
        let (f, g) = (face(e), face(f));
        let (a, b) = (&soup.tris[f as usize], &soup.tris[g as usize]);
        let sum = b.v.iter().fold([0.0; 3], |sum, &v| {
            geom::add(sum, soup.positions[v as usize])
        });
        let middle = scale(sum, 1.0 / 3.0);
        let rise = dot(a.normal, sub(middle, soup.positions[a.v[0] as usize]));
        let one = a.material == b.material
            && (dot(a.normal, b.normal) >= s.crease_cos || rise <= ON_EDGE);
        let (x, y) = (owner[f as usize], owner[g as usize]);
        if one && x != y {
            *cuts.entry((x.min(y), x.max(y))).or_insert(0.0) += together;
        }
    }
    Tees {
        single: lonely.len(),
        edges: pairs.len(),
        length: pairs.values().sum(),
        cuts: cuts.len(),
        cut_length: cuts.values().sum(),
    }
}
