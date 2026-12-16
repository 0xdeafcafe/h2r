//! Actual source skeletal triangles and skinning in the canonical model form.
//! Source bone names/order and section bone maps are authoritative. No donor
//! animation graph or ordinal correspondence is assumed by this writer.

use std::collections::{BTreeMap, BTreeSet};

use campaign_evolved_map::{
    reference_skeleton::Bone,
    skeletal_mesh::{Influence, Section, Streams, mapped_weights},
};
use h1_assets::models::{h1, mode};
use map::{TagId, build::Block, converted::Converted};

/// Explicit source-to-canonical units and handedness.
#[derive(Clone, Copy, Debug)]
pub struct TransformOptions {
    /// Number of source centimetres in a canonical world unit.
    pub centimetres_per_unit: f32,
    /// Reflect UE's right-facing Y axis into the canonical left-facing Y.
    /// This also reverses triangle winding and conjugates bone rotations.
    pub reflect_y: bool,
}

impl Default for TransformOptions {
    fn default() -> Self {
        Self {
            centimetres_per_unit: 304.8,
            reflect_y: true,
        }
    }
}

/// Policy for the canonical four-influence vertex limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InfluencePolicy {
    /// Refuse any vertex with more than four distinct nonzero influences.
    #[default]
    Refuse,
    /// Keep the greatest four, breaking ties by source bone index. Report
    /// every discarded weight fraction, then renormalize retained weights.
    PruneToFour,
}

/// Source tangent X is not carried by the stream decoder's public form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TangentPolicy {
    /// Require a tangent-bearing source reader rather than invent a frame.
    #[default]
    Refuse,
    /// Derive frames from source positions, normals and UV channel zero.
    /// Vertices without a UV derivative use a deterministic perpendicular
    /// frame and are counted explicitly in the conversion report.
    DeriveFromUv,
}

/// Conversion policies. Lossy operations require explicit opt-in.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Unit/axis conversion, applied equally to geometry and reference bones.
    pub transform: TransformOptions,
    /// Handling of more than four influences.
    pub influences: InfluencePolicy,
    /// Handling of missing serialized tangent X.
    pub tangents: TangentPolicy,
}

/// One source vertex whose weights required an explicitly requested reduction.
#[derive(Clone, Debug, PartialEq)]
pub struct PrunedVertex {
    /// Original source stream vertex index.
    pub source_vertex: usize,
    /// Fraction of that vertex's original total weight discarded.
    pub lost_weight: f32,
}

/// Every derivation or representational change made by this writer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Original triangle count, all preserved in the output.
    pub triangles: usize,
    /// Canonical geometry sections after partitioning by retail limits.
    pub sections: usize,
    /// Material parts retained across the packed canonical geometries.
    pub parts: usize,
    /// Largest aggregate vertex count in a canonical geometry (limit 65535).
    pub max_geometry_vertices: usize,
    /// Largest aggregate triangle-list index count (limit 65535).
    pub max_geometry_indices: usize,
    /// Vertices whose UVs supplied no usable tangent direction.
    pub degenerate_tangents: usize,
    /// Vertices whose stored weights needed normalization.
    pub normalised_vertices: usize,
    /// Bone names folded to ASCII lowercase for canonical matching.
    pub folded_bone_names: usize,
    /// Source vertex reductions, empty under the default influence policy.
    pub pruned: Vec<PrunedVertex>,
    /// Remaining source data and capabilities outside this geometry writer.
    pub gaps: Vec<String>,
}

/// Actual canonical render data and matching model-node allocation table.
pub struct Visual {
    /// Canonical `mode`, with raw geometry buffers ready to install.
    pub mode: Converted,
    /// `hlmt` node count and child. This must replace the donor's node table.
    pub hlmt_nodes: (u32, Block),
    /// Intermediate canonical geometry for validation and subsequent writers.
    pub model: h1::Model,
    /// Explicit conversion effects and omissions.
    pub report: Report,
}

