//! Input to surfaces: weld, drop the degenerate, triangulate what is not
//! convex and planar, split rings over eight, and gather planes.

use std::collections::HashMap;

use crate::geom::{self, V3};
use crate::{DEFAULT_WELD, Error, MAX_RING, Polygon, Report, Result, TWO_SIDED};

/// Largest distance a corner may lie off its polygon's plane before the
/// polygon is triangulated (world units).
pub(crate) const PLANAR_EPS: f64 = 1e-3;
/// Two planes are one when their normals' cosine is past this, their
/// distances differ by less than [`SAME_DISTANCE`], and every corner of
/// the new surface lies within [`PLANAR_EPS`] of the plane found.
const SAME_NORMAL: f64 = 1.0 - 1e-6;
const SAME_DISTANCE: f64 = 1e-3;

/// One surface to be: a ring of vertex indices and its fields.
#[derive(Clone, Debug)]
pub(crate) struct PrepSurface {
    pub ring: Vec<u32>,
    pub source: usize,
    pub material: u16,
    pub flags: u8,
    pub breakable_surface: u8,
    pub plane: usize,
    /// The surface faces the plane's back.
    pub flip: bool,
    /// Another two-sided surface lies on its back, corner for corner: each
    /// is seen from its own open side alone.
    pub backed: bool,
    /// Two such surfaces lie on this one's corners, and are seen in its place.
    pub covered: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Prepared {
    pub points: Vec<[f32; 3]>,
    pub surfaces: Vec<PrepSurface>,
    pub planes: Vec<[f32; 4]>,
    pub report: Report,
    /// Portal pieces: splitters for the 3D tree (`zones.rs`), never
    /// surfaces.
    pub portals: Vec<PrepPortal>,
    /// Per input portal, its polygon welded (consecutive repeats removed).
    pub portal_points: Vec<Vec<[f32; 3]>>,
}

/// One convex, planar piece of an input portal, on a plane of the shared
/// list.
#[derive(Clone, Debug)]
pub(crate) struct PrepPortal {
    pub source: usize,
    pub pts: Vec<V3>,
    pub plane: usize,
}

impl Prepared {
    pub(crate) fn ring_points(&self, s: usize) -> Vec<V3> {
        self.surfaces[s]
            .ring
            .iter()
            .map(|&v| geom::wide(self.points[v as usize]))
            .collect()
    }

    pub(crate) fn plane64(&self, p: usize) -> (V3, f64) {
        let [x, y, z, d] = self.planes[p];
        (geom::wide([x, y, z]), f64::from(d))
    }

    /// The surface's open-side normal.
    pub(crate) fn open_normal(&self, s: usize) -> V3 {
        let (n, _) = self.plane64(self.surfaces[s].plane);
        if self.surfaces[s].flip {
            n.map(|c| -c)
        } else {
            n
        }
    }
}

/// Marks the two-sided surfaces that lie back to back: the same corners on
/// one plane, one facing each way. The disc's levels draw their invisible
/// cliffs so (Coagulation has 140 pairs). Seen from both sides both would
/// be on each, and one plane's 2D tree cannot tell them apart. A wall on the
/// same corners as well, as under Headlong's climbable boxes, is solid
/// behind as ever and is met as the pair.
fn back_to_back(surfaces: &mut [PrepSurface]) {
    let mut lying: HashMap<(usize, Vec<u32>), Vec<usize>> = HashMap::new();
    for (s, surface) in surfaces.iter().enumerate() {
        let mut corners = surface.ring.clone();
        corners.sort_unstable();
        lying.entry((surface.plane, corners)).or_default().push(s);
    }
    for on in lying.into_values().filter(|on| on.len() > 1) {
        let (sheets, walls): (Vec<usize>, Vec<usize>) = on.into_iter().partition(|&s| surfaces[s].flags & TWO_SIDED != 0);
        if let [a, b] = sheets[..]
            && surfaces[a].flip != surfaces[b].flip
        {
            surfaces[a].backed = true;
            surfaces[b].backed = true;
            for wall in walls {
                surfaces[wall].covered = true;
            }
        }
    }
}

/// Points welded within a distance, lowest input index first.
pub(crate) struct Welder {
    weld: f64,
    cells: HashMap<[i64; 3], Vec<u32>>,
    pub points: Vec<[f32; 3]>,
    pub merged: usize,
}

impl Welder {
    pub(crate) fn new(weld: f32) -> Self {
        Self {
            weld: f64::from(weld.max(0.0)),
            cells: HashMap::new(),
            points: Vec::new(),
            merged: 0,
        }
    }

