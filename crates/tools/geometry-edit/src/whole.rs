//! Edits that read the whole BSP at once (docs/apps/studio/bsp-editing.md,
//! "The whole BSP"): a soft (proportional) transform, a raise with
//! falloff, smoothing and rounding off, a sculpt-style brush on the
//! existing vertices, and selections that cross cluster seams (by
//! normal, grown, shrunk, linked, in a sphere).
//!
//! Each cluster is its own mesh, and the vertices along a seam are
//! separate copies in each cluster. So every function here works on the
//! **welded** surface: vertices are keyed by their position, a vertex's
//! new place is a function of its position and the selection alone (a
//! soft move) or is computed once for its welded group (smoothing), and
//! so the copies on both sides of a seam land together and no crack
//! opens. The answer is, per cluster, the `MeshOp`s to apply as one step
//! ([`crate::GeometrySession::apply_many`]): `MoveVerts` for positions,
//! `Select` for selections. Nothing here changes a mesh.

use std::collections::{BTreeSet, HashMap, VecDeque};

use mesh_edit::math;
use mesh_edit::{Affine, Falloff, FaceId, Mesh, MeshOp, SelectHow, SelectMode, VertId};

use crate::target::Target;

pub type Vec3 = [f32; 3];

/// One step per target: what [`crate::GeometrySession::apply_many`] takes.
pub type Steps = Vec<(Target, Vec<MeshOp>)>;

/// Positions closer than this (after rounding to it) are one welded
/// vertex.
pub const WELD: f32 = 1e-3;

/// A place to [`WELD`]: positions with one key are one welded corner.
pub type Key = [i64; 3];

fn key(p: Vec3) -> Key {
    p.map(|c| (c / WELD).round() as i64)
}

fn dist(a: Vec3, b: Vec3) -> f32 {
    math::length(math::sub(a, b))
}

/// A spatial hash of points (each with the mesh it came from) for the
/// nearest-point query a falloff makes.
struct Grid {
    cell: f32,
    cells: HashMap<[i32; 3], Vec<(Vec3, usize)>>,
}

impl Grid {
    fn new(points: &[(Vec3, usize)], cell: f32) -> Grid {
        let cell = cell.max(1e-4);
        let mut cells: HashMap<[i32; 3], Vec<(Vec3, usize)>> = HashMap::new();
        for &(p, mi) in points {
            cells.entry(Self::at(p, cell)).or_default().push((p, mi));
        }
        Grid { cell, cells }
    }

    fn at(p: Vec3, cell: f32) -> [i32; 3] {
        p.map(|c| (c / cell).floor() as i32)
    }

    /// The distance to the nearest point that `keep` takes, when it is
    /// under `limit`.
    fn nearest(&self, p: Vec3, limit: f32, keep: impl Fn(usize) -> bool) -> Option<f32> {
        let c = Self::at(p, self.cell);
        let reach = (limit / self.cell).ceil() as i32;
        let mut best: Option<f32> = None;
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                for dz in -reach..=reach {
                    if let Some(pts) = self.cells.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) {
                        for (q, mi) in pts {
                            if !keep(*mi) {
                                continue;
                            }
                            let d = dist(p, *q);
                            if d < limit && best.is_none_or(|b| d < b) {
                                best = Some(d);
                            }
                        }
                    }
                }
            }
        }
        best
    }
}

/// How a sculpt-style brush moves the vertices under it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Dab {
    /// Along `axis`, up.
    Raise,
    Lower,
    /// Toward the average of the welded neighbours.
    Smooth,
    /// To the plane through the dab's centre across `axis`.
    Flatten,
    /// Toward the centre, across `axis`.
    Pinch,
}

impl Dab {
    pub const ALL: [Dab; 5] = [Dab::Raise, Dab::Lower, Dab::Smooth, Dab::Flatten, Dab::Pinch];

    pub const fn name(self) -> &'static str {
        match self {
            Dab::Raise => "raise",
            Dab::Lower => "lower",
            Dab::Smooth => "smooth",
            Dab::Flatten => "flatten",
            Dab::Pinch => "pinch",
        }
    }

    pub fn parse(s: &str) -> Option<Dab> {
        Dab::ALL.into_iter().find(|d| d.name() == s)
    }
}

