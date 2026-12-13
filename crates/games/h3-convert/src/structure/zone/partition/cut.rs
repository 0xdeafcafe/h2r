//! Select complete cells from a validated source BSP. An omitted subtree
//! becomes solid. Never bypass a one-sided split: its plane bounds the
//! retained cell, even when the other child is no longer present.

use super::Converted;
use crate::{Result, invalid};
use collision_build::cell::{TOUCH, V, dot, plane_of, wide};
use tags::collision::{Bsp, Child, Child2d, Leaf};

pub(super) struct Cut {
    pub(super) bsp: Bsp,
    pub(super) clusters: Vec<u16>,
    pub(super) surfaces: Vec<Option<usize>>,
    pub(super) planes: Vec<Option<usize>>,
}

fn references(leaf: Leaf) -> std::ops::Range<usize> {
    let start = if leaf.ref_count == 0 {
        0
    } else {
        leaf.first_ref as usize
    };
    start..start + leaf.ref_count as usize
}

pub(super) fn seam_leaves(c: &Converted, removed: &[bool]) -> Result<Vec<bool>> {
    let src = &c.collision;
    let mut touching = vec![false; src.leaves.len()];
    let mut faces = Vec::new();
    for (&leaf, hit) in src.leaves.iter().zip(&mut touching) {
        for r in &src.refs[references(leaf)] {
            faces.clear();
            collision_build::cell::surfaces_2d(src, r.target(), &mut faces)
                .map_err(|e| invalid(e.to_string()))?;
            if faces.iter().any(|&f| removed[f as usize]) {
                *hit = true;
                break;
            }
        }
    }
    Ok(touching)
}

// Crossing does not switch the active slot until the player's root has
// entered the other member. Keep five world units around each seam face.
const MARGIN: f64 = 5.0;

// If x in a child cell is within MARGIN of a point p on the portal,
// p lies inside that child's half-space expanded by MARGIN. Carry those
// possible p through all ancestors. A tangent point or line suffices.
// Only this temporary polygon is clipped, never a collision surface.
fn clipped(poly: &[V], normal: V, d: f64, side: f64) -> Vec<V> {
    let offset = MARGIN * dot(normal, normal).sqrt() + TOUCH;
    let distance = |p| side * (dot(normal, p) - d) + offset;
    let mut out = Vec::with_capacity(poly.len() + 1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (da, db) = (distance(a), distance(b));
        if da >= 0.0 {
            out.push(a);
        }
        if (da > 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) {
            let t = da / (da - db);
            out.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t));
        }
    }
    out
}

// One box around all faces also covers distant terrain between crossings.
// Union the leaves reached by each face and pin all original references
// to shared 2D trees, including references outside the geometric margin.
fn corridor(c: &Converted, keep: &[bool], removed: &[bool]) -> Result<Vec<bool>> {
    let src = &c.collision;
    if src.nodes.is_empty() || !removed.contains(&true) {
        return Err(invalid("partition corridor has no bounded seam"));
    }
    let mut live = seam_leaves(c, removed)?;
    let mut stack = Vec::new();
    let mut visits = 0usize;
    for (face, &paired) in removed.iter().enumerate() {
        if !paired {
            continue;
        }
        let poly: Vec<_> = src
            .surface_ring(face)
            .into_iter()
            .map(|i| wide(src.vertices[i].point))
            .collect();
        if poly.len() < 3 {
            return Err(invalid("partition corridor has a degenerate face"));
        }
        stack.push((Child::Node(0), poly));
        while let Some((child, poly)) = stack.pop() {
            visits += 1;
            if visits > 1 << 23 {
                return Err(invalid("partition corridor exceeds clipping budget"));
            }
            match child {
                Child::None => {}
                Child::Leaf(i) => live[i as usize] = true,
                Child::Node(i) => {
                    let n = src.nodes[i as usize];
                    let (normal, d) =
                        plane_of(src, n.plane as usize).map_err(|e| invalid(e.to_string()))?;
                    for (child, side) in [(n.back, -1.), (n.front, 1.)] {
                        if child != Child::None {
                            let part = clipped(&poly, normal, d, side);
                            if !part.is_empty() {
                                stack.push((child, part));
                            }
                        }
                    }
                }
            }
        }
    }
    let mut missing = keep.to_vec();
    for (&cluster, &selected) in c.leaf_clusters.iter().zip(&live) {
        if selected {
            missing[cluster as usize] = false;
        }
    }
    if missing.contains(&true) {
        return Err(invalid("partition corridor omits a required cluster"));
    }
    Ok(live)
}