    fn cell(&self, p: [f32; 3]) -> [i64; 3] {
        if self.weld == 0.0 {
            return p.map(|c| i64::from(c.to_bits()));
        }
        p.map(|c| (f64::from(c) / self.weld).floor() as i64)
    }

    pub(crate) fn add(&mut self, p: [f32; 3]) -> u32 {
        let c = self.cell(p);
        let reach = if self.weld == 0.0 { 0 } else { 1 };
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                for dz in -reach..=reach {
                    let Some(list) = self.cells.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) else {
                        continue;
                    };
                    for &i in list {
                        let q = self.points[i as usize];
                        let near = if self.weld == 0.0 {
                            q.map(f32::to_bits) == p.map(f32::to_bits)
                        } else {
                            geom::len(geom::sub(geom::wide(p), geom::wide(q))) <= self.weld
                        };
                        if near {
                            self.merged += 1;
                            return i;
                        }
                    }
                }
            }
        }
        let i = self.points.len() as u32;
        self.points.push(p);
        self.cells.entry(c).or_default().push(i);
        i
    }
}

impl Welder {
    /// This welder, its points as they are, welding what is added from here on
    /// within `weld` when that is farther.
    fn reaching(mut self, weld: f32) -> Self {
        if self.weld < f64::from(weld) {
            self.weld = f64::from(weld);
            self.cells.clear();
            for (i, &p) in self.points.iter().enumerate() {
                let c = p.map(|c| (f64::from(c) / self.weld).floor() as i64);
                self.cells.entry(c).or_default().push(i as u32);
            }
        }
        self
    }
}

/// Whether a ring (positions) is convex about `n`.
pub(crate) fn convex(points: &[V3], n: V3) -> bool {
    let k = points.len();
    (0..k).all(|i| {
        let (a, b, c) = (points[i], points[(i + 1) % k], points[(i + 2) % k]);
        let (e1, e2) = (geom::sub(b, a), geom::sub(c, b));
        let s = geom::dot(geom::cross(e1, e2), n);
        s >= -1e-6 * geom::len(e1) * geom::len(e2)
    })
}

/// A ring with consecutive repeats removed; `None` when a vertex repeats
/// elsewhere or fewer than three are left.
pub(crate) fn tidy_ring(ring: &[u32]) -> Option<Vec<u32>> {
    let mut out: Vec<u32> = Vec::with_capacity(ring.len());
    for &v in ring {
        if out.last() != Some(&v) {
            out.push(v);
        }
    }
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    let mut seen = out.clone();
    seen.sort_unstable();
    seen.dedup();
    (out.len() >= 3 && seen.len() == out.len()).then_some(out)
}

/// A convex ring in fans of at most [`MAX_RING`] vertices, all from its
/// first corner.
pub(crate) fn fan_split(ring: &[u32]) -> Vec<Vec<u32>> {
    if ring.len() <= MAX_RING {
        return vec![ring.to_vec()];
    }
    let mut out = Vec::new();
    let mut k = 1;
    while k < ring.len() - 1 {
        let end = (k + MAX_RING - 2).min(ring.len() - 1);
        let mut piece = vec![ring[0]];
        piece.extend_from_slice(&ring[k..=end]);
        out.push(piece);
        k = end;
    }
    out
}

