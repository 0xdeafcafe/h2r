//! Union of the open cells of two adjacent structures. Their enclosing
//! boxes overlap, and each mesh seals both sides of the common seam.

use collision_build::cell::{Cell, plane_of};
use tags::collision::{Bsp, Child, Child2d, LEAF_FIRST_LIMIT, Node3d};

use crate::{Result, invalid};

/// An input surface either becomes a surface of the zone or is an
/// interior seam face. Keep the table for navigation and picking.
pub(super) fn append(
    out: &mut Bsp,
    mut src: Bsp,
    removed: &[bool],
    material: usize,
) -> Result<Vec<Option<u16>>> {
    if removed.len() != src.surfaces.len() {
        return Err(invalid("zone collision surface map length"));
    }
    let (planes, nodes, edges, verts) = (
        out.planes.len(),
        out.nodes_2d.len(),
        out.edges.len(),
        out.vertices.len(),
    );
    let mut next = out.surfaces.len();
    for (what, count, max) in [
        ("planes", planes + src.planes.len(), 0x8000),
        ("2D nodes", nodes + src.nodes_2d.len(), 0x8000),
        (
            "surfaces",
            next + removed.iter().filter(|&&r| !r).count(),
            0x7fff,
        ),
        ("edges", edges + src.edges.len(), 0x10000),
        ("vertices", verts + src.vertices.len(), 0x10000),
        ("leaves", out.leaves.len() + src.leaves.len(), 0x7fffff),
        (
            "references",
            out.refs.len() + src.refs.len(),
            LEAF_FIRST_LIMIT as usize,
        ),
    ] {
        if count > max {
            return Err(invalid(format!(
                "zone collision has {count} {what}, limit {max}"
            )));
        }
    }
    let surfaces: Vec<_> = removed
        .iter()
        .map(|&remove| {
            if remove {
                None
            } else {
                next += 1;
                Some((next - 1) as u16)
            }
        })
        .collect();
    let surface = |i: u16| -> Result<u16> {
        if i == u16::MAX {
            return Ok(i);
        }
        surfaces
            .get(i as usize)
            .map(|s| s.unwrap_or(u16::MAX))
            .ok_or_else(|| invalid(format!("zone collision surface {i} out of range")))
    };
    // A seam plane may be a whole 2D tree. Remove its references
    // entirely so no leaf lookup or volume query hits a portal as a wall.
    let mut keep = Vec::with_capacity(src.nodes_2d.len());
    let mut indices = Vec::with_capacity(src.nodes_2d.len());
    let mut kept = 0;
    for i in 0..src.nodes_2d.len() {
        let mut hits = Vec::new();
        collision_build::cell::surfaces_2d(&src, Child2d::Node(i as u16), &mut hits)
            .map_err(|e| invalid(e.to_string()))?;
        let mut n = 0;
        for &hit in &hits {
            if surface(hit)? != u16::MAX {
                n += 1;
            }
        }
        if n > 0 && n != hits.len() {
            return Err(invalid(
                "zone seam shares a 2D search tree with a solid face",
            ));
        }
        keep.push(n > 0);
        indices.push(if n > 0 {
            kept += 1;
            Some((nodes + kept - 1) as u16)
        } else {
            None
        });
    }
    let child = |c: Child2d| -> Result<Option<Child2d>> {
        Ok(match c {
            Child2d::Node(i) => indices
                .get(i as usize)
                .ok_or_else(|| invalid("zone 2D node index out of range"))?
                .map(Child2d::Node),
            Child2d::Surface(0x7fff) => None,
            Child2d::Surface(i) => {
                let target = surface(i)?;
                (target != u16::MAX).then_some(Child2d::Surface(target))
            }
        })
    };
    let plane = |p: u16| -> Result<u16> {
        let index = (p & 0x7fff) as usize + planes;
        if index >= 0x8000 {
            return Err(invalid("zone plane index overflow"));
        }
        Ok(index as u16 | (p & 0x8000))
    };
    let mut offsets = Vec::with_capacity(src.refs.len() + 1);
    offsets.push(out.refs.len());
    for mut r in src.refs {
        if let Some(c) = child(r.target())? {
            r.plane = plane(r.plane)?;
            r.node = c.raw();
            out.refs.push(r);
        }
        offsets.push(out.refs.len());
    }
    for leaf in &mut src.leaves {
        if leaf.ref_count == 0 {
            continue;
        }
        let first = leaf.first_ref as usize;
        let last = first + leaf.ref_count as usize;
        if last >= offsets.len() {
            return Err(invalid("zone leaf references out of bounds"));
        }
        leaf.ref_count = (offsets[last] - offsets[first]) as u8;
        leaf.first_ref = if leaf.ref_count == 0 {
            0xffff
        } else {
            offsets[first] as u32
        };
    }
    for (mut n, keep) in src.nodes_2d.into_iter().zip(keep) {
        if keep {
            n.back = child(n.back)?.ok_or_else(|| invalid("missing zone 2D back child"))?;
            n.front = child(n.front)?.ok_or_else(|| invalid("missing zone 2D front child"))?;
            out.nodes_2d.push(n);
        }
    }
    let shift = |i: u16, by: usize| {
        u16::try_from(i as usize + by).map_err(|_| invalid("zone index overflow"))
    };
    // Partition cuts leave gaps in the input indices. Allocate a bit
    // only on the first retained face of a pane in this member.
    let mut next_bit = out.surfaces.iter().filter(|s| s.flags & 8 != 0)
        .map(|s| usize::from(s.breakable_surface) + 1).max().unwrap_or(0);
    let mut assigned = [u8::MAX; 256];
    for (mut s, &remove) in src.surfaces.into_iter().zip(removed) {
        if remove {
            continue;
        }
        if s.flags & 8 != 0 {
            if s.breakable_surface == u8::MAX {
                return Err(invalid("missing zone breakable surface bit"));
            }
            let bit = &mut assigned[usize::from(s.breakable_surface)];
            if *bit == u8::MAX {
                if next_bit >= usize::from(u8::MAX) {
                    return Err(invalid("zone exceeds Halo 2's breakable surface mask"));
                }
                *bit = next_bit as u8;
                next_bit += 1;
            }
            s.breakable_surface = *bit;
        }
        s.plane = plane(s.plane)?;
        s.first_edge = shift(s.first_edge, edges)?;
        s.material = shift(s.material, material)?;
        out.surfaces.push(s);
    }
    for e in &mut src.edges {
        e.start_vertex = shift(e.start_vertex, verts)?;
        e.end_vertex = shift(e.end_vertex, verts)?;
        e.forward_edge = shift(e.forward_edge, edges)?;
        e.reverse_edge = shift(e.reverse_edge, edges)?;
        e.left_surface = surface(e.left_surface)?;
        e.right_surface = surface(e.right_surface)?;
    }
    for vertex in &mut src.vertices {
        vertex.edge = vertex
            .edge
            .checked_add(edges as u32)
            .ok_or_else(|| invalid("zone vertex edge overflow"))?;
    }
    out.planes.append(&mut src.planes);
    out.leaves.append(&mut src.leaves);
    out.edges.append(&mut src.edges);
    out.vertices.append(&mut src.vertices);
    Ok(surfaces)
}

