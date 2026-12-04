//! Seam analysis over an indexed triangle soup (docs/apps/studio/inspect.md,
//! "A face"): the findings that show in the game as a crack, a sparkling
//! line, a hard shading line or a lightmap step, found from the vertex and
//! index streams of a structure section, so a level is checked with no game.
//!
//! The soup is a [`Source`]'s triangles as they sit in a section: two
//! vertices with equal positions but different attributes are two vertices
//! (a UV, normal or lightmap seam is exactly that). Positions are matched
//! by quantising them to [`Tolerances::weld`], so "welded" means one vertex
//! index and "coincident" means equal positions in two vertices.
//!
//! | Finding | Found when |
//! |---|---|
//! | `degenerate` | a zero-area triangle, or two triangles on the same three points |
//! | `t_junction` | an edge of one triangle only, with another's vertex inside it |
//! | `crack` | two edges of one triangle only, ends within `near` and not welded |
//! | `open_edge` | an edge of one triangle only, that is neither of those, nor on the soup's bounding box |
//! | `normal_split` | coincident vertices with normals apart by more than the angle, where the two faces are smooth |
//! | `lightmap_seam` | faces joined in the world whose lightmap coordinates at the joint differ by more than `lightmap_gap` |
//! | `lightmap_bleed` | two lightmap charts whose triangles lie within `bleed` of each other |
//! | `instance_gap` | a placed piece's open edge on a host's surface that meets none of the host's vertices ([`instance_gaps`]) |
//!
//! The lightmap findings read lightmap coordinates, not the page's texels,
//! and assume one page for the soup.

use std::collections::{HashMap, HashSet};

use crate::attrs::Corner;
use crate::io::Source;
use crate::math::{self, Vec2, Vec3};

/// The kind of a finding, named as the game's symptom is in the docs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    OpenEdge,
    TJunction,
    Crack,
    NormalSplit,
    LightmapSeam,
    LightmapBleed,
    Degenerate,
    InstanceGap,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::OpenEdge,
        Kind::TJunction,
        Kind::Crack,
        Kind::NormalSplit,
        Kind::LightmapSeam,
        Kind::LightmapBleed,
        Kind::Degenerate,
        Kind::InstanceGap,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::OpenEdge => "open_edge",
            Kind::TJunction => "t_junction",
            Kind::Crack => "crack",
            Kind::NormalSplit => "normal_split",
            Kind::LightmapSeam => "lightmap_seam",
            Kind::LightmapBleed => "lightmap_bleed",
            Kind::Degenerate => "degenerate",
            Kind::InstanceGap => "instance_gap",
        }
    }
}

/// How close is close. World units for the first three, lightmap UV for the
/// last two, radians for the angle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerances {
    /// Positions closer than this are one point.
    pub weld: f32,
    /// A vertex this close to an edge is on it.
    pub on_edge: f32,
    /// Edge ends this close, and no closer than `weld`, are a crack.
    pub near: f32,
    /// Normals further apart than this are split.
    pub normal_angle: f32,
    /// Lightmap coordinates at a joint further apart than this are a seam.
    pub lightmap_gap: f32,
    /// Lightmap charts closer than this bleed (one texel of the page).
    pub bleed: f32,
}

impl Default for Tolerances {
    fn default() -> Self {
        Tolerances {
            weld: 1e-4,
            on_edge: 1e-3,
            near: 0.02,
            normal_angle: 20f32.to_radians(),
            lightmap_gap: 1e-3,
            bleed: 1.0 / 256.0,
        }
    }
}

/// One finding. `triangle` is the soup's index of the triangle the finding
/// is on; `at` a world point; `size` its extent (the gap, the angle in
/// radians, the area or the lightmap distance).
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub kind: Kind,
    pub triangle: u32,
    pub at: Vec3,
    pub size: f32,
    pub edge: Option<[Vec3; 2]>,
    pub why: String,
}

