use super::*;
use crate::visual_build;
use campaign_evolved_map::bindings::{ComponentBinding, MaterialOverride};
use campaign_evolved_tags::{Field, Struct, Value as TagValue};
use map::FourCC;

fn target(name: &str) -> ObjectTarget {
    ObjectTarget::Soft {
        package: format!("/Game/Invented/{name}"),
        asset: name.into(),
        sub_path: String::new(),
    }
}
fn component() -> Component {
    Component {
        owner: ResolvedObject {
            package: "Meteorite/Content/Invented/Actor.uasset".into(),
            export: 0,
            target: ObjectTarget::Export {
                index: 0,
                name: "Actor".into(),
            },
        },
        region: "body".into(),
        permutation: "paint_b".into(),
        binding: ComponentBinding {
            kind: ComponentKind::Static,
            asset: target("Mesh"),
            materials: Vec::new(),
            fields: BTreeMap::new(),
        },
        parent_bone: Some("root_m".into()),
        transform: Some(Transform {
            rotation: [0., 0., 0., 1.],
            translation: [0.; 3],
            scale: [1.; 3],
        }),
    }
}
fn triangle() -> Streams {
    Streams {
        indices: vec![0, 1, 2],
        positions: vec![[1., 0., 0.], [0., 1., 0.], [0., 0., 0.]],
        normals: vec![[0., 0., 1.]; 3],
        uvs: vec![
            vec![[0., 0.], [0., 0.], [0., 0.]],
            vec![[6., 0.5], [3., 0.25], [0., 0.]],
        ],
        bone_weights: vec![
            vec![Influence {
                bone: 0,
                weight: 1.
            }];
            3
        ],
        consumed: 0,
    }
}
fn section() -> Section {
    Section {
        material: 0,
        first_index: 0,
        index_count: 3,
        first_vertex: 0,
        vertex_count: 3,
        bone_map: vec![0],
    }
}

#[test]
fn material_overrides_match_actual_slot_names_and_keep_explicit_nulls() {
    let slots = vec![
        MaterialSlot {
            name: "Body".into(),
            material: Some(target("OriginalBody")),
            imported_name: None,
            uv: None,
        },
        MaterialSlot {
            name: "Magazine".into(),
            material: Some(target("OriginalMagazine")),
            imported_name: None,
            uv: None,
        },
    ];
    let mut component = component();
    component.binding.materials = vec![
        MaterialOverride {
            slot: "magazine".into(),
            material: None,
        },
        MaterialOverride {
            slot: "BODY".into(),
            material: Some(target("NewBody")),
        },
    ];
    let selected = slots_with_overrides(&slots, &component).unwrap();
    assert_eq!(selected[0].1, Some(target("NewBody")));
    assert_eq!(selected[1].1, None);
    assert!(selected.iter().all(|(_, _, overridden)| *overridden));
    component.binding.materials.push(MaterialOverride {
        slot: "not_a_slot".into(),
        material: Some(target("Guess")),
    });
    assert!(
        slots_with_overrides(&slots, &component)
            .unwrap_err()
            .contains("absent material slot")
    );
}

#[test]
fn declared_uv_channel_and_udim_grid_are_applied_without_clamping() {
    let source = triangle();
    let material = MaterialUse {
        shader: visual_build::source_key(FourCC(*b"shad"), "/Game/Invented/Material").unwrap(),
        uv_channel: 1,
        space: UvSpace::Udim,
        blocks: [6, 1],
        scale: [1., 1.],
        offset: [0., 0.],
        gaps: Vec::new(),
    };
    let mut merged = empty_streams();
    let mut sections = Vec::new();
    append_section(
        &mut merged,
        &mut sections,
        &source,
        &section(),
        &material,
        7,
    )
    .unwrap();
    assert_eq!(merged.uvs[0], [[1., 0.5], [0.5, 0.25], [0., 0.]]);
    assert_eq!(merged.positions, source.positions);
    assert_eq!(sections[0].material, 7);
    assert_eq!(sections[0].bone_map, [0]);
    let mut invalid = section();
    invalid.first_vertex = 1;
    assert!(
        append_section(
            &mut empty_streams(),
            &mut Vec::new(),
            &source,
            &invalid,
            &material,
            7
        )
        .is_err()
    );
}

