use super::*;
use campaign_evolved_tags::{Field, Struct};

fn field(name: &str, value: Value) -> Field {
    Field {
        name: name.into(),
        ty: String::new(),
        definition: String::new(),
        value,
    }
}

fn node(name: &str, parent: i64, position: [f32; 3]) -> Struct {
    Struct {
        fields: vec![
            field(
                "name",
                Value::StringIdText {
                    id: 0,
                    bytes: name.as_bytes().to_vec(),
                },
            ),
            field("parent node", Value::Integer(parent)),
            field("default translation", Value::Point3(position)),
            field("default rotation", Value::Quaternion([0., 0., 0., 1.])),
            field("inverse scale", Value::Real(1.)),
        ],
    }
}

fn sample() -> (Tag, Vec<Bone>, Vec<Section>) {
    let source = Tag {
        group: "skel".into(),
        version: 1,
        root: Struct {
            fields: vec![field(
                "nodes",
                Value::Block(vec![
                    node("world", -1, [0.; 3]),
                    node("aimpitch", 0, [0.; 3]),
                    node("root_m", 0, [0., -1., 0.]),
                    node("hand_l", 2, [1., 0., 0.]),
                    node("ik_target", 3, [0.; 3]),
                ]),
            )],
        },
    };
    let bones = [
        ("World", -1, [0.; 3]),
        ("Root_M", 0, [0., 304.8, 0.]),
        ("Hand_L", 1, [304.8, 0., 0.]),
    ]
    .into_iter()
    .map(|(name, parent, translation)| Bone {
        name: name.into(),
        parent,
        translation,
        rotation: [0., 0., 0., 1.],
        scale: [1.; 3],
    })
    .collect();
    let sections = vec![Section {
        material: 0,
        first_index: 0,
        index_count: 3,
        first_vertex: 0,
        vertex_count: 3,
        bone_map: vec![2, 1],
    }];
    (source, bones, sections)
}

#[test]
fn campaign_evolved_rig_matches_names_and_preserves_extra_source_animation_nodes() {
    let (source, ue, sections) = sample();
    let result = bridge(
        &source,
        &ue,
        &sections,
        TransformOptions::default(),
        Tolerances::default(),
    )
    .unwrap();
    assert_eq!(result.ue_to_blam, [Some(0), Some(2), Some(3)]);
    assert_eq!(result.sections[0].bone_map, [3, 2]);
    assert_eq!(result.bones.len(), 5);
    assert_eq!(result.preserved_extra_nodes, ["aimpitch", "ik_target"]);
    assert_eq!(result.bones[2].name, "root_m");
    assert_eq!(result.bones[2].translation, [0., 304.8, 0.]);
    assert_eq!(result.bones[3].parent, 2);
    assert!(result.maximum_translation_error < 1e-5);
    assert!(result.maximum_rotation_error < 1e-5);
}

#[test]
fn campaign_evolved_static_source_bones_use_the_shared_source_decoder_without_a_ue_mesh() {
    let (source, _, _) = sample();
    let bones = source_bones(&source, TransformOptions::default()).unwrap();
    assert_eq!(bones.len(), 5);
    assert_eq!(bones[2].name, "root_m");
    assert_eq!(bones[2].parent, 0);
    assert_eq!(bones[2].translation, [0., 304.8, 0.]);
    assert_eq!(bones[3].translation, [304.8, 0., 0.]);
    assert_eq!(bones[4].name, "ik_target");
}

#[test]
fn campaign_evolved_rig_refuses_named_rest_mismatches_and_unknown_bones() {
    let (source, mut ue, sections) = sample();
    ue[2].translation[0] += 1.;
    let error = bridge(
        &source,
        &ue,
        &sections,
        TransformOptions::default(),
        Tolerances::default(),
    )
    .unwrap_err();
    assert!(error.contains("rest pose mismatch"));
    assert!(error.contains("Hand_L"));
    ue[2].name = "Unknown".into();
    assert!(
        bridge(
            &source,
            &ue,
            &sections,
            TransformOptions::default(),
            Tolerances::default()
        )
        .unwrap_err()
        .contains("no source Blam node")
    );
    ue[2].name = "WORLD".into();
    assert!(
        bridge(
            &source,
            &ue,
            &sections,
            TransformOptions::default(),
            Tolerances::default()
        )
        .unwrap_err()
        .contains("ambiguous")
    );
}