/// The vertex and index streams of a section.
#[derive(Clone, Copy, Debug)]
pub struct Soup<'a> {
    pub positions: &'a [Vec3],
    pub corners: &'a [Corner],
    pub triangles: &'a [[u32; 3]],
    /// Per triangle; empty is part 0.
    pub groups: &'a [u16],
}

impl<'a> Soup<'a> {
    pub fn of(source: &'a Source) -> Self {
        Soup {
            positions: &source.positions,
            corners: &source.corners,
            triangles: &source.triangles,
            groups: &source.groups,
        }
    }

    fn pos(&self, v: u32) -> Vec3 {
        self.positions.get(v as usize).copied().unwrap_or([0.0; 3])
    }

    fn corner(&self, v: u32) -> Corner {
        self.corners.get(v as usize).copied().unwrap_or_default()
    }

    fn tri(&self, t: u32) -> [u32; 3] {
        self.triangles.get(t as usize).copied().unwrap_or([0; 3])
    }

    /// The part a triangle is in.
    pub fn part(&self, t: u32) -> u16 {
        self.groups.get(t as usize).copied().unwrap_or(0)
    }

    fn points(&self, t: u32) -> [Vec3; 3] {
        self.tri(t).map(|v| self.pos(v))
    }

    fn normal(&self, t: u32) -> Vec3 {
        let [a, b, c] = self.points(t);
        math::normalize(math::cross(math::sub(b, a), math::sub(c, a)))
    }

    fn area(&self, t: u32) -> f32 {
        let [a, b, c] = self.points(t);
        0.5 * math::length(math::cross(math::sub(b, a), math::sub(c, a)))
    }

    /// The triangle with these three vertex indices, in any order.
    pub fn find_by_vertices(&self, vertices: [u32; 3]) -> Option<u32> {
        let mut want = vertices;
        want.sort_unstable();
        self.triangles
            .iter()
            .position(|t| {
                let mut got = *t;
                got.sort_unstable();
                got == want
            })
            .map(|i| i as u32)
    }

    /// The `n`th triangle of a part, in stream order.
    pub fn nth_in_part(&self, part: u16, n: u32) -> Option<u32> {
        (0..self.triangles.len() as u32)
            .filter(|&t| self.part(t) == part)
            .nth(n as usize)
    }

    /// A triangle's index in its part: the inverse of [`Self::nth_in_part`].
    pub fn index_in_part(&self, t: u32) -> u32 {
        let part = self.part(t);
        (0..t).filter(|&u| self.part(u) == part).count() as u32
    }
}

/// How a face is joined along one of its edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shared {
    /// The neighbour has the same two vertices.
    Welded,
    /// The neighbour has equal positions in other vertices.
    Coincident,
    /// No other triangle has this edge.
    None,
}

impl Shared {
    pub fn name(self) -> &'static str {
        match self {
            Shared::Welded => "welded",
            Shared::Coincident => "coincident",
            Shared::None => "none",
        }
    }
}

/// What lies across one edge of a face. `edge` `e` runs from the triangle's
/// vertex `e` to vertex `e + 1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neighbour {
    pub edge: u8,
    pub triangle: Option<u32>,
    pub shared: Shared,
    /// Between the two faces' normals, radians.
    pub normal_angle: f32,
    /// The largest texture-coordinate difference at the two ends.
    pub uv_gap: f32,
    /// The largest lightmap-coordinate difference at the two ends.
    pub lightmap_gap: f32,
}

/// A triangle as the Face lens shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub vertices: [u32; 3],
    pub positions: [Vec3; 3],
    pub normals: [Vec3; 3],
    pub uvs: [Vec2; 3],
    pub lightmap_uvs: [Vec2; 3],
    pub area: f32,
    pub face_normal: Vec3,
    /// Lightmap UV extent a world unit of the face holds: the square root
    /// of lightmap area over world area. Times the page's side it is the
    /// texels a unit.
    pub lightmap_uv_per_unit: f32,
}

