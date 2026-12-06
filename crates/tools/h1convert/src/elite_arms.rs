//! The multiplayer Elite's first-person arms on Halo 1 weapon animations.
//! The mesh, UVs and material slots come from the Xbox multiplayer model.
//! The complete node block comes from the converted cyborg arms.

use std::collections::BTreeSet;
use std::io::{Read, Seek};

use h1_assets::models::{SELF_ID, h1, mode};
use h1store::{Built, Refs};
use map::{FourCC, Map, TagQuery};
use tags::bytes::f32_at;
use tags::geometry::{PART_FLAG_TRIANGLE_LIST, RawSource};
use tags::model::{MODEL_SECTION, RenderModelGeometry, Section};
use tags::repo::TagKey;

mod retarget;
pub mod target;

#[cfg(test)]
mod tests;

pub const NAME: &str = r"characters\elite\fp\fp";
pub const SOURCE: &str = r"objects\characters\elite\fp_arms\fp_arms";

/// Build a store entry. Each material points at its original Halo 2 shader
/// key, retaining the shader template, colour-change inputs and bitmap closure.
pub fn build<R: Read + Seek>(
    base: &mut Map<R>,
    raw: &mut dyn RawSource,
    target_nodes: &[h1::Node],
) -> Result<Built, String> {
    let source_id = base
        .tag(TagQuery::NameInGroup(SOURCE, FourCC(*b"mode")))
        .map_err(|e| format!("{SOURCE}.mode: {e}"))?
        .id;
    let elite = RenderModelGeometry::read(base, source_id, raw)
        .map_err(|e| format!("{SOURCE}.mode: {e}"))?;
    let rig = retarget::Rig::new(&elite, target_nodes)?;
    let mut refs = Refs::new();
    let mut shaders = Vec::new();
    let mut slots = Vec::new();
    for mat in &elite.materials {
        let shader = base
            .tag(mat.shader.id)
            .map_err(|e| format!("Elite arm shader: {e}"))?;
        if shader.group != FourCC(*b"shad") || mat.shader.group != shader.group {
            return Err(format!(
                "Elite arm material references {}, expected shad",
                shader.group
            ));
        }
        let name = shader.name.as_deref().ok_or("unnamed Elite arm shader")?;
        shaders.push(refs.id(&TagKey::new(shader.group, name)));
        // All of the source model's parts are opaque. The common model
        // writer accepts an H1 material class for choosing the part kind;
        // the actual shader references above are the original H2 shaders.
        slots.push(h1::ShaderRef {
            group: h1map::Group::new(b"soso"),
            tag: h1map::TagId(shader.id.0),
            permutation: 0,
        });
    }

    let mut regions = Vec::new();
    let mut geometries = Vec::new();
    if elite.sections.len() != 2 || elite.regions.len() != 2 {
        return Err(format!("{SOURCE} needs one section and region per arm"));
    }
    for (index, name) in ["l_arm", "r_arm"].into_iter().enumerate() {
        let region = &elite.regions[index];
        let [perm] = region.permutations.as_slice() else {
            return Err(format!("{SOURCE}: expected one {name} permutation"));
        };
        if region.name.as_deref() != Some(name) || perm.lod_sections != [Some(index); 6] {
            return Err(format!(
                "{SOURCE}: {name} does not name section {index} at every LOD"
            ));
        }
        regions.push(h1::Region {
            name: name.into(),
            permutations: vec![h1::Permutation {
                name: perm
                    .name
                    .clone()
                    .ok_or_else(|| format!("{name}: unnamed permutation"))?,
                flags: 0,
                lods: [index as i16; 5],
            }],
        });
        let parts = section_parts(&rig, &elite.sections[index])
            .map_err(|e| format!("{SOURCE}, {name}: {e}"))?;
        geometries.push(h1::Geometry { flags: 0, parts });
    }

    let model = h1::Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.; 5],
        base_map_scale: [1.; 2],
        markers: vec![],
        nodes: target_nodes.to_vec(),
        regions,
        geometries,
        shaders: slots,
    };
    let opts = mode::ModelOptions {
        shaders,
        strips: false,
    };
    let mut converted =
        mode::convert_model(&model, "fp", &opts).map_err(|e| format!("{NAME}.mode: {e}"))?;
    for (side, ((bytes, _), source)) in converted.raw.iter_mut().zip(&elite.sections).enumerate() {
        fit_part_records(bytes, source, &rig, side)?;
    }
    let key = h1store::key::key(FourCC(*b"mode"), NAME).map_err(|e| e.to_string())?;
    Built::new(
        key,
        &converted.root,
        &converted.raw,
        Some(SELF_ID),
        &refs,
        None,
    )
    .map_err(|e| format!("{NAME}.mode: {e}"))
}