#[test]
fn campaign_evolved_rig_checks_global_pose_with_inserted_source_nodes() {
    let (mut source, ue, sections) = sample();
    // An inserted source node can carry a transform absent from the mesh's
    // hierarchy if the named child's global bind pose is still identical.
    {
        let Value::Block(nodes) = &mut source.root.fields[0].value else {
            unreachable!()
        };
        nodes[1].fields[2].value = Value::Point3([0., -0.5, 0.]);
        nodes[2].fields[1].value = Value::Integer(1);
        nodes[2].fields[2].value = Value::Point3([0., -0.5, 0.]);
    }
    assert!(
        bridge(
            &source,
            &ue,
            &sections,
            TransformOptions::default(),
            Tolerances::default()
        )
        .is_ok()
    );
    let Value::Block(nodes) = &mut source.root.fields[0].value else {
        unreachable!()
    };
    nodes[2].fields[2].value = Value::Point3([0., -0.6, 0.]);
    assert!(
        bridge(
            &source,
            &ue,
            &sections,
            TransformOptions::default(),
            Tolerances::default()
        )
        .is_err()
    );
}

#[test]
fn campaign_evolved_actual_player_rig_bridge_reports_source_compatibility() {
    let (Some(paks), Some(defs)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };
    use campaign_evolved_map::{Container, ZenPackage, reference_skeleton, skeletal_mesh};
    let mut container =
        Container::open(&std::path::PathBuf::from(paks).join("pakchunk0-Windows.utoc")).unwrap();
    let definitions =
        campaign_evolved_tags::Definitions::load_dir(&std::path::PathBuf::from(defs)).unwrap();
    for (mesh, skel) in [
        (
            "Meteorite/Content/Characters/spartans/default/Mesh/SK_Spartans_Default.uasset",
            "Meteorite/Content/Tags/objects/Characters/spartans/spartans-skeleton_model.uasset",
        ),
        (
            "Meteorite/Content/Characters/SpartansFP/default/Mesh/SK_SpartansFP_Default.uasset",
            "Meteorite/Content/Tags/objects/Characters/spartans_fp/spartans_fp-skeleton_model.uasset",
        ),
    ] {
        let bytes = container.read_package(mesh).unwrap();
        let package = ZenPackage::read(&bytes).unwrap();
        let (_, bones) = reference_skeleton::discover(&bytes, &package.names, 4096).unwrap();
        let frames =
            skeletal_mesh::discover_streams(&bytes, skeletal_mesh::Limits::default()).unwrap();
        let sections =
            skeletal_mesh::discover_sections(&bytes, &frames[0], skeletal_mesh::Limits::default())
                .unwrap();
        let source = campaign_evolved_tags::read_tag(&mut container, skel, &definitions).unwrap();
        if let Some(camera) = bones.iter().position(|bone| bone.name == "CameraControl_M") {
            let actual_weights = campaign_evolved_map::skeletal_mesh::mapped_weights(
                &frames[0].streams,
                &sections.sections,
                bones.len(),
            )
            .unwrap();
            assert!(!actual_weights.iter().flatten().any(|influence| influence.weight > 0. && usize::from(influence.bone) == camera), "source CameraControl_M is weighted and its rest pose must match");
        }
        let result = bridge_used(
            &source,
            &bones,
            &frames[0].streams,
            &sections.sections,
            TransformOptions::default(),
            Tolerances::default(),
        )
        .unwrap_or_else(|error| panic!("{mesh}: {error}"));
        eprintln!(
            "actual source rig {mesh}: UE={} Blam={} extras={} helpers={:?} max_position_error={} max_rotation_error={}",
            bones.len(),
            result.rig.bones.len(),
            result.rig.preserved_extra_nodes.len(),
            result.rig.omitted_ue_helpers,
            result.rig.maximum_translation_error,
            result.rig.maximum_rotation_error
        );
        assert_eq!(
            result.rig.bones.len(),
            source.root.block("nodes").unwrap().len()
        );
        assert_eq!(result.rig.ue_to_blam.len(), bones.len());
        let mapped = campaign_evolved_map::skeletal_mesh::mapped_weights(
            &result.streams,
            &result.rig.sections,
            result.rig.bones.len(),
        )
        .unwrap();
        assert_eq!(mapped.len(), frames[0].streams.positions.len());
    }
}

