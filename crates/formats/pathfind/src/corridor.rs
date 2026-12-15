//! Native sector rings for small, already supported walking surfaces.
//! The caller owns the surface table and clearance checks. Only complete,
//! oppositely wound edges shared in XYZ form portals, never proximity in XY.

use crate::generate::{Options, generate};
use crate::geom::{V3, cross, dot, sub};
use crate::merge::PLANE_TOLERANCE;
use crate::trim::NONE;
use std::collections::HashMap;
use tags::collision::{Bsp, Edge, Plane, Surface, Vertex};
use tags::pathfinding::PathfindingData;

/// Each convex CCW quad is a local collision surface. Keep its index as
/// the key into the returned refs. Disjoint floors are allowed. The rings
/// are input to the ordinary generator, not a queryable collision BSP.
pub fn from_quads(quads: &[[V3; 4]]) -> Result<PathfindingData, String> {
    let bsp = rings(quads)?;
    let pf = generate(&bsp, 0, 0, &Options::default()).map_err(|e| e.to_string())?;
    if pf.sectors.len() != quads.len() {
        return Err("corridor includes an unwalkable surface".into());
    }
    let errors = pf.validate(Some(quads.len()));
    if !errors.is_empty() {
        return Err(errors.join(", "));
    }
    Ok(pf)
}

/// Append physical surface records without adding any leaf, spatial
/// reference or collision primitive. Only a verified live hit can use them.
/// No mutation on malformed input or overflow of a guest index.
pub fn append_quads(
    bsp: &mut Bsp,
    quads: &[[V3; 4]],
    material: u16,
) -> Result<std::ops::Range<usize>, String> {
    let mut extra = rings(quads)?;
    let first = bsp.surfaces.len();
    let (p, s, e, v) = (bsp.planes.len(), first, bsp.edges.len(), bsp.vertices.len());
    if p + extra.planes.len() > 0x8000 || s + extra.surfaces.len() > 0x7fff {
        return Err("corridor exceeds guest plane or surface range".into());
    }
    index(e + extra.edges.len() - 1)?;
    index(v + extra.vertices.len() - 1)?;
    for surface in &mut extra.surfaces {
        surface.plane += p as u16;
        surface.first_edge += e as u16;
        surface.material = material;
    }
    for edge in &mut extra.edges {
        edge.start_vertex += v as u16;
        edge.end_vertex += v as u16;
        edge.forward_edge += e as u16;
        edge.reverse_edge += e as u16;
        edge.left_surface += s as u16;
        if edge.right_surface != NONE {
            edge.right_surface += s as u16;
        }
    }
    for vertex in &mut extra.vertices {
        vertex.edge += e as u32;
    }
    bsp.planes.extend(extra.planes);
    bsp.surfaces.extend(extra.surfaces);
    bsp.edges.extend(extra.edges);
    bsp.vertices.extend(extra.vertices);
    Ok(first..bsp.surfaces.len())
}

