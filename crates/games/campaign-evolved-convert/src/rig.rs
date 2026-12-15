//! Name-validated source rig bridge between cooked UE skinning and Blam tags.
//! The Blam skeleton's node order is retained for its own animation graph.
//! UE section-local weights reach that order only through matched names and
//! verified global rest transforms, never by ordinal or a donor graph.

use std::collections::{BTreeMap, BTreeSet};

use campaign_evolved_map::{
    reference_skeleton::Bone,
    skeletal_mesh::{Section, Streams, mapped_weights},
};
use campaign_evolved_tags::{Tag, Value};

use crate::visual::TransformOptions;

/// Maximum allowed rest-pose error after conversion into canonical units.
#[derive(Clone, Copy, Debug)]
pub struct Tolerances {
    /// Euclidean model-space translation error, in canonical world units.
    pub translation: f32,
    /// Model-space quaternion angular error, in radians.
    pub rotation: f32,
}

impl Default for Tolerances {
    fn default() -> Self {
        Self {
            translation: 1e-4,
            rotation: 1e-3,
        }
    }
}

/// A checked source rig ready for [`crate::visual::convert`].
#[derive(Clone, Debug)]
pub struct Rig {
    /// All source Blam nodes, in exact source order, expressed back in UE
    /// centimetres/axes so the visual writer applies its transform once.
    pub bones: Vec<Bone>,
    /// Original sections with their bone maps rewritten into Blam node order.
    pub sections: Vec<Section>,
    /// UE reference-bone index to source Blam node index, resolved by name.
    /// `None` is permitted only for an explicitly unweighted UE helper.
    pub ue_to_blam: Vec<Option<usize>>,
    /// Unweighted UE helper names absent from the source Blam rig. Their
    /// transforms still participate in model-space bind-pose validation.
    pub omitted_ue_helpers: Vec<String>,
    /// Matched UE helper rest poses that differ but carry no positive mesh
    /// weight. The source Blam pose remains authoritative for its graph.
    /// Full UE parent transforms still contribute to weighted-child checks.
    pub unweighted_pose_differences: Vec<String>,
    /// Source Blam animation nodes absent from the mesh's UE skeleton.
    pub preserved_extra_nodes: Vec<String>,
    /// Largest measured model-space translation error of required bones.
    pub maximum_translation_error: f32,
    /// Largest measured model-space angular error of required bones.
    pub maximum_rotation_error: f32,
    /// Explicit unconverted rig data, without claiming donor compatibility.
    pub gaps: Vec<String>,
}

/// Decode source `skel` nodes and bridge a UE mesh onto that same game's
/// animation rig. Source Blam rest fields use canonical world units and
/// quaternion convention. Their serialized inverse matrices are caches,
/// not an independent source of node identity or a replacement for the
/// default local transforms.
pub fn bridge(
    source: &Tag,
    ue_bones: &[Bone],
    sections: &[Section],
    transform: TransformOptions,
    tolerance: Tolerances,
) -> Result<Rig, String> {
    bridge_required(source, ue_bones, sections, transform, tolerance, None)
}

/// A checked source rig and skin streams rewritten to its compact palettes.
#[derive(Clone, Debug)]
pub struct UsedRig {
    /// Source Blam node order, remapped palettes and bind-pose measurements.
    pub rig: Rig,
    /// Actual geometry with section-local influence indices rewritten.
    pub streams: Streams,
}

/// Source identities and actual weighted dependencies for a failed binding.
/// This distinguishes selecting another object's rig from a codec or pose
/// problem without changing the source skin weights or inventing aliases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindingDiagnostic {
    /// Full cooked UE reference order.
    pub ue_nodes: Vec<String>,
    /// Full source Blam rig order.
    pub source_nodes: Vec<String>,
    /// UE node names carrying a positive vertex weight, in reference order.
    pub weighted_ue_nodes: Vec<String>,
    /// Weighted UE node names absent from the source Blam rig.
    pub missing_weighted_ue_nodes: Vec<String>,
}

