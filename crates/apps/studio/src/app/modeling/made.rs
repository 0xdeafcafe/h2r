//! The faces made by hand in a map New map made, kept beside it as it is
//! saved, so that its next build has them too
//! (docs/apps/studio/whole-levels.md, "Joining by hand").

use std::collections::HashMap;

use geometry_edit::TargetKind;
use geometry_edit::mesh_edit::{Mesh, face_flags, triangulate};
use starter_map::made::{self, Changed, Face, Made, Now};

use crate::app::{App, SaveTarget};

/// What a save keeps of them, taken as it starts.
pub(in crate::app) struct Keeps {
    package: String,
    made: Made,
}

/// A triangle of a mesh.
struct Tri {
    face: Face,
    /// Its number in the map.
    src: Option<u32>,
    by_hand: bool,
}

/// The triangles of `mesh`. `shader` names a face's material.
fn triangles(mesh: &Mesh, shader: &dyn Fn(u16) -> String) -> Vec<Tri> {
    let mut out = Vec::new();
    for id in mesh.face_ids() {
        let poly = mesh.face_poly(id);
        let points: Vec<[f32; 3]> = poly.verts.iter().map(|v| mesh.position(*v)).collect();
        for corners in triangulate(&points) {
            let corners = corners.map(|i| {
                let ([x, y, z], [u, v]) = (points[i], poly.corners[i].uv);
                [x, y, z, u, v]
            });
            out.push(Tri {
                face: Face { shader: shader(poly.material), corners },
                src: poly.src,
                by_hand: poly.flags & face_flags::BY_HAND != 0,
            });
        }
    }
    out
}

fn changed(was: &Mesh, now: &Mesh, shader: &dyn Fn(u16) -> String) -> Changed {
    let was = triangles(was, shader);
    let numbers: HashMap<u32, usize> = was.iter().enumerate().filter_map(|(i, t)| Some((t.src?, i))).collect();
    let now = triangles(now, shader).into_iter().map(|t| Now {
        from: t.src.and_then(|src| numbers.get(&src).copied()),
        face: t.face,
        by_hand: t.by_hand,
    });
    Changed { now: now.collect(), was: was.into_iter().map(|t| t.face).collect() }
}

impl App {
    /// The faces made by hand in the open map as they are now, for the save
    /// that starts. None for a map New map did not make, and for one whose
    /// geometry nobody has changed since it was opened.
    pub(in crate::app) fn made_faces(&mut self) -> Result<Option<Keeps>, String> {
        self.sync_modeling();
        let Some(package) = self.structure_package() else { return Ok(None) };
        if !matches!(self.save_target(), SaveTarget::Package(_)) {
            return Ok(None);
        }
        if self.modeling.made_was.is_none() {
            if !self.modeling.session.has_changes() {
                return Ok(None);
            }
            // Every save since the map was opened starts from these: its
            // meshes are told from what they were then.
            let dir = self.structure_package_dir(&package).map_err(|e| e.to_string())?;
            let had = made::read(&dir.join("sources").join(&package)).map_err(|e| e.to_string())?;
            self.modeling.made_was = Some(had);
        }
        let session = &self.modeling.session;
        let mut meshes = Vec::new();
        for target in session.open_targets().into_iter().filter(|t| t.kind == TargetKind::Cluster) {
            let (Some(was), Some(now)) = (session.original(target), session.mesh(target)) else { continue };
            if session.ops(target).is_empty() {
                continue;
            }
            let materials = self.structure_materials(target.tag).unwrap_or_default();
            let shader = |i: u16| {
                let material = materials.get(usize::from(i)).and_then(|m| m.shader.as_ref());
                material.map(|(_, path)| path.clone()).unwrap_or_default()
            };
            meshes.push(changed(was, now, &shader));
        }
        let mut made = self.modeling.made_was.as_ref().map(|had| had.after(&meshes)).unwrap_or_default();
        let stands = self.structures_placed(&package).map_err(|e| e.to_string())?;
        made.of_the_disc |= !stands.placed.is_empty();
        Ok(Some(Keeps { package, made }))
    }

    /// Keeps them beside the map they are in now.
    pub(in crate::app) fn keep_made_faces(&mut self, keeps: &Keeps) {
        let dir = self.structure_package_dir(&keeps.package).map_err(|e| e.to_string());
        let kept = dir.and_then(|dir| {
            let sources = dir.join("sources").join(&keeps.package);
            made::write(&sources, &keeps.made).map_err(|e| e.to_string())
        });
        if let Err(why) = kept {
            self.error(format!("the faces made by hand are in the map, and its next build will not have them: {why}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use geometry_edit::mesh_edit::{FaceId, MeshOp};

    use super::*;

    /// A square with a hole in it, which is filled.
    #[test]
    fn a_face_that_fills_a_hole_is_told_from_the_maps_own() {
        let quad = |x: f32| [[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x + 1.0, 1.0, 0.0], [x, 1.0, 0.0]];
        let mut positions = Vec::new();
        let mut mesh = Mesh::new();
        for x in [0.0, 2.0] {
            let verts: Vec<_> = quad(x).iter().map(|p| mesh.add_vert(*p, None)).collect();
            positions.push(verts.clone());
            mesh.add_face(&geometry_edit::mesh_edit::Poly::new(verts)).unwrap();
        }
        let was = mesh.clone();
        let gap = vec![positions[0][1], positions[1][0], positions[1][3], positions[0][2]];
        mesh.apply(&MeshOp::Fill { verts: Some(gap) }).unwrap();
        let out = changed(&was, &mesh, &|i| format!("shader {i}"));
        assert_eq!(out.was.len(), 4);
        let by_hand: Vec<&Now> = out.now.iter().filter(|t| t.by_hand).collect();
        assert_eq!((out.now.len(), by_hand.len()), (6, 2), "a square of two triangles");
        assert!(by_hand.iter().all(|t| t.from.is_none() && t.face.shader == "shader 0"));
        let made = Made::default().after(&[out]);
        assert_eq!(made.faces.len(), 2);
        assert!(made.faces.iter().flat_map(|f| f.corners).all(|c| (1.0..=2.0).contains(&c[0])));
        assert_eq!(mesh.face_flags(FaceId(0)) & face_flags::BY_HAND, 0);
    }
}