pub fn face(soup: &Soup, t: u32) -> Face {
    let v = soup.tri(t);
    let c = v.map(|i| soup.corner(i));
    let lm_area = {
        let [a, b, d] = c.map(|c| c.lightmap);
        0.5 * ((b[0] - a[0]) * (d[1] - a[1]) - (d[0] - a[0]) * (b[1] - a[1])).abs()
    };
    let area = soup.area(t);
    Face {
        vertices: v,
        positions: soup.points(t),
        normals: c.map(|c| c.normal),
        uvs: c.map(|c| c.uv),
        lightmap_uvs: c.map(|c| c.lightmap),
        area,
        face_normal: soup.normal(t),
        lightmap_uv_per_unit: if area > 0.0 { (lm_area / area).sqrt() } else { 0.0 },
    }
}

fn quant(p: Vec3, weld: f32) -> (i64, i64, i64) {
    let q = |x: f32| (x / weld).round() as i64;
    (q(p[0]), q(p[1]), q(p[2]))
}

type EdgeKey = (u32, u32);

fn edge_key(a: u32, b: u32) -> EdgeKey {
    (a.min(b), a.max(b))
}

/// Triangles joined by position, for one soup.
struct Topology {
    /// The point id of each vertex.
    pid: Vec<u32>,
    /// Each non-degenerate triangle's edges, by point ids: `(triangle, edge)`.
    edges: HashMap<EdgeKey, Vec<(u32, u8)>>,
    degenerate: Vec<bool>,
}

fn topology(soup: &Soup, tol: &Tolerances) -> Topology {
    let mut ids: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let pid: Vec<u32> = soup
        .positions
        .iter()
        .map(|&p| {
            let n = ids.len() as u32;
            *ids.entry(quant(p, tol.weld)).or_insert(n)
        })
        .collect();
    let id = |v: u32| pid.get(v as usize).copied().unwrap_or(u32::MAX);
    let mut degenerate = vec![false; soup.triangles.len()];
    let mut seen: HashMap<[u32; 3], u32> = HashMap::new();
    for (t, tri) in soup.triangles.iter().enumerate() {
        let mut p = tri.map(id);
        let collapsed = p[0] == p[1] || p[1] == p[2] || p[0] == p[2];
        p.sort_unstable();
        if collapsed || soup.area(t as u32) <= tol.weld * tol.weld {
            degenerate[t] = true;
        } else if seen.insert(p, t as u32).is_some() {
            degenerate[t] = true;
        }
    }
    let mut edges: HashMap<EdgeKey, Vec<(u32, u8)>> = HashMap::new();
    for (t, tri) in soup.triangles.iter().enumerate() {
        if degenerate[t] {
            continue;
        }
        for e in 0..3u8 {
            let (a, b) = (id(tri[e as usize]), id(tri[(e as usize + 1) % 3]));
            edges.entry(edge_key(a, b)).or_default().push((t as u32, e));
        }
    }
    Topology { pid, edges, degenerate }
}

fn mid(a: Vec3, b: Vec3) -> Vec3 {
    math::lerp(a, b, 0.5)
}

/// The parameter along `a..b` of the point of the segment nearest `p`, and
/// the distance to it.
fn along(a: Vec3, b: Vec3, p: Vec3) -> (f32, f32) {
    let ab = math::sub(b, a);
    let l2 = math::dot(ab, ab);
    if l2 <= 0.0 {
        return (0.0, math::length(math::sub(p, a)));
    }
    let t = (math::dot(math::sub(p, a), ab) / l2).clamp(0.0, 1.0);
    (t, math::length(math::sub(p, math::lerp(a, b, t))))
}