#[test]
fn source_static_attachment_composes_parent_local_transform_and_reflected_scale() {
    let root = Bone {
        name: "root_m".into(),
        parent: -1,
        rotation: [
            0.,
            0.,
            std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        ],
        translation: [10., 20., 30.],
        scale: [1.; 3],
    };
    let world = bone_world(&[root]).unwrap();
    let mut source = triangle();
    let transform = Transform {
        rotation: [0., 0., 0., 1.],
        translation: [1., 2., 3.],
        scale: [-2., 1., 1.],
    };
    apply_static_transform(&mut source, 0, &transform, &world).unwrap();
    for (got, want) in source.positions[0].iter().zip([8., 19., 33.]) {
        assert!((*got - want).abs() < 1e-5);
    }
    assert_eq!(source.indices, [0, 2, 1]);
    assert!((source.normals[0][2] - 1.).abs() < 1e-6);
    let mut invalid = transform;
    invalid.scale[0] = 0.;
    assert!(apply_static_transform(&mut source, 0, &invalid, &world).is_err());
}

#[test]
fn skeletal_lod_choice_is_explicit_serialized_order_not_vertex_count() {
    let a = skeletal_mesh::Located {
        offset: 100,
        streams: triangle(),
    };
    let b = skeletal_mesh::Located {
        offset: 50,
        streams: triangle(),
    };
    assert!(
        select_lod(
            vec![a.clone(), b.clone()],
            SkeletalLod::RequireUnique,
            &mut Vec::new()
        )
        .is_err()
    );
    let mut gaps = Vec::new();
    assert_eq!(
        select_lod(vec![a, b], SkeletalLod::FirstSerialized, &mut gaps)
            .unwrap()
            .offset,
        50
    );
    assert!(gaps[0].contains("serialized order"));
}

fn field(name: &str, value: TagValue) -> Field {
    Field {
        name: name.into(),
        ty: String::new(),
        definition: String::new(),
        value,
    }
}
fn row(fields: Vec<Field>) -> Struct {
    Struct { fields }
}
fn label(text: &str) -> TagValue {
    TagValue::StringIdText {
        id: 0,
        bytes: text.as_bytes().to_vec(),
    }
}
fn marker(permutation: i64) -> Struct {
    row(vec![
        field("region index", TagValue::Integer(0)),
        field("permutation index", TagValue::Integer(permutation)),
        field("node index", TagValue::Integer(0)),
        field("flags", TagValue::Flags(0)),
        field("translation", TagValue::Point3([0.; 3])),
        field("rotation", TagValue::Quaternion([0., 0., 0., 1.])),
        field("scale", TagValue::Real(1.)),
        field("direction", TagValue::Point3([0.; 3])),
    ])
}
fn skel() -> Tag {
    Tag {
        group: "skel".into(),
        version: 1,
        root: row(vec![
            field(
                "nodes",
                TagValue::Block(vec![row(vec![field("name", label("root_m"))])]),
            ),
            field(
                "regions",
                TagValue::Block(vec![row(vec![
                    field("name", label("body")),
                    field(
                        "permutations",
                        TagValue::Block(vec![
                            row(vec![field("name", label("paint_a"))]),
                            row(vec![field("name", label("paint_b"))]),
                        ]),
                    ),
                ])]),
            ),
            field(
                "marker groups",
                TagValue::Block(vec![row(vec![
                    field("name", label("primary_trigger")),
                    field("markers", TagValue::Block(vec![marker(0), marker(1)])),
                ])]),
            ),
        ]),
    }
}

