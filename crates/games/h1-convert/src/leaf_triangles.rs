//! Which render triangles lie in each structure leaf: the leaf runs
//! (`sbsp +0x2c`) and their triangle list (`sbsp +0x4c`) that object
//! lighting reads (docs/games/h1/multiplayer/multiplayer-convert.md,
//! "Object lighting").
//!
//! An object's lighting is the lightmap under it: a ray from its centre
//! (`0x0014af40`) hits the structure's collision, and `0x0014ac60` turns
//! the hit into a render triangle. It takes the hit's leaf (collision
//! record `+0x4c`), reads that structure leaf's run (`+0` the cluster,
//! `+2` an `i16` count, `+4` the first entry), and walks the run's
//! entries in the list at `sbsp +0x4c` (8 bytes: `u16` the triangle's
//! first index, `u16` the triangle, `i32` a 3D node). An entry matches
//! when its node's plane is the hit's plane (record `+0x54`, low 15
//! bits) and the hit lies inside the triangle of the cluster's section;
//! the lightmap texel there is the object's light
//! (`engine::sim_lightmap::object::ray`, `structure_hit`).
//!
//! V (Coagulation, Lockout): every node an entry names is an ancestor of
//! the entry's leaf, its plane one of the leaf's 2D reference planes;
//! entries with no such node hold -1 (2,369 of Coagulation's 24,861).
//! Here a triangle goes down the BSP: split by each plane it crosses, to
//! both sides of a plane it lies on, which becomes its node. Each leaf it
//! reaches in its own cluster gets an entry naming the nearest such node.
//! A triangle on no node's plane is never matched by the engine, so it
//! gets no entry.

use crate::collision::{Kid, Tree};

use crate::structure::Section;
use crate::{Error, Result};

/// How far from a plane a vertex counts as on it: a millimetre in Halo 1
/// units (about 3 mm). Halo 1's render and collision vertices of one
/// surface agree far closer than this.
pub const ON_PLANE: f32 = 1e-3;

/// Size of an entry of the triangle list at `sbsp +0x4c`.
pub const ENTRY: usize = 8;

/// One entry: a section's triangle and the 3D node whose plane it lies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LeafTriangle {
    /// The triangle, in its cluster's section (`indices[3t..3t + 3]`).
    pub triangle: u16,
    /// The 3D node, an ancestor of the leaf, whose plane holds the
    /// triangle.
    pub node: u32,
}

impl LeafTriangle {
    /// The entry as the list stores it: first index, triangle, node.
    pub fn bytes(self) -> [u8; ENTRY] {
        let mut e = [0u8; ENTRY];
        e[0..2].copy_from_slice(&(self.triangle.wrapping_mul(3)).to_le_bytes());
        e[2..4].copy_from_slice(&self.triangle.to_le_bytes());
        e[4..8].copy_from_slice(&self.node.to_le_bytes());
        e
    }
}

/// Each leaf's entries, in triangle order: for leaf `k`, the triangles of
/// section `cluster(k)` that lie on one of its ancestors' planes and
/// reach it.
pub fn leaf_triangles<T: Tree + ?Sized>(
    bsp: &T,
    sections: &[Section],
    cluster: impl Fn(usize) -> usize,
) -> Vec<Vec<LeafTriangle>> {
    let mut out = vec![Vec::new(); bsp.leaf_count()];
    let root = if bsp.node_count() == 0 { Kid::Leaf(0) } else { Kid::Node(0) };
    for (c, s) in sections.iter().enumerate() {
        for (t, tri) in s.indices.chunks_exact(3).enumerate() {
            let Ok(triangle) = u16::try_from(t) else { break };
            let Some(poly) = tri
                .iter()
                .map(|&i| s.vertices.get(usize::from(i)).map(|v| v.position))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            descend(bsp, root, poly, |leaf, node| {
                if cluster(leaf) == c
                    && let Some(list) = out.get_mut(leaf)
                {
                    list.push(LeafTriangle { triangle, node });
                }
            });
        }
    }
    for list in &mut out {
        list.sort_unstable();
        list.dedup();
    }
    out
}

