use super::*;

use campaign_evolved_map::{
    skeletal_mesh::Influence,
    texture::{BulkRegion, LinearMip, PixelFormat, TextureStorage},
};
use map::build::{Block, RawId, RawRef};
use tags::repo::{Body, Value};

tag_defs_data::install_for_tests!();

fn converted(byte: u8) -> Converted {
    let mut root = Block::zeroed(12);
    root.tag_id(0, SELF_ID).raw(4, RawRef::Local(RawId(0)));
    root.bytes[8] = byte;
    Converted {
        group: FourCC(*b"mode"),
        root,
        raw: vec![(vec![10, 20, 30], 4)],
    }
}

#[test]
fn source_keys_share_package_identity_and_refuse_parent_paths() {
    let from_game = source_key(FourCC(*b"mode"), "/Game/Characters/Spartans/Body").unwrap();
    assert_eq!(
        from_game,
        source_key(
            FourCC(*b"mode"),
            "Meteorite\\Content\\Characters\\spartans\\Body.uasset"
        )
        .unwrap()
    );
    assert!(from_game.path.starts_with(crate::game().prefix()));
    assert!(source_key(FourCC(*b"mode"), "/Game/../Other").is_err());
    assert!(source_key(FourCC(*b"mode"), "/Elsewhere/Body").is_err());
}

#[test]
fn repeated_outputs_share_one_record_and_self_raw_relocations_are_central() {
    let mut builder = Builder::new();
    let key = source_key(FourCC(*b"mode"), "/Game/Invented/Body").unwrap();
    builder
        .stage(key.clone(), b"same-source-rig", converted(1))
        .unwrap();
    builder
        .stage(key.clone(), b"same-source-rig", converted(1))
        .unwrap();
    assert_eq!(builder.len(), 1);
    assert!(
        builder
            .stage(key.clone(), b"another-rig", converted(1))
            .unwrap_err()
            .contains("context")
    );
    assert!(
        builder
            .stage(key.clone(), b"same-source-rig", converted(2))
            .unwrap_err()
            .contains("conflicting visual output")
    );
    let outputs = builder.finish();
    let Body::Tree(tree) = &outputs[0].tag.body else {
        panic!("a built tree");
    };
    assert!(tree.nodes[0].fields.contains(&(0, Value::Ref(key))));
    assert!(matches!(
        tree.nodes[0]
            .fields
            .iter()
            .find(|(offset, _)| *offset == 4)
            .unwrap()
            .1,
        Value::Raw(_)
    ));
    assert_eq!(outputs[0].raws, [vec![10, 20, 30]]);
}

fn texture() -> CookedTexture {
    CookedTexture {
        size: [4, 4],
        mip_count: 1,
        first_mip: 0,
        format: PixelFormat::Bc1,
        platform_offset: 0,
        storage: TextureStorage::Linear(vec![LinearMip {
            size: [4, 4],
            bulk: BulkRegion {
                offset: 0,
                size: 8,
                flags: 0x100,
                cooked_index: 0,
            },
        }]),
    }
}

fn triangle() -> (Streams, Vec<Section>, Vec<Bone>) {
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
        bone_map: vec![0],
    }];
    let bones = vec![Bone {
        name: "root_m".into(),
        parent: -1,
        rotation: [0., 0., 0., 1.],
        translation: [0.; 3],
        scale: [1.; 3],
    }];
    (streams, sections, bones)
}