/// Describe actual rig identities and required weights for a mesh/rig pair.
pub fn binding_diagnostic(
    source: &Tag,
    ue_bones: &[Bone],
    streams: &Streams,
    sections: &[Section],
) -> Result<BindingDiagnostic, String> {
    let source_nodes = decode_blam(source)?
        .into_iter()
        .map(|bone| bone.name)
        .collect::<Vec<_>>();
    let source_names: BTreeSet<_> = source_nodes
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    let weighted = mapped_weights(streams, sections, ue_bones.len())?
        .into_iter()
        .flatten()
        .filter(|w| w.weight > 0.)
        .map(|w| usize::from(w.bone))
        .collect::<BTreeSet<_>>();
    let weighted_ue_nodes = weighted
        .into_iter()
        .map(|index| ue_bones[index].name.clone())
        .collect::<Vec<_>>();
    let missing_weighted_ue_nodes = weighted_ue_nodes
        .iter()
        .filter(|name| !source_names.contains(&name.to_ascii_lowercase()))
        .cloned()
        .collect();
    Ok(BindingDiagnostic {
        ue_nodes: ue_bones.iter().map(|bone| bone.name.clone()).collect(),
        source_nodes,
        weighted_ue_nodes,
        missing_weighted_ue_nodes,
    })
}

/// Bridge actual weighted mesh vertices, permitting absent UE helper names
/// only when no positive source weight uses them. Unused palette entries are
/// removed and local skin indices rewritten; no unknown node maps to zero.
pub fn bridge_used(
    source: &Tag,
    ue_bones: &[Bone],
    streams: &Streams,
    sections: &[Section],
    transform: TransformOptions,
    tolerance: Tolerances,
) -> Result<UsedRig, String> {
    if streams.bone_weights.iter().any(|vertex| {
        vertex
            .iter()
            .any(|w| !w.weight.is_finite() || w.weight < 0.)
            || !vertex.iter().any(|w| w.weight > 0.)
    }) {
        return Err(
            "source rig requires finite nonnegative weights and a positive weight per vertex"
                .into(),
        );
    }
    let weights = mapped_weights(streams, sections, ue_bones.len())?;
    let required = weights
        .iter()
        .flatten()
        .filter(|w| w.weight > 0.)
        .map(|w| usize::from(w.bone))
        .collect::<BTreeSet<_>>();
    let mut rig = bridge_required(
        source,
        ue_bones,
        sections,
        transform,
        tolerance,
        Some(&required),
    )?;
    let mut remapped_streams = streams.clone();
    for (index, section) in sections.iter().enumerate() {
        let start = section.first_vertex as usize;
        let end = start + section.vertex_count as usize;
        let used = streams.bone_weights[start..end]
            .iter()
            .flatten()
            .filter(|w| w.weight > 0.)
            .map(|w| w.bone)
            .collect::<BTreeSet<_>>();
        let mut palette = Vec::with_capacity(used.len());
        let mut local_map = BTreeMap::new();
        for old_local in used {
            let ue = *section
                .bone_map
                .get(usize::from(old_local))
                .ok_or("source skin bone is outside section palette")?;
            let blam = rig.ue_to_blam[usize::from(ue)].ok_or_else(|| {
                format!(
                    "weighted UE bone {:?} has no source Blam node",
                    ue_bones[usize::from(ue)].name
                )
            })?;
            local_map.insert(
                old_local,
                u16::try_from(palette.len())
                    .map_err(|_| "source rig compact palette exceeds index width")?,
            );
            palette.push(u16::try_from(blam).map_err(|_| "source Blam node exceeds index width")?);
        }
        for vertex in &mut remapped_streams.bone_weights[start..end] {
            vertex.retain(|w| w.weight > 0.);
            for influence in vertex {
                influence.bone = *local_map
                    .get(&influence.bone)
                    .ok_or("source skin influence lost during palette compaction")?;
            }
        }
        rig.sections[index].bone_map = palette;
    }
    Ok(UsedRig {
        rig,
        streams: remapped_streams,
    })
}