/// The meshes of a whole BSP, read together.
pub struct Whole<'a> {
    meshes: &'a [(Target, &'a Mesh)],
}

/// A welded vertex: its place, its neighbours and every copy of it.
struct Group {
    at: Vec3,
    neighbours: BTreeSet<usize>,
    copies: Vec<(usize, VertId)>,
}

impl<'a> Whole<'a> {
    pub fn new(meshes: &'a [(Target, &'a Mesh)]) -> Self {
        Whole { meshes }
    }

    /// The selected vertices' places over every cluster (faces, edges
    /// and vertices alike: the selection is flushed to vertices).
    pub fn selected_points(&self) -> Vec<Vec3> {
        let mut out = Vec::new();
        for (_, m) in self.meshes {
            out.extend(m.selection().verts().filter(|&v| m.is_vert(v)).map(|v| m.position(v)));
        }
        out
    }

    pub fn selected_face_count(&self) -> usize {
        self.meshes.iter().map(|(_, m)| m.selection().faces().filter(|&f| m.is_face(f)).count()).sum()
    }

    /// The centre of the selected vertices (welded copies counted once).
    pub fn centre(&self) -> Option<Vec3> {
        let mut seen = BTreeSet::new();
        let pts: Vec<Vec3> = self.selected_points().into_iter().filter(|p| seen.insert(key(*p))).collect();
        (!pts.is_empty()).then(|| math::centroid(&pts))
    }

    /// How far the selection reaches from its centre; 0 with none.
    pub fn reach(&self) -> f32 {
        let Some(c) = self.centre() else { return 0.0 };
        self.selected_points().into_iter().map(|p| math::length(math::sub(p, c))).fold(0.0, f32::max)
    }

    /// The mean normal of the selected faces; +z with none.
    pub fn mean_normal(&self) -> Vec3 {
        let mut sum = [0.0; 3];
        for (_, m) in self.meshes {
            for f in m.selection().faces().filter(|&f| m.is_face(f)) {
                sum = math::add(sum, m.face_normal(f));
            }
        }
        let n = math::normalize(sum);
        if n == [0.0; 3] { [0.0, 0.0, 1.0] } else { n }
    }

    /// Every vertex's weight under a soft selection: 1 on the selection
    /// and on its copies across a seam (a vertex of another cluster at
    /// the same place), falling to 0 at `radius` from the nearest selected
    /// vertex by `falloff`. No radius is the selection alone: a vertex of
    /// the same cluster that only lies on a selected one (a copy just
    /// duplicated) stays.
    fn soft_weight(&self, radius: f32, falloff: Falloff) -> impl Fn(usize, VertId, Vec3) -> f32 {
        let mut sources = Vec::new();
        let mut chosen: Vec<BTreeSet<VertId>> = Vec::new();
        for (mi, (_, m)) in self.meshes.iter().enumerate() {
            let verts: BTreeSet<VertId> = m.selection().verts().filter(|&v| m.is_vert(v)).collect();
            sources.extend(verts.iter().map(|&v| (m.position(v), mi)));
            chosen.push(verts);
        }
        let grid = Grid::new(&sources, radius.max(WELD));
        let radius = radius.max(0.0);
        move |mi, v, p| {
            if chosen[mi].contains(&v) || grid.nearest(p, WELD, |other| other != mi).is_some() {
                return 1.0;
            }
            match grid.nearest(p, radius, |_| true) {
                Some(d) if radius > 0.0 => falloff.weight(d / radius),
                _ => 0.0,
            }
        }
    }

    /// The moves each cluster takes to put every vertex at
    /// `place(cluster, vertex, position)`, vertices already there left out.
    fn steps_by(&self, place: impl Fn(usize, VertId, Vec3) -> Vec3) -> Steps {
        let mut out = Steps::new();
        for (mi, (t, m)) in self.meshes.iter().enumerate() {
            let moves: Vec<(u32, Vec3)> = m
                .vert_ids()
                .filter_map(|v| {
                    let p = m.position(v);
                    let q = place(mi, v, p);
                    (dist(p, q) > 1e-6).then_some((v.0, q))
                })
                .collect();
            if !moves.is_empty() {
                out.push((*t, vec![MeshOp::MoveVerts { moves }]));
            }
        }
        out
    }

    /// The moves each cluster takes to put every vertex at
    /// `place(position)`, vertices already there left out.
    fn steps_for(&self, place: impl Fn(Vec3) -> Vec3) -> Steps {
        self.steps_by(|_, _, p| place(p))
    }

    /// Blender's proportional editing (O): the selection moved, rotated
    /// or scaled by `matrix` about `pivot` (the selection's centre by
    /// default), and every vertex within `radius` of it by the
    /// falloff's share of that move.
    pub fn soft_transform(&self, matrix: [[f32; 4]; 3], pivot: Option<Vec3>, radius: f32, falloff: Falloff) -> Steps {
        let Some(centre) = pivot.or_else(|| self.centre()) else {
            return Steps::new();
        };
        let xf = Affine { rows: matrix }.about(centre);
        let w = self.soft_weight(radius, falloff);
        self.steps_by(|mi, v, p| {
            let k = w(mi, v, p);
            if k == 0.0 {
                return p;
            }
            let q = xf.apply(p);
            math::add(p, math::scale(math::sub(q, p), k))
        })
    }

    /// The selection raised by `distance` along its mean normal (`axis`
    /// when given), the surround following by the falloff.
    pub fn raise(&self, distance: f32, axis: Option<Vec3>, radius: f32, falloff: Falloff) -> Steps {
        let n = axis.map_or_else(|| self.mean_normal(), math::normalize);
        let t = math::scale(n, distance);
        self.soft_transform(Affine::translate(t).rows, None, radius, falloff)
    }

    /// The selection laid onto one flat plane through its centre, across
    /// its mean normal, the surround following by the falloff.
    pub fn flatten(&self, radius: f32, falloff: Falloff) -> Steps {
        let Some(centre) = self.centre() else { return Steps::new() };
        let n = self.mean_normal();
        let w = self.soft_weight(radius, falloff);
        self.steps_by(|mi, v, p| {
            let off = math::dot(math::sub(centre, p), n);
            math::add(p, math::scale(n, off * w(mi, v, p)))
        })
    }

    /// The welded vertices of every cluster, with their neighbours.
    fn groups(&self) -> (Vec<Group>, Vec<Vec<usize>>) {
        let mut index: HashMap<Key, usize> = HashMap::new();
        let mut groups: Vec<Group> = Vec::new();
        let mut of: Vec<Vec<usize>> = Vec::new();
        for (mi, (_, m)) in self.meshes.iter().enumerate() {
            let mut row = vec![usize::MAX; m.vert_ids().map(|v| v.0 as usize + 1).max().unwrap_or(0)];
            for v in m.vert_ids() {
                let p = m.position(v);
                let g = *index.entry(key(p)).or_insert_with(|| {
                    groups.push(Group { at: p, neighbours: BTreeSet::new(), copies: Vec::new() });
                    groups.len() - 1
                });
                groups[g].copies.push((mi, v));
                row[v.0 as usize] = g;
            }
            of.push(row);
        }
        for (mi, (_, m)) in self.meshes.iter().enumerate() {
            for v in m.vert_ids() {
                let g = of[mi][v.0 as usize];
                for n in m.vert_neighbors(v) {
                    let h = of[mi][n.0 as usize];
                    if h != g {
                        groups[g].neighbours.insert(h);
                    }
                }
            }
        }
        (groups, of)
    }

    /// Laplacian smoothing of the selection: each of `iterations` moves
    /// every selected welded vertex `factor` of the way to the average
    /// of its neighbours. With a `radius` the surround is smoothed too,
    /// weighted by the falloff, which rounds off the edge of a plateau.
    pub fn smooth(&self, iterations: u32, factor: f32, radius: f32, falloff: Falloff) -> Steps {
        let (groups, _) = self.groups();
        let w = self.soft_weight(radius, falloff);
        let weights: Vec<f32> = groups.iter().map(|g| g.copies.iter().map(|&(mi, v)| w(mi, v, g.at)).fold(0.0, f32::max)).collect();
        let mut at: Vec<Vec3> = groups.iter().map(|g| g.at).collect();
        for _ in 0..iterations {
            let mut next = at.clone();
            for (i, g) in groups.iter().enumerate() {
                if weights[i] == 0.0 || g.neighbours.is_empty() {
                    continue;
                }
                let avg = math::centroid(&g.neighbours.iter().map(|&n| at[n]).collect::<Vec<_>>());
                next[i] = math::add(at[i], math::scale(math::sub(avg, at[i]), factor * weights[i]));
            }
            at = next;
        }
        let moved: HashMap<Key, Vec3> = groups
            .iter()
            .zip(&at)
            .filter(|(g, p)| dist(g.at, **p) > 1e-6)
            .map(|(g, p)| (key(g.at), *p))
            .collect();
        self.steps_for(|p| moved.get(&key(p)).copied().unwrap_or(p))
    }

    /// One brush dab at `centre`: every vertex within `radius` moves by
    /// `strength` times the falloff. Raise and lower go along `axis`
    /// (`strength` is a distance there); flatten and pinch take that
    /// share of the way.
    pub fn dab(&self, kind: Dab, centre: Vec3, radius: f32, strength: f32, falloff: Falloff, axis: Vec3) -> Steps {
        let axis = math::normalize(axis);
        let weight = |p: Vec3| falloff.weight(dist(p, centre) / radius.max(WELD));
        match kind {
            Dab::Raise | Dab::Lower => {
                let s = if kind == Dab::Raise { strength } else { -strength };
                self.steps_for(|p| math::add(p, math::scale(axis, s * weight(p))))
            }
            Dab::Flatten => {
                let h = math::dot(centre, axis);
                self.steps_for(|p| {
                    let k = (strength * weight(p)).clamp(0.0, 1.0);
                    math::add(p, math::scale(axis, (h - math::dot(p, axis)) * k))
                })
            }
            Dab::Pinch => self.steps_for(|p| {
                let k = (strength * weight(p)).clamp(0.0, 1.0);
                let to = math::sub(centre, p);
                let across = math::sub(to, math::scale(axis, math::dot(to, axis)));
                math::add(p, math::scale(across, k))
            }),
            Dab::Smooth => {
                let (groups, _) = self.groups();
                let at: Vec<Vec3> = groups.iter().map(|g| g.at).collect();
                let moved: HashMap<Key, Vec3> = groups
                    .iter()
                    .filter(|g| !g.neighbours.is_empty())
                    .filter_map(|g| {
                        let k = (strength * weight(g.at)).clamp(0.0, 1.0);
                        if k == 0.0 {
                            return None;
                        }
                        let avg = math::centroid(&g.neighbours.iter().map(|&n| at[n]).collect::<Vec<_>>());
                        Some((key(g.at), math::add(g.at, math::scale(math::sub(avg, g.at), k))))
                    })
                    .collect();
                self.steps_for(|p| moved.get(&key(p)).copied().unwrap_or(p))
            }
        }
    }

    // --- Selection across seams ---

    /// Faces by the welded vertices they touch.
    fn face_index(&self) -> HashMap<Key, Vec<(usize, FaceId)>> {
        let mut by: HashMap<Key, Vec<(usize, FaceId)>> = HashMap::new();
        for (mi, (_, m)) in self.meshes.iter().enumerate() {
            for f in m.face_ids() {
                for p in m.face_positions(f) {
                    by.entry(key(p)).or_default().push((mi, f));
                }
            }
        }
        by
    }

    fn selected_faces(&self) -> BTreeSet<(usize, FaceId)> {
        let mut out = BTreeSet::new();
        for (mi, (_, m)) in self.meshes.iter().enumerate() {
            out.extend(m.selection().faces().filter(|&f| m.is_face(f)).map(|f| (mi, f)));
        }
        out
    }

    /// The face selection `faces` as the ops that make it the selection
    /// (face mode, ids set), a step for every cluster that holds one
    /// now or then.
    fn select_faces(&self, faces: &BTreeSet<(usize, FaceId)>) -> Steps {
        let mut out = Steps::new();
        for (mi, (t, m)) in self.meshes.iter().enumerate() {
            let ids: Vec<u32> = faces.iter().filter(|(i, _)| *i == mi).map(|(_, f)| f.0).collect();
            if ids.is_empty() && m.selection().is_empty() {
                continue;
            }
            let mut ops = Vec::new();
            if m.selection().mode() != SelectMode::Face {
                ops.push(MeshOp::Mode { mode: SelectMode::Face });
            }
            ops.push(if ids.is_empty() { MeshOp::SelectNone } else { MeshOp::Select { ids, how: SelectHow::Set } });
            out.push((*t, ops));
        }
        out
    }

    /// Faces facing within `angle` degrees of `dir` (the selected
    /// faces' mean normal by default). With `linked` only the ones
    /// reached from the current selection over welded vertices, which
    /// is "the top of the mountain" from one picked face; without, every
    /// such face of the BSP.
    pub fn select_normal(&self, dir: Option<Vec3>, angle: f32, linked: bool) -> Steps {
        let dir = dir.map_or_else(|| self.mean_normal(), math::normalize);
        let limit = angle.to_radians().cos();
        let facing = |mi: usize, f: FaceId| math::dot(self.meshes[mi].1.face_normal(f), dir) >= limit;
        let mut out = BTreeSet::new();
        if !linked {
            for (mi, (_, m)) in self.meshes.iter().enumerate() {
                out.extend(m.face_ids().filter(|&f| facing(mi, f)).map(|f| (mi, f)));
            }
            return self.select_faces(&out);
        }
        let by = self.face_index();
        let mut queue: VecDeque<(usize, FaceId)> = self.selected_faces().into_iter().collect();
        out.extend(queue.iter().copied());
        while let Some((mi, f)) = queue.pop_front() {
            for p in self.meshes[mi].1.face_positions(f) {
                for &(mj, g) in by.get(&key(p)).into_iter().flatten() {
                    if !out.contains(&(mj, g)) && facing(mj, g) {
                        out.insert((mj, g));
                        queue.push_back((mj, g));
                    }
                }
            }
        }
        self.select_faces(&out)
    }

    /// Everything connected to the selection over welded vertices.
    pub fn select_linked(&self) -> Steps {
        self.select_normal(None, 180.0, true)
    }

    /// The selection grown by one ring of faces over welded vertices.
    pub fn grow(&self) -> Steps {
        let by = self.face_index();
        let mut out = self.selected_faces();
        for (mi, f) in out.clone() {
            for p in self.meshes[mi].1.face_positions(f) {
                out.extend(by.get(&key(p)).into_iter().flatten().copied());
            }
        }
        self.select_faces(&out)
    }

    /// The selection shrunk by one ring: faces that touch an unselected
    /// one over a welded vertex are let go.
    pub fn shrink(&self) -> Steps {
        let by = self.face_index();
        let chosen = self.selected_faces();
        let out = chosen
            .iter()
            .copied()
            .filter(|&(mi, f)| {
                self.meshes[mi]
                    .1
                    .face_positions(f)
                    .into_iter()
                    .all(|p| by.get(&key(p)).into_iter().flatten().all(|x| chosen.contains(x)))
            })
            .collect();
        self.select_faces(&out)
    }

    /// The faces whose centre is within `radius` of `centre`, set as the
    /// selection, added to it or taken from it: a paint selection's dab.
    pub fn select_sphere(&self, centre: Vec3, radius: f32, how: SelectHow) -> Steps {
        let mut out = if how == SelectHow::Set { BTreeSet::new() } else { self.selected_faces() };
        for (mi, (_, m)) in self.meshes.iter().enumerate() {
            let inside = m.face_ids().filter(|&f| dist(m.face_center(f), centre) <= radius).map(|f| (mi, f));
            match how {
                SelectHow::Remove => inside.for_each(|x| {
                    out.remove(&x);
                }),
                SelectHow::Toggle => inside.for_each(|x| {
                    if !out.remove(&x) {
                        out.insert(x);
                    }
                }),
                SelectHow::Set | SelectHow::Add => out.extend(inside),
            }
        }
        self.select_faces(&out)
    }

    /// The elements of `mode` inside a shape drawn on the picture: `shape`
    /// is two corners of a box or, with three points or more, a lasso,
    /// in the picture's 0..1 (`project` takes a point there). A vertex is
    /// inside by where it is drawn, an edge with both ends inside, a face
    /// with every corner inside. With `eye`, only what faces it is taken
    /// (a face turned toward the eye, an edge or vertex of one), so a box
    /// over a hill takes its near side, not the far one.
    pub fn select_screen(
        &self,
        project: impl Fn(Vec3) -> Option<[f32; 2]>,
        shape: &[[f32; 2]],
        mode: SelectMode,
        how: SelectHow,
        eye: Option<Vec3>,
    ) -> Steps {
        let inside = |p: Vec3| project(p).is_some_and(|q| in_shape(q, shape));
        let mut out = Steps::new();
        for (t, m) in self.meshes {
            let faces_eye = |f: FaceId| eye.is_none_or(|e| math::dot(m.face_normal(f), math::sub(e, m.face_center(f))) > 0.0);
            let ids: Vec<u32> = match mode {
                SelectMode::Vert => m
                    .vert_ids()
                    .filter(|&v| inside(m.position(v)) && m.vert_faces(v).into_iter().any(faces_eye))
                    .map(|v| v.0)
                    .collect(),
                SelectMode::Edge => m
                    .edge_ids()
                    .filter(|&e| {
                        m.edge_verts(e).iter().all(|&v| inside(m.position(v))) && m.edge_faces(e).into_iter().any(faces_eye)
                    })
                    .map(|e| e.0)
                    .collect(),
                SelectMode::Face => m
                    .face_ids()
                    .filter(|&f| faces_eye(f) && m.face_positions(f).into_iter().all(inside))
                    .map(|f| f.0)
                    .collect(),
            };
            let mut ops = Vec::new();
            if m.selection().mode() != mode {
                ops.push(MeshOp::Mode { mode });
            }
            if !ids.is_empty() {
                ops.push(MeshOp::Select { ids, how });
            } else if how == SelectHow::Set && !m.selection().is_empty() {
                ops.push(MeshOp::SelectNone);
            }
            if !ops.is_empty() {
                out.push((*t, ops));
            }
        }
        out
    }

    /// The first face a ray meets over every cluster: which cluster, the
    /// hit (`t`, face, corner weights), the point and the face's
    /// material and texture coordinate there. A brush on the surface
    /// (painting, a dab) starts here.
    pub fn hit(&self, origin: Vec3, dir: Vec3) -> Option<SurfaceHit> {
        self.meshes
            .iter()
            .filter_map(|(t, m)| {
                let h = m.raycast_hit(origin, dir)?;
                Some(SurfaceHit {
                    target: *t,
                    face: h.face,
                    point: math::add(origin, math::scale(dir, h.t)),
                    t: h.t,
                    material: m.face_material(h.face),
                    uv: m.hit_uv(&h),
                    normal: m.face_normal(h.face),
                })
            })
            .min_by(|a, b| a.t.total_cmp(&b.t))
    }
}

/// Where a ray met the whole BSP ([`Whole::hit`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceHit {
    pub target: Target,
    pub face: FaceId,
    pub point: Vec3,
    pub t: f32,
    pub material: u16,
    pub uv: [f32; 2],
    pub normal: Vec3,
}

/// Whether `p` is inside `shape`: the box between two corners, or the
/// polygon of three points or more (even-odd).
pub fn in_shape(p: [f32; 2], shape: &[[f32; 2]]) -> bool {
    match shape {
        [] | [_] => false,
        [a, b] => {
            (a[0].min(b[0])..=a[0].max(b[0])).contains(&p[0]) && (a[1].min(b[1])..=a[1].max(b[1])).contains(&p[1])
        }
        poly => {
            let mut inside = false;
            let mut j = poly.len() - 1;
            for i in 0..poly.len() {
                let (a, b) = (poly[i], poly[j]);
                if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
                    inside = !inside;
                }
                j = i;
            }
            inside
        }
    }
}

#[path = "whole_build.rs"]
mod build;
pub use build::{Cut, Pull};

#[cfg(test)]
#[path = "whole_tests.rs"]
mod tests;
