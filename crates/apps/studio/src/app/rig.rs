//! A render model's bones and markers on the tag the Tags tool shows, with
//! its unsaved edits (docs/tools/anim-edit/animation-documents.md, "The
//! rig"). A marker is a place on a bone with a name, which the game and
//! other tags ask for: a hand's grip, a muzzle, where a badge goes. A list
//! of edits is one undo step and saves as any field edit does. The weights
//! are the mesh's (`geometry_edit::GeometrySession::rig`), and the bones
//! are edited in [`bones`]. A clip of another skeleton is matched to them in
//! [`matching`].

pub mod bones;
pub mod matching;

use anim_edit::Node;
use geometry_edit::Bone;
use map::{FourCC, TagId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tags::anim_sample::{NodeTransform, Pose};

use super::tag_structure::{self, Command, Op};
use super::{App, BlockOp, tag_api};

/// Lists of the model (`tag-defs-data/defs/mode.txt`): where, and how long
/// an entry is.
const REGIONS: (u32, usize) = (0x1c, 0x10);
const PERMUTATIONS: (u32, usize) = (8, 0x10);
const NODES: (u32, usize) = (0x48, 0x60);
const MARKER_GROUPS: (u32, usize) = (0x58, 0xc);
const MARKERS: (u32, usize) = (4, 0x24);
/// More entries than any list here has.
const MOST: usize = 4096;

/// One place of a marker. A name may have several, one a variant.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Marker {
    pub name: String,
    /// Which of the name's places.
    pub index: usize,
    pub bone: u8,
    /// From the bone, and turning with it.
    pub at: [f32; 3],
    pub turn: [f32; 4],
    pub scale: f32,
    /// The region and permutation it is for, -1 for any.
    pub region: i8,
    pub permutation: i8,
    /// Which list of the tag it is in.
    #[serde(skip)]
    pub(crate) group: usize,
}

fn no_turn() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn any() -> i8 {
    -1
}