/// Decode the complete named source Blam rig into the UE centimetre/axis
/// convention consumed by the geometry writer and component assembler.
/// This reads the same source nodes as the weighted rig bridge; no mesh or
/// fabricated UE reference skeleton is needed for rigid component assembly.
pub fn source_bones(source: &Tag, transform: TransformOptions) -> Result<Vec<Bone>, String> {
    if !transform.centimetres_per_unit.is_finite() || transform.centimetres_per_unit <= 0. {
        return Err("source rig unit scale must be finite and positive".into());
    }
    let mut bones = decode_blam(source)?;
    for bone in &mut bones {
        bone.translation = translation(bone.translation, transform, true)?;
        bone.rotation = rotation(bone.rotation, transform)?;
    }
    Ok(bones)
}

fn decode_blam(source: &Tag) -> Result<Vec<Bone>, String> {
    if source.group != "skel" {
        return Err("source rig requires a skeleton_model tag".into());
    }
    let rows = source
        .root
        .block("nodes")
        .ok_or("source skeleton has no nodes block")?;
    if rows.is_empty() || rows.len() > 255 {
        return Err("source rig is empty or exceeds canonical animation node limits".into());
    }
    let mut blam = Vec::with_capacity(rows.len());
    let mut names = BTreeSet::new();
    for (index, row) in rows.iter().enumerate() {
        let name = row
            .string_id_text("name")
            .filter(|name| !name.is_empty() && !name.contains('\0'))
            .ok_or_else(|| format!("source skeleton node {index} has no valid serialized name"))?
            .to_owned();
        if !names.insert(name.to_ascii_lowercase()) {
            return Err(format!("ambiguous source skeleton node name {name:?}"));
        }
        let parent = row
            .integer("parent node")
            .and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| format!("source node {name:?} has no valid parent"))?;
        let translation = row
            .point3("default translation")
            .filter(|v| v.iter().all(|v| v.is_finite()))
            .ok_or_else(|| format!("source node {name:?} has no finite default translation"))?;
        let rotation = match row.get("default rotation") {
            Some(Value::Quaternion(q)) => normalise(*q)?,
            _ => return Err(format!("source node {name:?} has no default quaternion")),
        };
        let inverse_scale = row
            .real("inverse scale")
            .ok_or_else(|| format!("source node {name:?} has no inverse scale"))?;
        if !inverse_scale.is_finite() || (inverse_scale - 1.).abs() > 1e-4 {
            return Err(format!(
                "source node {name:?} has unsupported non-unit inverse scale"
            ));
        }
        blam.push(Bone {
            name,
            parent,
            rotation,
            translation,
            scale: [1.; 3],
        });
    }
    world(&blam)?;
    Ok(blam)
}

