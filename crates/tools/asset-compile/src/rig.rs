//! Fits the built mesh and model-space marks to a vehicle's animation rig.

use std::collections::{BTreeMap, BTreeSet};

use asset_flow::{Asset, Role, What};
use content_kit::brought::{Bone, Brought, MAX_BONES, RigMarker, numbered};
use map::build::{Block, FixupKind};

use crate::Refusal;

const MODE_NODES: u32 = 0x48;
const NODE_SIZE: usize = 0x60;
const MARKER_GROUPS: u32 = 0x58;
const GROUP_SIZE: usize = 0x0c;
const MARKER_SIZE: usize = 0x24;
const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

pub(crate) struct Marker {
    pub name: String,
    pub at: [f32; 3],
    pub facing: f32,
    pub on: Option<String>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ReadMarker {
    pub name: String,
    pub at: [f32; 3],
    pub node: String,
    pub facing: f32,
}

fn broken_model(field: impl Into<String>, why: impl Into<String>) -> Refusal {
    Refusal::new(
        field,
        why,
        "Choose a donor with a complete model and rig in the level",
    )
}

/// Reads an owned array from the model's tag tree. A non-empty array
/// without a child is refused rather than mistaken for an empty array.
fn array<'a>(
    block: &'a Block,
    at: u32,
    stride: usize,
    field: &str,
) -> Result<Option<(usize, &'a Block)>, Refusal> {
    let count = block
        .bytes
        .get(at as usize..at as usize + 4)
        .ok_or_else(|| broken_model(field, "The model tag ends before this list"))?;
    let count = u32::from_le_bytes(count.try_into().expect("a four-byte count"));
    match block
        .fixups
        .iter()
        .find(|f| f.offset == at)
        .map(|f| &f.kind)
    {
        Some(FixupKind::Block { count, child }) => {
            let count = *count as usize;
            if child.bytes.len() / stride < count {
                return Err(broken_model(
                    field,
                    "The model's list ends before its last entry",
                ));
            }
            Ok(Some((count, child)))
        }
        None if count == 0 => Ok(None),
        _ => Err(broken_model(field, "The model's list could not be read")),
    }
}

fn name(block: &Block, at: usize, strings: &[String], field: &str) -> Result<String, Refusal> {
    let value = block
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::StringId(s) if f.offset as usize == at => Some(s),
            _ => None,
        })
        .or_else(|| {
            let bytes = block.bytes.get(at..at + 4)?;
            let id = u32::from_le_bytes(bytes.try_into().ok()?);
            if id == 0 || id == u32::MAX {
                return None;
            }
            strings.get((id & 0x00ff_ffff) as usize)
        });
    value
        .filter(|s| !s.is_empty())
        .cloned()
        .ok_or_else(|| broken_model(field, "The model names a string that is not in the level"))
}

fn floats<const N: usize>(row: &[u8], at: usize) -> [f32; N] {
    std::array::from_fn(|i| {
        let start = at + i * 4;
        f32::from_le_bytes(
            row[start..start + 4]
                .try_into()
                .expect("a checked model row"),
        )
    })
}