fn section_parts(rig: &retarget::Rig, section: &Section) -> Result<Vec<h1::Part>, String> {
    let mut parts = Vec::new();
    for part in &section.geometry.parts {
        if part.kind != mode::PART_KIND_OPAQUE {
            return Err(format!("unexpected arm part kind {}", part.kind));
        }
        let mut triangles = section.geometry.part_triangles(part);
        if triangles.is_empty() {
            return Err("arm part has no triangles".into());
        }

        // Source indices address a whole section. Rebase the used vertices
        // into one part in their original order, preserving seams and winding.
        let indices: Vec<_> = triangles
            .iter()
            .flatten()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let vertices = indices
            .iter()
            .map(|&i| rig.vertex(section, usize::from(i)))
            .collect::<Result<Vec<_>, _>>()?;
        for index in triangles.iter_mut().flatten() {
            *index = indices.binary_search(index).expect("used index") as u16;
        }
        parts.push(h1::Part {
            flags: 0,
            shader: i16::try_from(part.material).map_err(|_| "arm part has no material")?,
            // The common writer emits two centroid weights. The original
            // four-weight record is fitted and installed by fit_part_records.
            centroid_nodes: [-1; 2],
            centroid_weights: [0.; 2],
            centroid: [0.; 3],
            vertices,
            strip: h1::triangles_strip(&triangles),
        });
    }
    Ok(parts)
}

// The H1 model writer puts the parts in its first resource. The offsets/counts
// of the new index ranges belong to the writer. Keep the retail material flags,
// four centroid nodes, weights and remaining material-specific fields.
fn fit_part_records(
    raw: &mut [u8],
    source: &Section,
    rig: &retarget::Rig,
    side: usize,
) -> Result<(), String> {
    let start = 8 + MODEL_SECTION.section_size as usize;
    let stride = usize::from(MODEL_SECTION.part_stride);
    let count = source.geometry.parts.len();
    if raw.get(start..start + 4) != Some(b"crsr")
        || raw.get(8..12) != Some(&(count as u32).to_le_bytes())
    {
        return Err("unexpected model writer part resource".into());
    }
    let start = start + 4;
    let encoded = raw
        .get_mut(start..start + stride * count)
        .ok_or("short model writer part resource")?;
    for (out, part) in encoded.chunks_exact_mut(stride).zip(&source.geometry.parts) {
        let p = &part.raw;
        if out[4..6] != part.material.to_le_bytes() || p.len() != stride {
            return Err("model writer changed the Elite material slots".into());
        }
        out[2..4].copy_from_slice(&(part.flags | PART_FLAG_TRIANGLE_LIST).to_le_bytes());
        out[0x1c..].copy_from_slice(&p[0x1c..]);
        let position = [0x10, 0x14, 0x18].map(|at| f32_at(p, at));
        let fitted = rig.bind_point(side, position)?;
        // These are model node indices on disc. A zero-weight slot may
        // contain the base node; it maps normally along with the live slots.
        for i in 0..4 {
            out[0x1c + i] = rig.model_node(p[0x1c + i])?;
        }
        for (dst, v) in out[0x10..0x1c].chunks_exact_mut(4).zip(fitted) {
            dst.copy_from_slice(&v.to_le_bytes());
        }
    }
    Ok(())
}
