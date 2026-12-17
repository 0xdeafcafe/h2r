//! Lossless removal of nodes outside positive-weight, marker and explicit
//! semantic dependencies. Retained local transforms and source order never change.
use crate::markers::SourceMarkers;
use campaign_evolved_map::{
    reference_skeleton::Bone,
    skeletal_mesh::{Section, Streams, mapped_weights},
};
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub struct Compact {
    pub bones: Vec<Bone>,
    pub sections: Vec<Section>,
    pub markers: SourceMarkers,
    pub old_to_new: Vec<Option<usize>>,
    pub removed: Vec<String>,
}

/// The same deterministic source-index map is used by geometry and graph
/// writers. Every retained node's ancestors must remain, so no resampling or
/// transform recomposition can change its animated world pose.
pub fn index_map(
    names: &[String],
    parents: &[i16],
    required: &[String],
    limit: usize,
) -> Result<Vec<Option<usize>>, String> {
    if names.len() != parents.len() {
        return Err("compact rig names/parents differ".into());
    }
    let mut keep = BTreeSet::new();
    for name in required {
        let matches = names
            .iter()
            .enumerate()
            .filter(|(_, n)| n.eq_ignore_ascii_case(name))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        if matches.len() != 1 {
            return Err(format!(
                "compact required node {name:?} is absent or ambiguous"
            ));
        }
        let mut node = matches[0];
        let mut path = BTreeSet::new();
        loop {
            if !path.insert(node) {
                return Err("compact rig parent cycle".into());
            }
            keep.insert(node);
            let parent = parents[node];
            if parent == -1 {
                break;
            }
            if parent < 0 || parent as usize >= names.len() {
                return Err("compact rig parent out of bounds".into());
            }
            node = parent as usize;
        }
    }
    if keep.is_empty() || keep.len() > limit {
        return Err(format!(
            "lossless first-person rig dependency closure requires {} nodes, native limit {limit}; weighted/marker/ancestor nodes cannot be removed: {:?}",
            keep.len(),
            keep.iter().map(|&i| &names[i]).collect::<Vec<_>>()
        ));
    }
    let mut map = vec![None; names.len()];
    for (new, old) in keep.into_iter().enumerate() {
        map[old] = Some(new);
    }
    Ok(map)
}