#[test]
fn source_bitmap_material_and_model_stage_as_shared_dependency_keys() {
    let mut builder = Builder::new();
    let bitmap = builder
        .bitmap(
            "/Game/Invented/Color",
            b"source1",
            &texture(),
            &[0; 8],
            0,
            0,
        )
        .unwrap();
    let material = builder
        .shader(
            "/Game/Invented/Material",
            b"declared-source-base",
            &h1_convert::shad::TEX_BUMP,
            &[TextureMap {
                role: Role::Base,
                bitmap: bitmap.clone(),
                scale: [1., 1.],
                lod_offset: 0.,
            }],
            &Extras::default(),
            &StoreTemplates::default(),
        )
        .unwrap();
    assert!(material.gaps.iter().any(|gap| gap.contains("host/owed")));
    assert!(material.gaps.iter().any(|gap| gap.contains("Bump")));
    let (streams, sections, bones) = triangle();
    let options = visual::Options {
        tangents: visual::TangentPolicy::DeriveFromUv,
        ..Default::default()
    };
    let first = builder
        .model(
            "/Game/Invented/Body",
            b"rig1",
            &streams,
            &sections,
            &bones,
            std::slice::from_ref(&material.shader),
            options,
            &ModelLinks::default(),
        )
        .unwrap();
    let second = builder
        .model(
            "/Game/Invented/Body",
            b"rig1",
            &streams,
            &sections,
            &bones,
            &[material.shader],
            options,
            &ModelLinks::default(),
        )
        .unwrap();
    assert_eq!(first.model, second.model);
    assert_eq!(first.report.triangles, 1);
    assert_eq!(first.bounds.min, [0., -1., 0.]);
    assert_eq!(first.bounds.max, [1., 0., 0.]);
    assert_eq!(first.bounds.center, [0.5, -0.5, 0.]);
    assert!((first.bounds.radius - 0.5f32.sqrt()).abs() < 1e-6);
    assert!(first.marker_report.is_none());
    assert_eq!(builder.len(), 4);
    let outputs = builder.finish();
    let model = outputs.iter().find(|b| b.tag.key == first.model).unwrap();
    assert!(model.tag.tree().unwrap().nodes.iter().any(|n| {
        n.fields
            .iter()
            .any(|(_, v)| *v == Value::Ref(first.render.clone()))
    }));
    let shader = outputs
        .iter()
        .find(|b| b.tag.key.group == FourCC(*b"shad"))
        .unwrap();
    assert!(shader.tag.tree().unwrap().nodes.iter().any(|n| {
        n.fields
            .iter()
            .any(|(_, v)| *v == Value::Ref(bitmap.clone()))
    }));
    assert!(
        outputs
            .iter()
            .filter(|b| b.tag.key.group == FourCC(*b"bitm"))
            .all(|b| b.templates.is_empty())
    );
}

#[test]
fn material_role_defaults_never_substitute_a_donor_base_picture() {
    let mut builder = Builder::new();
    assert!(
        builder
            .shader(
                "/Game/Invented/M",
                b"",
                &h1_convert::shad::TEX_BUMP,
                &[],
                &Extras::default(),
                &StoreTemplates::default()
            )
            .unwrap_err()
            .contains("source base map")
    );
    let donor = TextureMap {
        role: Role::Base,
        bitmap: TagKey::new(FourCC(*b"bitm"), "objects\\donor\\base"),
        scale: [1., 1.],
        lod_offset: 0.,
    };
    assert!(
        builder
            .shader(
                "/Game/Invented/M",
                b"",
                &h1_convert::shad::TEX_BUMP,
                &[donor],
                &Extras::default(),
                &StoreTemplates::default()
            )
            .unwrap_err()
            .contains("source bitmap")
    );
    assert!(builder.is_empty());
}

fn source_markers() -> markers::SourceMarkers {
    markers::SourceMarkers {
        node_names: vec!["root_m".into()],
        groups: vec![markers::Group {
            name: "Primary_Trigger".into(),
            instances: vec![markers::Marker {
                region: Some(4),
                permutation: Some(2),
                node: Some(0),
                flags: 0,
                translation: [0.75, 0.125, 0.25],
                rotation: [0., 0., 0., 1.],
                scale: 1.,
                direction: [0.; 3],
            }],
        }],
    }
}

fn marker_options() -> markers::Options {
    markers::Options {
        regions: vec![markers::RegionBinding {
            source: (4, 2),
            target: (0, 0),
        }],
        ..Default::default()
    }
}

fn child_index(tree: &tags::repo::Tree, parent: usize, offset: u32) -> usize {
    match &tree.nodes[parent]
        .fields
        .iter()
        .find(|(at, _)| *at == offset)
        .unwrap()
        .1
    {
        Value::Block(index) => *index as usize,
        _ => panic!("expected a canonical block"),
    }
}

#[test]
fn selected_source_markers_reach_staged_mode_and_preserve_blambind_positions() {
    let mut builder = Builder::new();
    let (streams, sections, bones) = triangle();
    let source = source_markers();
    let marker_options = marker_options();
    let shader = source_key(FourCC(*b"shad"), "/Game/Invented/Material").unwrap();
    let result = builder
        .model_with_markers(
            "/Game/Invented/Body",
            b"selected-source-variant",
            &streams,
            &sections,
            &bones,
            &[shader],
            visual::Options {
                tangents: visual::TangentPolicy::DeriveFromUv,
                ..Default::default()
            },
            &ModelLinks::default(),
            Some(MarkerInput {
                source: &source,
                options: &marker_options,
            }),
        )
        .unwrap();
    assert_eq!(result.marker_report.as_ref().unwrap().instances, 1);
    assert!(result.marker_report.as_ref().unwrap().gaps.is_empty());
    let outputs = builder.finish();
    let mode = outputs
        .iter()
        .find(|output| output.tag.key == result.render)
        .unwrap();
    let tree = mode.tag.tree().unwrap();
    let groups = child_index(tree, 0, 0x58);
    let instances = child_index(tree, groups, 4);
    assert_eq!(&tree.nodes[instances].bytes[..3], &[0, 0, 0]);
    for (offset, expected) in [(4, 0.75f32), (8, 0.125), (12, 0.25)] {
        assert_eq!(
            f32::from_le_bytes(
                tree.nodes[instances].bytes[offset..offset + 4]
                    .try_into()
                    .unwrap()
            ),
            expected
        );
    }
}