// Keep the original order, especially the 3D root, the navigation surface
// IDs, contiguous leaf reference runs, and the six final spill planes.
fn numbering(used: &[bool]) -> Vec<Option<usize>> {
    let mut next = 0..;
    used.iter()
        .map(|&yes| if yes { next.next() } else { None })
        .collect()
}

fn rows<T: Copy>(src: &[T], ids: &[Option<usize>]) -> Vec<T> {
    src.iter()
        .zip(ids)
        .filter_map(|(&v, i)| i.map(|_| v))
        .collect()
}

fn branches(src: &Bsp, leaves: &[Option<usize>]) -> Result<Vec<Option<usize>>> {
    if src.nodes.is_empty() {
        return Err(invalid("partition needs a collision root"));
    }
    let mut live = vec![false; src.nodes.len()];
    let mut done = vec![false; src.nodes.len()];
    let mut stack = vec![(0, false)];
    while let Some((i, visited)) = stack.pop() {
        if done[i] {
            continue;
        }
        let node = src.nodes[i];
        let children = [node.back, node.front];
        if !visited {
            stack.push((i, true));
            for child in children {
                if let Child::Node(j) = child {
                    stack.push((j as usize, false));
                }
            }
        } else {
            live[i] = children.into_iter().any(|child| match child {
                Child::None => false,
                Child::Leaf(j) => leaves[j as usize].is_some(),
                Child::Node(j) => live[j as usize],
            });
            done[i] = true;
        }
    }
    if !live[0] {
        return Err(invalid("partition contains no reachable open cells"));
    }
    Ok(numbering(&live))
}

fn index(ids: &[Option<usize>], i: u16) -> Result<u16> {
    ids.get(i as usize)
        .copied()
        .flatten()
        .and_then(|j| u16::try_from(j).ok())
        .ok_or_else(|| invalid(format!("partition lost required index {i}")))
}