fn read_bones(mode: &Block, strings: &[String]) -> Result<Vec<Bone>, Refusal> {
    let (count, block) = array(mode, MODE_NODES, NODE_SIZE, "mode.nodes")?
        .filter(|(count, _)| (1..=MAX_BONES).contains(count))
        .ok_or_else(|| broken_model("mode.nodes", "It has no usable list of bones"))?;
    (0..count)
        .map(|i| {
            let at = i * NODE_SIZE;
            let row = &block.bytes[at..at + NODE_SIZE];
            let name = name(block, at, strings, &format!("mode.nodes[{i}].name"))?;
            let parent = match i16::from_le_bytes([row[4], row[5]]) {
                -1 => None,
                p if p >= 0 && (p as usize) < count => Some(p as usize),
                _ => return Err(broken_model(&name, "Its parent bone is missing")),
            };
            let [scale] = floats(row, 0x28);
            if scale != 0.0 && scale != 1.0 {
                return Err(broken_model(
                    &name,
                    "Its donor bone has a scale other than one",
                ));
            }
            Ok(Bone {
                name,
                parent,
                translation: floats(row, 0xc),
                rotation: floats(row, 0x18),
            })
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Pose {
    t: [f32; 3],
    q: [f32; 4],
}

impl Pose {
    const ID: Self = Self {
        t: [0.0; 3],
        q: IDENTITY,
    };

    /// A model-space point expressed in this bone.
    fn local(self, world: [f32; 3]) -> [f32; 3] {
        rotate(inv(self.q), std::array::from_fn(|i| world[i] - self.t[i]))
    }

    fn point(self, local: [f32; 3]) -> [f32; 3] {
        let turned = rotate(self.q, local);
        std::array::from_fn(|i| self.t[i] + turned[i])
    }
}

fn inv([x, y, z, w]: [f32; 4]) -> [f32; 4] {
    [-x, -y, -z, w]
}

fn mul([a, b, c, d]: [f32; 4], [x, y, z, w]: [f32; 4]) -> [f32; 4] {
    [
        d * x + a * w + b * z - c * y,
        d * y - a * z + b * w + c * x,
        d * z + a * y - b * x + c * w,
        d * w - a * x - b * y - c * z,
    ]
}

fn rotate(q: [f32; 4], [x, y, z]: [f32; 3]) -> [f32; 3] {
    let [x, y, z, _] = mul(mul(q, [x, y, z, 0.0]), inv(q));
    [x, y, z]
}

fn unit(q: [f32; 4], field: &str) -> Result<[f32; 4], Refusal> {
    let length = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !length.is_finite() {
        return Err(broken_model(
            field,
            "Its rotation does not have finite coordinates",
        ));
    }
    // The tags also use an all-zero rotation for an unturned node.
    Ok(if length > 0.0 {
        q.map(|v| v / length)
    } else {
        IDENTITY
    })
}

/// Fit specified model-space pivots, and keep the remaining bones in
/// their original local pose, so they follow any parent that moves.
fn fit(bones: &mut [Bone], pivots: &BTreeMap<usize, Pose>) -> Result<Vec<Pose>, Refusal> {
    fn solve(
        i: usize,
        bones: &mut [Bone],
        pivots: &BTreeMap<usize, Pose>,
        solved: &mut [Option<Pose>],
        depth: usize,
    ) -> Result<Pose, Refusal> {
        if let Some(pose) = solved[i] {
            return Ok(pose);
        }
        if depth >= bones.len() {
            return Err(broken_model(&bones[i].name, "Its parent bones make a loop"));
        }
        let parent = match bones[i].parent {
            Some(p) if p < bones.len() => solve(p, bones, pivots, solved, depth + 1)?,
            None => Pose::ID,
            _ => return Err(broken_model(&bones[i].name, "Its parent bone is missing")),
        };
        let bone = &mut bones[i];
        let pose = match pivots.get(&i) {
            Some(at) => {
                bone.translation = parent.local(at.t);
                bone.rotation = mul(inv(parent.q), at.q);
                *at
            }
            None => {
                bone.rotation = unit(bone.rotation, &bone.name)?;
                Pose {
                    t: parent.point(bone.translation),
                    q: mul(parent.q, bone.rotation),
                }
            }
        };
        if !pose.t.iter().all(|v| v.is_finite()) {
            return Err(broken_model(
                &bone.name,
                "Its pivot does not have finite coordinates",
            ));
        }
        solved[i] = Some(pose);
        Ok(pose)
    }

    let mut solved = vec![None; bones.len()];
    (0..bones.len())
        .map(|i| solve(i, bones, pivots, &mut solved, 0))
        .collect()
}

pub(crate) fn markers(mode: &Block, strings: &[String]) -> Result<Vec<ReadMarker>, Refusal> {
    let mut bones = read_bones(mode, strings)?;
    let poses = fit(&mut bones, &BTreeMap::new())?;
    let Some((count, groups)) = array(mode, MARKER_GROUPS, GROUP_SIZE, "mode.marker_groups")?
    else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for i in 0..count {
        let at = i * GROUP_SIZE;
        let name = name(
            groups,
            at,
            strings,
            &format!("mode.marker_groups[{i}].name"),
        )?;
        let Some((count, members)) = array(groups, (at + 4) as u32, MARKER_SIZE, &name)? else {
            continue;
        };
        for row in members.bytes.chunks_exact(MARKER_SIZE).take(count) {
            let node = usize::from(row[2]);
            let pose = *poses
                .get(node)
                .ok_or_else(|| broken_model(&name, "Its marker's bone is missing"))?;
            let at = pose.point(floats(row, 4));
            if !at.iter().all(|v| v.is_finite()) {
                return Err(broken_model(&name, "Its marker has a non-finite position"));
            }
            let q = mul(pose.q, unit(floats(row, 0x10), &name)?);
            let [x, y, _] = rotate(q, [1.0, 0.0, 0.0]);
            out.push(ReadMarker {
                name: name.clone(),
                at,
                node: bones[node].name.clone(),
                facing: y.atan2(x).to_degrees(),
            });
        }
    }
    Ok(out)
}

/// Total mass and its weighted centre, transformed out of the donor's bones.
pub(crate) fn balance(
    mode: &Block,
    strings: &[String],
    samples: &[(u16, f32, [f32; 3])],
) -> Result<(Option<f32>, Option<[f32; 3]>), Refusal> {
    let weight: f32 = samples.iter().map(|(_, m, _)| m).sum();
    if weight == 0.0 {
        return Ok((None, None));
    }
    let mut bones = read_bones(mode, strings)?;
    let poses = fit(&mut bones, &BTreeMap::new())?;
    let mut total = [0.0; 3];
    for &(node, mass, at) in samples {
        let pose = if node == u16::MAX {
            Pose::ID
        } else {
            *poses.get(node as usize).ok_or_else(|| broken_model("balance", "The body's bone is missing"))?
        };
        let world = pose.point(at);
        for i in 0..3 {
            total[i] += world[i] * mass;
        }
    }
    let centre = total.map(|coordinate| coordinate / weight);
    if !weight.is_finite() || !centre.iter().all(|coordinate| coordinate.is_finite()) {
        return Err(broken_model("balance", "The body has a non-finite mass or centre of mass"));
    }
    Ok((Some(weight), Some(centre)))
}

fn root(bones: &[Bone]) -> Result<usize, Refusal> {
    let mut roots = bones.iter().enumerate().filter(|(_, b)| b.parent.is_none());
    match (roots.next(), roots.next()) {
        (Some((i, _)), None) => Ok(i),
        _ => Err(broken_model(
            "mode.nodes",
            "It needs one root bone for the vehicle's body",
        )),
    }
}

pub(crate) fn root_local(model: &Brought, position: [f32; 3]) -> Result<[f32; 3], Refusal> {
    let b = &model.bones[root(&model.bones)?];
    Ok(Pose {
        t: b.translation,
        q: b.rotation,
    }
    .local(position))
}

fn bone_names(bones: &[Bone]) -> Result<BTreeMap<String, usize>, Refusal> {
    let mut names = BTreeMap::new();
    for (i, b) in bones.iter().enumerate() {
        if names.insert(b.name.clone(), i).is_some() {
            return Err(broken_model(&b.name, "Two bones have this name"));
        }
    }
    Ok(names)
}

fn add_bone(
    bones: &mut Vec<Bone>,
    names: &mut BTreeMap<String, usize>,
    own: &str,
    parent: usize,
) -> Result<usize, Refusal> {
    let i = bones.len();
    if i == MAX_BONES {
        return Err(Refusal::new(
            own,
            "The rig has no room for another bone",
            "Remove an unused moving part or choose a simpler donor rig",
        ));
    }
    let name = if names.contains_key(own) {
        (2..)
            .map(|n| numbered(own, n))
            .find(|n| !names.contains_key(n))
            .expect("there are fewer than 255 bone names")
    } else {
        own.to_owned()
    };
    names.insert(name.clone(), i);
    bones.push(Bone {
        name,
        parent: Some(parent),
        rotation: IDENTITY,
        translation: [0.0; 3],
    });
    Ok(i)
}

fn rigid(node: usize) -> [(i16, f32); 4] {
    [(node as i16, 1.0), (-1, 0.0), (-1, 0.0), (-1, 0.0)]
}

/// Preserves donor node identities and ordering for the borrowed graph.
/// The mesh stays in model space. Named movable parts become rigid on
/// their own bones, whose pivots come from the document; unlisted mesh
/// pieces keep their skin on matching or appended GLB bones.
pub(crate) fn prepare(
    asset: &Asset,
    model: &Brought,
    donor_mode: &Block,
    strings: &[String],
    parts_on_donor: &BTreeMap<String, String>,
    markers: &[Marker],
) -> Result<(Brought, Vec<RigMarker>), Refusal> {
    model.check().map_err(|e| {
        Refusal::new(
            "model.file",
            e.to_string(),
            "Bring in a model with valid parts and skin weights",
        )
    })?;
    let mut model = model.clone();
    let mut source_bones = std::mem::take(&mut model.bones);
    let source_names = bone_names(&source_bones)?;
    let source_poses = fit(&mut source_bones, &BTreeMap::new())?;
    let mut bones = read_bones(donor_mode, strings)?;
    let root = root(&bones)?;
    let donor_poses = fit(&mut bones, &BTreeMap::new())?;
    let donor_names = bone_names(&bones)?;
    let mut parts_on_donor = parts_on_donor.clone();
    let yaws: Vec<_> = asset
        .model
        .parts
        .iter()
        .filter(|p| p.role == Role::TurretYaw)
        .collect();
    if let [yaw] = yaws.as_slice() {
        let parents: BTreeSet<_> = asset
            .model
            .parts
            .iter()
            .filter(|p| p.role == Role::TurretPitch)
            .filter_map(|p| donor_names.get(parts_on_donor.get(&p.name).unwrap_or(&p.name)))
            .filter_map(|&node| bones[node].parent)
            .filter(|&node| node != root)
            .collect();
        if parents.len() == 1 {
            let parent = *parents.first().expect("one donor yaw parent");
            parts_on_donor
                .entry(yaw.name.clone())
                .or_insert_with(|| bones[parent].name.clone());
        }
    }
    let mut names = donor_names.clone();
    let mut used = BTreeSet::from([root]);
    let mut part_nodes = BTreeMap::new();
    let mut pivots = BTreeMap::new();
    for part in &asset.model.parts {
        if !model.parts.iter().any(|mesh| mesh.name == part.name) {
            return Err(Refusal::new(
                &part.name,
                "The built model has no mesh part with this name",
                "Split this part out in the model and give it the same name as the document",
            ));
        }
        let node = if part.role == Role::Body {
            root
        } else {
            let borrowed = parts_on_donor.get(&part.name).unwrap_or(&part.name);
            let donor = donor_names
                .get(borrowed)
                .copied()
                .filter(|i| used.insert(*i));
            let (node, q) = if let Some(node) = donor {
                (node, donor_poses[node].q)
            } else {
                let q = source_names
                    .get(&part.name)
                    .map_or(IDENTITY, |&i| source_poses[i].q);
                (add_bone(&mut bones, &mut names, &part.name, root)?, q)
            };
            pivots.insert(node, Pose { t: part.pivot, q });
            node
        };
        part_nodes.insert(part.name.clone(), node);
    }

    let yaws: Vec<usize> = asset
        .model
        .parts
        .iter()
        .filter(|p| p.role == Role::TurretYaw)
        .map(|p| part_nodes[&p.name])
        .collect();
    for part in asset.model.parts.iter().filter(|p| p.role != Role::Body) {
        let node = part_nodes[&part.name];
        let source_parent = source_names
            .get(&part.name)
            .and_then(|&i| source_bones[i].parent);
        let mut ancestor = source_parent;
        let explicit = std::iter::from_fn(|| {
            let bone = &source_bones[ancestor?];
            ancestor = bone.parent;
            Some(&bone.name)
        })
        .find_map(|n| part_nodes.get(n).copied());
        if part.role == Role::TurretPitch {
            bones[node].parent = match explicit
                .filter(|p| yaws.contains(p))
                .or_else(|| bones[node].parent.filter(|p| yaws.contains(p)))
            {
                Some(p) => Some(p),
                None if yaws.len() == 1 => Some(yaws[0]),
                _ => {
                    return Err(Refusal::new(
                        &part.name,
                        "A pitch part needs its yaw part as parent",
                        "Put this part under its turret yaw part in the model",
                    ));
                }
            };
        } else if let Some(p) = explicit {
            bones[node].parent = Some(p);
        }
    }

    let mut lift_nodes = BTreeMap::new();
    for lift in asset
        .physics
        .marks
        .iter()
        .filter(|m| matches!(m.what, What::Lift { .. }))
    {
        let parent = match &lift.on {
            Some(on) => *part_nodes
                .get(on)
                .or_else(|| names.get(on))
                .ok_or_else(|| {
                    Refusal::new(
                        &lift.name,
                        format!("The lift is attached to missing part {on}"),
                        "Attach it to a part in the built model",
                    )
                })?,
            None => root,
        };
        let node = add_bone(&mut bones, &mut names, &lift.name, parent)?;
        pivots.insert(
            node,
            Pose {
                t: lift.at,
                q: facing(lift.facing),
            },
        );
        lift_nodes.insert(lift.name.clone(), node);
    }

    // Keep secondary GLB skin influences for parts the asset does not
    // assign to a rigid bone. Only the influences those pieces use and
    // their ancestor chains need to be retained.
    let mut sources = BTreeSet::new();
    for part in model
        .parts
        .iter()
        .filter(|p| !part_nodes.contains_key(&p.name))
    {
        for (index, weight) in part.vertices.iter().flat_map(|v| v.bones) {
            if index < 0 || weight <= 0.0 {
                continue;
            }
            let mut at = Some(index as usize);
            while let Some(i) = at {
                if !sources.insert(i) {
                    break;
                }
                at = source_bones[i].parent;
            }
        }
    }
    let mut skin = BTreeMap::new();
    for &i in &sources {
        let b = &source_bones[i];
        let node = match part_nodes
            .get(&b.name)
            .or_else(|| names.get(&b.name))
            .copied()
        {
            Some(node) => node,
            None if b.parent.is_none() => root,
            None => {
                let node = add_bone(&mut bones, &mut names, &b.name, root)?;
                pivots.insert(node, source_poses[i]);
                node
            }
        };
        skin.insert(i, node);
    }
    for &i in &sources {
        let b = &source_bones[i];
        let node = skin[&i];
        let appended = node >= donor_poses.len()
            && !part_nodes.values().any(|p| *p == node)
            && !lift_nodes.values().any(|p| *p == node);
        if appended && let Some(parent) = b.parent.map(|p| skin[&p]).filter(|p| *p != node) {
            bones[node].parent = Some(parent);
        }
    }
    for part in &mut model.parts {
        for v in &mut part.vertices {
            if let Some(&node) = part_nodes.get(&part.name) {
                v.bones = rigid(node);
            } else {
                for (index, weight) in &mut v.bones {
                    if *index >= 0 && *weight > 0.0 {
                        *index = skin[&(*index as usize)] as i16;
                    } else {
                        (*index, *weight) = (-1, 0.0);
                    }
                }
                if v.bones[0].0 < 0 {
                    v.bones = rigid(root);
                }
            }
        }
    }

    let poses = fit(&mut bones, &pivots)?;
    model.bones = bones;
    let markers = markers
        .iter()
        .map(|mark| {
            if !mark.at.iter().all(|v| v.is_finite()) || !mark.facing.is_finite() {
                return Err(Refusal::new(
                    &mark.name,
                    "Its position or facing is not finite",
                    "Set a finite position and facing on the mark",
                ));
            }
            let node = match (lift_nodes.get(&mark.name), &mark.on) {
                (Some(&node), _) => node,
                (None, Some(on)) => *lift_nodes
                    .get(on)
                    .or_else(|| part_nodes.get(on))
                    .or_else(|| names.get(on))
                    .ok_or_else(|| {
                        Refusal::new(
                            &mark.name,
                            format!("It is attached to missing part {on}"),
                            "Attach this mark to a part in the built model",
                        )
                    })?,
                (None, None) => root,
            };
            let pose = poses[node];
            Ok(RigMarker {
                name: mark.name.clone(),
                node,
                translation: pose.local(mark.at),
                rotation: mul(inv(pose.q), facing(mark.facing)),
            })
        })
        .collect::<Result<_, _>>()?;
    Ok((model, markers))
}

fn facing(degrees: f32) -> [f32; 4] {
    let (z, w) = (degrees.to_radians() * 0.5).sin_cos();
    [0.0, 0.0, z, w]
}

#[cfg(test)]
#[path = "rig_tests.rs"]
mod tests;
