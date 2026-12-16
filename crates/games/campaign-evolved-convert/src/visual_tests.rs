use super::*;

#[test]
fn campaign_evolved_visual_batches_material_parts_across_index_boundary_without_welding() {
    let (mut streams, _, mut bones) = sample();
    for n in 2..4 {
        let mut b = bones[1].clone();
        b.name = format!("extra_{n}");
        bones.push(b);
    }
    streams.bone_weights = vec![
        (0..4)
            .map(|bone| Influence { bone, weight: 0.25 })
            .collect();
        3
    ];
    let mut sections = Vec::new();
    streams.indices.clear();
    for material in 0..21 {
        // Distinct source indices/ranges intentionally share identical vertex
        // attributes: section ownership is valid and batching must not weld.
        let vertex = u32::from(material) * 3;
        if material != 0 {
            let positions = streams.positions[..3].to_vec();
            let normals = streams.normals[..3].to_vec();
            let uv = streams.uvs[0][..3].to_vec();
            let weights = streams.bone_weights[..3].to_vec();
            streams.positions.extend(positions);
            streams.normals.extend(normals);
            streams.uvs[0].extend(uv);
            streams.bone_weights.extend(weights);
        }
        let first = streams.indices.len();
        let triangles = if material == 0 { 21_846 } else { 1 };
        for _ in 0..triangles {
            streams.indices.extend([vertex, vertex + 1, vertex + 2]);
        }
        sections.push(Section {
            material,
            first_index: first as u32,
            index_count: (triangles * 3) as u32,
            first_vertex: vertex,
            vertex_count: 3,
            bone_map: vec![0, 1, 2, 3],
        });
    }
    let shaders = (0..21).map(|i| TagId(0x10000 + i)).collect::<Vec<_>>();
    let result = convert("batched", &streams, &sections, &bones, &shaders, options()).unwrap();
    assert_eq!(result.model.regions.len(), 2);
    assert_eq!(result.report.sections, 2);
    assert_eq!(result.report.parts, 22);
    assert_eq!(result.report.max_geometry_indices, 65_535);
    assert_eq!(result.report.triangles, 21_866);
    let parts = result
        .model
        .geometries
        .iter()
        .flat_map(|g| &g.parts)
        .collect::<Vec<_>>();
    assert_eq!(
        parts
            .iter()
            .map(|p| h1::strip_triangles(&p.strip).len())
            .sum::<usize>(),
        21_866
    );
    assert_eq!(
        parts.iter().map(|p| p.shader).collect::<Vec<_>>(),
        std::iter::once(0).chain(0..21).collect::<Vec<_>>()
    );
    for part in parts {
        assert_eq!(
            part.vertices.len(),
            3,
            "separate source material parts are never welded"
        );
        assert_eq!(part.vertices[0].nodes, [0, 1]);
        assert_eq!(part.vertices[0].weights, [0.25; 2]);
        assert_eq!(part.vertices[0].texcoord, [0., 0.]);
    }
    assert!(result.report.pruned.is_empty());
    assert!(
        !result.mode.raw.is_empty(),
        "canonical writer validates extra influences and aggregate budgets"
    );
}

fn sample() -> (Streams, Vec<Section>, Vec<Bone>) {
    let streams = Streams {
        indices: vec![0, 1, 2],
        positions: vec![[0., 0., 0.], [304.8, 0., 0.], [0., 304.8, 0.]],
        normals: vec![[0., 0., 1.]; 3],
        uvs: vec![vec![[0., 0.], [1., 0.], [0., 1.]]],
        bone_weights: vec![
            vec![Influence {
                bone: 0,
                weight: 1.
            }];
            3
        ],
        consumed: 0,
    };
    let sections = vec![Section {
        material: 0,
        first_index: 0,
        index_count: 3,
        first_vertex: 0,
        vertex_count: 3,
        bone_map: vec![1, 0],
    }];
    let bones = vec![
        Bone {
            name: "World".into(),
            parent: -1,
            rotation: [0., 0., 0., 1.],
            translation: [0.; 3],
            scale: [1.; 3],
        },
        Bone {
            name: "Root_M".into(),
            parent: 0,
            rotation: [0., 0., 0., 1.],
            translation: [0., 304.8, 0.],
            scale: [1.; 3],
        },
    ];
    (streams, sections, bones)
}

fn options() -> Options {
    Options {
        tangents: TangentPolicy::DeriveFromUv,
        ..Options::default()
    }
}

#[test]
fn campaign_evolved_actual_triangles_skin_names_units_and_winding_reach_canonical_model() {
    let (streams, sections, bones) = sample();
    let result = convert(
        "source",
        &streams,
        &sections,
        &bones,
        &[TagId(0x10000)],
        options(),
    )
    .unwrap();
    assert_eq!(result.mode.group.0, *b"mode");
    assert_eq!(result.hlmt_nodes.0, 2);
    assert_eq!(result.model.nodes[0].name, "world");
    assert_eq!(result.model.nodes[1].name, "root_m");
    assert_eq!(result.model.nodes[1].translation, [0., -1., 0.]);
    assert_eq!(result.model.nodes[0].first_child, 1);
    let part = &result.model.geometries[0].parts[0];
    assert_eq!(part.vertices[1].position, [0., -1., 0.]);
    assert_eq!(part.vertices[2].position, [1., 0., 0.]);
    assert_eq!(
        part.vertices[0].nodes,
        [1, -1],
        "source section maps local bone 0 to actual skeleton bone 1"
    );
    assert_eq!(h1::strip_triangles(&part.strip), [[0, 1, 2]]);
    assert_eq!(result.report.triangles, 1);
    assert_eq!(result.report.degenerate_tangents, 0);
    assert!(!result.mode.raw.is_empty());
}