// Copy the second tree into the first tree's solid cells. A child whose
// half-space misses the current convex cell is unreachable. Pruning those
// sides keeps one parent per node and avoids replaying an entire BSP at
// every solid edge. Leaves still refer to their original 2D search trees.
struct Union<'a> {
    a: &'a Bsp,
    b: &'a Bsp,
    nodes: Vec<Node3d>,
    visits: usize,
}

impl Union<'_> {
    fn cut(&mut self, second: bool, child: Child, cell: &Cell, depth: usize) -> Result<Child> {
        self.visits += 1;
        if depth > 2 * h1_convert::collision::MAX_DEPTH || self.visits > 1 << 23 {
            return Err(invalid("zone collision tree exceeds clipping budget"));
        }
        let tree = if second { self.b } else { self.a };
        let i = match child {
            Child::None if !second => return self.cut(true, Child::Node(0), cell, depth),
            Child::None => return Ok(Child::None),
            Child::Leaf(i) => {
                if i as usize >= tree.leaves.len() {
                    return Err(invalid("zone collision leaf out of bounds"));
                }
                return Ok(Child::Leaf(if second {
                    i + self.a.leaves.len() as u32
                } else {
                    i
                }));
            }
            Child::Node(i) => i as usize,
        };
        let n = *tree
            .nodes
            .get(i)
            .ok_or_else(|| invalid("zone collision node out of bounds"))?;
        let (normal, dist) =
            plane_of(tree, n.plane as usize).map_err(|e| invalid(e.to_string()))?;
        let back = cell.clip(normal, dist, false);
        let front = cell.clip(normal, dist, true);
        if back.is_empty() && front.is_empty() {
            return Err(invalid("zone collision split lost both halves of a cell"));
        }
        if back.is_empty() {
            return self.cut(second, n.front, &front, depth + 1);
        }
        if front.is_empty() {
            return self.cut(second, n.back, &back, depth + 1);
        }
        let id = self.nodes.len();
        self.nodes.push(n);
        let back = self.cut(second, n.back, &back, depth + 1)?;
        let front = self.cut(second, n.front, &front, depth + 1)?;
        if back == front {
            self.nodes.pop();
            return Ok(back);
        }
        let plane = if second {
            n.plane as usize + self.a.planes.len()
        } else {
            n.plane as usize
        };
        if plane >= 0x8000 {
            return Err(invalid("zone collision plane overflow"));
        }
        self.nodes[id] = Node3d {
            plane: plane as u16,
            back,
            front,
        };
        Ok(Child::Node(id as u32))
    }
}

pub(super) fn union(a: &Bsp, b: &Bsp, bounds: [f32; 6]) -> Result<Vec<Node3d>> {
    let cell = Cell::cube(
        std::array::from_fn(|i| f64::from(bounds[2 * i]) - 1.0),
        std::array::from_fn(|i| f64::from(bounds[2 * i + 1]) + 1.0),
    );
    let mut u = Union {
        a,
        b,
        nodes: Vec::new(),
        visits: 0,
    };
    if u.cut(false, Child::Node(0), &cell, 0)? != Child::Node(0) {
        return Err(invalid("zone has no collision root"));
    }
    Ok(u.nodes)
}