/// The leaf runs (8 bytes a leaf: `i16` cluster as `cluster(k)` gives it,
/// `i16` count, `u32` first entry) and the list they index, from
/// [`leaf_triangles`]. A leaf with more entries than an `i16` counts is
/// an error.
pub fn runs(
    lists: &[Vec<LeafTriangle>],
    cluster: impl Fn(usize) -> u16,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut leaves = Vec::with_capacity(8 * lists.len());
    let mut entries = Vec::new();
    for (k, list) in lists.iter().enumerate() {
        let count = i16::try_from(list.len()).map_err(|_| Error::TooBig {
            what: "render triangles in one leaf",
            value: list.len() as u32,
            max: i16::MAX as u32,
        })?;
        let first = (entries.len() / ENTRY) as u32;
        leaves.extend(cluster(k).to_le_bytes());
        leaves.extend(count.to_le_bytes());
        leaves.extend(first.to_le_bytes());
        entries.extend(list.iter().flat_map(|e| e.bytes()));
    }
    Ok((leaves, entries))
}

/// Sends `poly` down the tree from `child`, calling `reached(leaf, node)`
/// at each leaf a piece of it reaches below a node whose plane it lies
/// on (`node` the nearest).
fn descend<T: Tree + ?Sized>(bsp: &T, child: Kid, poly: Vec<[f32; 3]>, mut reached: impl FnMut(usize, u32)) {
    let mut stack = vec![(child, poly, None::<u32>)];
    while let Some((child, poly, on)) = stack.pop() {
        let n = match child {
            Kid::Solid => continue,
            Kid::Leaf(k) => {
                if let Some(node) = on {
                    reached(k, node);
                }
                continue;
            }
            Kid::Node(n) => n,
        };
        let Some((plane, back, front)) = bsp.node(n) else { continue };
        let Some([a, b, c, d]) = bsp.plane(plane) else { continue };
        let n = n as u32;
        let dist: Vec<f32> = poly.iter().map(|p| a * p[0] + b * p[1] + c * p[2] - d).collect();
        let side = |x: f32| {
            if x > ON_PLANE {
                1
            } else if x < -ON_PLANE {
                -1
            } else {
                0
            }
        };
        let sides: Vec<i8> = dist.iter().map(|&x| side(x)).collect();
        if sides.iter().all(|&s| s == 0) {
            stack.push((back, poly.clone(), Some(n)));
            stack.push((front, poly, Some(n)));
        } else if sides.iter().all(|&s| s >= 0) {
            stack.push((front, poly, on));
        } else if sides.iter().all(|&s| s <= 0) {
            stack.push((back, poly, on));
        } else {
            let (front_kid, back_kid) = (front, back);
            let (front, back) = split(&poly, &dist, &sides);
            if front.len() >= 3 {
                stack.push((front_kid, front, on));
            }
            if back.len() >= 3 {
                stack.push((back_kid, back, on));
            }
        }
    }
}

