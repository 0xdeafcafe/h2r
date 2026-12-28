//! `Slice` and `Mirror`: the selected faces cut in two by a plane, and
//! turned over or copied across one. `SplitEdge`: corners put on an edge
//! where another mesh has them.
//!
//! The front of the plane is the side its normal points to. A corner
//! within [`ON`] of the plane is on it and is not cut again, so a slice
//! through existing corners makes none.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::attrs::{Corner, dirty};
use crate::error::MeshError;
use crate::ids::{EdgeId, FaceId, VertId};
use crate::math::{self, Vec3};
use crate::mesh::{Mesh, Poly, face_flags};
use crate::triangulate::triangulate;

/// How near the plane a corner is on it, world units.
pub(crate) const ON: f32 = 1e-4;

/// What `MeshOp::Slice` leaves.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SliceKeep {
    /// Both halves; the front one is selected.
    #[default]
    Both,
    /// The half in front of the plane.
    Front,
    /// The half behind it.
    Back,
}

/// A plane by a point on it and its unit normal.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Plane {
    pub(crate) point: Vec3,
    pub(crate) normal: Vec3,
}

impl Plane {
    pub(crate) fn new(point: Vec3, normal: Vec3) -> Result<Plane, MeshError> {
        let n = math::normalize(normal);
        if n == [0.0; 3] || !point.iter().chain(&n).all(|v| v.is_finite()) {
            return Err(MeshError::BadInput("the plane has no direction".into()));
        }
        Ok(Plane { point, normal: n })
    }

    pub(crate) fn height(&self, p: Vec3) -> f32 {
        math::dot(self.normal, math::sub(p, self.point))
    }

    /// 1 in front, -1 behind, 0 on it.
    pub(crate) fn side(&self, p: Vec3) -> i8 {
        let h = self.height(p);
        if h > ON {
            1
        } else if h < -ON {
            -1
        } else {
            0
        }
    }

    fn turn(&self, v: Vec3) -> Vec3 {
        math::sub(v, math::scale(self.normal, 2.0 * math::dot(self.normal, v)))
    }

    fn reflect(&self, p: Vec3) -> Vec3 {
        math::sub(p, math::scale(self.normal, 2.0 * self.height(p)))
    }

    fn corner(&self, c: &Corner) -> Corner {
        Corner {
            normal: self.turn(c.normal),
            binormal: self.turn(c.binormal),
            tangent: self.turn(c.tangent),
            light_dir: self.turn(c.light_dir),
            dirty: dirty::ALL,
            ..*c
        }
    }
}

/// What [`Mesh::cut_faces`] did.
pub(crate) struct PlaneCut {
    /// The corners it put on the plane.
    pub(crate) on: BTreeSet<VertId>,
    /// Each face cut, with the part of it that is a new face.
    pub(crate) splits: Vec<(FaceId, FaceId)>,
}

impl Mesh {
    /// Cuts `e` where `plane` crosses it. Both ends clear of the plane on
    /// opposite sides, else nothing. The new corner is reckoned from the
    /// end that sorts first, so the copies of one edge in two meshes are
    /// cut at the very same point.
    fn cut_edge_at(&mut self, e: EdgeId, plane: Plane) -> Result<Option<VertId>, MeshError> {
        let [a, b] = self.edge_verts(e);
        let (pa, pb) = (self.position(a), self.position(b));
        if plane.side(pa) * plane.side(pb) >= 0 {
            return Ok(None);
        }
        let first = pa.iter().zip(&pb).map(|(x, y)| x.total_cmp(y)).find(|o| o.is_ne());
        let (from, ha, hb) = if first == Some(std::cmp::Ordering::Greater) {
            (b, plane.height(pb), plane.height(pa))
        } else {
            (a, plane.height(pa), plane.height(pb))
        };
        Ok(self.split_edge(e, from, &[ha / (ha - hb)])?.first().copied())
    }

    /// `SplitEdge`: `edge` gets a corner at each of `points`, exactly
    /// there, in their order along it. A point past an end is refused.
    pub(crate) fn split_edge_at(&mut self, edge: EdgeId, points: &[Vec3]) -> Result<(), MeshError> {
        if !self.is_edge(edge) {
            return Err(MeshError::Dead);
        }
        let [a, b] = self.edge_verts(edge);
        let from = self.position(a);
        let along = math::sub(self.position(b), from);
        let len2 = math::dot(along, along);
        let mut at: Vec<(f32, Vec3)> =
            points.iter().map(|&p| (math::dot(math::sub(p, from), along) / len2, p)).collect();
        if at.is_empty() || !at.iter().all(|(t, _)| *t > 0.0 && *t < 1.0) {
            return Err(MeshError::BadInput("a corner to add is not between the edge's ends".into()));
        }
        at.sort_by(|x, y| x.0.total_cmp(&y.0));
        let ts: Vec<f32> = at.iter().map(|x| x.0).collect();
        for (v, (_, p)) in self.split_edge(edge, a, &ts)?.into_iter().zip(at) {
            self.set_position(v, p);
        }
        Ok(())
    }

