//! `CutAcross`, and what `LoopCut` does where no ring of four-sided faces
//! runs: a plane cut that starts at one edge and goes on through each face
//! it meets.
//!
//! A game level is triangles and nothing else, so an edge there has no ring
//! to follow. The plane stands across the edge, and the cut walks the faces
//! it crosses: out of a face by the edge it leaves through, or over a corner
//! when it runs exactly through one. It ends where the surface does: at an
//! open edge, and at one with more than two faces.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::error::MeshError;
use crate::ids::{EdgeId, FaceId, VertId};
use crate::math::{self, Vec3};
use crate::mesh::Mesh;
use crate::ops::slice::{ON, Plane};
use crate::select::SelectMode;

/// How near an edge a point is on it, world units: a seam's two copies are
/// one edge to this.
const NEAR: f32 = 1e-3;

/// The sine of the turn below which a corner lies on the line of its
/// neighbours.
const FLAT: f32 = 1e-3;

/// Where a cut starts.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Start {
    Edge(EdgeId),
    Vert(VertId),
}

/// One plane of a `CutAcross`: a point on it, and the points on edges it is
/// walked from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaneStart {
    pub point: Vec3,
    pub from: Vec<Vec3>,
}

/// The faces a cut goes through, before it is made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CutPath {
    /// The faces it splits.
    pub faces: BTreeSet<FaceId>,
    /// The edges there are already that it runs along.
    pub along: BTreeSet<EdgeId>,
    /// Where it meets an open edge or an open edge's corner: where it goes
    /// on in the mesh next door, when there is one.
    pub ends: Vec<Vec3>,
}

impl CutPath {
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty() && self.along.is_empty()
    }
}

enum Step {
    Face(FaceId),
    /// Over the corner, come to by this face.
    Corner(VertId, FaceId),
}

impl Mesh {
    /// Whether `LoopCut` through `edge` follows a ring of four-sided faces,
    /// and not a plane. A face with a corner on the line of its neighbours
    /// (a triangle that gained one from a cut beside it) is not four-sided.
    pub fn has_cut_ring(&self, edge: EdgeId) -> bool {
        self.ring(edge).is_some_and(|r| !r.quads.is_empty() && !r.quads.iter().any(|&f| self.has_flat_corner(f)))
    }

    fn has_flat_corner(&self, f: FaceId) -> bool {
        let p = self.face_positions(f);
        let n = p.len();
        (0..n).any(|i| {
            let a = math::normalize(math::sub(p[(i + 1) % n], p[i]));
            let b = math::normalize(math::sub(p[(i + 2) % n], p[(i + 1) % n]));
            math::length(math::cross(a, b)) < FLAT
        })
    }

    /// The planes a cut through `edge` makes: `cuts` of them evenly along
    /// it, or one at `factor` from its first corner. Each is a point on the
    /// edge; they all stand across it.
    pub fn cut_planes(&self, edge: EdgeId, cuts: u32, factor: f32) -> Result<(Vec<Vec3>, Vec3), MeshError> {
        if !self.is_edge(edge) {
            return Err(MeshError::Dead);
        }
        let [a, b] = self.edge_verts(edge).map(|v| self.position(v));
        let points = cut_shares(cuts, factor).into_iter().map(|t| math::lerp(a, b, t)).collect();
        Ok((points, math::sub(b, a)))
    }

    /// Where a plane cut that starts at each of `from` goes. A point that is
    /// on no edge of this mesh starts nothing.
    pub fn cut_path(&self, point: Vec3, normal: Vec3, from: &[Vec3]) -> Result<CutPath, MeshError> {
        let plane = Plane::new(point, normal)?;
        Ok(self.walk(&self.starts(from), plane))
    }

    fn starts(&self, from: &[Vec3]) -> Vec<Start> {
        let mut out = Vec::new();
        for &p in from {
            let near = |q: Vec3| math::length(math::sub(q, p)) <= ON;
            if let Some(v) = self.vert_ids().find(|&v| near(self.position(v))) {
                out.push(Start::Vert(v));
                continue;
            }
            out.extend(self.edge_ids().filter(|&e| self.edge_holds(e, p)).map(Start::Edge));
        }
        out
    }