/// Convert actual source triangles using their serialized section/skeleton
/// bindings and caller-resolved canonical shader tag IDs. Null shaders,
/// unsupported bone scales and ambiguous names are refused.
pub fn convert(
    name: &str,
    streams: &Streams,
    sections: &[Section],
    bones: &[Bone],
    shaders: &[TagId],
    options: Options,
) -> Result<Visual, String> {
    let transform = options.transform;
    if !transform.centimetres_per_unit.is_finite() || transform.centimetres_per_unit <= 0.0 {
        return Err("visual source unit scale must be finite and positive".into());
    }
    if options.tangents == TangentPolicy::Refuse {
        return Err("source tangent X is unavailable; explicitly choose DeriveFromUv to report reconstructed tangent frames".into());
    }
    let count = streams.positions.len();
    if count == 0
        || streams.normals.len() != count
        || streams.bone_weights.len() != count
        || streams.uvs.first().is_none_or(|uv| uv.len() != count)
    {
        return Err("visual source vertex streams have different lengths".into());
    }
    if bones.is_empty() || bones.len() > i16::MAX as usize {
        return Err("visual source skeleton is empty or exceeds canonical node indices".into());
    }
    if shaders.is_empty()
        || shaders.len() > i16::MAX as usize
        || shaders.iter().any(|id| *id == TagId::NULL)
    {
        return Err("visual conversion requires resolved, non-null canonical shader IDs".into());
    }
    let mapped = mapped_weights(streams, sections, bones.len())?;
    if streams.indices.len() % 3 != 0 {
        return Err("source visual indices are not a triangle list".into());
    }
    let mut owned_indices = vec![false; streams.indices.len()];
    for section in sections {
        if section.first_index % 3 != 0 {
            return Err("source section begins inside a triangle".into());
        }
        let start = section.first_index as usize;
        let end = start + section.index_count as usize;
        for owned in &mut owned_indices[start..end] {
            if *owned {
                return Err("source section triangle ranges overlap".into());
            }
            *owned = true;
        }
    }
    if owned_indices.iter().any(|owned| !owned) {
        return Err("source triangle has no owning section".into());
    }
    let mut report = Report::default();
    let nodes = nodes(bones, transform, &mut report)?;
    let positions: Vec<_> = streams
        .positions
        .iter()
        .map(|&v| vector(v, transform, true))
        .collect::<Result<_, _>>()?;
    let normals: Vec<_> = streams
        .normals
        .iter()
        .map(|&v| vector(v, transform, false).and_then(unit))
        .collect::<Result<_, _>>()?;
    let uv = &streams.uvs[0];
    if uv.iter().flatten().any(|v| !v.is_finite()) {
        return Err("visual source UVs are not finite".into());
    }
    let weights = mapped
        .iter()
        .enumerate()
        .map(|(i, w)| four(i, w, options.influences, &mut report))
        .collect::<Result<Vec<_>, _>>()?;
    let (tangents, binormals) = frames(
        &positions,
        &normals,
        uv,
        streams,
        transform.reflect_y,
        &mut report,
    )?;
    let mut geometries: Vec<h1::Geometry> = Vec::new();
    let mut extra: Vec<Vec<Vec<[(i16, f32); 2]>>> = Vec::new();
    let mut regions = Vec::new();
    let mut batch_indices = 65_535;
    for (section_index, section) in sections.iter().enumerate() {
        if usize::from(section.material) >= shaders.len() {
            return Err(format!(
                "source section {section_index} has no resolved canonical shader"
            ));
        }
        let start = section.first_index as usize;
        let end = start
            .checked_add(section.index_count as usize)
            .ok_or("source visual index range overflow")?;
        let source_indices = streams
            .indices
            .get(start..end)
            .ok_or("source visual index range exceeds stream")?;
        let mut cursor = 0;
        while cursor < source_indices.len() {
            if batch_indices == 65_535 {
                geometries.push(h1::Geometry {
                    flags: 0,
                    parts: Vec::new(),
                });
                extra.push(Vec::new());
                batch_indices = 0;
            }
            let take = (65_535 - batch_indices).min(source_indices.len() - cursor);
            let indices = &source_indices[cursor..cursor + take];
            cursor += take;
            let mut local = BTreeMap::new();
            let mut vertices = Vec::new();
            let mut influences = Vec::new();
            let mut triangles = Vec::new();
            for triangle in indices.chunks_exact(3) {
                let source = if transform.reflect_y {
                    [triangle[0], triangle[2], triangle[1]]
                } else {
                    [triangle[0], triangle[1], triangle[2]]
                };
                if source[0] == source[1] || source[1] == source[2] || source[0] == source[2] {
                    return Err("source visual contains a degenerate indexed triangle".into());
                }
                let mut target = [0; 3];
                for (corner, source) in source.into_iter().enumerate() {
                    let index = source as usize;
                    if let Some(&existing) = local.get(&source) {
                        target[corner] = existing;
                        continue;
                    }
                    if index >= count {
                        return Err("source visual vertex index is out of bounds".into());
                    }
                    let slot = u16::try_from(vertices.len())
                        .map_err(|_| "canonical visual section exceeds vertex limit")?;
                    let w = weights[index];
                    vertices.push(h1::Vertex {
                        position: positions[index],
                        normal: normals[index],
                        tangent: tangents[index],
                        binormal: binormals[index],
                        texcoord: uv[index],
                        nodes: [w[0].0, w[1].0],
                        weights: [w[0].1, w[1].1],
                    });
                    influences.push([w[2], w[3]]);
                    local.insert(source, slot);
                    target[corner] = slot;
                }
                triangles.push(target);
            }
            let mut centroid = [0.; 3];
            for vertex in &vertices {
                for axis in 0..3 {
                    centroid[axis] += vertex.position[axis] / vertices.len() as f32;
                }
            }
            let part = h1::Part {
                flags: 0,
                shader: section.material as i16,
                centroid_nodes: [-1, -1],
                centroid_weights: [0., 0.],
                centroid,
                vertices,
                strip: h1::triangles_strip(&triangles),
            };
            geometries.last_mut().unwrap().parts.push(part);
            extra.last_mut().unwrap().push(influences);
            batch_indices += indices.len();
            report.parts += 1;
            report.triangles += triangles.len();
        }
    }
    if geometries.is_empty() {
        return Err("source visual has no drawable triangles".into());
    }
    report.sections = geometries.len();
    if geometries.len() > tags::model::NATIVE_OBJECT_REGION_LIMIT {
        return Err(format!(
            "lossless source visual needs {} canonical regions; native model region-state budget is {} ({} triangles); no triangles, materials or bones were dropped",
            geometries.len(),
            tags::model::NATIVE_OBJECT_REGION_LIMIT,
            report.triangles
        ));
    }
    for (index, geometry) in geometries.iter().enumerate() {
        let vertices = geometry
            .parts
            .iter()
            .map(|part| part.vertices.len())
            .sum::<usize>();
        let indices = geometry
            .parts
            .iter()
            .map(|part| h1::strip_triangles(&part.strip).len() * 3)
            .sum::<usize>();
        report.max_geometry_vertices = report.max_geometry_vertices.max(vertices);
        report.max_geometry_indices = report.max_geometry_indices.max(indices);
        regions.push(h1::Region {
            name: format!("source_batch_{index}"),
            permutations: vec![h1::Permutation {
                name: "default".into(),
                flags: 0,
                lods: [index as i16; 5],
            }],
        });
    }
    report.gaps.push(format!("lossless source section batching: {} material parts in {} regions (native budget {}); maximum aggregate vertices {} and triangle-list indices {} per geometry (limits 65535); source vertex identities remain separate across material parts", report.parts, report.sections, tags::model::NATIVE_OBJECT_REGION_LIMIT, report.max_geometry_vertices, report.max_geometry_indices));
    report.gaps.extend([
        "tangent X and binormal reconstructed from source UV channel zero under explicit policy".into(),
        "source morph targets and runtime cosmetic switching are not represented by the supplied canonical section layout".into(),
        "canonical signed-16 position/UV compression and u8 skin weight quantization apply".into(),
        "animation requires name-validated source graph binding; a donor graph is not bound by node ordinal".into(),
    ]);
    if streams.uvs.len() > 1 {
        report.gaps.push(format!("{} additional source UV channels are retained by the reader but not represented by this canonical model", streams.uvs.len() - 1));
    }
    let model = h1::Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.; 5],
        base_map_scale: [1., 1.],
        markers: vec![],
        nodes,
        regions,
        geometries,
        shaders: shaders
            .iter()
            .map(|_| h1::ShaderRef {
                group: h1_map::Group::new(b"soso"),
                tag: h1_map::TagId::NONE,
                permutation: 0,
            })
            .collect(),
    };
    let mode = mode::convert_model_skinned(
        &model,
        name,
        &mode::ModelOptions {
            shaders: shaders.to_vec(),
            strips: false,
        },
        &extra,
    )
    .map_err(|e| e.to_string())?;
    let hlmt_nodes = mode::hlmt_nodes(&model);
    Ok(Visual {
        mode,
        hlmt_nodes,
        model,
        report,
    })
}