#[test]
fn marker_policies_and_source_selection_are_explicit_and_part_of_the_memo() {
    let mut builder = Builder::new();
    let (streams, sections, bones) = triangle();
    let mut source = source_markers();
    source.groups[0].instances[0].scale = 0.01;
    let mut marker_options = marker_options();
    let shader = source_key(FourCC(*b"shad"), "/Game/Invented/Material").unwrap();
    let shaders = [shader];
    let options = visual::Options {
        tangents: visual::TangentPolicy::DeriveFromUv,
        ..Default::default()
    };
    let links = ModelLinks::default();
    let first = builder.model_with_markers(
        "/Game/Invented/Body",
        b"selected",
        &streams,
        &sections,
        &bones,
        &shaders,
        options,
        &links,
        Some(MarkerInput {
            source: &source,
            options: &marker_options,
        }),
    );
    assert!(first.unwrap_err().contains("scale"));
    assert!(builder.is_empty());
    marker_options.scale = markers::UnsupportedPolicy::ReportOnly;
    let result = builder
        .model_with_markers(
            "/Game/Invented/Body",
            b"selected",
            &streams,
            &sections,
            &bones,
            &shaders,
            options,
            &links,
            Some(MarkerInput {
                source: &source,
                options: &marker_options,
            }),
        )
        .unwrap();
    assert!(
        result
            .marker_report
            .unwrap()
            .gaps
            .iter()
            .any(|gap| gap.contains("scale 0.01"))
    );
    let repeated = builder
        .model_with_markers(
            "/Game/Invented/Body",
            b"selected",
            &streams,
            &sections,
            &bones,
            &shaders,
            options,
            &links,
            Some(MarkerInput {
                source: &source,
                options: &marker_options,
            }),
        )
        .unwrap();
    assert_eq!(repeated.marker_report.unwrap().instances, 1);
    assert_eq!(builder.len(), 2);
    source.groups[0].instances[0].translation[0] += 0.1;
    assert!(
        builder
            .model_with_markers(
                "/Game/Invented/Body",
                b"selected",
                &streams,
                &sections,
                &bones,
                &shaders,
                options,
                &links,
                Some(MarkerInput {
                    source: &source,
                    options: &marker_options
                })
            )
            .unwrap_err()
            .contains("context")
    );
}

#[test]
fn unrelated_marker_cosmetics_are_neither_mapped_by_ordinal_nor_discarded() {
    let (streams, sections, bones) = triangle();
    let mut source = source_markers();
    let mut other = source.groups[0].instances[0].clone();
    other.permutation = Some(3);
    source.groups[0].instances.push(other);
    let shader = source_key(FourCC(*b"shad"), "/Game/Invented/Material").unwrap();
    let mut binding = marker_options();
    let mut builder = Builder::new();
    let options = visual::Options {
        tangents: visual::TangentPolicy::DeriveFromUv,
        ..Default::default()
    };
    assert!(
        builder
            .model_with_markers(
                "/Game/Invented/Body",
                b"selected",
                &streams,
                &sections,
                &bones,
                std::slice::from_ref(&shader),
                options,
                &ModelLinks::default(),
                Some(MarkerInput {
                    source: &source,
                    options: &binding
                })
            )
            .unwrap_err()
            .contains("no canonical binding")
    );
    assert!(builder.is_empty());
    binding.regions.push(markers::RegionBinding {
        source: (4, 3),
        target: (0, 0),
    });
    assert!(
        builder
            .model_with_markers(
                "/Game/Invented/Body",
                b"selected",
                &streams,
                &sections,
                &bones,
                std::slice::from_ref(&shader),
                options,
                &ModelLinks::default(),
                Some(MarkerInput {
                    source: &source,
                    options: &binding
                })
            )
            .unwrap_err()
            .contains("multiple cosmetic permutations")
    );
    binding.regions = vec![markers::RegionBinding {
        source: (4, 2),
        target: (4, 2),
    }];
    assert!(
        builder
            .model_with_markers(
                "/Game/Invented/Body",
                b"selected",
                &streams,
                &sections,
                &bones,
                &[shader],
                options,
                &ModelLinks::default(),
                Some(MarkerInput {
                    source: &source,
                    options: &binding
                })
            )
            .unwrap_err()
            .contains("canonical region/permutation (0,0)")
    );
    assert!(builder.is_empty());
}