    /// Whether `p` is on `e`, between its ends.
    fn edge_holds(&self, e: EdgeId, p: Vec3) -> bool {
        let [a, b] = self.edge_verts(e).map(|v| self.position(v));
        if (0..3).any(|k| p[k] < a[k].min(b[k]) - NEAR || p[k] > a[k].max(b[k]) + NEAR) {
            return false;
        }
        let along = math::sub(b, a);
        let len2 = math::dot(along, along);
        let t = math::dot(math::sub(p, a), along) / len2;
        t > 0.0 && t < 1.0 && math::length(math::sub(p, math::lerp(a, b, t))) <= NEAR
    }

    fn walk(&self, starts: &[Start], plane: Plane) -> CutPath {
        let side = |v: VertId| plane.side(self.position(v));
        let mut path = CutPath::default();
        let mut queue = VecDeque::new();
        let mut ends: BTreeMap<u32, Vec3> = BTreeMap::new();
        for &start in starts {
            match start {
                Start::Vert(v) => queue.extend(self.vert_faces(v).into_iter().map(|f| Step::Corner(v, f))),
                Start::Edge(e) => {
                    for f in self.edge_faces(e) {
                        queue.push_back(Step::Face(f));
                        queue.extend(self.edge_verts(e).into_iter().filter(|&v| side(v) == 0).map(|v| Step::Corner(v, f)));
                    }
                }
            }
        }
        let mut corners = BTreeSet::new();
        while let Some(step) = queue.pop_front() {
            match step {
                Step::Face(f) => {
                    if self.crossings(f, plane) < 2 || !path.faces.insert(f) {
                        continue;
                    }
                    for e in self.face_edges(f) {
                        let [a, b] = self.edge_verts(e);
                        if side(a) * side(b) >= 0 {
                            continue;
                        }
                        let faces = self.edge_faces(e);
                        if faces.len() == 2 {
                            queue.extend(faces.into_iter().map(Step::Face));
                        } else if faces.len() == 1 {
                            let (pa, pb) = (self.position(a), self.position(b));
                            let (ha, hb) = (plane.height(pa), plane.height(pb));
                            ends.insert(e.0, math::lerp(pa, pb, ha / (ha - hb)));
                        }
                    }
                    queue.extend(self.face_verts(f).into_iter().filter(|&v| side(v) == 0).map(|v| Step::Corner(v, f)));
                }
                // The faces round the corner, as far as they join in twos.
                Step::Corner(v, f) => {
                    let mut fan = vec![f];
                    while let Some(g) = fan.pop() {
                        if !corners.insert((v, g)) {
                            continue;
                        }
                        queue.push_back(Step::Face(g));
                        for e in self.face_edges(g) {
                            let [a, b] = self.edge_verts(e);
                            if a != v && b != v {
                                continue;
                            }
                            let far = if a == v { b } else { a };
                            if side(far) == 0 {
                                path.along.insert(e);
                                queue.push_back(Step::Corner(far, g));
                            }
                            let faces = self.edge_faces(e);
                            if faces.len() == 2 {
                                fan.extend(faces);
                            } else if faces.len() == 1 {
                                path.ends.push(self.position(v));
                            }
                        }
                    }
                }
            }
        }
        path.ends.extend(ends.into_values());
        path
    }

    /// `CutAcross`: the faces of [`Mesh::cut_path`] split where the plane
    /// crosses them. Positions, corners and skins interpolate along the
    /// edges, and a face keeps its material and group. A triangle is left as
    /// triangles, so the same cut can be made again beside this one. Selects
    /// the cut's edges.
    pub(crate) fn cut_across(&mut self, normal: Vec3, cuts: &[PlaneStart]) -> Result<(), MeshError> {
        let (mut cut, mut triangles) = (BTreeSet::new(), BTreeSet::new());
        for PlaneStart { point, from } in cuts {
            let starts = self.starts(from);
            // The planes never meet, so no cut splits a side of one before.
            cut.extend(self.cut_through(&starts, Plane::new(*point, normal)?, &mut triangles)?);
        }
        self.triangles_again(triangles)?;
        self.select_cut(cut)
    }