fn vector(mut v: [f32; 3], options: TransformOptions, position: bool) -> Result<[f32; 3], String> {
    if v.iter().any(|v| !v.is_finite()) {
        return Err("visual source vector is not finite".into());
    }
    if options.reflect_y {
        v[1] = -v[1];
    }
    if position {
        v = v.map(|v| v / options.centimetres_per_unit);
    }
    Ok(v)
}

fn nodes(
    bones: &[Bone],
    options: TransformOptions,
    report: &mut Report,
) -> Result<Vec<h1::Node>, String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(bones.len());
    for (index, bone) in bones.iter().enumerate() {
        if bone.name.is_empty()
            || bone.name.contains('\0')
            || !seen.insert(bone.name.to_ascii_lowercase())
        {
            return Err("visual source skeleton has empty or ambiguous canonical names".into());
        }
        if (index == 0 && bone.parent != -1)
            || (index > 0 && (bone.parent < 0 || bone.parent as usize >= index))
        {
            return Err("visual source skeleton parents are not in hierarchy order".into());
        }
        if bone
            .scale
            .iter()
            .any(|v| !v.is_finite() || (v - 1.).abs() > 1e-5)
        {
            return Err(
                "non-unit source bone scales require a scale-aware canonical skin conversion"
                    .into(),
            );
        }
        let translation = vector(bone.translation, options, true)?;
        let mut rotation = bone.rotation;
        let length = rotation.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !length.is_finite() || length < 1e-6 {
            return Err("visual source bone quaternion is invalid".into());
        }
        rotation = rotation.map(|v| v / length);
        if options.reflect_y {
            rotation = [-rotation[0], rotation[1], -rotation[2], rotation[3]];
        }
        let name = bone.name.to_ascii_lowercase();
        report.folded_bone_names += usize::from(name != bone.name);
        out.push(h1::Node {
            name,
            parent: bone.parent as i16,
            first_child: -1,
            next_sibling: -1,
            translation,
            rotation,
            distance_from_parent: dot(translation, translation).sqrt(),
        });
    }
    for index in 1..out.len() {
        let parent = out[index].parent as usize;
        let first = out[parent].first_child;
        if first < 0 {
            out[parent].first_child = index as i16;
        } else {
            let mut sibling = first as usize;
            while out[sibling].next_sibling >= 0 {
                sibling = out[sibling].next_sibling as usize;
            }
            out[sibling].next_sibling = index as i16;
        }
    }
    Ok(out)
}