#[test]
fn source_culling_bounds_reject_missing_or_nonfinite_vertices() {
    assert!(source_bounds(Vec::<[f32; 3]>::new().into_iter()).is_err());
    assert!(source_bounds(vec![[0., 0., f32::INFINITY]].into_iter()).is_err());
    let bounds = source_bounds(vec![[1., 2., 3.], [1., 2., 7.]].into_iter()).unwrap();
    assert_eq!(bounds.center, [1., 2., 5.]);
    assert_eq!(bounds.radius, 2.);
}

fn host_health() -> ModelHealth {
    ModelHealth {
        origin: "halo2:objects/characters/host/host".into(),
        maximum_vitality: 100.,
        minimum_stun_damage: 0.1,
        stun_time: 2.,
        recharge_time: 5.,
        recharge_fraction: 0.25,
        maximum_shield_vitality: 70.,
        shield_minimum_stun_damage: 0.1,
        shield_stun_time: 4.,
        shield_recharge_time: 2.,
        shield_damaged_threshold: 0.5,
        shield_recharge_velocity: 0.5,
        health_recharge_velocity: 0.2,
    }
}

#[test]
fn scalar_host_health_is_a_positive_singleton_without_invulnerability_or_old_hit_indices() {
    use tags::defs::{self, Defs, Val};
    let definition = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let mut model =
        defs::to_built(definition, &defs::default_record(definition), &mut |_| None).unwrap();
    let health = host_health();
    install_health(&mut model, &health).unwrap();
    let record = defs::from_built(definition, &model).unwrap();
    let Some(Val::Block(rows)) = record.at("new_damage_info") else {
        panic!("one damage profile");
    };
    assert_eq!(rows.len(), 1);
    for (name, value) in health.scalars() {
        assert_eq!(rows[0].at(name), Some(&Val::Float(value)));
    }
    assert_eq!(rows[0].at("flags"), Some(&Val::Flags(0)));
    assert_eq!(
        rows[0].at("indirect_damage_section_index"),
        Some(&Val::Int(-1))
    );
    assert!(
        matches!(rows[0].at("damage_sections"),Some(Val::Block(sections)) if sections.is_empty())
    );
    assert_eq!(
        ModelHealth::from_host_model(health.origin.clone(), &model).unwrap(),
        health
    );

    let (streams, sections, bones) = triangle();
    let shader = source_key(FourCC(*b"shad"), "/Game/Invented/Material").unwrap();
    let mut builder = Builder::new();
    let result = builder
        .model(
            "/Game/Invented/Player",
            b"source-player",
            &streams,
            &sections,
            &bones,
            &[shader],
            visual::Options {
                tangents: visual::TangentPolicy::DeriveFromUv,
                ..Default::default()
            },
            &ModelLinks {
                health: Some(health),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        result
            .report
            .gaps
            .iter()
            .any(|gap| gap.contains("host/owed vitality profile"))
    );
    let outputs = builder.finish();
    let tree = outputs
        .iter()
        .find(|output| output.tag.key == result.model)
        .unwrap()
        .tag
        .tree()
        .unwrap();
    let damage = child_index(tree, 0, 0x60);
    assert_eq!(tree.nodes[damage].count, 1);
    assert_eq!(
        f32::from_le_bytes(tree.nodes[damage].bytes[0x28..0x2c].try_into().unwrap()),
        100.
    );
    assert_eq!(
        u32::from_le_bytes(tree.nodes[damage].bytes[..4].try_into().unwrap()) & (1 << 7),
        0
    );
    assert_eq!(&tree.nodes[damage].bytes[0xbc..0xc0], &[0; 4]);
}

#[test]
fn host_health_refuses_zero_body_nonfinite_fields_and_missing_profiles() {
    use tags::defs::{self, Defs};
    let mut health = host_health();
    health.maximum_vitality = 0.;
    assert!(health.validate().unwrap_err().contains("spawns alive"));
    health.maximum_vitality = 100.;
    health.shield_recharge_velocity = f32::NAN;
    assert!(health.validate().is_err());
    let definition = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let model =
        defs::to_built(definition, &defs::default_record(definition), &mut |_| None).unwrap();
    assert!(ModelHealth::from_host_model("declared-host", &model).is_err());
}