fn rings(quads: &[[V3; 4]]) -> Result<Bsp, String> {
    // Bit 15 flips the plane. Each surface gets its own plane.
    if quads.is_empty() || quads.len() > 0x8000 {
        return Err("corridor needs 1..=32768 surfaces".into());
    }
    let mut bsp = Bsp::default();
    let mut vertices = HashMap::new();
    let mut edges = HashMap::new();
    for (s, q) in quads.iter().enumerate() {
        let side = |i: usize| sub(q[(i + 1) % 4], q[i % 4]);
        let n = cross(side(0), side(1));
        let len = dot(n, n).sqrt();
        if !len.is_finite()
            || len == 0.
            || !q.iter().flatten().all(|v| v.is_finite())
            || (0..4).any(|i| {
                let turn = cross(side(i), side(i + 1))[2];
                !turn.is_finite() || turn <= 0.
            })
        {
            return Err(format!("surface {s} needs a convex CCW floor"));
        }
        let n = n.map(|v| v / len);
        if dot(n, sub(q[3], q[0])).abs() > PLANE_TOLERANCE {
            return Err(format!("non-planar surface {s}"));
        }
        bsp.planes.push(Plane([n[0], n[1], n[2], dot(n, q[0])]));
        let mut corners = [0; 4];
        for (slot, &point) in corners.iter_mut().zip(q) {
            let key = point.map(|v| if v == 0. { 0 } else { v.to_bits() });
            let i = *vertices.entry(key).or_insert_with(|| {
                bsp.vertices.push(Vertex { point, edge: 0 });
                bsp.vertices.len() - 1
            });
            *slot = index(i)?;
        }
        let mut ring = [0; 4];
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            let key = (a.min(b), a.max(b));
            let edge = if let Some(&e) = edges.get(&key) {
                let edge = &mut bsp.edges[usize::from(e)];
                if edge.start_vertex != b || edge.right_surface != NONE {
                    return Err(format!("overlapping edge on surface {s}"));
                }
                edge.right_surface = s as u16;
                e
            } else {
                let e = index(bsp.edges.len())?;
                bsp.edges.push(Edge {
                    start_vertex: a,
                    end_vertex: b,
                    forward_edge: e,
                    reverse_edge: e,
                    left_surface: s as u16,
                    right_surface: NONE,
                });
                edges.insert(key, e);
                e
            };
            bsp.vertices[usize::from(a)].edge = u32::from(edge);
            ring[i] = edge;
        }
        for i in 0..4 {
            let e = &mut bsp.edges[usize::from(ring[i])];
            let next = ring[(i + 1) % 4];
            if e.left_surface == s as u16 {
                e.forward_edge = next;
            } else {
                e.reverse_edge = next;
            }
        }
        bsp.surfaces.push(Surface {
            plane: s as u16,
            first_edge: ring[0],
            flags: 0,
            breakable_surface: 0xff,
            material: 0,
        });
    }
    Ok(bsp)
}

fn index(n: usize) -> Result<u16, String> {
    if n >= usize::from(NONE) {
        return Err("corridor exceeds 16-bit indices".into());
    }
    Ok(n as u16)
}

/// Walk an ordered series of surface refs through the actual sector rings.
/// Require a direct portal on each leg. This checks a specific corridor,
/// without searching for detours, inferring jumps or running actor AI.
pub fn walk(pf: &PathfindingData, surfaces: &[usize], diameter: f32) -> Result<Vec<usize>, String> {
    if surfaces.is_empty() || !diameter.is_finite() || diameter <= 0. {
        return Err("need a route and positive body diameter".into());
    }
    let mut sectors = Vec::new();
    for &s in surfaces {
        let sector = pf
            .refs
            .get(s)
            .and_then(|r| match r.target() {
                tags::pathfinding::RefTarget::Sector(i) if (i as usize) < pf.sectors.len() => {
                    Some(i as usize)
                }
                _ => None,
            })
            .ok_or_else(|| format!("missing direct sector for surface {s}"))?;
        sectors.push(sector);
    }
    for pair in sectors.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let ring = |s| {
            pf.sector_ring(s)
                .ok_or_else(|| format!("broken sector {s}"))
        };
        let arrival = ring(to)?;
        if !ring(from)?.iter().any(|&i| {
            let l = pf.links[i];
            let other = if usize::from(l.left_sector) == from {
                l.right_sector
            } else {
                l.left_sector
            };
            if other == NONE || usize::from(other) != to || !arrival.contains(&i) {
                return false;
            }
            let vertex = |v: u16| pf.vertices.get(usize::from(v));
            let (Some(a), Some(b)) = (vertex(l.vertex1), vertex(l.vertex2)) else {
                return false;
            };
            (a[0] - b[0]).hypot(a[1] - b[1]) >= diameter
        }) {
            return Err(format!("no portal for body from sector {from} to {to}"));
        }
    }
    Ok(sectors)
}