fn bridge_required(
    source: &Tag,
    ue_bones: &[Bone],
    sections: &[Section],
    transform: TransformOptions,
    tolerance: Tolerances,
    required: Option<&BTreeSet<usize>>,
) -> Result<Rig, String> {
    if source.group != "skel" {
        return Err(format!(
            "source rig bridge requires skel, got {}",
            source.group
        ));
    }
    if !transform.centimetres_per_unit.is_finite() || transform.centimetres_per_unit <= 0. {
        return Err("source rig unit scale must be finite and positive".into());
    }
    if !tolerance.translation.is_finite()
        || tolerance.translation < 0.
        || !tolerance.rotation.is_finite()
        || tolerance.rotation < 0.
    {
        return Err("source rig tolerances must be finite and nonnegative".into());
    }
    if ue_bones.is_empty() {
        return Err("source rig is empty or exceeds canonical animation node limits".into());
    }
    let blam = decode_blam(source)?;
    let names = blam
        .iter()
        .enumerate()
        .map(|(index, bone)| (bone.name.to_ascii_lowercase(), index))
        .collect::<BTreeMap<_, _>>();
    let mut unique_ue = BTreeSet::new();
    let mut ue_to_blam = Vec::with_capacity(ue_bones.len());
    let mut converted_ue = Vec::with_capacity(ue_bones.len());
    let mut omitted_ue_helpers = Vec::new();
    for (index, bone) in ue_bones.iter().enumerate() {
        if bone.name.is_empty() || !unique_ue.insert(bone.name.to_ascii_lowercase()) {
            return Err(format!("ambiguous UE reference bone name {:?}", bone.name));
        }
        let target = names.get(&bone.name.to_ascii_lowercase()).copied();
        if target.is_none() {
            if required.is_none_or(|required| required.contains(&index)) {
                return Err(format!(
                    "weighted or required UE reference bone {:?} has no source Blam node; weighted/required UE nodes={:?}; full UE reference order={:?}; source Blam order={:?}",
                    bone.name,
                    ue_bones
                        .iter()
                        .enumerate()
                        .filter(
                            |(index, _)| required.is_none_or(|required| required.contains(index))
                        )
                        .map(|(_, bone)| bone.name.as_str())
                        .collect::<Vec<_>>(),
                    ue_bones
                        .iter()
                        .map(|bone| bone.name.as_str())
                        .collect::<Vec<_>>(),
                    blam.iter()
                        .map(|bone| bone.name.as_str())
                        .collect::<Vec<_>>()
                ));
            }
            omitted_ue_helpers.push(bone.name.clone());
        }
        if bone
            .scale
            .iter()
            .any(|v| !v.is_finite() || (v - 1.).abs() > 1e-4)
        {
            return Err(format!(
                "UE reference bone {:?} has unsupported non-unit scale",
                bone.name
            ));
        }
        let mut converted = bone.clone();
        converted.translation = translation(bone.translation, transform, false)?;
        converted.rotation = rotation(bone.rotation, transform)?;
        converted_ue.push(converted);
        ue_to_blam.push(target);
    }
    let blam_world = world(&blam)?;
    let ue_world = world(&converted_ue)?;
    let mut maximum_translation_error = 0_f32;
    let mut maximum_rotation_error = 0_f32;
    let mut mismatches = Vec::new();
    let mut unweighted_pose_differences = Vec::new();
    for (ue, &target) in ue_to_blam.iter().enumerate() {
        let Some(target) = target else { continue };
        let (ue_rotation, ue_position) = ue_world[ue];
        let (blam_rotation, blam_position) = blam_world[target];
        let distance = (0..3)
            .map(|a| (ue_position[a] - blam_position[a]).powi(2))
            .sum::<f32>()
            .sqrt();
        let product = (0..4)
            .map(|a| ue_rotation[a] * blam_rotation[a])
            .sum::<f32>()
            .abs()
            .clamp(0., 1.);
        let angle = 2. * product.acos();
        let contributes = required.is_none_or(|required| required.contains(&ue));
        if contributes {
            maximum_translation_error = maximum_translation_error.max(distance);
            maximum_rotation_error = maximum_rotation_error.max(angle);
        }
        if distance > tolerance.translation || angle > tolerance.rotation {
            let difference = format!(
                "{:?}: translation {distance:.8} world units, rotation {angle:.8} radians",
                ue_bones[ue].name
            );
            if contributes {
                mismatches.push(difference);
            } else {
                unweighted_pose_differences.push(difference);
            }
        }
    }
    if !mismatches.is_empty() {
        return Err(format!(
            "source rig rest pose mismatch for {} named bones: {}",
            mismatches.len(),
            mismatches
                .iter()
                .take(8)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    let mut remapped = sections.to_vec();
    for section in &mut remapped {
        // The weighted path builds complete compact palettes only after
        // validating actual vertex use. Do not write a placeholder index.
        if required.is_some() {
            continue;
        }
        for bone in &mut section.bone_map {
            let target = *ue_to_blam
                .get(usize::from(*bone))
                .ok_or("source section bone map references a missing UE bone")?;
            let target = target.ok_or("required section bone has no source Blam node")?;
            *bone = u16::try_from(target)
                .map_err(|_| "source Blam node exceeds section bone index width")?;
        }
    }
    let used: BTreeSet<_> = ue_to_blam.iter().copied().flatten().collect();
    let preserved_extra_nodes = blam
        .iter()
        .enumerate()
        .filter(|(index, _)| !used.contains(index))
        .map(|(_, bone)| bone.name.clone())
        .collect();
    let mut bones = blam;
    for bone in &mut bones {
        bone.translation = translation(bone.translation, transform, true)?;
        bone.rotation = rotation(bone.rotation, transform)?;
    }
    Ok(Rig { bones, sections: remapped, ue_to_blam, omitted_ue_helpers, unweighted_pose_differences, preserved_extra_nodes, maximum_translation_error, maximum_rotation_error, gaps: vec![
        "source skeleton markers, region permutations and inverse-pose caches are not copied by the node bridge".into(),
        "the source animation graph must validate its own exact node names/order against this rig; no donor graph is assumed compatible".into(),
    ] })
}

fn translation(
    mut value: [f32; 3],
    options: TransformOptions,
    into_ue: bool,
) -> Result<[f32; 3], String> {
    if value.iter().any(|v| !v.is_finite()) {
        return Err("non-finite source rig translation".into());
    }
    if options.reflect_y {
        value[1] = -value[1];
    }
    value = value.map(|v| {
        if into_ue {
            v * options.centimetres_per_unit
        } else {
            v / options.centimetres_per_unit
        }
    });
    if value.iter().any(|v| !v.is_finite()) {
        return Err("source rig unit conversion overflow".into());
    }
    Ok(value)
}

fn rotation(value: [f32; 4], options: TransformOptions) -> Result<[f32; 4], String> {
    let q = normalise(value)?;
    Ok(if options.reflect_y {
        [-q[0], q[1], -q[2], q[3]]
    } else {
        q
    })
}

fn normalise(q: [f32; 4]) -> Result<[f32; 4], String> {
    let length = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !length.is_finite() || length < 1e-6 {
        return Err("source rig quaternion has no finite rotation".into());
    }
    Ok(q.map(|v| v / length))
}

fn multiply(a: [f32; 4], b: [f32; 4]) -> Result<[f32; 4], String> {
    let [x, y, z, w] = a;
    let [i, j, k, r] = b;
    normalise([
        w * i + x * r + y * k - z * j,
        w * j - x * k + y * r + z * i,
        w * k + x * j - y * i + z * r,
        w * r - x * i - y * j - z * k,
    ])
}

pub(crate) fn world(bones: &[Bone]) -> Result<Vec<([f32; 4], [f32; 3])>, String> {
    let mut result: Vec<([f32; 4], [f32; 3])> = Vec::with_capacity(bones.len());
    for (index, bone) in bones.iter().enumerate() {
        let local = normalise(bone.rotation)?;
        if index == 0 {
            if bone.parent != -1 {
                return Err("source rig root has a parent".into());
            }
            result.push((local, bone.translation));
        } else {
            if bone.parent < 0 || bone.parent as usize >= index {
                return Err(format!(
                    "source bone {:?} has a missing or forward parent",
                    bone.name
                ));
            }
            let (parent_rotation, parent_position) = result[bone.parent as usize];
            let matrix = h1_assets::models::mode::quat_matrix(parent_rotation);
            let position = std::array::from_fn(|a| {
                parent_position[a]
                    + (0..3)
                        .map(|b| matrix[a][b] * bone.translation[b])
                        .sum::<f32>()
            });
            result.push((multiply(parent_rotation, local)?, position));
        }
    }
    Ok(result)
}

#[cfg(test)]
#[path = "rig_tests.rs"]
mod tests;