#[test]
fn marker_filters_follow_named_variant_selection_and_report_other_cosmetics() {
    let (source, options, gaps) = selected_markers(
        &skel(),
        &[("body".into(), "paint_b".into())],
        markers::UnsupportedPolicy::Refuse,
        markers::UnsupportedPolicy::Refuse,
    )
    .unwrap();
    assert_eq!(source.groups[0].instances.len(), 1);
    assert_eq!(source.groups[0].instances[0].permutation, Some(1));
    assert_eq!(options.regions[0].source, (0, 1));
    assert_eq!(options.regions[0].target, (0, 0));
    assert_eq!(gaps.len(), 1);
    let (disabled, _, gaps) = selected_markers(
        &skel(),
        &[("body".into(), "None".into())],
        markers::UnsupportedPolicy::Refuse,
        markers::UnsupportedPolicy::Refuse,
    )
    .unwrap();
    assert!(disabled.groups.is_empty());
    assert_eq!(gaps.len(), 2);
    assert!(
        selected_markers(
            &skel(),
            &[("body".into(), "not_a_variant".into())],
            markers::UnsupportedPolicy::Refuse,
            markers::UnsupportedPolicy::Refuse
        )
        .is_err()
    );
}

#[test]
fn parent_bone_identity_is_required_not_an_ordinal_or_root_default() {
    let bone = Bone {
        name: "root_m".into(),
        parent: -1,
        rotation: [0., 0., 0., 1.],
        translation: [0.; 3],
        scale: [1.; 3],
    };
    let mut component = component();
    assert_eq!(rigid_attachment(&component, std::slice::from_ref(&bone)).unwrap().0, 0);
    component.parent_bone = Some("some_other_bone".into());
    assert!(rigid_attachment(&component, std::slice::from_ref(&bone)).is_err());
    component.parent_bone = None;
    assert!(
        rigid_attachment(&component, &[bone])
            .unwrap_err()
            .contains("unproven")
    );
}