#[test]
fn campaign_evolved_influence_reduction_requires_explicit_policy_and_reports_loss() {
    let (mut streams, mut sections, mut bones) = sample();
    for index in 2..5 {
        bones.push(Bone {
            name: format!("bone_{index}"),
            parent: 0,
            rotation: [0., 0., 0., 1.],
            translation: [0.; 3],
            scale: [1.; 3],
        });
    }
    sections[0].bone_map = vec![4, 3, 2, 1, 0];
    streams.bone_weights = vec![(0..5).map(|bone| Influence { bone, weight: 0.2 }).collect(); 3];
    let refused = convert(
        "source",
        &streams,
        &sections,
        &bones,
        &[TagId(0x10000)],
        options(),
    )
    .err()
    .unwrap();
    assert!(refused.contains("PruneToFour"));
    let result = convert(
        "source",
        &streams,
        &sections,
        &bones,
        &[TagId(0x10000)],
        Options {
            influences: InfluencePolicy::PruneToFour,
            ..options()
        },
    )
    .unwrap();
    assert_eq!(result.report.pruned.len(), 3);
    assert!((result.report.pruned[0].lost_weight - 0.2).abs() < 1e-6);
    assert_eq!(
        result.model.geometries[0].parts[0].vertices[0].nodes,
        [0, 1],
        "ties resolve by source skeleton bone, not section order"
    );
}

#[test]
fn campaign_evolved_writer_refuses_missing_tangents_ambiguous_names_and_unresolved_shaders() {
    let (streams, sections, mut bones) = sample();
    assert!(
        convert(
            "source",
            &streams,
            &sections,
            &bones,
            &[TagId(0x10000)],
            Options::default()
        )
        .is_err()
    );
    assert!(
        convert(
            "source",
            &streams,
            &sections,
            &bones,
            &[TagId::NULL],
            options()
        )
        .is_err()
    );
    bones[1].name = "WORLD".into();
    assert!(
        convert(
            "source",
            &streams,
            &sections,
            &bones,
            &[TagId(0x10000)],
            options()
        )
        .is_err()
    );
    bones[1].name = "Root_M".into();
    bones[1].scale[1] = 2.;
    assert!(
        convert(
            "source",
            &streams,
            &sections,
            &bones,
            &[TagId(0x10000)],
            options()
        )
        .is_err()
    );
}

#[test]
fn campaign_evolved_zero_uv_derivative_is_reported_under_explicit_tangent_derivation() {
    let (mut streams, sections, bones) = sample();
    streams.uvs[0] = vec![[0., 0.]; 3];
    let result = convert(
        "source",
        &streams,
        &sections,
        &bones,
        &[TagId(0x10000)],
        options(),
    )
    .unwrap();
    assert_eq!(result.report.degenerate_tangents, 3);
    for vertex in &result.model.geometries[0].parts[0].vertices {
        assert!(dot(vertex.normal, vertex.tangent).abs() < 1e-6);
        assert!((dot(vertex.tangent, vertex.tangent) - 1.).abs() < 1e-6);
    }
}

#[test]
fn campaign_evolved_real_player_geometry_writes_canonical_buffers_with_named_source_bones() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    use campaign_evolved_map::{Container, ZenPackage, reference_skeleton, skeletal_mesh};
    let mut container =
        Container::open(&std::path::PathBuf::from(paks).join("pakchunk0-Windows.utoc")).unwrap();
    let bytes = container
        .read_package(
            "Meteorite/Content/Characters/spartans/default/Mesh/SK_Spartans_Default.uasset",
        )
        .unwrap();
    let package = ZenPackage::read(&bytes).unwrap();
    let (_, bones) = reference_skeleton::discover(&bytes, &package.names, 4096).unwrap();
    let frames = skeletal_mesh::discover_streams(&bytes, skeletal_mesh::Limits::default()).unwrap();
    let sections =
        skeletal_mesh::discover_sections(&bytes, &frames[0], skeletal_mesh::Limits::default())
            .unwrap();
    let materials = sections
        .sections
        .iter()
        .map(|s| usize::from(s.material) + 1)
        .max()
        .unwrap();
    let shaders: Vec<_> = (0..materials).map(|i| TagId(0x10000 + i as u32)).collect();
    let result = convert(
        "actual_player",
        &frames[0].streams,
        &sections.sections,
        &bones,
        &shaders,
        Options {
            influences: InfluencePolicy::PruneToFour,
            ..options()
        },
    )
    .unwrap();
    assert_eq!(result.report.triangles, frames[0].streams.indices.len() / 3);
    assert_eq!(result.hlmt_nodes.0 as usize, bones.len());
    assert!(result.model.nodes.iter().any(|n| n.name == "root_m"));
    assert!(!result.mode.raw.is_empty());
    eprintln!(
        "canonical actual player: triangles={} nodes={} sections={} pruned_vertices={} tangent_fallbacks={}",
        result.report.triangles,
        result.hlmt_nodes.0,
        result.report.sections,
        result.report.pruned.len(),
        result.report.degenerate_tangents
    );
}
