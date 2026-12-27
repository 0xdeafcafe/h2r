//! Texture coordinates live on loops so adjacent faces may have a seam.
use crate::mesh::edge_flags;
use crate::{FaceId, LoopId, Mesh, MeshError, SelectMode, dirty};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Projection {
    Planar,
    Box,
    Cylindrical,
}

impl Mesh {
    pub fn uv_selected(&self, l: LoopId) -> bool {
        let corner = self.l(l);
        match self.select.mode() {
            SelectMode::Face => self.select.has_face(corner.f),
            SelectMode::Vert => self.select.has_vert(corner.v),
            SelectMode::Edge => {
                self.select.has_edge(corner.e) || self.select.has_edge(self.loop_edge(corner.prev))
            }
        }
    }

    pub fn uv_pinned(&self, l: LoopId) -> bool {
        self.l(l).uv_pinned
    }

    pub(crate) fn pin_uv(&mut self, pinned: bool) -> Result<(), MeshError> {
        let selected: Vec<_> = self.loop_ids().filter(|&l| self.uv_selected(l)).collect();
        if selected.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        for l in selected {
            self.l_mut(l).uv_pinned = pinned;
        }
        Ok(())
    }

    /// The corner `corner` of `face`.
    fn named_loop(&self, face: u32, corner: u32) -> Result<LoopId, MeshError> {
        if !self.is_face(FaceId(face)) {
            return Err(MeshError::Dead);
        }
        let loops = self.face_loops(FaceId(face));
        loops.get(corner as usize).copied().ok_or(MeshError::Dead)
    }

    pub(crate) fn pin_corners(&mut self, corners: &[(u32, u32)], pinned: bool) -> Result<(), MeshError> {
        let named: Vec<LoopId> = corners.iter().map(|&(f, k)| self.named_loop(f, k)).collect::<Result<_, _>>()?;
        for l in named {
            self.l_mut(l).uv_pinned = pinned;
        }
        Ok(())
    }

    pub(crate) fn select_uv_island(&mut self) -> Result<(), MeshError> {
        let mut pending: Vec<_> = self
            .face_ids()
            .filter(|&f| self.face_loops(f).into_iter().any(|l| self.uv_selected(l)))
            .collect();
        if pending.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        let mut visited = std::collections::BTreeSet::new();
        while let Some(f) = pending.pop() {
            if !visited.insert(f) {
                continue;
            }
            for l in self.face_loops(f) {
                let n = self.loop_next(l);
                for other in self.edge_loops(self.loop_edge(l)) {
                    let next = self.loop_next(other);
                    let (a, b) = if self.loop_vert(l) == self.loop_vert(other) {
                        (other, next)
                    } else {
                        (next, other)
                    };
                    if self.corner(l).uv == self.corner(a).uv
                        && self.corner(n).uv == self.corner(b).uv
                        && !visited.contains(&self.loop_face(other))
                    {
                        pending.push(self.loop_face(other));
                    }
                }
            }
        }
        self.select_only(
            SelectMode::Face,
            &[],
            &[],
            &visited.into_iter().collect::<Vec<_>>(),
        );
        Ok(())
    }

    pub(crate) fn set_uv(&mut self, l: LoopId, uv: [f32; 2]) {
        if self.uv_pinned(l) {
            return;
        }
        let c = &mut self.l_mut(l).attrs;
        if c.uv != uv {
            c.uv = uv;
            c.dirty |= dirty::UV;
        }
    }

    pub(crate) fn transform_uv(&mut self, matrix: [[f32; 3]; 2]) -> Result<(), MeshError> {
        let loops: Vec<_> = self.loop_ids().filter(|&l| self.uv_selected(l)).collect();
        if loops.is_empty() {
            return Err(MeshError::NothingSelected);
        }
        for l in loops {
            let [u, v] = self.corner(l).uv;
            self.set_uv(l, matrix.map(|[a, b, t]| a * u + b * v + t));
        }
        Ok(())
    }