#[test]
fn installed_assault_rifle_assembles_actual_world_and_required_first_person() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let Some(definitions) = std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS") else {
        return;
    };
    let Some(executable) = std::env::var_os("CAMPAIGN_EVOLVED_EXE") else {
        return;
    };
    let paks = std::path::Path::new(&paks);
    let metadata =
        Metadata::open(&paks.join("global.utoc"), std::path::Path::new(&executable)).unwrap();
    let mut assets = Assets::open(
        &paks.join("pakchunk0-Windows.utoc"),
        std::path::Path::new(&definitions),
        1 << 30,
    )
    .unwrap();
    let source = TagRef {
        group: "weap".into(),
        path: "objects\\weapons\\rifle\\assault_rifle\\assault_rifle".into(),
    };
    let tag = assets.tag(&source).unwrap();
    let object = tag
        .root
        .structure("item")
        .unwrap()
        .structure("object")
        .unwrap();
    let default = object.string_id_text("default model variant").unwrap();
    let explicit = default.is_empty().then_some("default");
    let plan = visual_source::plan(&mut assets, &metadata, &source, explicit).unwrap();
    let material = MaterialProfile {
        max_texture_edge: Some(8192),
        recipe: &shad::TEX_BUMP,
        parameters: vec![
            ParameterRule {
                parameter: ParameterIdentity {
                    name: "Diffuse Map".into(),
                    association: 0,
                    index: 0,
                },
                role: Role::Base,
                uv_channel: 0,
                uv_space: UvSpace::Udim,
                scale: [1., 1.],
                offset: [0., 0.],
                first_mip: 0,
                layer: 0,
                required: false,
            },
            ParameterRule {
                parameter: ParameterIdentity {
                    name: "Diffuse".into(),
                    association: 2,
                    index: -1,
                },
                role: Role::Base,
                uv_channel: 0,
                uv_space: UvSpace::Udim,
                scale: [1., 1.],
                offset: [0., 0.],
                first_mip: 0,
                layer: 0,
                required: false,
            },
        ],

        extras: Extras::default(),
        templates: StoreTemplates::default(),
    };
    let mut options = Options::strict(material);
    options.skeletal_lod = SkeletalLod::FirstSerialized;
    options.omit_unsupported_translucency = true;
    options.uniform_emissive = true;
    options.fp_weapon_rest_attachment = true;
    let source_player = TagRef {
        group: "bipd".into(),
        path: r"objects\characters\spartans\spartans".into(),
    };
    options.fp_player_gun_marker =
        visual_source::player_gun_marker(&mut assets, &source_player).unwrap();
    let mut archive = campaign_evolved_map::Pak::open(&paks.join("pakchunk0-Windows.pak")).unwrap();
    let config = campaign_evolved_map::project_config::ProjectConfig::from_pak(
        &mut archive,
        "Meteorite",
        "Windows",
    )
    .unwrap();
    let pawn = visual_source::project_default_pawn(&mut assets, &metadata, &config).unwrap();
    options.fp_weapon_socket =
        Some(visual_source::first_person_weapon_socket(&mut assets, &metadata, &pawn).unwrap());

    options.visual.tangents = visual::TangentPolicy::DeriveFromUv;
    options.visual.influences = visual::InfluencePolicy::PruneToFour;
    options.marker_direction = markers::UnsupportedPolicy::ReportOnly;
    options.marker_scale = markers::UnsupportedPolicy::ReportOnly;
    options.required_first_person.insert(0);
    let context = b"source-assembly-test:Diffuse Map:association0:index0:uv0:UDIM:TEX_BUMP:v1";
    let profile_gap = "host/owed material profile: source Diffuse Map association 0/index 0 uses source UV0 as UDIM coordinates with identity scale/offset; the cooked UE shader-expression graph is not reconstructed or proven equivalent to TEX_BUMP";
    let mut builder = Builder::new();
    let hands_plans = visual_source::player_hands(
        &mut assets,
        &metadata,
        &pawn,
        &TagRef {
            group: "matg".into(),
            path: r"globals\globals".into(),
        },
        &source_player,
        "default",
    )
    .unwrap();
    for hands in hands_plans {
        let (model, _, _) = assemble_hands_native(
            &mut builder,
            &mut assets,
            &metadata,
            &hands,
            &options,
            context,
        )
        .unwrap();
        options.fp_required_nodes.extend(model.node_names);
    }
    let assembled = assemble_native(
        &mut builder,
        &mut assets,
        &metadata,
        &plan,
        &options,
        context,
    );
    if let Some(path) = std::env::var_os("CAMPAIGN_EVOLVED_ASSEMBLY_REPORT") {
        let stats = assets.stats();
        let report = match &assembled {
            Ok(result) => serde_json::json!({
                "object":source.path,"selected_variant":plan.variant,
                "variant_origin":if explicit.is_some() {"explicit port profile"} else {"source object default"},
                "model":result.model.path,"render":result.render.path,
                "source_graph":result.source_graph.as_ref().map(|key|&key.path),
                "bounds":{"min":result.bounds.min,"max":result.bounds.max,"radius":result.bounds.radius},
                "world_components":result.reports.iter().map(|component|serde_json::json!({
                    "package":component.package,"export":component.export,
                    "triangles":component.triangles,"vertices":component.vertices,"omitted_materials":component.omitted_materials,"omitted_sections":component.omitted_sections,"omitted_triangles":component.omitted_triangles,
                    "source_slots":component.source_slots,"gaps":component.gaps,
                })).collect::<Vec<_>>(),
                "first_person":result.first_person.iter().map(|fp|serde_json::json!({
                    "index":fp.source_index,"model":fp.model.model.path,"render":fp.model.render.path,
                    "source_graph":fp.graph.as_ref().map(|key|&key.path),"components":fp.components.len(),"gaps":fp.gaps,
                })).collect::<Vec<_>>(),
                "staged":builder.len(),"reads":{"packages":stats.packages,"tags":stats.tags,"bytes":stats.bytes},
                "gaps":result.gaps,"profile_gap":profile_gap,
            }),
            Err(error) => {
                serde_json::json!({"object":source.path,"error":error,"staged":builder.len(),
                "world_skeleton":plan.skeleton.path,
                "first_person":plan.first_person.iter().map(|fp|serde_json::json!({"index":fp.index,
                    "skeleton":fp.skeleton.as_ref().map(|r|&r.path),"graph":fp.animation.as_ref().map(|a|&a.graph.path),
                    "components":fp.components.iter().map(|c|serde_json::json!({"region":c.region,"permutation":c.permutation,"asset":c.binding.asset})).collect::<Vec<_>>()
                })).collect::<Vec<_>>(),
                "reads":{"packages":stats.packages,"tags":stats.tags,"bytes":stats.bytes},"profile_gap":profile_gap})
            }
        };
        let path = std::path::Path::new(&path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    let assembled =
        assembled.unwrap_or_else(|why| panic!("actual source AR assembly refused: {why}"));
    assert!(!assembled.reports.is_empty());
    assert!(
        assembled
            .reports
            .iter()
            .any(|report| report.triangles > 0 && report.vertices > 0)
    );
    assert!(assembled.model.path.starts_with(crate::game().prefix()));
    assert!(assembled.render.path.starts_with(crate::game().prefix()));
    assert!(assembled.source_graph.is_some());
    let fp = assembled
        .first_person
        .iter()
        .find(|fp| fp.source_index == 0)
        .expect("required source FP0");
    assert!(fp.components.iter().any(|report| report.triangles > 0));
    for report in assembled.reports.iter().chain(&fp.components) {
        if report.triangles == 0 {
            assert!(report.omitted_triangles > 0);
            assert!(report.omitted_sections > 0);
            if report.kind == ComponentKind::Skeletal {
                assert!(
                    report
                        .gaps
                        .iter()
                        .any(|gap| gap.contains("rig bridge is unnecessary"))
                );
            }
        }
        if report.omitted_materials > 0 {
            assert!(report.omitted_sections > 0 && report.omitted_triangles > 0);
            assert!(
                report.gaps.iter().any(|gap| gap.contains("typed BlendMode")
                    && gap.contains("omitted source translucent"))
            );
        }
    }

    assert!(fp.graph.is_some());
    assert!(
        fp.gaps
            .iter()
            .any(|gap| gap.contains("independent mechanical bone deformation"))
    );
    assert!(fp.model.render.path.starts_with(crate::game().prefix()));
    assert_ne!(fp.model.render, assembled.render);
    let staged = builder.finish();
    assert!(!staged.is_empty());
    assert!(staged.iter().any(|built| built.tag.key == assembled.model));
    assert!(staged.iter().any(|built| built.tag.key == assembled.render));
    assert!(staged.iter().any(|built| built.tag.key == fp.model.render));
    assert!(
        staged
            .iter()
            .all(|built| built.tag.key.path.starts_with(crate::game().prefix()))
    );
    assert!(
        staged
            .iter()
            .any(|built| built.tag.key.group == FourCC(*b"bitm") && !built.raws.is_empty())
    );
    assert!(
        staged
            .iter()
            .any(|built| built.tag.key.group == FourCC(*b"mode") && !built.raws.is_empty())
    );
    assert!(
        staged
            .iter()
            .any(|built| built.tag.key.group == FourCC(*b"jmad") && !built.raws.is_empty())
    );
}

#[test]
fn only_proven_translucent_source_modes_are_omittable() {
    for value in 2..=6 {
        assert!(translucent_blend(Some(&Value::Unsigned(value))));
    }
    for value in [0, 1, 7, 255] {
        assert!(!translucent_blend(Some(&Value::Unsigned(value))));
    }
    assert!(!translucent_blend(None));
    assert!(!translucent_blend(Some(&Value::Zero)));
    assert!(!translucent_blend(Some(&Value::Text(
        "translucent_guess".into()
    ))));
}

#[test]
fn unfiltered_markers_do_not_map_runtime_variant_placeholder_to_skel_regions() {
    let mut instance = marker(-1);
    instance
        .fields
        .iter_mut()
        .find(|field| field.name == "region index")
        .unwrap()
        .value = TagValue::Integer(-1);
    let source = Tag {
        group: "skel".into(),
        version: 1,
        root: row(vec![
            field(
                "nodes",
                TagValue::Block(vec![row(vec![field("name", label("root_m"))])]),
            ),
            field("regions", TagValue::Block(Vec::new())),
            field(
                "marker groups",
                TagValue::Block(vec![row(vec![
                    field("name", label("unrestricted")),
                    field("markers", TagValue::Block(vec![instance])),
                ])]),
            ),
        ]),
    };
    let (selected, options, _) = selected_markers(
        &source,
        &[("default".into(), "default".into())],
        markers::UnsupportedPolicy::Refuse,
        markers::UnsupportedPolicy::Refuse,
    )
    .unwrap();
    assert_eq!(selected.groups[0].instances.len(), 1);
    assert!(options.regions.is_empty());
}

#[test]
fn static_vertices_share_only_exact_cluster_and_section_identity() {
    use campaign_evolved_map::nanite::Vertex;
    let vertex = |u| Vertex {
        raw_position: [0; 3],
        position: [0.; 3],
        normal: [0., 0., 1.],
        tangent: None,
        color: [255; 4],
        uvs: vec![[u, 0.], [u, 1.]],
    };
    let a = ResolvedCluster {
        vertices: vec![vertex(0.), vertex(1.), vertex(2.), vertex(3.)],
        triangles: vec![[0, 1, 2], [2, 1, 0], [0, 2, 3], [0, 1, 2]],
        triangle_materials: vec![0, 0, 0, 1],
        flags: 4,
    };
    let b = ResolvedCluster {
        vertices: vec![vertex(0.), vertex(1.), vertex(2.)],
        triangles: vec![[0, 1, 2]],
        triangle_materials: vec![0],
        flags: 4,
    };
    let (streams, sections) = static_streams(&[a, b], 7).unwrap();
    assert_eq!(
        streams.indices,
        vec![0, 1, 2, 2, 1, 0, 0, 2, 3, 4, 5, 6, 7, 8, 9]
    );
    assert_eq!(streams.positions.len(), 10); // Four + three per-cluster, three for material1.
    assert_eq!(
        streams.uvs[0],
        vec![
            [0., 0.],
            [1., 0.],
            [2., 0.],
            [3., 0.],
            [0., 0.],
            [1., 0.],
            [2., 0.],
            [0., 0.],
            [1., 0.],
            [2., 0.]
        ]
    );
    assert_eq!(streams.uvs[1][3], [3., 1.]);
    assert_eq!(sections[0].vertex_count, 7);
    assert_eq!(sections[1].first_vertex, 7);
    assert_eq!(sections[1].vertex_count, 3);
    for section in sections {
        assert_eq!(section.bone_map, vec![7]);
        assert!(
            streams.indices[section.first_index as usize
                ..(section.first_index + section.index_count) as usize]
                .iter()
                .all(|index| *index >= section.first_vertex
                    && *index < section.first_vertex + section.vertex_count)
        );
    }
}

#[test]
fn uniform_emissive_requires_exact_source_switch_colour_and_intensity() {
    let parameter = |name: &str, value: Value| {
        Value::Fields(BTreeMap::from([
            (
                "ParameterInfo".into(),
                Value::Fields(BTreeMap::from([
                    ("Name".into(), Value::Text(name.into())),
                    ("Association".into(), Value::Unsigned(0)),
                    ("Index".into(), Value::Signed(0)),
                ])),
            ),
            ("ParameterValue".into(), value),
        ]))
    };
    let colour = [0.0f32, 2., 0.0216, 1.];
    let mut fields = BTreeMap::from([
        (
            "VectorParameterValues".into(),
            Value::Array(vec![parameter(
                "Base - Color - Emissive Color",
                Value::Bytes(colour.into_iter().flat_map(f32::to_le_bytes).collect()),
            )]),
        ),
        (
            "ScalarParameterValues".into(),
            Value::Array(vec![parameter(
                "Base - Emissive Intensity",
                Value::Number(80.),
            )]),
        ),
    ]);
    assert!(uniform_emissive_fields(&fields).unwrap().is_none());
    let Value::Fields(mut switch) = parameter("Base - Use Emissive", Value::Bool(true)) else {
        unreachable!()
    };
    switch.insert("Value".into(), Value::Bool(true));
    switch.insert("bOverride".into(), Value::Bool(true));
    fields.insert(
        "StaticParametersRuntime".into(),
        Value::Fields(BTreeMap::from([(
            "StaticSwitchParameters".into(),
            Value::Array(vec![Value::Fields(switch)]),
        )])),
    );
    let (actual, intensity) = uniform_emissive_fields(&fields).unwrap().unwrap();
    assert_eq!(actual, colour);
    assert_eq!(intensity, 80.);
    fields.remove("VectorParameterValues");
    assert!(uniform_emissive_fields(&fields).unwrap().is_none());
}

#[test]
fn native_static_lod_adapter_keeps_source_indices_and_channels() {
    use campaign_evolved_map::static_mesh::{Mesh, Section as NativeSection};
    let source = Mesh {
        positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        normals: vec![[0., 0., 1.]; 3],
        tangents: vec![[1., 0., 0., 1.]; 3],
        colors: None,
        uvs: vec![
            vec![[0., 0.], [1., 0.], [0., 1.]],
            vec![[2., 2.], [3., 2.], [2., 3.]],
        ],
        indices: vec![2, 1, 0],
        sections: vec![NativeSection {
            material: 3,
            first_index: 0,
            index_count: 3,
            min_vertex: 0,
            max_vertex: 2,
        }],
        offset: 0,
        consumed: 128,
        lod: 0,
        lod_count: 1,
    };
    let (streams, sections) = native_static_streams(source.clone(), 7).unwrap();
    assert_eq!(streams.indices, source.indices);
    assert_eq!(streams.positions, source.positions);
    assert_eq!(streams.uvs, source.uvs);
    assert_eq!(sections[0].material, 3);
    assert_eq!(sections[0].bone_map, vec![7]);
    let mut invalid = source;
    invalid.indices[0] = 3;
    assert!(native_static_streams(invalid, 7).is_err());
}

#[test]
fn texture_budget_selects_original_mips_and_preserves_explicit_requests() {
    assert_eq!(
        select_texture_mip([12288, 2048], 12, 0, Some(8192)).unwrap(),
        (1, [6144, 1024])
    );
    assert_eq!(
        select_texture_mip([6144, 1024], 12, 0, Some(8192)).unwrap(),
        (0, [6144, 1024])
    );
    assert_eq!(
        select_texture_mip([12288, 2048], 12, 2, Some(8192)).unwrap(),
        (2, [3072, 512])
    );
    assert_eq!(
        select_texture_mip([12288, 2048], 12, 0, None).unwrap(),
        (0, [12288, 2048])
    );
    assert!(select_texture_mip([12288, 2048], 1, 0, Some(8192)).is_err());
    assert!(select_texture_mip([1, 1], 1, 0, Some(0)).is_err());
}
