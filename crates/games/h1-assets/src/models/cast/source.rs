//! Read the installed render model's surfaces on the matching gameplay rig.
//! Loose tags replace block pointers and raw offsets with repository fields.
//! The vertex streams and index buffers still use the native section format.

use super::{h1, mode};
use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use tags::bytes::{i16_at, u16_at, u32_at};
use tags::geometry::{self, Compression, GeometryBlockInfo, LoadedBlock, TagView, Vertices};
use tags::model::{BlendRow, MODEL_SECTION};
use tags::repo::{LooseTag, Node, TagSource, Tree, Value};

fn invalid(message: impl std::fmt::Display) -> Error {
    Error::new(ErrorKind::InvalidData, message.to_string())
}

fn field(node: &Node, at: usize) -> Result<&Value> {
    node.fields
        .binary_search_by_key(&at, |(off, _)| *off as usize)
        .map(|i| &node.fields[i].1)
        .map_err(|_| invalid(format!("missing mode field at {at:#x}")))
}

fn block<'a>(tree: &'a Tree, owner: &Node, at: usize, stride: u32) -> Result<&'a Node> {
    let Value::Block(index) = field(owner, at)? else {
        return Err(invalid(format!("expected mode block at {at:#x}")));
    };
    tree.nodes
        .get(*index as usize)
        .filter(|n| {
            n.size == stride
                && n.count == u32_at(&owner.bytes, at)
                && (n.count as usize).checked_mul(stride as usize) == Some(n.bytes.len())
        })
        .ok_or_else(|| invalid(format!("bad mode block at {at:#x}, stride {stride:#x}")))
}

fn check_name(n: &Node, index: usize, name: &str) -> Result<()> {
    if matches!(field(n, index * n.size as usize)?, Value::String(s) if s == name) {
        Ok(())
    } else {
        Err(invalid(format!("mode does not match rig at {name}")))
    }
}

// Inverse of mode::convert_model, which repeats super high in slots 4 and
// 5. For distinct slots use the finest one present. Keep -1 at absent LODs.
fn levels(record: &[u8]) -> [usize; 5] {
    [0, 1, 2, 3, if i16_at(record, 14) == -1 { 4 } else { 5 }]
}

