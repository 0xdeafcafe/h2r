//! Building on the whole BSP (docs/apps/studio/bsp-editing.md, "The whole
//! BSP"): a piece picked from one of its faces, a pull, a slice, a mirror
//! and a half copied over, each over every cluster it touches.
//!
//! Clusters meet edge to edge at their seams, each with its own copy of the
//! edge. So a pull makes no wall along a seam both sides of which go up,
//! and an op that puts corners on one copy of a seam is followed by
//! [`Whole::stitch`], which puts them on the other, or the surface would
//! open there.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use mesh_edit::connected::Connected;
use mesh_edit::math;
use mesh_edit::{Affine, EdgeId, FaceId, Mesh, MeshOp, PlaneStart, SelectHow, SliceKeep};

use super::{Key, Steps, Vec3, WELD, Whole, key};
use crate::target::{Target, TargetKind};

/// An edge by its welded ends, and the space it is in: 0 for the level,
/// where clusters meet, and one of its own for each instanced definition.
type EdgeKey = (usize, Key, Key);

/// How near the slicing plane a corner is on it, as the slice has it.
const ON: f32 = 1e-4;

/// A pull of the selected faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pull {
    /// How far, in world units; below zero pushes in.
    pub distance: f32,
    /// How much narrower the far end is, as a share: 0 straight, 1 a
    /// point, below 0 wider.
    pub taper: f32,
    /// The way it goes; the selected faces' mean normal by default.
    pub axis: Option<Vec3>,
    /// Each face alone along its own normal, and not the region as one.
    pub alone: bool,
}

/// What [`Whole::slice`] leaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub point: Vec3,
    pub normal: Vec3,
    pub keep: SliceKeep,
    /// Cap the cut of the half that stays.
    pub fill: bool,
}