fn four(
    index: usize,
    source: &[Influence],
    policy: InfluencePolicy,
    report: &mut Report,
) -> Result<[(i16, f32); 4], String> {
    let mut merged = BTreeMap::<u16, f32>::new();
    for influence in source {
        if !influence.weight.is_finite() || influence.weight < 0. || influence.weight > 1. {
            return Err("visual source skin weight is not a finite fraction".into());
        }
        if influence.weight > 0. {
            *merged.entry(influence.bone).or_default() += influence.weight;
        }
    }
    let mut influences: Vec<_> = merged.into_iter().collect();
    influences.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let original: f32 = influences.iter().map(|(_, weight)| weight).sum();
    if !original.is_finite() || original <= 0. {
        return Err("visual source skin vertex has no positive total weight".into());
    }
    if influences.len() > 4 {
        if policy == InfluencePolicy::Refuse {
            return Err(format!(
                "source vertex {index} has {} nonzero bone influences, exceeding canonical four; explicit PruneToFour is required",
                influences.len()
            ));
        }
        let lost: f32 = influences[4..].iter().map(|(_, weight)| weight).sum();
        report.pruned.push(PrunedVertex {
            source_vertex: index,
            lost_weight: lost / original,
        });
        influences.truncate(4);
    }
    let retained: f32 = influences.iter().map(|(_, weight)| weight).sum();
    report.normalised_vertices += usize::from((retained - 1.).abs() > 1e-5);
    let mut out = [(-1, 0.); 4];
    for (slot, (bone, weight)) in influences.into_iter().enumerate() {
        out[slot] = (
            i16::try_from(bone).map_err(|_| "source bone exceeds canonical signed node index")?,
            weight / retained,
        );
    }
    Ok(out)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(v: [f32; 3]) -> Result<[f32; 3], String> {
    let length = dot(v, v).sqrt();
    if !length.is_finite() || length < 1e-12 {
        return Err("visual source normal has no finite direction".into());
    }
    Ok(v.map(|v| v / length))
}

fn frames(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    streams: &Streams,
    reverse: bool,
    report: &mut Report,
) -> Result<(Vec<[f32; 3]>, Vec<[f32; 3]>), String> {
    let mut tangents = vec![[0.; 3]; positions.len()];
    let mut binormals = tangents.clone();
    for triangle in streams.indices.chunks_exact(3) {
        let [a, b, c] = if reverse {
            [triangle[0], triangle[2], triangle[1]]
        } else {
            [triangle[0], triangle[1], triangle[2]]
        }
        .map(|v| v as usize);
        if [a, b, c].into_iter().any(|i| i >= positions.len()) {
            return Err("visual tangent triangle index is out of range".into());
        }
        let e1: [f32; 3] = std::array::from_fn(|i| positions[b][i] - positions[a][i]);
        let e2: [f32; 3] = std::array::from_fn(|i| positions[c][i] - positions[a][i]);
        let du1 = uvs[b][0] - uvs[a][0];
        let dv1 = uvs[b][1] - uvs[a][1];
        let du2 = uvs[c][0] - uvs[a][0];
        let dv2 = uvs[c][1] - uvs[a][1];
        let determinant = du1 * dv2 - du2 * dv1;
        if determinant.abs() < 1e-12 {
            continue;
        }
        for vertex in [a, b, c] {
            for axis in 0..3 {
                tangents[vertex][axis] += (dv2 * e1[axis] - dv1 * e2[axis]) / determinant;
                binormals[vertex][axis] += (du1 * e2[axis] - du2 * e1[axis]) / determinant;
            }
        }
    }
    for i in 0..positions.len() {
        let normal = normals[i];
        let projected =
            std::array::from_fn(|axis| tangents[i][axis] - normal[axis] * dot(normal, tangents[i]));
        let tangent = match unit(projected) {
            Ok(tangent) => tangent,
            Err(_) => {
                report.degenerate_tangents += 1;
                let axis = (0..3)
                    .min_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
                    .unwrap();
                let mut direction = [0.; 3];
                direction[axis] = 1.;
                unit(cross(direction, normal))?
            }
        };
        let perpendicular = cross(normal, tangent);
        let sign = if dot(perpendicular, binormals[i]) < 0. {
            -1.
        } else {
            1.
        };
        tangents[i] = tangent;
        binormals[i] = perpendicular.map(|v| v * sign);
    }
    Ok((tangents, binormals))
}

#[cfg(test)]
#[path = "visual_tests.rs"]
mod tests;
