//! The seal checker of BSP surgery (docs/apps/studio/bsp-surgery.md, "The
//! seal checker"): every edge of one or more meshes, their corners welded
//! by exact position, with the faces that use it counted. One face is an
//! **open** edge, three or more a **non-manifold** edge.
//!
//! A structure's clusters are separate meshes that meet at their portals,
//! so the checker takes them together: an edge two clusters share by
//! position is whole.

use std::collections::{BTreeMap, BTreeSet};

use crate::math::{self, Vec3};
use crate::mesh::Mesh;

/// A position as its bits: exact welding, no tolerance.
type Key = [u32; 3];

fn key(p: Vec3) -> Key {
    // +0.0 and -0.0 are one place.
    p.map(|c| if c == 0.0 { 0 } else { c.to_bits() })
}

/// An edge by its two ends, the lesser key first.
type EdgeKey = (Key, Key);

/// What [`seal`] found: the open and non-manifold edges, each by its two
/// end points, sorted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seal {
    pub open: Vec<[Vec3; 2]>,
    pub non_manifold: Vec<[Vec3; 2]>,
}

impl Seal {
    /// No open edge and no non-manifold edge.
    pub fn is_sealed(&self) -> bool {
        self.open.is_empty() && self.non_manifold.is_empty()
    }

    /// What `self` (after a step) has that `before` did not: every open
    /// edge `before` did not have, by position, nor had as a part of a
    /// longer one (a level's own rim, cut across), and, when `self` has more
    /// non-manifold edges than `before` plus `allowed` (a copied piece's
    /// own), its non-manifold edges `before` did not have.
    pub fn added_since(&self, before: &Seal, allowed: usize) -> Seal {
        let keys = |edges: &[[Vec3; 2]]| -> BTreeSet<EdgeKey> { edges.iter().map(|e| edge_key(e[0], e[1])).collect() };
        let (open_before, nm_before) = (keys(&before.open), keys(&before.non_manifold));
        let new = self.open.iter().filter(|e| !open_before.contains(&edge_key(e[0], e[1])));
        let open = new.filter(|e| !before.open.iter().any(|whole| is_part(e, whole))).copied().collect();
        let non_manifold = if self.non_manifold.len() > before.non_manifold.len() + allowed {
            self.non_manifold.iter().filter(|e| !nm_before.contains(&edge_key(e[0], e[1]))).copied().collect()
        } else {
            Vec::new()
        };
        Seal { open, non_manifold }
    }
}

/// How far a corner put on an edge may be off it.
const ON: f32 = 1e-3;

/// Whether both ends of `part` lie on `whole`.
fn is_part(part: &[Vec3; 2], whole: &[Vec3; 2]) -> bool {
    let along = math::sub(whole[1], whole[0]);
    let long = math::dot(along, along);
    part.iter().all(|&p| {
        let from = math::sub(p, whole[0]);
        let at = (math::dot(from, along) / long.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
        math::length(math::sub(from, math::scale(along, at))) < ON
    })
}

fn edge_key(a: Vec3, b: Vec3) -> EdgeKey {
    let (a, b) = (key(a), key(b));
    if a <= b { (a, b) } else { (b, a) }
}

/// Every edge of `meshes` with one face (open) or three or more
/// (non-manifold), corners welded by exact position across the meshes. An
/// edge whose ends weld to one point is not an edge.
pub fn seal(meshes: &[&Mesh]) -> Seal {
    let mut count: BTreeMap<EdgeKey, (usize, [Vec3; 2])> = BTreeMap::new();
    for mesh in meshes {
        for f in mesh.face_ids() {
            let p = mesh.face_positions(f);
            for i in 0..p.len() {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                let k = edge_key(a, b);
                if k.0 == k.1 {
                    continue;
                }
                let ends = if key(a) <= key(b) { [a, b] } else { [b, a] };
                count.entry(k).or_insert((0, ends)).0 += 1;
            }
        }
    }
    let mut out = Seal::default();
    for (n, ends) in count.into_values() {
        match n {
            1 => out.open.push(ends),
            2 => {}
            _ => out.non_manifold.push(ends),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn a_cube_is_sealed_an_open_box_has_its_rim_and_a_fin_is_non_manifold() {
        assert!(seal(&[&fixtures::cube(2.0)]).is_sealed());
        let open = seal(&[&fixtures::open_box(2.0)]);
        assert_eq!((open.open.len(), open.non_manifold.len()), (4, 0));
        // Every open edge of the box is on its top rim.
        assert!(open.open.iter().all(|e| e[0][2] == 1.0 && e[1][2] == 1.0));
        let fin = seal(&[&fixtures::fin()]);
        assert_eq!(fin.non_manifold.len(), 1);
    }

    #[test]
    fn a_rim_that_was_open_is_not_opened_by_dividing_it() {
        let before = Seal { open: vec![[[0.0; 3], [4.0, 2.0, 0.0]]], non_manifold: Vec::new() };
        let halves = vec![[[0.0; 3], [2.0, 1.0, 0.0]], [[2.0, 1.0, 0.0], [4.0, 2.0, 0.0]]];
        let now = Seal { open: halves.clone(), non_manifold: Vec::new() };
        assert!(now.added_since(&before, 0).is_sealed());
        // One that leaves the rim is new, and so is one past its end.
        let off = [[2.0, 1.0, 0.0], [2.0, 1.0, 1.0]];
        let past = [[2.0, 1.0, 0.0], [6.0, 3.0, 0.0]];
        let now = Seal { open: [halves, vec![off, past]].concat(), non_manifold: Vec::new() };
        assert_eq!(now.added_since(&before, 0).open, vec![off, past]);
    }

    #[test]
    fn meshes_meeting_by_position_seal_each_other() {
        // A cube cut in two along z = 0: each half is open, the two
        // together are whole.
        let lower = fixtures::open_box(2.0);
        let mut upper = fixtures::open_box(2.0);
        for v in upper.vert_ids().collect::<Vec<_>>() {
            let p = upper.position(v);
            upper.set_position(v, [p[0], p[1], 2.0 - p[2]]);
        }
        assert_eq!(seal(&[&lower]).open.len(), 4);
        assert!(seal(&[&lower, &upper]).is_sealed());
    }

    #[test]
    fn added_since_names_only_new_edges() {
        let before = seal(&[&fixtures::open_box(2.0)]);
        let after = seal(&[&fixtures::open_box(2.0), &fixtures::fin()]);
        let added = after.added_since(&before, 0);
        // The fin's own rim and its three-face edge are new; the box's rim is not.
        assert!(added.open.iter().all(|e| !before.open.contains(e)));
        assert_eq!(added.non_manifold.len(), 1);
        // A copy that brings its own non-manifold edge is allowed it.
        assert!(after.added_since(&before, 1).non_manifold.is_empty());
        assert!(before.added_since(&before, 0).is_sealed());
    }
}