/// Whether `p` is on the edge, its ends among it.
fn on_edge(p: Vec3, [a, b]: [Vec3; 2]) -> bool {
    if (0..3).any(|k| p[k] < a[k].min(b[k]) - WELD || p[k] > a[k].max(b[k]) + WELD) {
        return false;
    }
    let along = math::sub(b, a);
    let t = (math::dot(math::sub(p, a), along) / math::dot(along, along).max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
    math::length(math::sub(p, math::add(a, math::scale(along, t)))) < WELD
}

impl Whole<'_> {
    fn edge_key(&self, mi: usize, e: EdgeId) -> EdgeKey {
        let (t, m) = &self.meshes[mi];
        let [a, b] = m.edge_verts(e).map(|v| key(m.position(v)));
        let space = if t.kind == TargetKind::Cluster { 0 } else { mi + 1 };
        if a <= b { (space, a, b) } else { (space, b, a) }
    }

    /// The faces on each welded edge, of those `keep` takes.
    fn edge_index(&self, keep: impl Fn(usize, FaceId) -> bool) -> HashMap<EdgeKey, Vec<(usize, FaceId)>> {
        let mut by: HashMap<EdgeKey, Vec<(usize, FaceId)>> = HashMap::new();
        for (mi, (_, m)) in self.meshes.iter().enumerate() {
            for f in m.face_ids().filter(|&f| keep(mi, f)) {
                for e in m.face_edges(f) {
                    by.entry(self.edge_key(mi, e)).or_default().push((mi, f));
                }
            }
        }
        by
    }

    /// The piece `seed` belongs to: every face reached from it over shared
    /// edges and cluster seams, stopped where `within` stops, set as the
    /// selection, added to it or taken from it.
    pub fn select_piece(&self, seed: (Target, FaceId), within: Connected, how: SelectHow) -> Steps {
        let Some(start) = self.meshes.iter().position(|(t, m)| *t == seed.0 && m.is_face(seed.1)) else {
            return Steps::new();
        };
        let piece = self.pieces(BTreeSet::from([(start, seed.1)]), within);
        let now = self.selected_faces();
        let out: BTreeSet<(usize, FaceId)> = match how {
            SelectHow::Set => piece,
            SelectHow::Add => now.union(&piece).copied().collect(),
            SelectHow::Remove => now.difference(&piece).copied().collect(),
            // A piece that is all selected goes; any other joins.
            SelectHow::Toggle if piece.is_subset(&now) => now.difference(&piece).copied().collect(),
            SelectHow::Toggle => now.union(&piece).copied().collect(),
        };
        self.select_faces(&out)
    }

    /// The selected faces grown to the whole pieces they belong to.
    pub fn select_connected(&self, within: Connected) -> Steps {
        self.select_faces(&self.pieces(self.selected_faces(), within))
    }

    /// Every face reached from `seeds`.
    fn pieces(&self, seeds: BTreeSet<(usize, FaceId)>, within: Connected) -> BTreeSet<(usize, FaceId)> {
        let by = self.edge_index(|_, _| true);
        let mut queue: VecDeque<(usize, FaceId)> = seeds.iter().copied().collect();
        let mut piece = seeds;
        while let Some((mi, f)) = queue.pop_front() {
            let m = self.meshes[mi].1;
            for e in m.face_edges(f) {
                for &(mj, g) in by.get(&self.edge_key(mi, e)).into_iter().flatten() {
                    if !piece.contains(&(mj, g)) && within.joins((m, f), (self.meshes[mj].1, g)) {
                        piece.insert((mj, g));
                        queue.push_back((mj, g));
                    }
                }
            }
        }
        piece
    }

    /// Per cluster with a selected face, those faces.
    fn chosen(&self) -> Vec<(usize, Target, &Mesh, BTreeSet<FaceId>)> {
        self.meshes
            .iter()
            .enumerate()
            .map(|(mi, (t, m))| (mi, *t, *m, m.selection().faces().filter(|&f| m.is_face(f)).collect::<BTreeSet<_>>()))
            .filter(|(.., faces)| !faces.is_empty())
            .collect()
    }

    /// The selected faces pulled out ([`Pull`]).
    pub fn pull(&self, pull: Pull) -> Steps {
        let n = pull.axis.map_or_else(|| self.mean_normal(), math::normalize);
        if pull.alone {
            return self.pull_alone(pull);
        }
        let offset = math::scale(n, pull.distance);
        let chosen = self.selected_faces();
        let by = self.edge_index(|mi, f| chosen.contains(&(mi, f)));
        // Narrowed across the pull, about the middle of the far end.
        let k = 1.0 - pull.taper;
        let mut narrow = Affine::scale([k; 3]);
        for i in 0..3 {
            for j in 0..3 {
                narrow.rows[i][j] += (1.0 - k) * n[i] * n[j];
            }
        }
        let pivot = self.centre().map(|c| math::add(c, offset));
        self.chosen()
            .into_iter()
            .map(|(mi, t, m, faces)| {
                let edges: BTreeSet<EdgeId> = faces.iter().flat_map(|&f| m.face_edges(f)).collect();
                let seam: Vec<EdgeId> = edges
                    .into_iter()
                    .filter(|&e| by[&self.edge_key(mi, e)].iter().any(|&(mj, _)| mj != mi))
                    .collect();
                let mut ops = vec![if seam.is_empty() {
                    MeshOp::ExtrudeFaces { offset }
                } else {
                    MeshOp::ExtrudeAcross { offset, seam }
                }];
                if pull.taper != 0.0 {
                    ops.push(MeshOp::Transform { matrix: narrow.rows, pivot });
                }
                (t, ops)
            })
            .collect()
    }

    /// Each selected face pulled along its own normal (or `axis`), with
    /// sides of its own.
    fn pull_alone(&self, pull: Pull) -> Steps {
        let how = SelectHow::Set;
        self.chosen()
            .into_iter()
            .map(|(_, t, m, faces)| {
                let mut ops = vec![MeshOp::Inset { thickness: 0.0, depth: pull.distance, individual: true }];
                if pull.taper == 0.0 && pull.axis.is_none() {
                    return (t, ops);
                }
                for &f in &faces {
                    // The inset went along the face's own normal: what is
                    // left is the narrowing, and the axis's difference.
                    let out = m.face_normal(f);
                    let gone = math::scale(out, pull.distance);
                    let wanted = pull.axis.map_or(gone, |a| math::scale(math::normalize(a), pull.distance));
                    let mut matrix = Affine::translate(math::sub(wanted, gone)).rows;
                    let k = 1.0 - pull.taper;
                    for (i, row) in matrix.iter_mut().enumerate() {
                        for j in 0..3 {
                            row[j] = if i == j { k } else { 0.0 } + (1.0 - k) * out[i] * out[j];
                        }
                    }
                    ops.push(MeshOp::Select { ids: vec![f.0], how });
                    ops.push(MeshOp::Transform { matrix, pivot: Some(math::add(m.face_center(f), gone)) });
                }
                ops.push(MeshOp::Select { ids: faces.iter().map(|f| f.0).collect(), how });
                (t, ops)
            })
            .collect()
    }

    /// Every welded place a corner is at: what [`Self::stitch`] tells new
    /// corners from.
    pub fn places(&self) -> BTreeSet<Key> {
        self.meshes.iter().flat_map(|(_, m)| m.vert_ids().map(|v| key(m.position(v)))).collect()
    }

    /// The corners `touched` areas have gained since `before`
    /// ([`Self::places`]), put on the edges of other areas they lie on.
    pub fn stitch(&self, touched: &[Target], before: &BTreeSet<Key>) -> Steps {
        let is_level = |t: &Target| t.kind == TargetKind::Cluster;
        let mut fresh: Vec<(usize, Vec3)> = Vec::new();
        for (mi, (t, m)) in self.meshes.iter().enumerate() {
            if is_level(t) && touched.contains(t) {
                let border = m.vert_ids().filter(|&v| m.vert_edges(v).iter().any(|&e| m.edge_face_count(e) == 1));
                fresh.extend(border.map(|v| (mi, m.position(v))).filter(|(_, p)| !before.contains(&key(*p))));
            }
        }
        if fresh.is_empty() {
            return Steps::new();
        }
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for (_, p) in &fresh {
            for k in 0..3 {
                (lo[k], hi[k]) = (lo[k].min(p[k] - WELD), hi[k].max(p[k] + WELD));
            }
        }
        let mut steps = Steps::new();
        for (mi, (t, m)) in self.meshes.iter().enumerate().filter(|(_, (t, _))| is_level(t)) {
            let mut ops = Vec::new();
            for e in m.edge_ids().filter(|&e| m.edge_face_count(e) == 1) {
                let [a, b] = m.edge_verts(e).map(|v| m.position(v));
                if (0..3).any(|k| a[k].max(b[k]) < lo[k] || a[k].min(b[k]) > hi[k]) {
                    continue;
                }
                let along = math::sub(b, a);
                let len = math::length(along);
                let mut points: Vec<Vec3> = Vec::new();
                for &(mj, p) in &fresh {
                    let s = math::dot(math::sub(p, a), along) / len.max(f32::MIN_POSITIVE);
                    let off = math::sub(p, math::add(a, math::scale(along, s / len.max(f32::MIN_POSITIVE))));
                    let on = mj != mi && s > WELD && s < len - WELD && math::length(off) < WELD;
                    if on && !points.iter().any(|q| key(*q) == key(p)) {
                        points.push(p);
                    }
                }
                if !points.is_empty() {
                    ops.push(MeshOp::SplitEdge { edge: e, points });
                }
            }
            if !ops.is_empty() {
                steps.push((*t, ops));
            }
        }
        steps
    }

    /// A cut through `edge` of `of`: round its ring of four-sided faces
    /// where there is one (`MeshOp::LoopCut`, in that area alone), else a
    /// plane across the edge through each face it meets, going on over a
    /// seam into the area next door. What is left selected is the cut.
    pub fn cut(&self, of: Target, edge: EdgeId, cuts: u32, factor: f32) -> Result<Steps, String> {
        let start = self.meshes.iter().position(|(t, _)| *t == of).ok_or("Cut: that area is not open")?;
        let m = self.meshes[start].1;
        if !m.is_edge(edge) {
            return Err("Cut: that edge is not there any more".into());
        }
        let mut ops: BTreeMap<usize, Vec<MeshOp>> = BTreeMap::new();
        if m.has_cut_ring(edge) {
            ops.insert(start, vec![MeshOp::LoopCut { edge, cuts, factor }]);
        } else {
            let (points, normal) = m.cut_planes(edge, cuts, factor).map_err(|e| e.to_string())?;
            let mut planes: BTreeMap<usize, Vec<PlaneStart>> = BTreeMap::new();
            for point in points {
                for (mi, from) in self.cut_from(start, point, normal)? {
                    planes.entry(mi).or_default().push(PlaneStart { point, from });
                }
            }
            ops.extend(planes.into_iter().map(|(mi, cuts)| (mi, vec![MeshOp::CutAcross { normal, cuts }])));
        }
        for (mi, (_, m)) in self.meshes.iter().enumerate() {
            if !m.selection().is_empty() {
                ops.entry(mi).or_insert_with(|| vec![MeshOp::SelectNone]);
            }
        }
        Ok(ops.into_iter().map(|(mi, ops)| (self.meshes[mi].0, ops)).collect())
    }

    /// Where the plane through `point` starts in each area it comes to,
    /// from `point` in the area `start`. It goes over a seam where one other
    /// area alone has the open edge it stopped at.
    fn cut_from(&self, start: usize, point: Vec3, normal: Vec3) -> Result<BTreeMap<usize, Vec<Vec3>>, String> {
        let level = |mi: usize| self.meshes[mi].0.kind == TargetKind::Cluster;
        let mut from: BTreeMap<usize, Vec<Vec3>> = BTreeMap::from([(start, vec![point])]);
        let mut wave = from.clone();
        // The open edges of every other area, found once.
        let mut borders: Option<Vec<Vec<[Vec3; 2]>>> = None;
        while !wave.is_empty() {
            let mut next: BTreeMap<usize, Vec<Vec3>> = BTreeMap::new();
            for (mi, at) in &wave {
                let path = self.meshes[*mi].1.cut_path(point, normal, at).map_err(|e| e.to_string())?;
                if !level(*mi) {
                    continue;
                }
                let borders = borders.get_or_insert_with(|| self.borders());
                for p in path.ends {
                    let mut beside = (0..borders.len()).filter(|mj| mj != mi && borders[*mj].iter().any(|e| on_edge(p, *e)));
                    let (Some(mj), None) = (beside.next(), beside.next()) else { continue };
                    let known = from.entry(mj).or_default();
                    if !known.iter().any(|q| key(*q) == key(p)) {
                        known.push(p);
                        next.entry(mj).or_default().push(p);
                    }
                }
            }
            wave = next;
        }
        from.retain(|_, at| !at.is_empty());
        Ok(from)
    }

    /// The open edges of each area of the level; none for what is not one.
    fn borders(&self) -> Vec<Vec<[Vec3; 2]>> {
        self.meshes
            .iter()
            .map(|(t, m)| {
                if t.kind != TargetKind::Cluster {
                    return Vec::new();
                }
                m.edge_ids().filter(|&e| m.edge_face_count(e) == 1).map(|e| m.edge_verts(e).map(|v| m.position(v))).collect()
            })
            .collect()
    }

    /// The selected faces cut by a plane ([`Cut`]).
    pub fn slice(&self, cut: Cut) -> Result<Steps, String> {
        let Cut { point, normal, keep, fill } = cut;
        let n = math::normalize(normal);
        if n == [0.0; 3] {
            return Err("the plane has no direction".into());
        }
        let side = |p: Vec3| {
            let h = math::dot(n, math::sub(p, point));
            if h.abs() <= ON { 0 } else { h.signum() as i32 }
        };
        let chosen = self.chosen();
        if chosen.is_empty() {
            return Err("select the faces to slice first".into());
        }

        let sides: BTreeSet<i32> =
            chosen.iter().flat_map(|(_, _, m, faces)| faces.iter().flat_map(|&f| m.face_positions(f))).map(side).collect();
        if !(sides.contains(&1) && sides.contains(&-1)) {
            return Err("the plane does not cross the selection: move it, or choose another axis".into());
        }
        Ok(chosen.iter().map(|(_, t, ..)| (*t, vec![MeshOp::Slice { point, normal: n, keep, fill }])).collect())
    }

    /// The selection turned over a plane, or with `copy` a mirrored copy
    /// of the selected faces joined to them along it.
    pub fn mirror(&self, point: Vec3, normal: Vec3, copy: bool) -> Result<Steps, String> {
        if math::normalize(normal) == [0.0; 3] {
            return Err("the plane has no direction".into());
        }
        let steps: Steps = self
            .meshes
            .iter()
            .filter(|(_, m)| if copy { m.selection().faces().next().is_some() } else { !m.selection().is_empty() })
            .map(|(t, _)| (*t, vec![MeshOp::Mirror { point, normal, copy }]))
            .collect();
        if steps.is_empty() {
            return Err("select what to mirror first".into());
        }
        Ok(steps)
    }

    /// The half of the selection in front of the plane kept, and copied
    /// over in place of the half behind it.
    pub fn copy_half(&self, point: Vec3, normal: Vec3) -> Result<Steps, String> {
        let mut steps = self.slice(Cut { point, normal, keep: SliceKeep::Front, fill: false })?;
        let side = math::normalize(normal);
        for (t, ops) in &mut steps {
            // A cluster with nothing left in front has nothing to copy.
            let left = self.meshes.iter().find(|(u, _)| u == t).is_some_and(|(_, m)| {
                m.selection().faces().filter(|&f| m.is_face(f)).any(|f| {
                    m.face_positions(f).into_iter().any(|p| math::dot(side, math::sub(p, point)) > ON)
                })
            });
            if left {
                ops.push(MeshOp::Mirror { point, normal, copy: true });
            }
        }
        Ok(steps)
    }
}