/// Material indices stay in source order until the caller assigns CE shaders.
/// Read only the sections selected by permutations, sharing repeated LODs.
pub fn read(repo: &mut dyn TagSource, source: &LooseTag, rig: &h1::Model) -> Result<h1::Model> {
    let tree = source
        .tree()
        .ok_or_else(|| invalid("mode alias has no geometry"))?;
    let root = tree
        .nodes
        .first()
        .filter(|n| source.key.group.0 == *b"mode" && n.bytes.len() >= 0x68)
        .ok_or_else(|| invalid("expected a render model header"))?;
    let regions = block(tree, root, 0x1c, 0x10)?;
    let sections = block(tree, root, 0x24, 0x5c)?;
    let groups = block(tree, root, 0x34, 0xc)?;
    let materials = block(tree, root, 0x60, 0x20)?;
    let nodes = block(tree, root, 0x48, 0x60)?;
    if rig.regions.len() != regions.count as usize || rig.nodes.len() != nodes.count as usize {
        return Err(invalid("mode region or node count differs from rig"));
    }
    for (i, node) in rig.nodes.iter().enumerate() {
        check_name(nodes, i, &node.name)?;
    }
    let compression = match u32_at(&root.bytes, 0x14) {
        0 => None,
        1 => {
            let bounds = block(tree, root, 0x14, 0x38)?;
            Some(Compression {
                position: h1::f32s(&bounds.bytes, 0),
                texcoord: h1::f32s(&bounds.bytes, 0x18),
            })
        }
        _ => return Err(invalid("multiple mode compression records")),
    };
    let mut out = rig.clone();
    out.base_map_scale = [1.; 2];
    out.geometries.clear();
    out.shaders = vec![
        h1::ShaderRef {
            group: h1_map::Group::new(b"soso"),
            tag: h1_map::TagId::NONE,
            permutation: 0,
        };
        materials.count as usize
    ];

    let mut seen = BTreeMap::new();
    for (i, region) in out.regions.iter_mut().enumerate() {
        check_name(regions, i, &region.name)?;
        let perms = block(tree, regions, i * 0x10 + 8, 0x10)?;
        if perms.count as usize != region.permutations.len() {
            return Err(invalid(format!(
                "mode permutation count for {}",
                region.name
            )));
        }
        for (j, perm) in region.permutations.iter_mut().enumerate() {
            check_name(perms, j, &perm.name)?;
            let record = &perms.bytes[j * 0x10..][..0x10];
            for (slot, level) in perm.lods.iter_mut().zip(levels(record)) {
                let index = i16_at(record, 4 + 2 * level);
                if index == -1 {
                    *slot = -1;
                    continue;
                }
                let group = usize::from(root.bytes[0x3c + level]);
                if index < 0 || index as u32 >= sections.count || group >= groups.count as usize {
                    return Err(invalid(format!(
                        "bad section {index} or group {group} in {}",
                        perm.name
                    )));
                }
                if let Some(&id) = seen.get(&(index, group)) {
                    *slot = id;
                    continue;
                }
                let at = group * 0xc + 4;
                let blends = if u32_at(&groups.bytes, at) == 0 {
                    &[][..]
                } else {
                    block(tree, groups, at, 0x10)?.bytes.as_slice()
                };
                let section =
                    read_section(repo, tree, sections, index as usize, compression.as_ref())
                        .map_err(|e| invalid(format!("{} section {index}: {e}", source.key)))?;
                let geom = parts(&section, rig.nodes.len(), blends, &mut out.shaders)
                    .map_err(|e| invalid(format!("{} section {index}: {e}", source.key)))?;
                *slot = i16::try_from(out.geometries.len()).map_err(invalid)?;
                seen.insert((index, group), *slot);
                out.geometries.push(geom);
            }
        }
    }
    Ok(out)
}

struct Section {
    mesh: geometry::Section,
    vertices: Vertices,
    node_map: Vec<u8>,
    rigid: i16,
}

fn read_section(
    repo: &mut dyn TagSource,
    tree: &Tree,
    sections: &Node,
    index: usize,
    compression: Option<&Compression>,
) -> Result<Section> {
    let base = index * 0x5c;
    let record = &sections.bytes[base..][..0x5c];
    let resources = block(tree, sections, base + 0x48, 0x10)?;
    // Loose block pointers are zero-based. Give the native block reader a
    // view of precisely this section's resource table at its recorded address.
    let view = TagView::new(&resources.bytes, u32_at(record, 0x4c));
    let info = GeometryBlockInfo::decode(&view, record, 0x38).map_err(invalid)?;
    let Value::Raw(raw) = field(sections, base + 0x38)? else {
        return Err(invalid("expected a geometry resource"));
    };
    let raw = tree
        .raws
        .get(*raw as usize)
        .ok_or_else(|| invalid("missing geometry resource"))?;
    let data = repo.raw(raw).map_err(invalid)?;
    if data.len() != raw.len as usize || tags::repo::sha256(&data) != raw.hash {
        return Err(invalid("geometry resource does not match the source tag"));
    }
    let loaded = LoadedBlock::parse(&info, data).map_err(invalid)?;
    let count = usize::from(u16_at(record, 4));
    let mesh = geometry::decode_section(loaded, &MODEL_SECTION, Some(count)).map_err(invalid)?;
    if mesh.parts.len() != usize::from(u16_at(record, 8)) {
        return Err(invalid("mode section part count"));
    }
    let node_map = mesh
        .extra_block(0x64, 1)
        .map_err(invalid)?
        .into_iter()
        .map(|b| b[0])
        .collect();
    let vertices = mesh.vertices(compression).map_err(invalid)?;
    if [
        vertices.positions.len(),
        vertices.texcoords.len(),
        vertices.normals.len(),
        vertices.binormals.len(),
        vertices.tangents.len(),
    ] != [count; 5]
        || vertices.node_indices.len() != vertices.node_weights.len()
        || !vertices.node_indices.is_empty() && vertices.node_indices.len() != count
    {
        return Err(invalid("incomplete mode vertex streams"));
    }
    Ok(Section {
        mesh,
        vertices,
        node_map,
        rigid: i16_at(record, 0x2c),
    })
}