#[test]
fn campaign_evolved_used_rig_omits_only_unweighted_helpers_and_compacts_palettes() {
    use campaign_evolved_map::skeletal_mesh::Influence;
    let (source, mut ue, mut sections) = sample();
    ue[0].name = "UnweightedHelper".into();
    sections[0].bone_map = vec![0, 2, 1];
    let mut streams = Streams {
        indices: vec![0, 1, 2],
        positions: vec![[0.; 3]; 3],
        normals: vec![[0., 0., 1.]; 3],
        uvs: vec![vec![[0.; 2]; 3]],
        bone_weights: vec![
            vec![Influence {
                bone: 1,
                weight: 1.
            }];
            3
        ],
        consumed: 0,
    };
    let result = bridge_used(
        &source,
        &ue,
        &streams,
        &sections,
        TransformOptions::default(),
        Tolerances::default(),
    )
    .unwrap();
    assert_eq!(result.rig.ue_to_blam, [None, Some(2), Some(3)]);
    assert_eq!(result.rig.omitted_ue_helpers, ["UnweightedHelper"]);
    assert_eq!(result.rig.sections[0].bone_map, [3]);
    assert_eq!(result.streams.bone_weights[0][0].bone, 0);
    assert_eq!(streams.bone_weights[0][0].bone, 1, "source is unchanged");
    streams.bone_weights[0][0].bone = 0;
    assert!(
        bridge_used(
            &source,
            &ue,
            &streams,
            &sections,
            TransformOptions::default(),
            Tolerances::default()
        )
        .unwrap_err()
        .contains("UnweightedHelper")
    );
}

#[test]
fn campaign_evolved_wrong_component_rig_diagnostic_names_weighted_dependencies() {
    use campaign_evolved_map::skeletal_mesh::Influence;
    let (source, mut ue, sections) = sample();
    ue[2].name = "ActualWeaponComponent".into();
    let streams = Streams {
        indices: vec![0, 1, 2],
        positions: vec![[0.; 3]; 3],
        normals: vec![[0., 0., 1.]; 3],
        uvs: vec![vec![[0.; 2]; 3]],
        bone_weights: vec![
            vec![Influence {
                bone: 0,
                weight: 1.
            }];
            3
        ],
        consumed: 0,
    };
    let diagnostic = binding_diagnostic(&source, &ue, &streams, &sections).unwrap();
    assert_eq!(diagnostic.weighted_ue_nodes, ["ActualWeaponComponent"]);
    assert_eq!(
        diagnostic.missing_weighted_ue_nodes,
        ["ActualWeaponComponent"]
    );
    assert_eq!(
        diagnostic.source_nodes,
        ["world", "aimpitch", "root_m", "hand_l", "ik_target"]
    );
    let error = bridge_used(
        &source,
        &ue,
        &streams,
        &sections,
        TransformOptions::default(),
        Tolerances::default(),
    )
    .unwrap_err();
    assert!(error.contains("full UE reference order="));
    assert!(error.contains("source Blam order="));
}