    pub(crate) fn place_uv(&mut self, corners: &[(u32, u32, [f32; 2])]) -> Result<(), MeshError> {
        let mut round: Option<(u32, Vec<LoopId>)> = None;
        for &(face, corner, uv) in corners {
            if round.as_ref().is_none_or(|(f, _)| *f != face) {
                if !self.is_face(FaceId(face)) {
                    return Err(MeshError::Dead);
                }
                round = Some((face, self.face_loops(FaceId(face))));
            }
            let l = round
                .as_ref()
                .and_then(|(_, loops)| loops.get(corner as usize))
                .copied()
                .ok_or(MeshError::Dead)?;
            if !uv.iter().all(|v| v.is_finite()) {
                return Err(MeshError::BadInput("a corner has to lie somewhere".to_owned()));
            }
            self.set_uv(l, uv);
        }
        Ok(())
    }

    pub(crate) fn seam_uv(&mut self, sides: &[(u32, u32)], seam: bool) -> Result<(), MeshError> {
        let mut edges = Vec::with_capacity(sides.len());
        for &(face, corner) in sides {
            edges.push(self.loop_edge(self.named_loop(face, corner)?));
        }
        for e in edges {
            let flags = &mut self.e_mut(e).flags;
            *flags = if seam {
                *flags | edge_flags::SEAM
            } else {
                *flags & !edge_flags::SEAM
            };
        }
        Ok(())
    }