/// `poly` cut by a plane at signed distances `dist` (sides `sides`): the
/// part in front and the part behind, each keeping the vertices on the
/// plane.
fn split(poly: &[[f32; 3]], dist: &[f32], sides: &[i8]) -> (Vec<[f32; 3]>, Vec<[f32; 3]>) {
    let (mut front, mut back) = (Vec::new(), Vec::new());
    for i in 0..poly.len() {
        let j = (i + 1) % poly.len();
        let (p, s) = (poly[i], sides[i]);
        if s >= 0 {
            front.push(p);
        }
        if s <= 0 {
            back.push(p);
        }
        if s * sides[j] < 0 {
            let t = dist[i] / (dist[i] - dist[j]);
            let q = [0, 1, 2].map(|k| p[k] + t * (poly[j][k] - p[k]));
            front.push(q);
            back.push(q);
        }
    }
    (front, back)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structure::{Vertex, pack, Mesh};

    fn vertex(p: [f32; 3]) -> Vertex {
        Vertex {
            position: p,
            frame: [0; 3],
            texcoord: [0.0; 2],
            lightmap: [0.0; 2],
            incident: 0,
        }
    }

    /// The invented room ([`crate::tests::room`]): the unit cube is leaf
    /// 0, node `i` tests plane `i` (x = 0, x = 1, y = 0, y = 1, z = 0, z =
    /// 1, each facing in). The floor's two triangles lie on node 4's
    /// plane, the ceiling's on node 5's, and a triangle standing in the
    /// middle of the room on none.
    fn room_sections() -> Vec<Section> {
        let mesh = |cluster, tris: Vec<[[f32; 3]; 3]>| Mesh {
            shader: "a".into(),
            page: None,
            cluster,
            vertices: tris.iter().flatten().copied().map(vertex).collect(),
            triangles: (0..tris.len() as u32).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect(),
        };
        pack(
            &[mesh(
                0,
                vec![
                    [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
                    [[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
                    [[0.2, 0.5, 0.2], [0.8, 0.5, 0.2], [0.5, 0.5, 0.8]],
                    [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]],
                ],
            )],
            &[0],
        )
    }

    /// The cause of near-black objects on converted levels: with every
    /// run empty (converter before level version 12), the lighting ray's
    /// structure hit finds no triangle in the hit's leaf, every
    /// direction fails, and an object keeps the default grey lighting
    /// instead of the lightmap under it. Each triangle on the room's
    /// floor and ceiling is now in leaf 0's run under the node of its
    /// plane; the standing one, on no node's plane, is not.
    /// The neutral wide form of the room gives the same runs: one walk
    /// reads both forms ([`crate::collision::Tree`]).
    #[test]
    fn the_wide_form_gives_the_same_runs() {
        let room = crate::tests::room();
        let narrow = crate::collision::convert(&room).unwrap();
        let wide = crate::collision::wide(&room).unwrap();
        let sections = room_sections();
        assert_eq!(leaf_triangles(&wide, &sections, |_| 0), leaf_triangles(&narrow, &sections, |_| 0));
    }

    #[test]
    fn the_rooms_floor_and_ceiling_are_in_its_leaf_under_their_planes_nodes() {
        let bsp = crate::collision::convert(&crate::tests::room()).unwrap();
        let sections = room_sections();
        let lists = leaf_triangles(&bsp, &sections, |_| 0);
        assert_eq!(lists.len(), bsp.leaves.len());
        assert_eq!(
            lists[0],
            [(0, 4), (1, 4), (3, 5)].map(|(triangle, node)| LeafTriangle { triangle, node })
        );
        for e in &lists[0] {
            // What the engine compares: the node's plane is the plane the
            // triangle lies on.
            let plane = bsp.planes[usize::from(bsp.nodes[e.node as usize].plane)].0;
            let s = &sections[0];
            for k in 0..3 {
                let p = s.vertices[usize::from(s.indices[3 * usize::from(e.triangle) + k])].position;
                let d = plane[0] * p[0] + plane[1] * p[1] + plane[2] * p[2] - plane[3];
                assert!(d.abs() <= ON_PLANE, "{e:?}");
            }
        }
        let (leaves, entries) = runs(&lists, |_| 0).unwrap();
        assert_eq!(&leaves[..8], [0, 0, 3, 0, 0, 0, 0, 0]);
        assert_eq!(
            entries,
            [[0, 0, 0, 0, 4, 0, 0, 0], [3, 0, 1, 0, 4, 0, 0, 0], [9, 0, 3, 0, 5, 0, 0, 0]].concat()
        );
    }

    /// A triangle reaches only the leaves of its own cluster: the engine
    /// reads the run's triangles from the leaf's cluster's section.
    #[test]
    fn a_leaf_of_another_cluster_lists_nothing() {
        let bsp = crate::collision::convert(&crate::tests::room()).unwrap();
        let lists = leaf_triangles(&bsp, &room_sections(), |_| 1);
        assert!(lists.iter().all(Vec::is_empty));
    }

    /// A triangle crossing a plane is cut into a piece on each side, both
    /// holding the crossing points.
    #[test]
    fn a_crossing_triangle_is_split_at_the_plane() {
        let poly = vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]];
        let dist = [-1.0, 1.0, -1.0];
        let sides = [-1, 1, -1];
        let (front, back) = split(&poly, &dist, &sides);
        assert_eq!(front, vec![[1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [1.0, 1.0, 0.0]]);
        assert_eq!(back.len(), 4);
    }
}