// Expand compound nodes backwards, so every contribution to a joint or
// earlier blend is accumulated before choosing CE's two strongest weights.
fn skin(
    nodes: usize,
    blends: &[u8],
    map: &[u8],
    rigid: i16,
    influences: Option<([u8; 4], [f32; 4])>,
) -> Result<([i16; 2], [f32; 2])> {
    let mut weights = BTreeMap::<usize, f32>::new();
    if let Some((indices, ws)) = influences {
        for (index, weight) in indices.into_iter().zip(ws) {
            if weight == 0. {
                continue;
            }
            let joint = if map.is_empty() {
                index
            } else {
                *map.get(usize::from(index))
                    .ok_or_else(|| invalid("bad local mode node"))?
            };
            *weights.entry(usize::from(joint)).or_default() += weight;
        }
    } else {
        let joint = if rigid == -1 {
            usize::from(map.first().copied().unwrap_or(0))
        } else {
            usize::try_from(rigid).map_err(invalid)?
        };
        weights.insert(joint, 1.);
    }
    while let Some((&joint, &weight)) = weights.last_key_value() {
        if joint < nodes {
            break;
        }
        weights.remove(&joint);
        let at = (joint - nodes) * 0x10;
        let row = blends
            .get(at..at + 0x10)
            .ok_or_else(|| invalid("mode node outside rig"))?;
        let blend = BlendRow {
            indices: [row[0], row[1], row[2], row[3]],
            weights: h1::f32s(row, 4),
        };
        let fourth = 1. - blend.weights.iter().sum::<f32>();
        for (id, w) in blend
            .indices
            .into_iter()
            .zip(blend.weights.into_iter().chain([fourth]))
        {
            if id == u8::MAX {
                break;
            }
            if usize::from(id) >= joint || !w.is_finite() || w < -1e-5 {
                return Err(invalid("invalid mode compound node"));
            }
            if w > 0. {
                *weights.entry(usize::from(id)).or_default() += w * weight;
            }
        }
    }
    strongest(weights)
}

fn strongest(weights: BTreeMap<usize, f32>) -> Result<([i16; 2], [f32; 2])> {
    let mut ids = [-1; 2];
    let mut ws = [0.; 2];
    for (joint, w) in weights {
        if w > ws[0] {
            ids[1] = ids[0];
            ws[1] = ws[0];
            ids[0] = i16::try_from(joint).map_err(invalid)?;
            ws[0] = w;
        } else if w > ws[1] {
            ids[1] = i16::try_from(joint).map_err(invalid)?;
            ws[1] = w;
        }
    }
    let sum = ws[0] + ws[1];
    if !sum.is_finite() || sum <= 0. {
        return Err(invalid("unweighted mode vertex"));
    }
    Ok((ids, ws.map(|w| w / sum)))
}