pub fn compact(
    streams: &Streams,
    sections: &[Section],
    bones: &[Bone],
    markers: &SourceMarkers,
    required: &[String],
    limit: usize,
) -> Result<Compact, String> {
    let names = bones.iter().map(|b| b.name.clone()).collect::<Vec<_>>();
    if names.len() != markers.node_names.len()
        || names
            .iter()
            .zip(&markers.node_names)
            .any(|(a, b)| !a.eq_ignore_ascii_case(b))
    {
        return Err("compact marker rig differs".into());
    }
    let mut needed = required.to_vec();
    let before = mapped_weights(streams, sections, bones.len())?;
    let weighted = before
        .iter()
        .flatten()
        .filter(|w| w.weight > 0.)
        .map(|w| usize::from(w.bone))
        .collect::<BTreeSet<_>>();
    for node in weighted {
        needed.push(names[node].clone());
    }
    for marker in markers.groups.iter().flat_map(|g| &g.instances) {
        if let Some(node) = marker.node {
            needed.push(
                names
                    .get(usize::from(node))
                    .ok_or("compact marker node exceeds rig")?
                    .clone(),
            );
        }
    }
    let parents = bones
        .iter()
        .map(|b| i16::try_from(b.parent).map_err(|_| "compact parent index overflow"))
        .collect::<Result<Vec<_>, _>>()?;
    let map = index_map(&names, &parents, &needed, limit)?;
    let mut compact_bones = Vec::new();
    let mut removed = Vec::new();
    for (i, bone) in bones.iter().enumerate() {
        if map[i].is_none() {
            removed.push(bone.name.clone());
            continue;
        }
        let mut bone = bone.clone();
        if bone.parent >= 0 {
            bone.parent = map[bone.parent as usize].ok_or("compact parent removed")? as i32;
        }
        compact_bones.push(bone);
    }
    let mut sections = sections.to_vec();
    let before_world = crate::rig::world(bones)?;
    let after_world = crate::rig::world(&compact_bones)?;
    for (old, new) in map.iter().enumerate() {
        if let Some(new) = new {
            if before_world[old] != after_world[*new] {
                return Err("compact rig retained world bind pose changed".into());
            }
        }
    }
    // Unused entries in section palettes may name removed helpers; retain a
    // valid palette slot without changing any positive source influence.
    for section in &mut sections {
        for node in &mut section.bone_map {
            *node = map.get(usize::from(*node)).copied().flatten().unwrap_or(0) as u16;
        }
    }
    let after = mapped_weights(streams, &sections, compact_bones.len())?;
    for (old, new) in before.iter().zip(&after) {
        if old.len() != new.len() {
            return Err("compact positive skin influence count changed".into());
        }
        for (old, new) in old.iter().zip(new) {
            if old.weight.to_bits() != new.weight.to_bits()
                || (old.weight > 0. && map[usize::from(old.bone)] != Some(usize::from(new.bone)))
            {
                return Err("compact positive skin influence identity/weight changed".into());
            }
        }
    }
    let mut markers = markers.clone();
    markers.node_names = compact_bones.iter().map(|b| b.name.clone()).collect();
    for marker in markers.groups.iter_mut().flat_map(|g| &mut g.instances) {
        if let Some(node) = marker.node {
            marker.node = Some(map[usize::from(node)].ok_or("compact marker removed")? as u8);
        }
    }
    Ok(Compact {
        bones: compact_bones,
        sections,
        markers,
        old_to_new: map,
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lossless_fp_compaction_preserves_weighted_marker_ancestor_closure() {
        let bones = (0..6)
            .map(|i| Bone {
                name: format!("n{i}"),
                parent: if i == 0 {
                    -1
                } else if i == 4 {
                    2
                } else {
                    0
                },
                rotation: [0., 0., 0., 1.],
                translation: [i as f32, 2., 3.],
                scale: [1.; 3],
            })
            .collect::<Vec<_>>();
        let streams = Streams {
            positions: vec![[1., 2., 3.]; 3],
            normals: vec![[0., 0., 1.]; 3],
            indices: vec![0, 1, 2],
            uvs: vec![vec![[0., 0.]; 3]],
            bone_weights: vec![
                vec![campaign_evolved_map::skeletal_mesh::Influence {
                    bone: 0,
                    weight: 1.
                }];
                3
            ],
            consumed: 0,
        };
        let section = Section {
            material: 0,
            first_index: 0,
            index_count: 3,
            first_vertex: 0,
            vertex_count: 3,
            bone_map: vec![4, 1],
        };
        let markers = SourceMarkers {
            node_names: bones.iter().map(|b| b.name.clone()).collect(),
            groups: vec![crate::markers::Group {
                name: "required".into(),
                instances: vec![crate::markers::Marker {
                    region: None,
                    permutation: None,
                    node: Some(3),
                    flags: 0,
                    translation: [0.; 3],
                    rotation: [0., 0., 0., 1.],
                    scale: 1.,
                    direction: [1., 0., 0.],
                }],
            }],
        };
        let compact = compact(&streams, std::slice::from_ref(&section), &bones, &markers, &[], 4).unwrap();
        assert_eq!(
            compact.old_to_new,
            vec![Some(0), None, Some(1), Some(2), Some(3), None]
        );
        assert_eq!(compact.sections[0].bone_map[0], 3);
        assert_eq!(compact.markers.groups[0].instances[0].node, Some(2));
        assert_eq!(compact.bones[3].parent, 1);
        assert_eq!(compact.bones[3].translation, bones[4].translation);
        assert_eq!(compact.bones[3].rotation, bones[4].rotation);
        assert!(super::compact(&streams, &[section], &bones, &markers, &[], 3).is_err());
        assert_eq!(compact.removed, vec!["n1", "n5"]);
    }
}
