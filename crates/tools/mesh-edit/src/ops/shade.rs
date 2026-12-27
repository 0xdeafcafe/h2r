//! Which edges look sharp (`MeshOp::SmoothNormals`): the corners of a vert
//! share a normal where their faces meet at no more than an angle.

use std::collections::BTreeSet;

use crate::attrs::dirty;
use crate::error::MeshError;
use crate::ids::{FaceId, LoopId};
use crate::math;
use crate::mesh::{Mesh, edge_flags};

impl Mesh {
    /// The selected faces shaded round where two of them meet at no more
    /// than `angle` degrees, and sharp everywhere else, their border with
    /// the rest included. Moves nothing. The edges are flagged to match.
    pub(crate) fn smooth_normals(&mut self, angle: f32) -> Result<(), MeshError> {
        if !angle.is_finite() {
            return Err(MeshError::BadInput("the angle is not a number".into()));
        }
        let scope: BTreeSet<FaceId> = self.selected_faces().into_iter().collect();
        if scope.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        let least = angle.clamp(0.0, 180.0).to_radians().cos() - 1e-5;
        let edges: BTreeSet<_> = scope.iter().flat_map(|&f| self.face_edges(f)).collect();
        for e in edges {
            let round = match self.edge_faces(e).as_slice() {
                [a, b] => scope.contains(a) && scope.contains(b) && math::dot(self.face_normal(*a), self.face_normal(*b)) >= least,
                _ => false,
            };
            let flags = &mut self.e_mut(e).flags;
            *flags = if round { *flags & !edge_flags::SHARP } else { *flags | edge_flags::SHARP };
        }
        let verts: BTreeSet<_> = scope.iter().flat_map(|&f| self.face_verts(f)).collect();
        let mut updates = Vec::new();
        for v in verts {
            let mut left: Vec<LoopId> = self.vert_loops(v).into_iter().filter(|&l| scope.contains(&self.loop_face(l))).collect();
            while let Some(first) = left.pop() {
                // The corners reached from the first over round edges.
                let mut fan = vec![first];
                let mut at = 0;
                while let Some(&l) = fan.get(at) {
                    at += 1;
                    for e in [self.loop_edge(l), self.loop_edge(self.loop_prev(l))] {
                        if self.edge_flags(e) & edge_flags::SHARP != 0 {
                            continue;
                        }
                        let faces = self.edge_faces(e);
                        let (next, rest) = left.into_iter().partition(|&o| faces.contains(&self.loop_face(o)));
                        fan.extend::<Vec<LoopId>>(next);
                        left = rest;
                    }
                }
                let n = self.fan_normal(&fan, self.corner(first).normal);
                updates.extend(fan.into_iter().map(|l| (l, n)));
            }
        }
        for (l, n) in updates {
            let attrs = &mut self.l_mut(l).attrs;
            attrs.normal = n;
            attrs.dirty |= dirty::NORMAL | dirty::FRAME;
        }
        Ok(())
    }
}
