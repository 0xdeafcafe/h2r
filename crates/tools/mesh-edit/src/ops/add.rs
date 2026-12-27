//! `AddPiece`: faces from another mesh put into this one, as BSP surgery
//! puts a placed piece into the room it stands in
//! (docs/apps/studio/bsp-surgery.md, "Set into the level").
//!
//! The piece brings its corners with it and shares none with what is
//! there. A foot that lies flat on a face is stitched into it as a snipped
//! piece's is (`ops/snip.rs`), so a piece set down where it was cut from
//! closes the level as it was.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::attrs::Corner;
use crate::error::MeshError;
use crate::ids::{FaceId, VertId};
use crate::math::{Vec2, Vec3};
use crate::mesh::{Mesh, Poly, face_flags};
use crate::op::MeshOp;

/// A face of an added piece.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PieceFace {
    /// Its corners, as places in the piece's points, anticlockwise from
    /// the front.
    pub corners: Vec<PieceCorner>,
    pub material: u16,
    /// The draw part it goes in.
    pub group: u16,
    /// It closes the piece's foot: it goes when the piece is stitched into
    /// what it stands on.
    #[serde(default)]
    pub foot: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PieceCorner {
    pub point: u32,
    pub uv: Vec2,
    pub lightmap: Vec2,
    pub normal: Vec3,
    #[serde(default)]
    pub binormal: Vec3,
    #[serde(default)]
    pub tangent: Vec3,
    #[serde(default)]
    pub light_dir: Vec3,
}

impl Mesh {
    /// The op that puts the whole of this mesh into another one: its points
    /// moved by `place`, its directions turned by `turn`. `feet` are the
    /// faces that close its foot.
    pub fn as_piece(&self, feet: &[FaceId], place: impl Fn(Vec3) -> Vec3, turn: impl Fn(Vec3) -> Vec3) -> MeshOp {
        let index: BTreeMap<VertId, u32> = self.vert_ids().enumerate().map(|(n, v)| (v, n as u32)).collect();
        let points = index.keys().map(|&v| place(self.position(v))).collect();
        let faces = self
            .face_ids()
            .map(|f| {
                let poly = self.face_poly(f);
                let corner = |(v, c): (&VertId, &Corner)| PieceCorner {
                    point: index[v],
                    uv: c.uv,
                    lightmap: c.lightmap,
                    normal: turn(c.normal),
                    binormal: turn(c.binormal),
                    tangent: turn(c.tangent),
                    light_dir: turn(c.light_dir),
                };
                PieceFace {
                    corners: poly.verts.iter().zip(&poly.corners).map(corner).collect(),
                    material: poly.material,
                    group: poly.group,
                    foot: feet.contains(&f),
                }
            })
            .collect();
        MeshOp::AddPiece { points, faces }
    }

    /// `AddPiece`: see the module docs. The piece is selected after it.
    pub(crate) fn add_piece(&mut self, points: &[Vec3], faces: &[PieceFace]) -> Result<(), MeshError> {
        let bad = |why: &str| Err(MeshError::BadInput(format!("a piece {why}")));
        if faces.is_empty() {
            return bad("has no faces");
        }
        if points.iter().flatten().any(|c| !c.is_finite()) {
            return bad("has a point that is not a number");
        }
        let verts: Vec<VertId> = points.iter().map(|&p| self.add_vert(p, None)).collect();
        let (mut added, mut feet) = (Vec::with_capacity(faces.len()), Vec::new());
        for face in faces {
            let mut poly = Poly::new(Vec::with_capacity(face.corners.len()));
            poly.corners.clear();
            for c in &face.corners {
                let Some(&v) = verts.get(c.point as usize) else {
                    return bad("names a point it does not have");
                };
                poly.verts.push(v);
                let corner = Corner {
                    uv: c.uv,
                    lightmap: c.lightmap,
                    normal: c.normal,
                    binormal: c.binormal,
                    tangent: c.tangent,
                    light_dir: c.light_dir,
                    ..Corner::default()
                };
                poly.corners.push(corner.fresh());
            }
            (poly.material, poly.group, poly.flags) = (face.material, face.group, face_flags::LIGHTMAP_STALE);
            let f = self.add_face(&poly)?;
            added.push(f);
            if face.foot {
                feet.push(f);
            }
        }
        let shell: BTreeSet<FaceId> = added.iter().copied().collect();
        for foot in feet {
            self.stitch(foot, &shell)?;
        }
        self.drop_loose(&BTreeSet::new(), &verts.into_iter().collect());
        added.retain(|&f| self.is_face(f));
        self.select_result(&[], &[], &added);
        Ok(())
    }
}

#[cfg(test)]
#[path = "add_tests.rs"]
mod tests;