    /// `LoopCut` through an edge with no ring.
    pub(crate) fn plane_loop_cut(&mut self, edge: EdgeId, cuts: u32, factor: f32) -> Result<(), MeshError> {
        let (points, normal) = self.cut_planes(edge, cuts, factor)?;
        let (mut cut, mut triangles) = (BTreeSet::new(), BTreeSet::new());
        for (i, &point) in points.iter().enumerate() {
            let starts = if i == 0 { vec![Start::Edge(edge)] } else { self.starts(&[point]) };
            cut.extend(self.cut_through(&starts, Plane::new(point, normal)?, &mut triangles)?);
        }
        self.triangles_again(triangles)?;
        self.select_cut(cut)
    }

    /// Those of `faces`, each a triangle or a part of one, that the cuts
    /// left with more corners, made triangles.
    fn triangles_again(&mut self, faces: BTreeSet<FaceId>) -> Result<(), MeshError> {
        for f in faces {
            let v = self.face_verts(f);
            if let [a, b, c, d] = v[..]
                && !self.has_flat_corner(f)
            {
                let across = |x: VertId, y: VertId| math::length(math::sub(self.position(x), self.position(y)));
                let (x, y) = if across(a, c) <= across(b, d) { (a, c) } else { (b, d) };
                self.split_face(f, x, y)?;
                continue;
            }
            if v.len() > 3 {
                self.as_triangles(f)?;
            }
        }
        Ok(())
    }

    fn select_cut(&mut self, cut: BTreeSet<EdgeId>) -> Result<(), MeshError> {
        if cut.is_empty() {
            return Err(MeshError::NothingToCut);
        }
        self.select.mode = SelectMode::Edge;
        let edges: Vec<EdgeId> = cut.into_iter().collect();
        self.select_result(&[], &edges, &[]);
        Ok(())
    }

    /// The cut of one plane; its edges. `triangles` gains the faces that
    /// were triangles before it, and every part of one.
    fn cut_through(&mut self, starts: &[Start], plane: Plane, triangles: &mut BTreeSet<FaceId>) -> Result<BTreeSet<EdgeId>, MeshError> {
        let path = self.walk(starts, plane);
        if path.is_empty() {
            return Err(MeshError::NothingToCut);
        }
        // The faces beside the cut get its corners too.
        let touched = path.faces.iter().flat_map(|&f| self.face_edges(f)).flat_map(|e| self.edge_faces(e));
        triangles.extend(touched.filter(|&f| self.face_len(f) == 3));
        let mut faces = path.faces;
        let cut = self.cut_faces(&mut faces, plane)?;
        for (f, far) in cut.splits {
            if triangles.contains(&f) {
                triangles.insert(far);
            }
        }
        // The cut: every edge with both ends in the plane that a face of the
        // cut has.
        let in_plane = |m: &Mesh, v: VertId| cut.on.contains(&v) || plane.side(m.position(v)) == 0;
        let mut edges: BTreeSet<EdgeId> = path.along.into_iter().filter(|&e| self.is_edge(e)).collect();
        for &f in &faces {
            edges.extend(self.face_edges(f).into_iter().filter(|&e| self.edge_verts(e).iter().all(|&v| in_plane(self, v))));
        }
        Ok(edges)
    }
}

/// Where along the edge each cut sits.
pub(crate) fn cut_shares(cuts: u32, factor: f32) -> Vec<f32> {
    let cuts = cuts.max(1);
    if cuts == 1 { vec![factor.clamp(0.0, 1.0)] } else { (1..=cuts).map(|k| k as f32 / (cuts + 1) as f32).collect() }
}