/// `polygons` as surfaces and `portals` as splitters. Portals are welded
/// with the same welder after every polygon and take their planes after
/// every surface's, so the surfaces, their vertices and their plane
/// indices are those of the polygons alone.
pub(crate) fn prepare(polygons: &[Polygon], portals: &[Vec<[f32; 3]>], weld: f32) -> Result<Prepared> {
    let mut welder = Welder::new(weld);
    let mut report = Report::default();
    // (ring in welded indices, source polygon)
    let mut pieces: Vec<(Vec<u32>, usize)> = Vec::new();
    for (i, poly) in polygons.iter().enumerate() {
        if !poly.points.iter().flatten().all(|c| c.is_finite()) {
            return Err(Error::NonFinite(i));
        }
        let ring: Vec<u32> = poly.points.iter().map(|&p| welder.add(p)).collect();
        let Some(ring) = tidy_ring(&ring) else {
            report.dropped.push(i);
            continue;
        };
        let pts: Vec<V3> = ring
            .iter()
            .map(|&v| geom::wide(welder.points[v as usize]))
            .collect();
        let nv = geom::newell(&pts);
        let l = geom::len(nv);
        if l / 2.0 <= geom::AREA_EPS {
            report.dropped.push(i);
            continue;
        }
        let n = nv.map(|c| c / l);
        let d = geom::dot(n, geom::centroid(&pts));
        let (lo, hi) = geom::extent(&pts, n, d);
        let planar = lo >= -PLANAR_EPS && hi <= PLANAR_EPS;
        if !planar || !convex(&pts, n) {
            report.triangulated.push(i);
            let flat: Vec<[f32; 3]> = ring.iter().map(|&v| welder.points[v as usize]).collect();
            for t in mesh_edit::triangulate(&flat) {
                let tri: Vec<u32> = t.iter().map(|&k| ring[k]).collect();
                let tp: Vec<V3> = tri
                    .iter()
                    .map(|&v| geom::wide(welder.points[v as usize]))
                    .collect();
                if tidy_ring(&tri).is_some() && geom::area(&tp) > geom::AREA_EPS {
                    pieces.push((tri, i));
                }
            }
            continue;
        }
        if ring.len() > MAX_RING {
            report.split.push(i);
        }
        for piece in fan_split(&ring) {
            pieces.push((piece, i));
        }
    }
    report.welded = welder.merged;

    // Portals after every polygon, so no surface vertex moves. A room's edge is
    // drawn beside its walls' corners, not on them, however these are welded.
    let mut welder = welder.reaching(DEFAULT_WELD);
    let mut portal_rings: Vec<Vec<u32>> = Vec::with_capacity(portals.len());
    for (i, portal) in portals.iter().enumerate() {
        if !portal.iter().flatten().all(|c| c.is_finite()) {
            return Err(Error::Invalid(format!(
                "portal {i} has a coordinate that is not finite"
            )));
        }
        portal_rings.push(portal.iter().map(|&p| welder.add(p)).collect());
    }

    // Only vertices a surface uses, in first-use order.
    let mut remap = vec![u32::MAX; welder.points.len()];
    let mut points = Vec::new();
    for (ring, _) in &mut pieces {
        for v in ring.iter_mut() {
            let r = &mut remap[*v as usize];
            if *r == u32::MAX {
                *r = points.len() as u32;
                points.push(welder.points[*v as usize]);
            }
            *v = *r;
        }
    }

    let mut planes: Vec<[f32; 4]> = Vec::new();
    let mut buckets: HashMap<[i64; 4], Vec<usize>> = HashMap::new();
    let mut surfaces = Vec::with_capacity(pieces.len());
    for (ring, source) in pieces {
        let pts: Vec<V3> = ring.iter().map(|&v| geom::wide(points[v as usize])).collect();
        let nv = geom::newell(&pts);
        let n = nv.map(|c| c / geom::len(nv));
        let d = geom::dot(n, geom::centroid(&pts));
        let (plane, flip) = find_plane(&mut planes, &mut buckets, &pts, n, d);
        let poly = &polygons[source];
        surfaces.push(PrepSurface {
            ring,
            source,
            material: poly.material,
            flags: poly.flags,
            breakable_surface: poly.breakable_surface,
            plane,
            flip,
            backed: false,
            covered: false,
        });
    }
    back_to_back(&mut surfaces);

    // Portal pieces: convex and planar like a surface's ring (triangles
    // otherwise), with no ring limit since none is written.
    let mut portal_pieces = Vec::new();
    let mut portal_points = Vec::with_capacity(portal_rings.len());
    for (source, raw) in portal_rings.iter().enumerate() {
        let mut ring: Vec<u32> = Vec::with_capacity(raw.len());
        for &v in raw {
            if ring.last() != Some(&v) {
                ring.push(v);
            }
        }
        while ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        portal_points.push(ring.iter().map(|&v| welder.points[v as usize]).collect());
        let Some(ring) = tidy_ring(&ring) else { continue };
        let pts: Vec<V3> = ring
            .iter()
            .map(|&v| geom::wide(welder.points[v as usize]))
            .collect();
        let nv = geom::newell(&pts);
        let l = geom::len(nv);
        if l / 2.0 <= geom::AREA_EPS {
            continue;
        }
        let n = nv.map(|c| c / l);
        let d = geom::dot(n, geom::centroid(&pts));
        let (lo, hi) = geom::extent(&pts, n, d);
        let shapes: Vec<Vec<V3>> = if lo >= -PLANAR_EPS && hi <= PLANAR_EPS && convex(&pts, n) {
            vec![pts]
        } else {
            let flat: Vec<[f32; 3]> = ring.iter().map(|&v| welder.points[v as usize]).collect();
            mesh_edit::triangulate(&flat)
                .into_iter()
                .map(|t| t.iter().map(|&k| pts[k]).collect::<Vec<V3>>())
                .filter(|t| geom::area(t) > geom::AREA_EPS)
                .collect()
        };
        for shape in shapes {
            let nv = geom::newell(&shape);
            let n = nv.map(|c| c / geom::len(nv));
            let d = geom::dot(n, geom::centroid(&shape));
            let (plane, _) = find_plane(&mut planes, &mut buckets, &shape, n, d);
            portal_pieces.push(PrepPortal {
                source,
                pts: shape,
                plane,
            });
        }
    }
    Ok(Prepared {
        points,
        surfaces,
        planes,
        report,
        portals: portal_pieces,
        portal_points,
    })
}