    pub(crate) fn project_uv(&mut self, projection: Projection) -> Result<(), MeshError> {
        let mut any = false;
        for f in self.face_ids().collect::<Vec<_>>() {
            let loops = self.face_loops(f);
            if !loops.iter().any(|&l| self.uv_selected(l)) {
                continue;
            }
            any = true;
            let normal = self.face_normal(f).map(f32::abs);
            let mut coords: Vec<_> = loops
                .iter()
                .map(|&l| {
                    let [x, y, z] = self.position(self.loop_vert(l));
                    match projection {
                        Projection::Box if normal[0] >= normal[1].max(normal[2]) => [y, z],
                        Projection::Box if normal[1] >= normal[2] => [x, z],
                        Projection::Cylindrical => [y.atan2(x) / std::f32::consts::TAU + 0.5, z],
                        _ => [x, y],
                    }
                })
                .collect();
            if projection == Projection::Cylindrical {
                let lo = coords.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
                let hi = coords
                    .iter()
                    .map(|p| p[0])
                    .fold(f32::NEG_INFINITY, f32::max);
                if hi - lo > 0.5 {
                    for p in &mut coords {
                        if p[0] < 0.5 {
                            p[0] += 1.0;
                        }
                    }
                }
            }
            for (l, uv) in loops.into_iter().zip(coords) {
                if self.uv_selected(l) {
                    self.set_uv(l, uv);
                }
            }
        }
        if any {
            Ok(())
        } else {
            Err(MeshError::NothingSelected)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MeshOp, SelectHow, fixtures};

    #[test]
    fn cube_projections_preserve_neighbouring_corners() {
        for (projection, expected) in [
            (Projection::Planar, [-1., -1.]),
            (Projection::Box, [-1., -1.]),
            (Projection::Cylindrical, [1.125, -1.]),
        ] {
            let mut m = fixtures::cube(2.);
            m.apply(&MeshOp::Mode {
                mode: SelectMode::Face,
            })
            .unwrap();
            m.apply(&MeshOp::Select {
                ids: vec![4],
                how: SelectHow::Set,
            })
            .unwrap();
            let other = m.face_corners(FaceId(0));
            m.apply(&MeshOp::UvProject { projection }).unwrap();
            let corners = m.face_corners(FaceId(4));
            assert_eq!(corners[0].uv, expected);
            assert_eq!(
                corners[1].uv[1],
                if projection == Projection::Planar {
                    -1.
                } else {
                    1.
                }
            );
            assert_eq!(m.face_corners(FaceId(0)), other);
        }
    }

    #[test]
    fn island_crosses_a_continuous_edge_and_pins_hold() {
        let mut m = fixtures::grid(2, 1, 1.);
        m.apply(&MeshOp::Mode {
            mode: SelectMode::Face,
        })
        .unwrap();
        m.apply(&MeshOp::Select {
            ids: vec![0],
            how: SelectHow::Set,
        })
        .unwrap();
        m.apply(&MeshOp::UvPin { pinned: true }).unwrap();
        m.apply(&MeshOp::UvSelectIsland).unwrap();
        assert_eq!(m.selection().faces().count(), 2);
        let before = m.face_corners(FaceId(0));
        m.apply(&MeshOp::UvTransform {
            matrix: [[1., 0., 2.], [0., 1., 0.]],
        })
        .unwrap();
        assert_eq!(m.face_corners(FaceId(0)), before);
        assert_eq!(m.face_corners(FaceId(1))[0].uv, [2.5, 0.]);
        m.apply(&MeshOp::Select {
            ids: vec![1],
            how: SelectHow::Set,
        })
        .unwrap();
        m.apply(&MeshOp::UvSelectIsland).unwrap();
        assert_eq!(m.selection().faces().count(), 1);
    }

    #[test]
    fn a_corner_is_laid_by_itself_and_the_picks_stay() {
        let mut m = fixtures::grid(2, 1, 1.);
        m.apply(&MeshOp::SelectAll).unwrap();
        let picked = m.selection().clone();
        let before = m.face_corners(FaceId(0));
        let place = |corners| MeshOp::UvPlace { corners };
        m.apply(&place(vec![(0, 2, [0.25, 0.75])])).unwrap();
        let after = m.face_corners(FaceId(0));
        assert_eq!(after[2].uv, [0.25, 0.75]);
        for n in [0, 1, 3] {
            assert_eq!(after[n], before[n]);
        }
        assert_eq!(m.selection(), &picked);
        assert!(m.apply(&place(vec![(0, 4, [0., 0.])])).is_err(), "a face of four corners");
        assert!(m.apply(&place(vec![(9, 0, [0., 0.])])).is_err());
        assert!(m.apply(&place(vec![(0, 0, [f32::NAN, 0.])])).is_err());
        assert_eq!(m.face_corners(FaceId(0)), after, "one that fails changes nothing");
    }

    #[test]
    fn a_corner_is_pinned_by_its_name() {
        let mut m = fixtures::grid(2, 1, 1.);
        let pin = |k, pinned| MeshOp::UvPinCorners { corners: vec![(0, k)], pinned };
        m.apply(&pin(2, true)).unwrap();
        let pinned = |m: &Mesh| m.loop_ids().filter(|&l| m.uv_pinned(l)).count();
        assert_eq!(pinned(&m), 1, "the faces beside it have corners of their own there");
        assert!(m.apply(&pin(4, true)).is_err(), "a face of four corners");
        m.apply(&pin(2, false)).unwrap();
        assert_eq!(pinned(&m), 0);
    }

    #[test]
    fn a_side_is_a_seam_until_it_is_none_and_lies_where_it_did() {
        let mut m = fixtures::grid(2, 1, 1.);
        let between = m.edge_ids().find(|e| m.edge_faces(*e).len() == 2).unwrap();
        let l = m.edge_loops(between)[0];
        let face = m.loop_face(l);
        let corner = m.face_loops(face).iter().position(|o| *o == l).unwrap() as u32;
        let before = m.face_corners(face);
        let seam = |seam| MeshOp::UvSeam { sides: vec![(face.0, corner)], seam };
        m.apply(&seam(true)).unwrap();
        let seams = |m: &Mesh| -> Vec<_> { m.edge_ids().filter(|e| m.edge_flags(*e) & edge_flags::SEAM != 0).collect() };
        assert_eq!(seams(&m), [between]);
        assert_eq!(m.face_corners(face), before);
        m.apply(&seam(false)).unwrap();
        assert!(seams(&m).is_empty());
        assert!(m.apply(&MeshOp::UvSeam { sides: vec![(face.0, 4)], seam: true }).is_err(), "a face of four corners");
    }

    #[test]
    fn uv_transform_round_trip() {
        let mut m = fixtures::cube(2.);
        let before = m.face_corners(FaceId(0));
        m.apply(&MeshOp::SelectAll).unwrap();
        for matrix in [
            [[0., -2., 4.], [2., 0., 1.]],
            [[0., 0.5, -0.5], [-0.5, 0., 2.]],
        ] {
            m.apply(&MeshOp::UvTransform { matrix }).unwrap();
        }
        for (a, b) in before.iter().zip(m.face_corners(FaceId(0))) {
            assert_eq!(a.uv, b.uv);
        }
    }
}
