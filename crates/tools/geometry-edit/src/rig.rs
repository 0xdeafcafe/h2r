//! A model's bones and the weights its sections follow them by
//! (docs/tools/anim-edit/animation-documents.md, "The rig").
//!
//! A mesh keeps its weights by the section's own numbers, its node map's.
//! A [`RigEdit`] names the model's bones. Binding or painting one the map
//! lacks adds it, in the same undo step, and the save writes the section
//! with a map and a stream that hold what the weights use (`crate::skin`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use map::TagId;
use mesh_edit::{Bind, BoneLine, Export, Mesh, MeshOp, OpResult, VertId, WeightStroke, WeightsOn};
use tags::anim_sample::{Mat4, NodeTransform, Pose};
use tags::model::RenderModelGeometry;

use super::{Error, GeometrySession, Source};
use crate::skin::{self, MAX_BONES, Reskin};
use crate::target::Target;

/// A bone of a render model, at rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: Option<String>,
    pub parent: Option<u8>,
    /// Where it stands in the model, column-major.
    pub rest: Mat4,
}

impl Bone {
    /// Its joint.
    pub fn joint(&self) -> [f32; 3] {
        [self.rest[3][0], self.rest[3][1], self.rest[3][2]]
    }
}

/// An edit of a section's weights. Bones are the model's, by number.
#[derive(Clone, Debug, PartialEq)]
pub enum RigEdit {
    /// Weights from the bones themselves. No `bones` is the section's own
    /// when its vertices have some, else every one of the model's.
    Bind { bones: Vec<u8>, sharpness: f32, influences: u8, on: WeightsOn },
    /// One brush stroke; its `node` and `rest` are model bones. With no
    /// `rest`, the bone's parent takes what a vertex on it alone loses.
    Paint(WeightStroke),
    /// These weights exactly.
    Set { weights: Vec<(u8, f32)>, on: WeightsOn },
}

/// How much of a section follows one bone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoneUse {
    /// The model's bone, or past them a blend of bones the model has rows
    /// for (`mode +0x34`).
    pub bone: u8,
    pub vertices: usize,
    /// The sum of its weights over those vertices.
    pub weight: f32,
}

/// A section's weights as they stand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RigRead {
    pub vertices: usize,
    /// By bone, the ones no vertex follows left out.
    pub bones: Vec<BoneUse>,
    /// The most bones a vertex follows.
    pub most: usize,
    /// The bone a section without weights follows whole.
    pub rigid: Option<u8>,
}

/// The model's bones, parents before their children or not, as the file
/// has them.
pub(super) fn skeleton(m: &RenderModelGeometry) -> Result<Vec<Bone>, String> {
    let parents: Vec<i16> = m.nodes.iter().map(|n| n.wire.parent_index).collect();
    let nodes = m
        .nodes
        .iter()
        .map(|n| NodeTransform {
            rotation: n.wire.orientation,
            translation: n.wire.translation,
            scale: 1.0,
            ..NodeTransform::default()
        })
        .collect();
    let rest = Pose { nodes }.world_matrices(&parents).map_err(|e| format!("the model's bones: {e}"))?;
    Ok(m.nodes
        .iter()
        .zip(rest)
        .map(|(n, rest)| Bone { name: n.name.clone(), parent: u8::try_from(n.wire.parent_index).ok(), rest })
        .collect())
}

/// `bones` of `skeleton` as lines: a joint to each joint after it. The last
/// bone of a limb runs on for half its parent's length.
fn lines(skeleton: &[Bone], bones: &[(u8, u8)]) -> Vec<BoneLine> {
    let mut out = Vec::new();
    for &(bone, node) in bones {
        let Some(b) = skeleton.get(usize::from(bone)) else { continue };
        let from = b.joint();
        let far = |to: &[f32; 3]| (0..3).map(|k| (to[k] - from[k]).powi(2)).sum::<f32>() > 1e-8;
        let before = out.len();
        let after = skeleton.iter().filter(|c| c.parent == Some(bone)).map(Bone::joint).filter(far);
        out.extend(after.map(|to| BoneLine { node, from, to }));
        if out.len() == before {
            let up = b.parent.and_then(|p| skeleton.get(usize::from(p))).map_or(from, Bone::joint);
            let to = std::array::from_fn(|k| from[k] + (from[k] - up[k]) * 0.5);
            out.push(BoneLine { node, from, to });
        }
    }
    out
}

impl GeometrySession {
    /// The bones of an open model section's model.
    pub fn skeleton(&self, t: Target) -> Result<&[Bone], Error> {
        let opened = self.find(t).ok_or_else(|| Error::NotOpen(t.id()))?;
        let refused = |reason: String| Error::Refused { target: t.id(), reason };
        match &opened.source {
            Source::Model { model, .. } => match self.drafted.get(&t.tag) {
                Some(bones) => Ok(bones),
                None => model.skeleton.as_deref().map_err(|e| refused(e.clone())),
            },
            _ => Err(refused("only a model's section has bones".into())),
        }
    }