/// The plane `n . p = d`, found among the planes so far (either facing)
/// or added.
fn find_plane(
    planes: &mut Vec<[f32; 4]>,
    buckets: &mut HashMap<[i64; 4], Vec<usize>>,
    pts: &[V3],
    n: V3,
    d: f64,
) -> (usize, bool) {
    // Bucket by the normal and distance with the dominant component made
    // positive, so both facings of a plane meet. A plane near a bucket's
    // edge may be added twice; nothing depends on one index per plane.
    let k = (0..3)
        .max_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs()))
        .unwrap_or(2);
    let s = if n[k] < 0.0 { -1.0 } else { 1.0 };
    let key = [
        (n[0] * s * 1e3).round() as i64,
        (n[1] * s * 1e3).round() as i64,
        (n[2] * s * 1e3).round() as i64,
        (d * s * 1e2).round() as i64,
    ];
    let list = buckets.entry(key).or_default();
    for &j in list.iter() {
        let [x, y, z, pd] = planes[j];
        let m = geom::wide([x, y, z]);
        let c = geom::dot(n, m);
        let on = || {
            let (lo, hi) = geom::extent(pts, m, f64::from(pd));
            lo >= -PLANAR_EPS && hi <= PLANAR_EPS
        };
        if c >= SAME_NORMAL && (d - f64::from(pd)).abs() <= SAME_DISTANCE && on() {
            return (j, false);
        }
        if c <= -SAME_NORMAL && (d + f64::from(pd)).abs() <= SAME_DISTANCE && on() {
            return (j, true);
        }
    }
    let j = planes.len();
    planes.push([n[0] as f32, n[1] as f32, n[2] as f32, d as f32]);
    list.push(j);
    (j, false)
}