#[test]
fn campaign_evolved_actual_ar_weapon_component_names_its_own_rig_not_the_arms_rig() {
    let (Some(paks), Some(defs)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };
    use campaign_evolved_map::{Container, ZenPackage, reference_skeleton, skeletal_mesh};
    let mut container =
        Container::open(&std::path::PathBuf::from(paks).join("pakchunk0-Windows.utoc")).unwrap();
    let definitions =
        campaign_evolved_tags::Definitions::load_dir(&std::path::PathBuf::from(defs)).unwrap();
    let mesh = "Meteorite/Content/Weapons/rifle/AssaultRifle/default/Mesh/SK_AssaultRifle_Translucent_Default.uasset";
    let bytes = container.read_package(mesh).unwrap();
    let package = ZenPackage::read(&bytes).unwrap();
    let (_, bones) = reference_skeleton::discover(&bytes, &package.names, 255).unwrap();
    let frames = skeletal_mesh::discover_streams(&bytes, skeletal_mesh::Limits::default()).unwrap();
    let sections =
        skeletal_mesh::discover_sections(&bytes, &frames[0], skeletal_mesh::Limits::default())
            .unwrap();
    let world = campaign_evolved_tags::read_tag(&mut container, "Meteorite/Content/Tags/objects/Weapons/rifle/assault_rifle/assault_rifle-skeleton_model.uasset", &definitions).unwrap();
    let arms = campaign_evolved_tags::read_tag(&mut container, "Meteorite/Content/Tags/objects/Characters/spartans_fp/Weapons/rifle/assault_rifle/spartans_fp_assault_rifle-skeleton_model.uasset", &definitions).unwrap();
    let own = binding_diagnostic(&world, &bones, &frames[0].streams, &sections.sections).unwrap();
    let wrong = binding_diagnostic(&arms, &bones, &frames[0].streams, &sections.sections).unwrap();
    eprintln!("actual component {mesh}: own={own:?}; arms={wrong:?}");
    assert!(
        wrong
            .missing_weighted_ue_nodes
            .iter()
            .any(|name| name.eq_ignore_ascii_case("GunBody_M"))
    );
    assert!(
        own.missing_weighted_ue_nodes.is_empty(),
        "actual weapon geometry must use its own named source rig, not the unrelated arm rig"
    );
}

#[test]
fn campaign_evolved_actual_shotgun_auxiliary_scales_are_authored_bind_scales() {
    let (Some(paks), Some(defs)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };
    use campaign_evolved_map::{Container, ZenPackage, reference_skeleton, skeletal_mesh};
    let mut container =
        Container::open(&std::path::PathBuf::from(paks).join("pakchunk0-Windows.utoc")).unwrap();
    let definitions =
        campaign_evolved_tags::Definitions::load_dir(&std::path::PathBuf::from(defs)).unwrap();
    let source = campaign_evolved_tags::read_tag(
        &mut container,
        "Meteorite/Content/Tags/objects/Weapons/rifle/Shotgun/shotgun-skeleton_model.uasset",
        &definitions,
    )
    .unwrap();
    let source_bones = source_bones(&source, TransformOptions::default()).unwrap();
    assert_eq!(source_bones.len(), 6);
    assert!(source_bones.iter().all(|bone| bone.scale == [1.; 3]));
    for path in [
        "Meteorite/Content/Weapons/rifle/Shotgun/default/Meshes/SK_Shotgun_Shadow_Default.uasset",
        "Meteorite/Content/Weapons/rifle/Shotgun/default/Meshes/SK_Shotgun_Translucent_Default.uasset",
    ] {
        let bytes = container.read_package(path).unwrap();
        let package = ZenPackage::read(&bytes).unwrap();
        let (_, bones) = reference_skeleton::discover(&bytes, &package.names, 255).unwrap();
        assert_eq!(bones.len(), 7);
        let scaled = bones
            .iter()
            .filter(|bone| bone.scale.iter().any(|scale| (scale - 1.).abs() > 1e-4))
            .collect::<Vec<_>>();
        assert_eq!(scaled.len(), 1);
        assert_eq!(scaled[0].name, "Root_M");
        assert!(
            scaled[0]
                .scale
                .iter()
                .all(|scale| (*scale - 0.9).abs() < 1e-6)
        );
        let ue_shell = bones.iter().find(|bone| bone.name == "ShellJnt_M").unwrap();
        let blam_shell = source_bones
            .iter()
            .find(|bone| bone.name.eq_ignore_ascii_case("ShellJnt_M"))
            .unwrap();
        for (ue, source) in ue_shell.translation.iter().zip(blam_shell.translation) {
            assert!(
                (*ue - source).abs() < 1e-4,
                "local units already match before the authored root scale"
            );
        }
        let frames =
            skeletal_mesh::discover_streams(&bytes, skeletal_mesh::Limits::default()).unwrap();
        let sections =
            skeletal_mesh::discover_sections(&bytes, &frames[0], skeletal_mesh::Limits::default())
                .unwrap();
        let error = bridge_used(
            &source,
            &bones,
            &frames[0].streams,
            &sections.sections,
            TransformOptions::default(),
            Tolerances::default(),
        )
        .unwrap_err();
        assert!(
            error.contains("non-unit scale"),
            "source scale guard must remain explicit: {error}"
        );
        eprintln!(
            "source auxiliary scale {path}: nonunit={:?}; UE local Shell={:?}; Blam→UE local Shell={:?}; refused={error}",
            scaled
                .iter()
                .map(|bone| (&bone.name, bone.scale))
                .collect::<Vec<_>>(),
            ue_shell.translation,
            blam_shell.translation
        );
    }
}