    /// The bones of the render model `tag` with their unsaved edits, which
    /// its sections' weights may name.
    pub fn set_bones(&mut self, tag: TagId, bones: Vec<Bone>) {
        self.drafted.insert(tag, bones);
    }

    /// The model bones a section's weights name, by its own numbers.
    pub(super) fn section_bones(&self, t: Target) -> Result<Arc<Vec<u8>>, Error> {
        let bones = self.skeleton(t)?.len();
        if let Some((_, held)) = self.state.bones.iter().find(|b| b.0 == t) {
            return Ok(held.clone());
        }
        let Some(Source::Model { model, section, .. }) = self.find(t).map(|o| &o.source) else {
            return Err(Error::NotOpen(t.id()));
        };
        let held = model.node_maps.get(*section).cloned().unwrap_or_default();
        Ok(Arc::new(match model.rigid.get(*section).copied().flatten() {
            _ if !held.is_empty() => held,
            Some(one) => vec![one],
            None => (0..bones.min(256)).map(|n| n as u8).collect(),
        }))
    }

    /// The model bones `t`'s weights name by place, once an edit of them
    /// chose its own. `None` while they are the file's.
    pub fn edited_bones(&self, t: Target) -> Option<&[u8]> {
        self.state.bones.iter().find(|b| b.0 == t).map(|b| b.1.as_slice())
    }

    /// Why the save could not hold `mesh`'s weights, if it could not.
    pub(super) fn check_bones(&self, t: Target, mesh: &Mesh) -> Result<(), Error> {
        self.check_bones_of(t, mesh, &*self.section_bones(t)?)
    }

    pub(super) fn check_bones_of(&self, t: Target, mesh: &Mesh, bones: &[u8]) -> Result<(), Error> {
        let refused = |reason: String| Err(Error::Refused { target: t.id(), reason });
        let used: BTreeSet<u8> =
            mesh.vert_ids().filter_map(|v| mesh.skin(v)).flat_map(|s| s.shares().map(|x| x.0).collect::<Vec<_>>()).collect();
        if let Some(n) = used.iter().find(|&&n| usize::from(n) >= bones.len()) {
            return refused(format!("a vertex follows bone {n} of the section, which has {}", bones.len()));
        }
        if used.len() > MAX_BONES {
            return refused(format!(
                "its vertices follow {} bones, and the game draws a section with at most {MAX_BONES}: name the ones to use",
                used.len()
            ));
        }
        Ok(())
    }

    /// The stream and node map a save writes `t`'s weights with, when an
    /// edit took them past its own: of its weights, or a higher level's
    /// geometry laid in it.
    pub(super) fn reskin(&self, t: Target, export: &Export) -> Result<Option<Reskin>, String> {
        if self.edited_bones(t).is_none() && !self.ops(t).iter().any(MeshOp::writes_weights) {
            return Ok(None);
        }
        let Some(Source::Model { model, section, .. }) = self.find(t).map(|o| &o.source) else {
            return Ok(None);
        };
        let Some(src) = &model.sections[*section] else {
            return Ok(None);
        };
        let bones = self.section_bones(t).map_err(|e| e.to_string())?;
        skin::plan(src, &model.node_maps[*section], &bones, export)
    }

    /// A section's weights by bone.
    pub fn rig_read(&self, t: Target) -> Result<RigRead, Error> {
        let bones = self.section_bones(t)?;
        let mesh = self.mesh(t).ok_or_else(|| Error::NotOpen(t.id()))?;
        let mut out = RigRead { vertices: mesh.vert_count(), ..RigRead::default() };
        let mut by_bone: BTreeMap<u8, (usize, u32)> = BTreeMap::new();
        for skin in mesh.vert_ids().filter_map(|v| mesh.skin(v)) {
            out.most = out.most.max(skin.shares().count());
            for (node, weight) in skin.shares() {
                if let Some(&bone) = bones.get(usize::from(node)) {
                    let held = by_bone.entry(bone).or_default();
                    held.0 += 1;
                    held.1 += u32::from(weight);
                }
            }
        }
        if by_bone.is_empty() {
            out.rigid = bones.first().copied();
        }
        out.bones = by_bone
            .into_iter()
            .map(|(bone, (vertices, sum))| BoneUse { bone, vertices, weight: sum as f32 / 255.0 })
            .collect();
        Ok(out)
    }