/// One edit of a model's markers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum MarkerEdit {
    /// A marker, or one more place for a name the model has.
    Add {
        name: String,
        bone: anim_edit::Bone,
        #[serde(default)]
        at: [f32; 3],
        #[serde(default = "no_turn")]
        turn: [f32; 4],
        #[serde(default)]
        scale: f32,
        #[serde(default = "any")]
        region: i8,
        #[serde(default = "any")]
        permutation: i8,
    },
    /// Change what is given of one place.
    Set {
        name: String,
        #[serde(default)]
        index: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bone: Option<anim_edit::Bone>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<[f32; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<[f32; 4]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<i8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permutation: Option<i8>,
    },
    /// Every place of a name under another.
    Rename { name: String, to: String },
    /// One place of a name, or with no `index` all of them.
    Remove {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
}

fn floats<const N: usize>(b: &[u8], at: usize) -> [f32; N] {
    std::array::from_fn(|k| {
        let i = at + 4 * k;
        f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
    })
}

fn u32_of(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The bones as the clip editor's nodes, to find one by name.
pub(crate) fn nodes(bones: &[Bone]) -> Vec<Node> {
    bones
        .iter()
        .map(|b| Node { name: b.name.clone(), parent: b.parent.map_or(-1, i16::from) })
        .collect()
}

/// A bone's name, or its number.
pub(crate) fn bone_name(bones: &[Bone], bone: usize) -> String {
    bones.get(bone).and_then(|b| b.name.clone()).unwrap_or_else(|| format!("bone {bone}"))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The address of `tag`'s model, when it is one and is here.
    fn model_root(&self, tag: TagId) -> Result<u32, String> {
        let t = self.shown_tags().tag(tag).ok_or("no such tag")?;
        if t.group != FourCC(*b"mode") {
            return Err(format!("{} is not a render model (mode)", t.name));
        }
        Ok(t.address)
    }

    /// The entries of the list at `at`.
    fn entries(&self, tag: TagId, at: u32, stride: usize) -> Result<Vec<(u32, Vec<u8>)>, String> {
        let doc = self.shown_tags();
        let pair = doc.read(tag, at, 8).filter(|b| b.len() == 8).ok_or("the model cannot be read")?;
        let (count, address) = (u32_of(&pair, 0) as usize, u32_of(&pair, 4));
        if count == 0 {
            return Ok(Vec::new());
        }
        if count > MOST {
            return Err("the model's lists cannot be read".into());
        }
        let bytes = doc
            .read(tag, address, (count * stride) as u32)
            .filter(|b| b.len() == count * stride)
            .ok_or("the model's lists cannot be read")?;
        let at = |i: usize| address + (i * stride) as u32;
        Ok(bytes.chunks_exact(stride).enumerate().map(|(i, b)| (at(i), b.to_vec())).collect())
    }

    /// The bones of the render model `tag`, at rest.
    pub(crate) fn model_bones(&self, tag: TagId) -> Result<Vec<Bone>, String> {
        let root = self.model_root(tag)?;
        let rows = self.entries(tag, root + NODES.0, NODES.1)?;
        let parents: Vec<i16> = rows.iter().map(|(_, b)| i16::from_le_bytes([b[4], b[5]])).collect();
        let nodes = rows
            .iter()
            .map(|(_, b)| NodeTransform {
                translation: floats(b, 0xc),
                rotation: floats(b, 0x18),
                ..NodeTransform::default()
            })
            .collect();
        let rest = Pose { nodes }.world_matrices(&parents).map_err(|e| format!("the model's bones: {e}"))?;
        let name = |b: &[u8]| self.shown_tags().string(u32_of(b, 0)).map(str::to_owned);
        Ok(rows
            .iter()
            .zip(&parents)
            .zip(rest)
            .map(|(((_, b), parent), rest)| Bone { name: name(b), parent: u8::try_from(*parent).ok(), rest })
            .collect())
    }

    /// The markers of the render model `tag`, in its own order.
    pub(crate) fn model_markers(&self, tag: TagId) -> Result<Vec<Marker>, String> {
        let root = self.model_root(tag)?;
        let mut out: Vec<Marker> = Vec::new();
        for (group, (at, head)) in self.entries(tag, root + MARKER_GROUPS.0, MARKER_GROUPS.1)?.iter().enumerate() {
            let name = self.shown_tags().string(u32_of(head, 0)).unwrap_or_default().to_owned();
            for (index, (_, b)) in self.entries(tag, at + MARKERS.0, MARKERS.1)?.iter().enumerate() {
                out.push(Marker {
                    name: name.clone(),
                    index,
                    region: b[0] as i8,
                    permutation: b[1] as i8,
                    bone: b[2],
                    at: floats(b, 4),
                    turn: floats(b, 0x10),
                    scale: floats::<1>(b, 0x20)[0],
                    group,
                });
            }
        }
        Ok(out)
    }

    /// Which list holds the markers called `name`.
    fn marker_group(&self, tag: TagId, name: &str) -> Result<Option<usize>, String> {
        let root = self.model_root(tag)?;
        let groups = self.entries(tag, root + MARKER_GROUPS.0, MARKER_GROUPS.1)?;
        Ok(groups.iter().position(|(_, b)| self.shown_tags().string(u32_of(b, 0)) == Some(name)))
    }

    /// Whether the model has region `region` with permutation `permutation`;
    /// -1 is any.
    fn check_variant(&self, tag: TagId, region: i8, permutation: i8) -> Result<(), String> {
        let Ok(region) = usize::try_from(region) else {
            return if region == -1 && permutation == -1 {
                Ok(())
            } else {
                Err("a marker for any region is for any permutation: -1 and -1".into())
            };
        };
        let regions = self.entries(tag, self.model_root(tag)? + REGIONS.0, REGIONS.1)?;
        let (at, _) = regions
            .get(region)
            .ok_or_else(|| format!("no region {region} of {}", regions.len()))?;
        let count = self.entries(tag, at + PERMUTATIONS.0, PERMUTATIONS.1)?.len();
        match usize::try_from(permutation) {
            Ok(p) if p < count => Ok(()),
            _ => Err(format!("no permutation {permutation} of region {region}'s {count}")),
        }
    }

    fn rig_field(&mut self, tag: TagId, path: &str, value: &Value) -> Result<(), String> {
        let action = tag_api::set_field(self.shown_tags(), tag, path, value)?;
        self.tag_edit(action)
    }

    fn rig_list(&mut self, tag: TagId, path: &str, op: BlockOp) -> Result<Option<u32>, String> {
        let cmd = Command { tag, path: path.to_owned(), op: Op::Block(op) };
        tag_structure::run(self.shown_tags_mut(), &cmd).map(|o| o.index).map_err(|e| format!("{path}: {e}"))
    }

    fn write_marker(&mut self, tag: TagId, m: &Marker) -> Result<(), String> {
        let turn = anim_edit::turn::unit(m.turn);
        let size = m.turn.iter().map(|v| v * v).sum::<f32>();
        if !(m.at.iter().chain(&m.turn).all(|v| v.is_finite()) && size > 1e-6 && m.scale.is_finite()) {
            return Err(format!("{}: its place, turn and scale must be finite, and a turn is a quaternion", m.name));
        }
        self.check_variant(tag, m.region, m.permutation).map_err(|e| format!("{}: {e}", m.name))?;
        let path = format!("marker_groups[{}].markers[{}]", m.group, m.index);
        for (field, value) in [
            ("region", json!(m.region)),
            ("permutation", json!(m.permutation)),
            ("node", json!(m.bone)),
            ("translation", json!(m.at)),
            ("rotation", json!(turn)),
            ("scale", json!(m.scale)),
        ] {
            self.rig_field(tag, &format!("{path}.{field}"), &value)?;
        }
        Ok(())
    }

    fn marker(&self, tag: TagId, name: &str, index: usize) -> Result<Marker, String> {
        let all = self.model_markers(tag)?;
        let places = all.iter().filter(|m| m.name == name).count();
        all.into_iter().find(|m| m.name == name && m.index == index).ok_or_else(|| match places {
            0 => format!("the model has no marker {name:?}"),
            _ => format!("{name} has {places} places, not one at {index}"),
        })
    }

    fn run_marker_edit(&mut self, tag: TagId, edit: &MarkerEdit) -> Result<String, String> {
        let bones = self.model_bones(tag)?;
        let find = |b: &anim_edit::Bone| -> Result<u8, String> {
            let at = b.find(&nodes(&bones))?;
            u8::try_from(at).map_err(|_| format!("a marker cannot name bone {at}"))
        };
        let named = |name: &str| {
            if name.trim().is_empty() || name.trim() != name {
                Err("a marker needs a name".to_owned())
            } else {
                Ok(())
            }
        };
        match edit {
            MarkerEdit::Add { name, bone, at, turn, scale, region, permutation } => {
                named(name)?;
                let bone = find(bone)?;
                let group = match self.marker_group(tag, name)? {
                    Some(group) => group,
                    None => {
                        let group = self.rig_list(tag, "marker_groups", BlockOp::Add)?;
                        let group = group.ok_or("nothing was added")? as usize;
                        self.rig_field(tag, &format!("marker_groups[{group}].name"), &json!(name))?;
                        group
                    }
                };
                let index = self.rig_list(tag, &format!("marker_groups[{group}].markers"), BlockOp::Add)?;
                let index = index.ok_or("nothing was added")? as usize;
                self.write_marker(
                    tag,
                    &Marker {
                        name: name.clone(),
                        index,
                        bone,
                        at: *at,
                        turn: *turn,
                        scale: *scale,
                        region: *region,
                        permutation: *permutation,
                        group,
                    },
                )?;
                Ok(format!("Add {name} on {}", bone_name(&bones, usize::from(bone))))
            }
            MarkerEdit::Set { name, index, bone, at, turn, scale, region, permutation } => {
                let mut m = self.marker(tag, name, *index)?;
                m.bone = bone.as_ref().map_or(Ok(m.bone), find)?;
                m.at = at.unwrap_or(m.at);
                m.turn = turn.unwrap_or(m.turn);
                m.scale = scale.unwrap_or(m.scale);
                m.region = region.unwrap_or(m.region);
                m.permutation = permutation.unwrap_or(m.permutation);
                self.write_marker(tag, &m)?;
                Ok(format!("Set {name} on {}", bone_name(&bones, usize::from(m.bone))))
            }
            MarkerEdit::Rename { name, to } => {
                named(to)?;
                let group = self.marker_group(tag, name)?.ok_or_else(|| format!("the model has no marker {name:?}"))?;
                if self.marker_group(tag, to)?.is_some() {
                    return Err(format!("the model has a marker {to} already"));
                }
                self.rig_field(tag, &format!("marker_groups[{group}].name"), &json!(to))?;
                Ok(format!("Rename {name} to {to}"))
            }
            MarkerEdit::Remove { name, index } => {
                let group = self.marker_group(tag, name)?.ok_or_else(|| format!("the model has no marker {name:?}"))?;
                let places = self.model_markers(tag)?.iter().filter(|m| m.group == group).count();
                match index {
                    Some(i) if places > 1 || *i > 0 => {
                        self.marker(tag, name, *i)?;
                        let path = format!("marker_groups[{group}].markers");
                        self.rig_list(tag, &path, BlockOp::Remove(*i as u32))?;
                    }
                    _ => {
                        self.rig_list(tag, "marker_groups", BlockOp::Remove(group as u32))?;
                    }
                }
                Ok(format!("Remove {name}"))
            }
        }
    }

    /// Run `edits` on the markers of the render model `tag` as one undo
    /// step, all or none: what each did, in words.
    pub(crate) fn edit_model_markers(&mut self, tag: TagId, edits: &[MarkerEdit]) -> Result<Vec<String>, String> {
        self.model_root(tag)?;
        let label = match edits {
            [] => return Err("no edit was given".into()),
            [one] => match one {
                MarkerEdit::Add { .. } => "Add marker".to_owned(),
                MarkerEdit::Set { .. } => "Set marker".to_owned(),
                MarkerEdit::Rename { .. } => "Rename marker".to_owned(),
                MarkerEdit::Remove { .. } => "Remove marker".to_owned(),
            },
            many => format!("{} marker edits", many.len()),
        };
        let mut done = Vec::new();
        self.tag_step(label, |app| {
            for (i, edit) in edits.iter().enumerate() {
                let words = app.run_marker_edit(tag, edit).map_err(|e| match edits.len() {
                    1 => e,
                    _ => format!("edit {i}: {e}"),
                })?;
                done.push(words);
            }
            Ok(())
        })?;
        Ok(done)
    }
}
