//! A collision surface table from a polygon soup: live ground (terrain
//! patches, hull faces) that has no structure BSP of its own. The result
//! feeds the ordinary generator, which keeps the walkable surfaces as
//! sectors. Polygons that share an edge in XYZ, wound oppositely, share a
//! winged edge (a portal); a third use of an edge, or one wound the same
//! way, gets its own boundary edge. The table has no tree: it is generator
//! input, not a queryable collision BSP.

use crate::geom::{V3, dot, newell, sub};
use crate::merge::PLANE_TOLERANCE;
use crate::trim::NONE;
use std::collections::HashMap;
use tags::collision::{Bsp, Edge, Plane, Surface, Vertex};

/// The most surfaces a table holds: plane indices keep bit 15 for the flip.
pub const MAX_SURFACES: usize = 0x7fff;

/// Positions closer than this share a vertex.
const WELD: f32 = 1. / 1024.;

/// What [`surfaces`] built and what it left out.
#[derive(Debug, Default)]
pub struct Soup {
    pub bsp: Bsp,
    /// Input polygon index of each surface.
    pub source: Vec<usize>,
    /// Polygons left out: degenerate, non-planar or too few corners.
    pub skipped: usize,
}

/// One surface per convex planar polygon, its normal by its winding
/// (counter-clockwise seen from the side the normal points to). Errs only
/// when the table would overflow its 16-bit indices.
pub fn surfaces(polys: &[Vec<V3>]) -> Result<Soup, String> {
    let mut soup = Soup::default();
    let mut vertices: HashMap<[i32; 3], u16> = HashMap::new();
    let mut open: HashMap<(u16, u16), u16> = HashMap::new();
    for (p, poly) in polys.iter().enumerate() {
        let Some(plane) = plane_of(poly) else {
            soup.skipped += 1;
            continue;
        };
        if soup.bsp.surfaces.len() >= MAX_SURFACES {
            return Err(format!("live ground needs more than {MAX_SURFACES} surfaces"));
        }
        let s = soup.bsp.surfaces.len() as u16;
        let mut corners = Vec::with_capacity(poly.len());
        for &point in poly {
            let key = point.map(|v| (v / WELD).round() as i32);
            let i = match vertices.get(&key) {
                Some(&i) => i,
                None => {
                    let i = index(soup.bsp.vertices.len())?;
                    soup.bsp.vertices.push(Vertex { point, edge: 0 });
                    vertices.insert(key, i);
                    i
                }
            };
            // A welded duplicate corner would make a zero-length edge.
            if corners.last() != Some(&i) {
                corners.push(i);
            }
        }
        if corners.len() > 1 && corners.first() == corners.last() {
            corners.pop();
        }
        if corners.len() < 3 {
            soup.skipped += 1;
            continue;
        }
        let n = corners.len();
        let mut ring = Vec::with_capacity(n);
        for i in 0..n {
            let (a, b) = (corners[i], corners[(i + 1) % n]);
            // Only the opposite winding of an edge still open can share it.
            let edge = match open.remove(&(b, a)) {
                Some(e) => {
                    soup.bsp.edges[usize::from(e)].right_surface = s;
                    e
                }
                None => {
                    let e = index(soup.bsp.edges.len())?;
                    soup.bsp.edges.push(Edge {
                        start_vertex: a,
                        end_vertex: b,
                        forward_edge: e,
                        reverse_edge: e,
                        left_surface: s,
                        right_surface: NONE,
                    });
                    open.entry((a, b)).or_insert(e);
                    e
                }
            };
            soup.bsp.vertices[usize::from(a)].edge = u32::from(edge);
            ring.push(edge);
        }
        for i in 0..n {
            let next = ring[(i + 1) % n];
            let e = &mut soup.bsp.edges[usize::from(ring[i])];
            if e.left_surface == s && e.start_vertex == corners[i] {
                e.forward_edge = next;
            } else {
                e.reverse_edge = next;
            }
        }
        soup.bsp.planes.push(Plane(plane));
        soup.bsp.surfaces.push(Surface {
            plane: s,
            first_edge: ring[0],
            flags: 0,
            breakable_surface: 0xff,
            material: 0,
        });
        soup.source.push(p);
    }
    Ok(soup)
}

/// The polygon's unit plane `[n, d]`, or none when it is degenerate or
/// its corners leave the plane.
fn plane_of(poly: &[V3]) -> Option<[f32; 4]> {
    if poly.len() < 3 || !poly.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let n = newell(poly);
    let len = dot(n, n).sqrt();
    if !len.is_finite() || len < 1e-6 {
        return None;
    }
    let n = n.map(|v| v / len);
    let d = dot(n, poly[0]);
    if poly.iter().any(|&p| (dot(n, p) - d).abs() > PLANE_TOLERANCE) {
        return None;
    }
    // Convex: every turn bends the same way about the normal.
    let k = poly.len();
    let convex = (0..k).all(|i| {
        let (a, b, c) = (poly[i], poly[(i + 1) % k], poly[(i + 2) % k]);
        dot(crate::geom::cross(sub(b, a), sub(c, b)), n) >= -1e-6
    });
    convex.then_some([n[0], n[1], n[2], d])
}

fn index(n: usize) -> Result<u16, String> {
    if n >= usize::from(NONE) {
        return Err("live ground exceeds 16-bit collision indices".into());
    }
    Ok(n as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{Options, generate};

    fn square(x: f32, y: f32, z: f32) -> Vec<V3> {
        vec![[x, y, z], [x + 1., y, z], [x + 1., y + 1., z], [x, y + 1., z]]
    }

    #[test]
    fn floors_that_touch_share_a_portal_and_walls_stay_out_of_the_sectors() {
        let wall = vec![[0., 0., 0.], [0., 1., 0.], [0., 1., 2.], [0., 0., 2.]];
        let polys = vec![square(0., 0., 0.), square(1., 0., 0.), wall, vec![[0.; 3]; 3]];
        let soup = surfaces(&polys).unwrap();
        assert_eq!((soup.bsp.surfaces.len(), soup.skipped), (3, 1));
        // The floors' seam, and the wall standing on the first floor's edge.
        let shared = soup.bsp.edges.iter().filter(|e| e.right_surface != NONE).count();
        assert_eq!(shared, 2);
        let pf = generate(&soup.bsp, 0, 0, &Options::default()).unwrap();
        assert_eq!(pf.sectors.len(), 2);
        assert!(pf.links.iter().any(|l| l.left_sector != NONE && l.right_sector != NONE));
    }

    #[test]
    fn a_third_use_of_an_edge_and_a_bent_or_concave_ring_are_kept_apart() {
        let up = square(1., 0., 0.);
        let bent = vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.5], [0., 1., 0.]];
        let concave = vec![[0., 0., 0.], [2., 0., 0.], [1., 0.2, 0.], [1., 1., 0.]];
        let soup = surfaces(&[square(0., 0., 0.), up, square(0., 0., 0.), bent, concave]).unwrap();
        assert_eq!((soup.bsp.surfaces.len(), soup.skipped), (3, 2));
        assert_eq!(soup.bsp.edges.iter().filter(|e| e.right_surface != NONE).count(), 1);
    }
}