    /// The model bones vertex `v` follows and how much, strongest first.
    pub fn vertex_weights(&self, t: Target, v: VertId) -> Result<Vec<(u8, f32)>, Error> {
        let bones = self.section_bones(t)?;
        let mesh = self.mesh(t).ok_or_else(|| Error::NotOpen(t.id()))?;
        let mut out: Vec<(u8, f32)> = mesh
            .is_vert(v)
            .then(|| mesh.skin(v))
            .flatten()
            .iter()
            .flat_map(|s| s.shares().collect::<Vec<_>>())
            .filter_map(|(n, w)| Some((*bones.get(usize::from(n))?, f32::from(w) / 255.0)))
            .collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        Ok(out)
    }

    /// Edit a section's weights as one undo step; `merge` as
    /// [`Self::apply`] takes it. Refused, nothing changes.
    pub fn rig(&mut self, t: Target, edit: &RigEdit, merge: Option<u64>) -> Result<OpResult, Error> {
        let (ops, bones) = self.rig_ops(t, edit)?;
        let before = self.state.clone();
        self.put_bones(t, bones);
        let (mesh, last) = match self.stage(t, &ops) {
            Ok(staged) => staged,
            Err(e) => {
                self.state = before;
                return Err(e);
            }
        };
        self.record(before, merge, "change the weights");
        self.put_mesh(t, &ops, mesh);
        self.rev += 1;
        Ok(last)
    }

    pub(super) fn put_bones(&mut self, t: Target, bones: Vec<u8>) {
        match self.state.bones.iter_mut().find(|b| b.0 == t) {
            Some(held) => held.1 = Arc::new(bones),
            None => self.state.bones.push((t, Arc::new(bones))),
        }
    }

    /// `edit` in the section's own numbers, and its bones with the ones it
    /// adds.
    fn rig_ops(&self, t: Target, edit: &RigEdit) -> Result<(Vec<MeshOp>, Vec<u8>), Error> {
        let refused = |reason: String| Error::Refused { target: t.id(), reason };
        let skeleton = self.skeleton(t)?;
        let mut bones = self.section_bones(t)?.to_vec();
        let mut own = |bone: u8| -> Result<u8, Error> {
            if usize::from(bone) >= skeleton.len() {
                return Err(refused(format!("the model has bones 0 to {}, not {bone}", skeleton.len().saturating_sub(1))));
            }
            let at = bones.iter().position(|&b| b == bone).unwrap_or_else(|| {
                bones.push(bone);
                bones.len() - 1
            });
            u8::try_from(at).map_err(|_| refused("the section names too many bones".into()))
        };
        let mesh = self.mesh(t).ok_or_else(|| Error::NotOpen(t.id()))?;
        let weighed = mesh.vert_ids().any(|v| mesh.skin(v).is_some());
        let mut ops = Vec::new();
        let whole = match edit {
            RigEdit::Bind { on, .. } | RigEdit::Set { on, .. } => {
                matches!(on, WeightsOn::All | WeightsOn::Unweighted)
            }
            RigEdit::Paint(_) => false,
        };
        if !weighed && !whole {
            // The rest follow the section's one bone, as they did.
            ops.push(MeshOp::SetWeights { weights: vec![(0, 1.0)], on: WeightsOn::All });
        }
        ops.push(match edit {
            RigEdit::Bind { bones, sharpness, influences, on } => {
                let picked: Vec<u8> = if !bones.is_empty() {
                    bones.clone()
                } else if weighed {
                    let held = self.rig_read(t)?.bones.into_iter().map(|b| b.bone);
                    held.filter(|&b| usize::from(b) < skeleton.len()).collect()
                } else {
                    (0..skeleton.len().min(256)).map(|b| b as u8).collect()
                };
                let nodes = picked.iter().map(|&b| Ok((b, own(b)?))).collect::<Result<Vec<_>, Error>>()?;
                MeshOp::BindWeights(Bind {
                    bones: lines(skeleton, &nodes),
                    sharpness: *sharpness,
                    influences: *influences,
                    on: on.clone(),
                })
            }
            RigEdit::Paint(stroke) => {
                let up = skeleton.get(usize::from(stroke.node)).and_then(|b| b.parent);
                let rest = stroke.rest.or(up).map(&mut own).transpose()?;
                MeshOp::PaintWeights(WeightStroke { node: own(stroke.node)?, rest, ..stroke.clone() })
            }
            RigEdit::Set { weights, on } => {
                let weights =
                    weights.iter().map(|&(b, w)| Ok((own(b)?, w))).collect::<Result<Vec<_>, Error>>()?;
                MeshOp::SetWeights { weights, on: on.clone() }
            }
        });
        Ok((ops, bones))
    }
}

#[cfg(test)]
#[path = "rig_tests.rs"]
mod tests;