    /// The times a face's outline goes from one side of the plane to the
    /// other: two for one clean cut, more for a face that turns back.
    pub(crate) fn crossings(&self, f: FaceId, plane: Plane) -> usize {
        let sides: Vec<i8> =
            self.face_positions(f).into_iter().map(|p| plane.side(p)).filter(|&s| s != 0).collect();
        (0..sides.len()).filter(|&i| sides[i] != sides[(i + 1) % sides.len()]).count()
    }

    /// `f` as triangles: it is the first of them, and the rest are returned.
    pub(crate) fn as_triangles(&mut self, f: FaceId) -> Result<Vec<FaceId>, MeshError> {
        let poly = self.face_poly(f);
        let mut more = Vec::new();
        for (k, tri) in triangulate(&self.face_positions(f)).into_iter().enumerate() {
            let part = Poly {
                verts: tri.map(|i| poly.verts[i]).to_vec(),
                corners: tri.map(|i| poly.corners[i]).to_vec(),
                src: None,
                ..poly.clone()
            };
            if k == 0 {
                self.rebuild_face(f, &part)?;
            } else {
                more.push(self.add_face(&part)?);
            }
        }
        Ok(more)
    }

    /// Splits every one of `faces` that `plane` crosses, in two, and adds
    /// the parts to them. Faces beside them that are not in `faces` gain
    /// the corners put on the edges they share.
    pub(crate) fn cut_faces(&mut self, faces: &mut BTreeSet<FaceId>, plane: Plane) -> Result<PlaneCut, MeshError> {
        let mut splits = Vec::new();
        // A face the plane crosses more than twice is cut as triangles.
        for f in faces.clone() {
            if self.crossings(f, plane) <= 2 {
                continue;
            }
            faces.extend(self.as_triangles(f)?);
        }
        let crossed: Vec<FaceId> = faces.iter().copied().filter(|&f| self.crossings(f, plane) == 2).collect();
        let edges: BTreeSet<EdgeId> = crossed.iter().flat_map(|&f| self.face_edges(f)).collect();
        let mut on: BTreeSet<VertId> = BTreeSet::new();
        for e in edges {
            on.extend(self.cut_edge_at(e, plane)?);
        }
        for f in crossed {
            let verts = self.face_verts(f);
            let side = |v: VertId| if on.contains(&v) { 0 } else { plane.side(self.position(v)) };
            let n = verts.len();
            let start = (0..n).find(|&i| side(verts[i]) != 0).expect("a crossed face has a corner off the plane");
            let (mut last, mut at) = (side(verts[start]), None);
            let mut ends = Vec::new();
            for k in 1..=n {
                let v = verts[(start + k) % n];
                match side(v) {
                    0 => at = at.or(Some(v)),
                    s => {
                        if s != last {
                            ends.extend(at);
                        }
                        (last, at) = (s, None);
                    }
                }
            }
            let [a, b] = ends[..] else {
                return Err(MeshError::BadInput("the plane does not cut a face cleanly in two".into()));
            };
            let far = self.split_face(f, a, b)?;
            splits.push((f, far));
            faces.insert(far);
        }
        Ok(PlaneCut { on, splits })
    }

    /// `Slice`: see [`SliceKeep`]. A half that goes takes the edges and
    /// corners no other face uses; with `fill` the cut it leaves is capped,
    /// one face a closed loop. A face flat in the plane goes with the half
    /// it is the skin of (the one behind the way it faces).
    pub(crate) fn slice(&mut self, point: Vec3, normal: Vec3, keep: SliceKeep, fill: bool) -> Result<(), MeshError> {
        let plane = Plane::new(point, normal)?;
        let mut faces: BTreeSet<FaceId> = self.selected_faces().into_iter().collect();
        if faces.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        let on = self.cut_faces(&mut faces, plane)?.on;
        let front: BTreeSet<FaceId> = faces
            .iter()
            .copied()
            .filter(|&f| {
                let mut sum = 0.0;
                for v in self.face_verts(f) {
                    if !on.contains(&v) && plane.side(self.position(v)) != 0 {
                        sum += plane.height(self.position(v));
                    }
                }
                if sum == 0.0 { math::dot(self.face_normal(f), plane.normal) < 0.0 } else { sum > 0.0 }
            })
            .collect();
        let back: BTreeSet<FaceId> = faces.difference(&front).copied().collect();
        let (kept, gone) = match keep {
            SliceKeep::Both => (front, BTreeSet::new()),
            SliceKeep::Front => (front, back),
            SliceKeep::Back => (back, front),
        };
        let gone_edges: BTreeSet<EdgeId> = gone.iter().flat_map(|&f| self.face_edges(f)).collect();
        let gone_verts: BTreeSet<VertId> = gone.iter().flat_map(|&f| self.face_verts(f)).collect();
        // The cut: the edges in the plane that both halves use.
        let rim: Vec<EdgeId> = gone_edges
            .iter()
            .copied()
            .filter(|&e| {
                self.edge_faces(e).iter().any(|f| kept.contains(f))
                    && self.edge_verts(e).iter().all(|v| on.contains(v) || plane.side(self.position(*v)) == 0)
            })
            .collect();
        for &f in &gone {
            self.kill_face(f);
        }
        self.drop_loose(&gone_edges, &gone_verts);
        let mut result: Vec<FaceId> = kept.into_iter().collect();
        if fill && !gone.is_empty() && !rim.is_empty() {
            let cycles = self.edge_cycles(&rim, "the cut")?;
            result.extend(self.caps(cycles)?);
        }
        self.select_result(&[], &[], &result);
        Ok(())
    }