/// The caller has checked the source trees, all index ranges and cycles.
pub(super) fn select(c: &Converted, keep: &[bool], removed: &[bool], narrow: bool) -> Result<Cut> {
    let src = &c.collision;
    let selected = if narrow {
        corridor(c, keep, removed)?
    } else {
        c.leaf_clusters.iter().map(|&i| keep[i as usize]).collect()
    };
    let leaves = numbering(&selected);
    let nodes = branches(src, &leaves)?;
    let mut planes = vec![false; src.planes.len()];
    let mut refs = vec![false; src.refs.len()];
    let mut nodes_2d = vec![false; src.nodes_2d.len()];
    let mut surfaces = vec![false; src.surfaces.len()];
    let mut pending = Vec::new();
    for p in &c.visibility.portals {
        *planes
            .get_mut(p.plane as usize)
            .ok_or_else(|| invalid("partition visibility plane"))? = true;
    }
    for (node, id) in src.nodes.iter().zip(&nodes) {
        if id.is_some() {
            planes[node.plane as usize] = true;
        }
    }
    for (&leaf, id) in src.leaves.iter().zip(&leaves) {
        if id.is_some() {
            refs[references(leaf)].fill(true);
        }
    }
    for (r, &used) in src.refs.iter().zip(&refs) {
        if used {
            planes[(r.plane & 0x7fff) as usize] = true;
            pending.push(r.target());
        }
    }
    while let Some(child) = pending.pop() {
        match child {
            Child2d::Surface(i) => surfaces[i as usize] = true,
            Child2d::Node(i) => {
                if !std::mem::replace(&mut nodes_2d[i as usize], true) {
                    let n = src.nodes_2d[i as usize];
                    pending.extend([n.back, n.front]);
                }
            }
        }
    }
    for ((s, &seam), &used) in src.surfaces.iter().zip(removed).zip(&surfaces) {
        if used {
            planes[(s.plane & 0x7fff) as usize] = true;
        } else if seam {
            return Err(invalid("partition would omit a paired seam face"));
        }
    }
    let planes = numbering(&planes);
    let refs = numbering(&refs);
    let nodes_2d = numbering(&nodes_2d);
    let surfaces = numbering(&surfaces);
    let mut out = Bsp {
        unknown_00: src.unknown_00,
        nodes: rows(&src.nodes, &nodes),
        planes: rows(&src.planes, &planes),
        leaves: rows(&src.leaves, &leaves),
        refs: rows(&src.refs, &refs),
        nodes_2d: rows(&src.nodes_2d, &nodes_2d),
        surfaces: rows(&src.surfaces, &surfaces),
        ..Bsp::default()
    };
    let child = |v| match v {
        Child::None => Child::None,
        Child::Node(i) => nodes[i as usize].map_or(Child::None, |j| Child::Node(j as u32)),
        Child::Leaf(i) => leaves[i as usize].map_or(Child::None, |j| Child::Leaf(j as u32)),
    };
    for node in &mut out.nodes {
        node.plane = index(&planes, node.plane)?;
        node.back = child(node.back);
        node.front = child(node.front);
    }
    for leaf in &mut out.leaves {
        if leaf.ref_count != 0 {
            leaf.first_ref =
                refs[leaf.first_ref as usize].ok_or_else(|| invalid("partition leaf run"))? as u32;
        }
    }
    let target = |v| -> Result<Child2d> {
        Ok(match v {
            Child2d::Node(i) => Child2d::Node(index(&nodes_2d, i)?),
            Child2d::Surface(i) => Child2d::Surface(index(&surfaces, i)?),
        })
    };
    let plane = |p: u16| index(&planes, p & 0x7fff).map(|i| i | (p & 0x8000));
    for r in &mut out.refs {
        r.plane = plane(r.plane)?;
        r.node = target(r.target())?.raw();
    }
    for n in &mut out.nodes_2d {
        n.back = target(n.back)?;
        n.front = target(n.front)?;
    }
    for s in &mut out.surfaces {
        s.plane = plane(s.plane)?;
    }
    rings(src, &mut out, &surfaces)?;
    Ok(Cut {
        bsp: out,
        clusters: rows(&c.leaf_clusters, &leaves),
        surfaces,
        planes,
    })
}

// Each retained face keeps its entire polygon. An edge formerly shared
// with an omitted face becomes a boundary; its unused successor is still
// required to be a valid edge index by the H2 collision reader.
fn rings(src: &Bsp, out: &mut Bsp, surfaces: &[Option<usize>]) -> Result<()> {
    let face = |i: u16| {
        surfaces
            .get(i as usize)
            .copied()
            .flatten()
            .map_or(u16::MAX, |v| v as u16)
    };
    let mut incident = vec![None; src.vertices.len()];
    let edges = numbering(
        &src.edges
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let used = face(e.left_surface) != u16::MAX || face(e.right_surface) != u16::MAX;
                if used {
                    incident[e.start_vertex as usize] = Some(i);
                    incident[e.end_vertex as usize] = Some(i);
                }
                used
            })
            .collect::<Vec<_>>(),
    );
    let vertices = numbering(&incident.iter().map(Option::is_some).collect::<Vec<_>>());
    out.edges = rows(&src.edges, &edges);
    for s in &mut out.surfaces {
        s.first_edge = index(&edges, s.first_edge)?;
    }
    for (i, e) in out.edges.iter_mut().enumerate() {
        e.start_vertex = index(&vertices, e.start_vertex)?;
        e.end_vertex = index(&vertices, e.end_vertex)?;
        e.left_surface = face(e.left_surface);
        e.right_surface = face(e.right_surface);
        e.forward_edge = if e.left_surface == u16::MAX {
            i as u16
        } else {
            index(&edges, e.forward_edge)?
        };
        e.reverse_edge = if e.right_surface == u16::MAX {
            i as u16
        } else {
            index(&edges, e.reverse_edge)?
        };
    }
    for (&v, fallback) in src.vertices.iter().zip(incident) {
        if let Some(i) = fallback {
            let edge = edges[v.edge as usize]
                .or(edges[i])
                .ok_or_else(|| invalid("partition vertex edge"))?;
            out.vertices.push(tags::collision::Vertex {
                edge: edge as u32,
                ..v
            });
        }
    }
    Ok(())
}
