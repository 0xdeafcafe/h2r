//! The Halo 1 Elite biped's shoulder-cut arm region on the cyborg FP skeleton.
//! The skin, armour, UVs and shader come from the same model as the world biped.

use h1_assets::models::{SELF_ID, h1, mode};
use h1_map::{Group, H1Map, TagRef};
use h1_store::{Built, Refs, key};
use map::FourCC;

mod retarget;
pub mod target;

#[cfg(test)]
mod tests;

pub const NAME: &str = r"characters\elite\fp\fp";
pub const SOURCE: &str = r"characters\elite\elite";
/// The material the biped and the multiplayer arm import resolve by key.
pub const ARM_SHADER: &str = r"characters\elite\shaders\elite arms";

/// Decoded once at asset export. No cache or map-local lookup is needed
/// when fitting these arms to a multiplayer skeleton.
pub struct Arms {
    model: h1::Model,
    shader: tags::repo::TagKey,
}

/// Read the biped and resolve its material while the source is open.
pub fn extract(map: &H1Map) -> Result<Arms, String> {
    let biped = map
        .find(Group::new(b"bipd"), SOURCE)
        .ok_or_else(|| format!("{}: missing {SOURCE}.bipd", map.header().name))?;
    let data = map.tag_data(biped).map_err(|e| e.to_string())?;
    let model_ref = TagRef::read(data, 0x28)
        .filter(|r| !r.id.is_none())
        .ok_or_else(|| format!("{SOURCE}.bipd: missing model"))?;
    let model_tag = map.tag(model_ref.id).map_err(|e| e.to_string())?;
    if model_tag.group != Group::new(b"mode") || model_tag.name != SOURCE {
        return Err(format!(
            "{SOURCE}.bipd names {}.{}",
            model_tag.name, model_tag.group
        ));
    }
    let elite =
        h1::Model::read(map, model_tag.data_address).map_err(|e| format!("{SOURCE}.mode: {e}"))?;
    let (_, _, _, slot) = surface(&elite)?;
    let material = map
        .tag(slot.tag)
        .map_err(|e| format!("Elite arm shader: {e}"))?;
    if slot.group != Group::new(b"soso")
        || material.group != slot.group
        || material.name != ARM_SHADER
    {
        return Err(format!(
            "{SOURCE}.mode: expected {ARM_SHADER}.soso, found {}.{}",
            material.name, material.group
        ));
    }
    // Same material key as h1_assets::store::shader_key gives the biped.
    let group = material.group.0.to_be_bytes();
    let group = if crate::h1_shaders::is_native(&group) {
        group
    } else {
        *b"shad"
    };
    let shader = key::key(FourCC(group), &material.name).map_err(|e| e.to_string())?;
    Ok(Arms {
        model: elite,
        shader,
    })
}

fn surface(
    elite: &h1::Model,
) -> Result<(&h1::Permutation, &h1::Geometry, &h1::Part, h1::ShaderRef), String> {
    let perm = elite
        .regions
        .iter()
        .find(|r| r.name == "arms")
        .and_then(|r| r.permutations.iter().find(|p| p.name == "base00"))
        .ok_or_else(|| format!("{SOURCE}.mode: missing arms/base00"))?;
    // Xbox H1 stores super-high last. The base arms region already ends at
    // both shoulders. None of the torso's geometry belongs to this cut.
    let geo = elite
        .geometries
        .get(perm.lods[4] as usize)
        .ok_or_else(|| format!("{SOURCE}.mode: missing super-high arms/base00 geometry"))?;
    let [source] = geo.parts.as_slice() else {
        return Err(format!(
            "{SOURCE}.mode: expected one arm surface, found {}",
            geo.parts.len()
        ));
    };
    let slot = *elite
        .shaders
        .get(source.shader as usize)
        .ok_or_else(|| format!("{SOURCE}.mode: missing arm material slot {}", source.shader))?;
    Ok((perm, geo, source, slot))
}