    /// `Mirror`: the selection turned over the plane, or with `copy` a
    /// mirrored copy of the selected faces beside them, sharing the corners
    /// that lie on the plane and any it lands on. Mirrored faces are wound the other way, so
    /// they still face out.
    pub(crate) fn mirror(&mut self, point: Vec3, normal: Vec3, copy: bool) -> Result<(), MeshError> {
        let plane = Plane::new(point, normal)?;
        if copy {
            return self.mirror_copy(plane);
        }
        let verts: BTreeSet<VertId> = self.selected_verts().into_iter().collect();
        if verts.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        let touched: BTreeSet<FaceId> = verts.iter().flat_map(|&v| self.vert_faces(v)).collect();
        for &v in &verts {
            let p = plane.reflect(self.position(v));
            self.set_position(v, p);
            for l in self.vert_loops(v) {
                self.l_mut(l).attrs.dirty |= dirty::POSITION;
            }
        }
        let (whole, part): (BTreeSet<FaceId>, BTreeSet<FaceId>) =
            touched.into_iter().partition(|&f| self.face_verts(f).iter().all(|v| verts.contains(v)));
        for &f in &whole {
            let mut poly = self.face_poly(f);
            poly.verts.reverse();
            poly.corners = poly.corners.iter().rev().map(|c| plane.corner(c)).collect();
            poly.flags |= face_flags::LIGHTMAP_STALE;
            self.rebuild_face(f, &poly)?;
        }
        for &f in &part {
            self.f_mut(f).flags |= face_flags::LIGHTMAP_STALE;
        }
        self.refresh_fans(&part, None);
        Ok(())
    }

    fn mirror_copy(&mut self, plane: Plane) -> Result<(), MeshError> {
        let faces = self.selected_faces();
        if faces.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        // A copy that lands on a corner already there is that corner, so
        // the half joins what stands round it.
        let place = |p: Vec3| p.map(|c| (c / ON).round() as i64);
        let there: BTreeMap<[i64; 3], VertId> =
            self.vert_ids().map(|v| (place(self.position(v)), v)).collect();
        let mut copies: BTreeMap<VertId, VertId> = BTreeMap::new();
        for &f in &faces {
            for v in self.face_verts(f) {
                if copies.contains_key(&v) {
                    continue;
                }
                let p = self.position(v);
                let c = if plane.side(p) == 0 {
                    v
                } else if let Some(&w) = there.get(&place(plane.reflect(p))) {
                    w
                } else {
                    let c = self.copy_vert(v);
                    self.set_position(c, plane.reflect(p));
                    c
                };
                copies.insert(v, c);
            }
        }
        let mut result = faces.clone();
        for f in faces {
            let poly = self.face_poly(f);
            let verts: Vec<VertId> = poly.verts.iter().rev().map(|v| copies[v]).collect();
            // A face flat in the plane is its own mirror.
            if poly.verts.iter().all(|v| copies[v] == *v) {
                continue;
            }
            // One that lands on a face already there, as a half does on the
            // other half of a part that is the same both ways, is that face.
            if let Some(there) = self.find_face(&verts) {
                if !result.contains(&there) {
                    result.push(there);
                }
                continue;
            }
            let corners = poly.corners.iter().rev().map(|c| plane.corner(c).fresh()).collect();
            let flags = poly.flags | face_flags::LIGHTMAP_STALE;
            result.push(self.add_face(&Poly { verts, corners, flags, src: None, ..poly })?);
        }
        self.select_result(&[], &[], &result);
        Ok(())
    }
}
