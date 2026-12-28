//! The shape of a model that is made of a mesh file: one brought in, or
//! built here (docs/apps/studio/design/model.md, "Shape").
//!
//! The map has no place for it: a package makes the model of the file
//! again. So what Shape and Wrap change of it is no write of the map's save
//! (`GeometrySession::set_apart`). A Save writes the file again with the
//! changed parts in it (`App::save_tags`), and what shots hit and what it
//! bumps by are made of that too.

use std::collections::HashMap;
use std::sync::Arc;

use ::structure_import::model as file;
use geometry_edit::mesh_edit::{Mesh, MeshOp};
use geometry_edit::{Target, TargetKind};
use map::TagId;

use crate::app::App;
use crate::app::tag_doc::Brought;

/// A model made of a file, with parts that were changed.
pub(crate) struct OwnShape {
    pub model: TagId,
    /// Something of it is not in the file a package has.
    pub unsaved: bool,
    /// The file with the parts in it as they are, or why they can't be.
    pub glb: Result<Arc<[u8]>, String>,
}

/// What each part was changed by when it was last saved.
pub(super) type Saved = HashMap<Target, Vec<MeshOp>>;

/// `ops` up to the last that changes the shape.
fn that_change(ops: &[MeshOp]) -> &[MeshOp] {
    let n = ops.iter().rposition(|op| !op.only_selects()).map_or(0, |i| i + 1);
    &ops[..n]
}

/// `mesh` as its file takes it.
fn shape_of(mesh: &Mesh) -> file::Shape {
    let out = mesh.export();
    file::Shape {
        normals: out.corners.iter().map(|c| c.normal).collect(),
        uvs: out.corners.iter().map(|c| c.uv).collect(),
        triangles: out.triangles.iter().zip(&out.materials).map(|(t, m)| (*t, usize::from(*m))).collect(),
        positions: out.positions,
    }
}

fn mode_of(made: &Brought) -> Option<TagId> {
    made.tags.iter().find(|(group, _, _)| group.0 == *b"mode").map(|(_, _, id)| *id)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The render models of the open map that are made of files.
    pub(super) fn own_modes(&self) -> Vec<TagId> {
        self.tags.brought().map(|map| map.models.iter().filter_map(mode_of).collect()).unwrap_or_default()
    }

    /// The models made of files that have parts changed now, or had when they
    /// were saved, and those parts.
    fn own_changed(&self) -> Vec<(&Brought, TagId, Vec<Target>)> {
        let m = &self.modeling;
        let Some(map) = self.tags.brought().filter(|_| m.for_rev == Some(self.session.world_rev())) else {
            return Vec::new();
        };
        let changed = |mode: TagId| {
            let mut targets: Vec<Target> = m.session.open_targets();
            targets.extend(m.own_saved.keys().filter(|t| !m.session.is_open(**t)));
            targets.retain(|t| t.kind == TargetKind::ModeSection && t.tag == mode && (!that_change(m.session.ops(*t)).is_empty() || m.own_saved.contains_key(t)));
            targets
        };
        let of = |made: &'_ Brought| made.model().filter(|id| self.tags.tag(*id).is_some()).zip(mode_of(made));
        map.models
            .iter()
            .filter_map(|made| {
                let (model, mode) = of(made)?;
                let targets = changed(mode);
                (!targets.is_empty()).then_some((made, model, targets))
            })
            .collect()
    }

    /// Whether part `t` is not as its file was last saved.
    fn own_part_unsaved(&self, t: Target) -> bool {
        let was = self.modeling.own_saved.get(&t).map_or(&[][..], Vec::as_slice);
        that_change(self.modeling.session.ops(t)) != was
    }

    /// Whether a model made of a file has a shape no Save has put in it.
    pub(crate) fn own_shapes_unsaved(&self) -> bool {
        self.own_changed().iter().any(|(_, _, parts)| parts.iter().any(|t| self.own_part_unsaved(*t)))
    }

    /// The models made of files with parts that were changed, each with its
    /// file as it is to be.
    pub(crate) fn own_shapes(&self) -> Vec<OwnShape> {
        let session = &self.modeling.session;
        let changed = self.own_changed();
        let of = changed.into_iter().map(|(made, model, parts)| {
            let shapes: Vec<(usize, file::Shape)> = parts
                .iter()
                .filter(|t| !that_change(session.ops(**t)).is_empty())
                .filter_map(|t| Some((t.index as usize, shape_of(session.mesh(*t)?))))
                .collect();
            // Taken back since, it is the file it was.
            let glb = if shapes.is_empty() {
                Ok(made.glb.clone())
            } else {
                file::reshaped(&made.glb, &shapes).map(Into::into).map_err(|e| e.to_string())
            };
            OwnShape { model, unsaved: parts.iter().any(|t| self.own_part_unsaved(*t)), glb }
        });
        of.collect()
    }

    /// A Save put the parts of `model` in its file as they are.
    pub(crate) fn own_shape_saved(&mut self, model: TagId) {
        let parts: Vec<Target> = self.own_changed().into_iter().filter(|(_, id, _)| *id == model).flat_map(|(_, _, parts)| parts).collect();
        for t in parts {
            let ops = that_change(self.modeling.session.ops(t)).to_vec();
            if ops.is_empty() {
                self.modeling.own_saved.remove(&t);
            } else {
                self.modeling.own_saved.insert(t, ops);
            }
        }
    }

    /// Whether render model `mode` is made of a file, and why a shape changed
    /// here can't be put back in that when it can't.
    pub(crate) fn own_file(&self, mode: TagId) -> Option<Result<(), String>> {
        let made = self.tags.brought()?.models.iter().find(|m| mode_of(m) == Some(mode))?;
        Some(file::read(&made.glb).map_err(|e| e.to_string()).and_then(|source| file::reshape_refusal(&source).map_or(Ok(()), Err)))
    }
}

#[cfg(test)]
mod tests {
    use geometry_edit::mesh_edit::fixtures;

    use super::*;

    #[test]
    fn what_is_only_picked_is_no_change() {
        let pull = MeshOp::ExtrudeFaces { offset: [0.0, 0.0, 1.0] };
        assert!(that_change(&[MeshOp::SelectAll]).is_empty());
        let ops = [MeshOp::SelectAll, pull.clone(), MeshOp::SelectNone];
        assert_eq!(that_change(&ops), &[MeshOp::SelectAll, pull][..], "what it was picked for stays with it");
    }

    #[test]
    fn a_shape_has_a_normal_and_a_place_on_its_picture_for_every_point() {
        let shape = shape_of(&fixtures::cube(1.0));
        assert_eq!(shape.triangles.len(), 12);
        assert_eq!((shape.normals.len(), shape.uvs.len()), (shape.positions.len(), shape.positions.len()));
        assert!(shape.triangles.iter().all(|(t, _)| t.iter().all(|v| (*v as usize) < shape.positions.len())));
    }
}