#[test]
fn campaign_evolved_unweighted_helper_transforms_still_affect_required_bind_poses() {
    use campaign_evolved_map::skeletal_mesh::Influence;
    let (source, mut ue, sections) = sample();
    ue[0].name = "UnweightedHelper".into();
    ue[0].translation = [0., 304.8, 0.];
    let streams = Streams {
        indices: vec![0, 1, 2],
        positions: vec![[0.; 3]; 3],
        normals: vec![[0., 0., 1.]; 3],
        uvs: vec![vec![[0.; 2]; 3]],
        bone_weights: vec![
            vec![Influence {
                bone: 0,
                weight: 1.
            }];
            3
        ],
        consumed: 0,
    };
    assert!(
        bridge_used(
            &source,
            &ue,
            &streams,
            &sections,
            TransformOptions::default(),
            Tolerances::default()
        )
        .unwrap_err()
        .contains("rest pose mismatch")
    );
}

#[test]
fn campaign_evolved_unweighted_matched_helper_keeps_source_pose_and_reports_ue_difference() {
    use campaign_evolved_map::skeletal_mesh::Influence;
    let (source, mut ue, sections) = sample();
    ue.push(Bone {
        name: "aimpitch".into(),
        parent: 0,
        rotation: [
            0.,
            0.,
            std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        ],
        translation: [10., 0., 0.],
        scale: [1.; 3],
    });
    let streams = Streams {
        indices: vec![0, 1, 2],
        positions: vec![[0.; 3]; 3],
        normals: vec![[0., 0., 1.]; 3],
        uvs: vec![vec![[0.; 2]; 3]],
        bone_weights: vec![
            vec![Influence {
                bone: 0,
                weight: 1.
            }];
            3
        ],
        consumed: 0,
    };
    let used = bridge_used(
        &source,
        &ue,
        &streams,
        &sections,
        TransformOptions::default(),
        Tolerances::default(),
    )
    .unwrap();
    assert_eq!(used.rig.bones[1].translation, [0.; 3]);
    assert_eq!(used.rig.bones[1].rotation, [0., 0., 0., 1.]);
    assert!(
        used.rig
            .unweighted_pose_differences
            .iter()
            .any(|difference| difference.contains("aimpitch"))
    );
    assert!(used.rig.maximum_rotation_error < Tolerances::default().rotation);
}