fn bounds(soup: &Soup) -> ([f32; 3], [f32; 3]) {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for p in soup.positions {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

/// An edge of one triangle only.
struct Single {
    tri: u32,
    ka: u32,
    kb: u32,
    a: Vec3,
    b: Vec3,
}

fn singles(soup: &Soup, topo: &Topology) -> Vec<Single> {
    let mut out: Vec<Single> = topo
        .edges
        .iter()
        .filter(|(_, v)| v.len() == 1)
        .map(|(k, v)| {
            let (tri, e) = v[0];
            let t = soup.tri(tri);
            Single {
                tri,
                ka: k.0,
                kb: k.1,
                a: soup.pos(t[e as usize]),
                b: soup.pos(t[(e as usize + 1) % 3]),
            }
        })
        .collect();
    out.sort_by_key(|s| (s.tri, s.ka, s.kb));
    out
}

fn on_boundary(s: &Single, lo: [f32; 3], hi: [f32; 3], tol: f32) -> bool {
    (0..3).any(|k| {
        let on = |v: f32, w: f32| (v - w).abs() <= tol;
        (on(s.a[k], lo[k]) && on(s.b[k], lo[k])) || (on(s.a[k], hi[k]) && on(s.b[k], hi[k]))
    })
}

/// Every finding of the soup, in a stable order.
pub fn analyse(soup: &Soup, tol: &Tolerances) -> Vec<Finding> {
    let topo = topology(soup, tol);
    let mut out = Vec::new();
    for (t, bad) in topo.degenerate.iter().enumerate() {
        if *bad {
            let [a, b, c] = soup.points(t as u32);
            out.push(Finding {
                kind: Kind::Degenerate,
                triangle: t as u32,
                at: math::centroid(&[a, b, c]),
                size: soup.area(t as u32),
                edge: None,
                why: "a triangle with no area, or on the same three points as another".into(),
            });
        }
    }
    open_edges(soup, &topo, tol, &mut out);
    joints(soup, &topo, tol, &mut out);
    bleed(soup, &topo, tol, &mut out);
    out.sort_by(|a, b| (a.kind, a.triangle).cmp(&(b.kind, b.triangle)));
    out
}

fn open_edges(soup: &Soup, topo: &Topology, tol: &Tolerances, out: &mut Vec<Finding>) {
    let singles = singles(soup, topo);
    let (lo, hi) = bounds(soup);
    // One point of each id, for the T-junction test.
    let mut points: Vec<(u32, Vec3)> = Vec::new();
    let mut seen = HashSet::new();
    for (v, &id) in topo.pid.iter().enumerate() {
        if seen.insert(id) {
            points.push((id, soup.pos(v as u32)));
        }
    }
    // Sorted along x, so an edge looks only at the points within its x range.
    points.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    let mut handled = vec![false; singles.len()];
    let mut explained: HashSet<EdgeKey> = HashSet::new();
    for (i, s) in singles.iter().enumerate() {
        let (lo, hi) = (s.a[0].min(s.b[0]) - tol.on_edge, s.a[0].max(s.b[0]) + tol.on_edge);
        let from = points.partition_point(|p| p.1[0] < lo);
        let mut on: Vec<(f32, u32, Vec3)> = points[from..]
            .iter()
            .take_while(|p| p.1[0] <= hi)
            .filter(|(id, _)| *id != s.ka && *id != s.kb)
            .filter_map(|&(id, p)| {
                let (t, d) = along(s.a, s.b, p);
                (d <= tol.on_edge && t > 0.0 && t < 1.0).then_some((t, id, p))
            })
            .collect();
        if on.is_empty() {
            continue;
        }
        on.sort_by(|x, y| x.0.total_cmp(&y.0));
        handled[i] = true;
        let mut chain = vec![s.ka];
        chain.extend(on.iter().map(|o| o.1));
        chain.push(s.kb);
        for w in chain.windows(2) {
            explained.insert(edge_key(w[0], w[1]));
        }
        out.push(Finding {
            kind: Kind::TJunction,
            triangle: s.tri,
            at: on[0].2,
            size: math::length(math::sub(s.b, s.a)),
            edge: Some([s.a, s.b]),
            why: format!("{} vertices of other triangles lie on this edge", on.len()),
        });
    }
    let rest: Vec<usize> = (0..singles.len())
        .filter(|&i| !handled[i] && !explained.contains(&edge_key(singles[i].ka, singles[i].kb)))
        .filter(|&i| !on_boundary(&singles[i], lo, hi, tol.on_edge))
        .collect();
    // Cracks: pair edges by their ends.
    let mut order = rest.clone();
    order.sort_by(|&x, &y| mid(singles[x].a, singles[x].b)[0].total_cmp(&mid(singles[y].a, singles[y].b)[0]));
    let mut paired: HashSet<usize> = HashSet::new();
    for (n, &i) in order.iter().enumerate() {
        let (s, m) = (&singles[i], mid(singles[i].a, singles[i].b));
        for &j in &order[n + 1..] {
            let (r, q) = (&singles[j], mid(singles[j].a, singles[j].b));
            if q[0] - m[0] > tol.near {
                break;
            }
            if r.tri == s.tri {
                continue;
            }
            let straight = (math::length(math::sub(s.a, r.a)), math::length(math::sub(s.b, r.b)));
            let crossed = (math::length(math::sub(s.a, r.b)), math::length(math::sub(s.b, r.a)));
            let (x, y) = if straight.0.max(straight.1) <= crossed.0.max(crossed.1) { straight } else { crossed };
            let gap = x.max(y);
            if gap <= tol.near && gap > tol.weld {
                paired.insert(i);
                paired.insert(j);
                out.push(Finding {
                    kind: Kind::Crack,
                    triangle: s.tri,
                    at: m,
                    size: gap,
                    edge: Some([s.a, s.b]),
                    why: format!("this edge and triangle {}'s edge end {gap:.4} apart", r.tri),
                });
            }
        }
    }
    for &i in &rest {
        if paired.contains(&i) {
            continue;
        }
        let s = &singles[i];
        out.push(Finding {
            kind: Kind::OpenEdge,
            triangle: s.tri,
            at: mid(s.a, s.b),
            size: math::length(math::sub(s.b, s.a)),
            edge: Some([s.a, s.b]),
            why: "no other triangle has this edge".into(),
        });
    }
}

/// The vertex of triangle `t` at point id `id`.
fn vertex_at(soup: &Soup, topo: &Topology, t: u32, id: u32) -> Option<u32> {
    soup.tri(t).into_iter().find(|&v| topo.pid.get(v as usize) == Some(&id))
}

fn gap2(a: Vec2, b: Vec2) -> f32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

fn joints(soup: &Soup, topo: &Topology, tol: &Tolerances, out: &mut Vec<Finding>) {
    let mut keys: Vec<&EdgeKey> = topo.edges.keys().collect();
    keys.sort();
    for key in keys {
        let faces = &topo.edges[key];
        if faces.len() < 2 {
            continue;
        }
        let (ti, ei) = faces[0];
        let tri = soup.tri(ti);
        let edge = [soup.pos(tri[ei as usize]), soup.pos(tri[(ei as usize + 1) % 3])];
        for &(tj, _) in &faces[1..] {
            let (mut normal, mut lightmap) = (0f32, 0f32);
            let mut split = false;
            for id in [key.0, key.1] {
                let (Some(vi), Some(vj)) = (vertex_at(soup, topo, ti, id), vertex_at(soup, topo, tj, id)) else {
                    continue;
                };
                if vi == vj {
                    continue;
                }
                let (ci, cj) = (soup.corner(vi), soup.corner(vj));
                if ci.normal != [0.0; 3] && cj.normal != [0.0; 3] {
                    let a = math::angle(ci.normal, cj.normal);
                    normal = normal.max(a);
                    split |= a > tol.normal_angle;
                }
                lightmap = lightmap.max(gap2(ci.lightmap, cj.lightmap));
            }
            let across = math::angle(soup.normal(ti), soup.normal(tj));
            if split && across < tol.normal_angle {
                out.push(Finding {
                    kind: Kind::NormalSplit,
                    triangle: ti,
                    at: mid(edge[0], edge[1]),
                    size: normal,
                    edge: Some(edge),
                    why: format!(
                        "vertex normals {:.0} degrees apart across a face joint {:.0} degrees apart",
                        normal.to_degrees(),
                        across.to_degrees()
                    ),
                });
            }
            if lightmap > tol.lightmap_gap {
                out.push(Finding {
                    kind: Kind::LightmapSeam,
                    triangle: ti,
                    at: mid(edge[0], edge[1]),
                    size: lightmap,
                    edge: Some(edge),
                    why: format!("joined in the world, {lightmap:.4} apart in the lightmap"),
                });
            }
        }
    }
}

fn find(parent: &mut Vec<u32>, x: u32) -> u32 {
    let mut r = x;
    while parent[r as usize] != r {
        r = parent[r as usize];
    }
    let mut c = x;
    while parent[c as usize] != r {
        let n = parent[c as usize];
        parent[c as usize] = r;
        c = n;
    }
    r
}

/// Charts are the triangles joined in the world and in the lightmap; two
/// charts with triangles within `bleed` of each other bleed.
fn bleed(soup: &Soup, topo: &Topology, tol: &Tolerances, out: &mut Vec<Finding>) {
    let n = soup.triangles.len();
    let mut parent: Vec<u32> = (0..n as u32).collect();
    for (key, faces) in &topo.edges {
        for &(tj, _) in faces.iter().skip(1) {
            let (ti, _) = faces[0];
            let joined = [key.0, key.1].iter().all(|&id| {
                match (vertex_at(soup, topo, ti, id), vertex_at(soup, topo, tj, id)) {
                    (Some(a), Some(b)) => gap2(soup.corner(a).lightmap, soup.corner(b).lightmap) <= tol.lightmap_gap,
                    _ => false,
                }
            });
            if joined {
                let (a, b) = (find(&mut parent, ti), find(&mut parent, tj));
                parent[a as usize] = b;
            }
        }
    }
    let rect = |t: u32| {
        let c = soup.tri(t).map(|v| soup.corner(v).lightmap);
        let lo = [c.iter().map(|p| p[0]).fold(f32::MAX, f32::min), c.iter().map(|p| p[1]).fold(f32::MAX, f32::min)];
        let hi = [c.iter().map(|p| p[0]).fold(f32::MIN, f32::max), c.iter().map(|p| p[1]).fold(f32::MIN, f32::max)];
        (lo, hi)
    };
    let mut order: Vec<u32> = (0..n as u32).filter(|&t| !topo.degenerate[t as usize]).collect();
    order.sort_by(|&a, &b| rect(a).0[0].total_cmp(&rect(b).0[0]));
    let mut reported: HashSet<(u32, u32)> = HashSet::new();
    for (k, &a) in order.iter().enumerate() {
        let (alo, ahi) = rect(a);
        for &b in &order[k + 1..] {
            let (blo, bhi) = rect(b);
            if blo[0] - ahi[0] > tol.bleed {
                break;
            }
            let (ca, cb) = (find(&mut parent, a), find(&mut parent, b));
            if ca == cb {
                continue;
            }
            let gap = [(blo[0] - ahi[0]).max(alo[0] - bhi[0]).max(0.0), (blo[1] - ahi[1]).max(alo[1] - bhi[1]).max(0.0)];
            let d = gap[0].max(gap[1]);
            if d <= tol.bleed && reported.insert((ca.min(cb), ca.max(cb))) {
                out.push(Finding {
                    kind: Kind::LightmapBleed,
                    triangle: a,
                    at: math::centroid(&soup.points(a)),
                    size: d,
                    edge: None,
                    why: format!("this triangle's lightmap chart is {d:.4} from triangle {b}'s chart"),
                });
            }
        }
    }
}

/// What lies across each of a triangle's edges.
pub fn neighbours(soup: &Soup, t: u32, tol: &Tolerances) -> [Neighbour; 3] {
    let topo = topology(soup, tol);
    let tri = soup.tri(t);
    [0u8, 1, 2].map(|e| {
        let (va, vb) = (tri[e as usize], tri[(e as usize + 1) % 3]);
        let key = edge_key(
            topo.pid.get(va as usize).copied().unwrap_or(u32::MAX),
            topo.pid.get(vb as usize).copied().unwrap_or(u32::MAX),
        );
        let other = topo
            .edges
            .get(&key)
            .and_then(|f| f.iter().find(|(u, _)| *u != t))
            .map(|&(u, _)| u);
        let Some(u) = other else {
            return Neighbour { edge: e, triangle: None, shared: Shared::None, normal_angle: 0.0, uv_gap: 0.0, lightmap_gap: 0.0 };
        };
        let (mut uv, mut lm) = (0f32, 0f32);
        let mut welded = true;
        for id in [key.0, key.1] {
            let (Some(x), Some(y)) = (vertex_at(soup, &topo, t, id), vertex_at(soup, &topo, u, id)) else {
                continue;
            };
            welded &= x == y;
            let (cx, cy) = (soup.corner(x), soup.corner(y));
            uv = uv.max(gap2(cx.uv, cy.uv));
            lm = lm.max(gap2(cx.lightmap, cy.lightmap));
        }
        Neighbour {
            edge: e,
            triangle: Some(u),
            shared: if welded { Shared::Welded } else { Shared::Coincident },
            normal_angle: math::angle(soup.normal(t), soup.normal(u)),
            uv_gap: uv,
            lightmap_gap: lm,
        }
    })
}

fn point_to_triangle(p: Vec3, tri: [Vec3; 3]) -> f32 {
    let n = math::normalize(math::cross(math::sub(tri[1], tri[0]), math::sub(tri[2], tri[0])));
    let plane = math::dot(math::sub(p, tri[0]), n);
    let foot = math::sub(p, math::scale(n, plane));
    let inside = (0..3).all(|i| {
        let (a, b) = (tri[i], tri[(i + 1) % 3]);
        math::dot(math::cross(math::sub(b, a), math::sub(foot, a)), n) >= -1e-6
    });
    if inside {
        return plane.abs();
    }
    (0..3)
        .map(|i| along(tri[i], tri[(i + 1) % 3], p).1)
        .fold(f32::MAX, f32::min)
}

/// A placed piece (an instanced geometry's triangles, already in the
/// host's space) whose open edge lies on the host's surface and meets none
/// of the host's vertices: a line where a placed piece meets the wall.
pub fn instance_gaps(host: &Soup, placed: &Soup, tol: &Tolerances) -> Vec<Finding> {
    let topo = topology(placed, tol);
    let host_points: Vec<Vec3> = host.positions.to_vec();
    let mut out = Vec::new();
    for s in singles(placed, &topo) {
        let touches = |p: Vec3| host_points.iter().any(|&h| math::length(math::sub(h, p)) <= tol.on_edge);
        if touches(s.a) || touches(s.b) {
            continue;
        }
        let near = |p: Vec3| {
            (0..host.triangles.len() as u32)
                .map(|t| point_to_triangle(p, host.points(t)))
                .fold(f32::MAX, f32::min)
        };
        let (da, db) = (near(s.a), near(s.b));
        if da <= tol.on_edge && db <= tol.on_edge {
            out.push(Finding {
                kind: Kind::InstanceGap,
                triangle: s.tri,
                at: mid(s.a, s.b),
                size: math::length(math::sub(s.b, s.a)),
                edge: Some([s.a, s.b]),
                why: "the placed piece's edge lies on the host's surface and shares none of its vertices".into(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests;