fn parts(
    section: &Section,
    nodes: usize,
    blends: &[u8],
    shaders: &mut [h1::ShaderRef],
) -> Result<h1::Geometry> {
    let v = &section.vertices;
    let mut parts = Vec::new();
    for part in section.mesh.parts.iter().filter(|p| p.is_drawn()) {
        let mut faces = section.mesh.part_triangles(part);
        if faces.is_empty() {
            continue;
        }
        let shader = i16::try_from(part.material).map_err(invalid)?;
        let material = shaders
            .get_mut(shader as usize)
            .ok_or_else(|| invalid("bad mode material"))?;
        if part.kind == mode::PART_KIND_TRANSPARENT {
            material.group = h1_map::Group::new(b"sotr");
        }

        // Halo 2's vertex buffers belong to a section. CE strips address
        // only the vertices of their own part, including shared seams.
        let mut remap = vec![u16::MAX; v.positions.len()];
        let mut vertices = Vec::new();
        for index in faces.iter_mut().flatten() {
            let i = usize::from(*index);
            let slot = remap
                .get_mut(i)
                .ok_or_else(|| invalid("bad mode vertex index"))?;
            if *slot == u16::MAX {
                *slot = u16::try_from(vertices.len()).map_err(invalid)?;
                let influences = v
                    .node_indices
                    .get(i)
                    .copied()
                    .zip(v.node_weights.get(i).copied());
                let (nodes, weights) =
                    skin(nodes, blends, &section.node_map, section.rigid, influences)?;
                vertices.push(h1::Vertex {
                    position: v.positions[i],
                    normal: v.normals[i],
                    tangent: v.tangents[i],
                    binormal: v.binormals[i],
                    texcoord: v.texcoords[i],
                    nodes,
                    weights,
                });
            }
            *index = *slot;
        }
        // Retain the authored sort point. Derive its palette from the
        // surviving CE influences, so both joints exist in the new section.
        let centroid: [f32; 3] = h1::f32s(&part.raw, 0x10);
        if !centroid.into_iter().all(f32::is_finite) {
            return Err(invalid("non-finite mode centroid"));
        }
        let mut totals = BTreeMap::new();
        for vertex in &vertices {
            for (id, weight) in vertex.nodes.into_iter().zip(vertex.weights) {
                if id >= 0 {
                    *totals.entry(id as usize).or_default() += weight;
                }
            }
        }
        let (centroid_nodes, centroid_weights) = strongest(totals)?;
        parts.push(h1::Part {
            flags: 0,
            shader,
            centroid_nodes,
            centroid_weights,
            centroid,
            vertices,
            strip: h1::triangles_strip(&faces),
        });
    }
    Ok(h1::Geometry { flags: 0, parts })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::SELF_ID;
    use tags::repo::TagRepo;

    #[test]
    fn skin_maps_local_joints_ignores_padding_and_reduces_after_blending() {
        let mut row = [0; 16];
        row[..4].copy_from_slice(&[1, 2, 255, 255]);
        row[4..8].copy_from_slice(&0.25f32.to_le_bytes());
        row[8..12].copy_from_slice(&0.75f32.to_le_bytes());
        // The compound joint contributes to both 1 and 2. Joint 2 also has
        // a direct contribution. Drop joint 0, then renormalize.
        let skinning = Some(([0, 1, 2, 255], [0.75, 0.125, 0.125, 0.]));
        let (ids, ws) = skin(3, &row, &[3, 2, 0], -1, skinning).unwrap();
        assert_eq!(ids, [2, 1]);
        assert!((ws[0] - 11. / 14.).abs() < 1e-6);
        assert!((ws[0] + ws[1] - 1.).abs() < 1e-6);
        assert_eq!(skin(3, &[], &[1], 2, None).unwrap(), ([2, -1], [1., 0.]));
        assert!(skin(3, &row, &[3, 2], -1, skinning).is_err());
        assert!(skin(3, &[], &[3, 2, 0], -1, skinning).is_err());
        row[0] = 3;
        assert!(skin(3, &row, &[3, 2, 0], -1, skinning).is_err());
    }

    fn fixture() -> h1::Model {
        let nodes = ["root", "joint"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| h1::Node {
                name: name.into(),
                parent: if i == 0 { -1 } else { 0 },
                first_child: if i == 0 { 1 } else { -1 },
                next_sibling: -1,
                translation: [0.; 3],
                rotation: [0., 0., 0., 1.],
                distance_from_parent: 0.,
            })
            .collect();
        let vertices = [[0., 0.], [1., 0.], [0., 1.], [1., 1.]]
            .into_iter()
            .map(|[x, y]| h1::Vertex {
                position: [x, y, 0.5],
                texcoord: [x, y],
                normal: [0., 0., 1.],
                tangent: [1., 0., 0.],
                binormal: [0., 1., 0.],
                nodes: [1, -1],
                weights: [1., 0.],
            })
            .collect();
        let part = h1::Part {
            flags: 0,
            shader: 1,
            centroid_nodes: [1, -1],
            centroid_weights: [1., 0.],
            centroid: [0.5; 3],
            vertices,
            strip: h1::triangles_strip(&[[0, 1, 2], [2, 1, 3]]),
        };
        let mut unused = part.clone();
        unused.shader = 0;
        h1::Model {
            flags: 0,
            node_list_checksum: 0,
            lod_cutoffs: [0.; 5],
            base_map_scale: [1.; 2],
            markers: vec![],
            nodes,
            regions: vec![h1::Region {
                name: "body".into(),
                permutations: vec![h1::Permutation {
                    name: "base".into(),
                    flags: 0,
                    lods: [-1, 1, 1, 1, 1],
                }],
            }],
            geometries: vec![
                h1::Geometry {
                    flags: 0,
                    parts: vec![unused],
                },
                h1::Geometry {
                    flags: 0,
                    parts: vec![part],
                },
            ],
            shaders: [b"soso", b"sotr"]
                .into_iter()
                .map(|group| h1::ShaderRef {
                    group: h1_map::Group::new(group),
                    tag: h1_map::TagId::NONE,
                    permutation: 0,
                })
                .collect(),
        }
    }

    #[test]
    fn loose_sections_round_trip_both_topologies_and_skip_unused_raws() {
        for strips in [false, true] {
            let model = fixture();
            let converted = mode::convert_model(
                &model,
                "fixture",
                &mode::ModelOptions {
                    shaders: vec![],
                    strips,
                },
            )
            .unwrap();
            let key = h1_store::key::key(map::FourCC(*b"mode"), "fixture").unwrap();
            let built = h1_store::Built::new(
                key,
                &converted.root,
                &converted.raw,
                Some(SELF_ID),
                &h1_store::Refs::new(),
                None,
            )
            .unwrap();
            assert_eq!(built.raws.len(), 2);
            let dir = tempfile::tempdir().unwrap();
            let mut repo = TagRepo::create(dir.path()).unwrap();
            let mut rig = model.clone();
            rig.geometries.clear();
            rig.shaders.clear();
            assert!(read(&mut repo, &built.tag, &rig).is_err());
            repo.put_raw(&built.raws[1]).unwrap();
            let output = read(&mut repo, &built.tag, &rig).unwrap();
            assert_eq!(output.geometries.len(), 1);
            assert_eq!(output.regions[0].permutations[0].lods, [-1, 0, 0, 0, 0]);
            assert_eq!(output.shaders, model.shaders);
            let part = &output.geometries[0].parts[0];
            assert_eq!(part.shader, 1);
            assert_eq!(h1::strip_triangles(&part.strip), [[0, 1, 2], [2, 1, 3]]);
            assert_eq!(part.vertices.len(), 4);
            for (got, expected) in part
                .vertices
                .iter()
                .zip(&model.geometries[1].parts[0].vertices)
            {
                assert_eq!(got.nodes, expected.nodes);
                assert_eq!(got.weights, expected.weights);
                assert!(got.normal[2] > 0.99 && got.tangent[0] > 0.99 && got.binormal[1] > 0.99);
                for (a, b) in got
                    .position
                    .into_iter()
                    .chain(got.texcoord)
                    .zip(expected.position.into_iter().chain(expected.texcoord))
                {
                    assert!((a - b).abs() < 0.001);
                }
            }
            rig.nodes.swap(0, 1);
            assert!(read(&mut repo, &built.tag, &rig).is_err());
        }
    }
}