/// Fit the exported mesh to a converted first-person skeleton.
pub fn build(asset: &Arms, target_nodes: &[h1::Node]) -> Result<Built, String> {
    let elite = &asset.model;
    let (perm, geo, source, slot) = surface(elite)?;
    let mut arms = split_arms(source, &elite.nodes)?;
    let rig = retarget::Rig::new(elite, target_nodes, [&arms[0], &arms[1]])?;
    for (side, arm) in arms.iter_mut().enumerate() {
        for v in &mut arm.vertices {
            *v = rig.vertex(side, v)?;
        }
        fit_centroid(arm);
    }
    let regions = ["l_arm", "r_arm"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| h1::Region {
            name: name.into(),
            permutations: vec![h1::Permutation {
                name: perm.name.clone(),
                flags: perm.flags,
                lods: [i as i16; 5],
            }],
        })
        .collect();
    let model = h1::Model {
        flags: elite.flags,
        node_list_checksum: 0,
        lod_cutoffs: [0.; 5],
        base_map_scale: elite.base_map_scale,
        markers: vec![],
        nodes: target_nodes.to_vec(),
        regions,
        geometries: arms
            .into_iter()
            .map(|part| h1::Geometry {
                flags: geo.flags,
                parts: vec![part],
            })
            .collect(),
        shaders: vec![slot],
    };
    let mut refs = Refs::new();
    let opts = mode::ModelOptions {
        shaders: vec![refs.id(&asset.shader)],
        strips: false,
    };
    let out = mode::convert_model(&model, "fp", &opts).map_err(|e| format!("{NAME}.mode: {e}"))?;
    let key = key::key(FourCC(*b"mode"), NAME).map_err(|e| e.to_string())?;
    Built::new(key, &out.root, &out.raw, Some(SELF_ID), &refs, None)
        .map_err(|e| format!("{NAME}.mode: {e}"))
}

/// Each arm vertex in this region carries at least one ipsilateral bone.
/// The shoulder seam shares weight with spine1 on the body. Removing the
/// torso transfers that weight onto the same vertex's upper-arm bone.
fn shoulder_vertex(mut v: h1::Vertex, nodes: &[h1::Node]) -> Result<(usize, h1::Vertex), String> {
    let mut side = None;
    let mut upperarm = None;
    let mut spine = false;
    for (id, w) in v.nodes.into_iter().zip(v.weights) {
        if w == 0. {
            continue;
        }
        let name = &nodes
            .get(id as usize)
            .ok_or("invalid Elite arm vertex node")?
            .name;
        let s = match name.as_str() {
            "bip01 spine1" => {
                spine = true;
                continue;
            }
            "bip01 l upperarm" | "bip01 l forearm" | "bip01 l hand" => 0,
            "bip01 r upperarm" | "bip01 r forearm" | "bip01 r hand" => 1,
            _ => return Err(format!("unexpected arm surface influence {name}")),
        };
        if side.replace(s).is_some_and(|prev| prev != s) {
            return Err("Elite arm vertex weighted to both arms".into());
        }
        if name.ends_with(" upperarm") {
            upperarm = Some(id);
        }
    }
    if spine {
        v.nodes = [
            upperarm.ok_or("Elite shoulder seam lacks upper-arm influence")?,
            -1,
        ];
        v.weights = [1., 0.];
    }
    Ok((side.ok_or("Elite arm vertex has no arm influence")?, v))
}

/// Split by skin assignment, retaining every source triangle and UV seam.
fn split_arms(source: &h1::Part, nodes: &[h1::Node]) -> Result<[h1::Part; 2], String> {
    let mut parts = std::array::from_fn(|_| h1::Part {
        flags: source.flags,
        shader: 0,
        centroid_nodes: [-1; 2],
        centroid_weights: [0.; 2],
        centroid: [0.; 3],
        vertices: vec![],
        strip: vec![],
    });
    let mut indices = Vec::with_capacity(source.vertices.len());
    for v in &source.vertices {
        let (side, v) = shoulder_vertex(*v, nodes)?;
        let vertices = &mut parts[side].vertices;
        indices.push((
            side,
            u16::try_from(vertices.len()).map_err(|_| "too many Elite arm vertices")?,
        ));
        vertices.push(v);
    }
    let mut tris = [vec![], vec![]];
    for tri in h1::strip_triangles(&source.strip) {
        // h1::Model::read validates strip indices against the part.
        let [(side, a), (sb, b), (sc, c)] = tri.map(|v| indices[usize::from(v)]);
        if side != sb || side != sc {
            return Err("Elite arm triangle crosses the shoulder cut".into());
        }
        tris[side].push([a, b, c]);
    }
    for (part, tris) in parts.iter_mut().zip(tris) {
        if tris.is_empty() {
            return Err("Elite arm has no triangles".into());
        }
        part.strip = h1::triangles_strip(&tris);
    }
    Ok(parts)
}

// The retail part's centroid spans both arms. Give each new part its own
// centre and the skin assignment of the surface vertex nearest that point.
fn fit_centroid(part: &mut h1::Part) {
    let centre: [f32; 3] = std::array::from_fn(|i| {
        part.vertices.iter().map(|v| v.position[i]).sum::<f32>() / part.vertices.len() as f32
    });
    let distance = |v: &h1::Vertex| {
        v.position
            .into_iter()
            .zip(centre)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
    };
    let nearest = part
        .vertices
        .iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .expect("arm has triangles");
    part.centroid = centre;
    part.centroid_nodes = nearest.nodes;
    part.centroid_weights = nearest.weights;
}
