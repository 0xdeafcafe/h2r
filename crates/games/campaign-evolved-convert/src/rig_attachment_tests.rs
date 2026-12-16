use super::*;

#[test]
fn campaign_evolved_attachment_prefers_declared_unit_marker_and_refuses_ambiguity() {
    let (_, _, _, mut markers, _, _) = sample();
    let anchor = Anchor::PreferredMarker {
        marker: "ActualMuzzle",
        fallback_node: Some("DeclaredHandle"),
    };
    assert!(matches!(
        resolve_anchor(anchor, &markers).unwrap(),
        Anchor::Marker("ActualMuzzle")
    ));
    let duplicate = markers.groups[0].instances[0].clone();
    markers.groups[0].instances.push(duplicate);
    assert!(resolve_anchor(anchor, &markers).is_err());
    markers.groups.clear();
    assert!(matches!(
        resolve_anchor(anchor, &markers).unwrap(),
        Anchor::Node("DeclaredHandle")
    ));
    assert!(
        resolve_anchor(
            Anchor::PreferredMarker {
                marker: "Missing",
                fallback_node: None
            },
            &markers
        )
        .is_err()
    );
}

#[test]
fn campaign_evolved_attachment_declared_direction_uses_rotated_parent_and_projected_up() {
    let mut parent = bone("Parent", -1, [12., -3., 9.]);
    let s = std::f32::consts::FRAC_1_SQRT_2;
    parent.rotation = [0., 0., s, s];
    let bones = world(&[parent]).unwrap();
    let mut source = marker(0, [2., 3., 4.]);
    source.flags = 1;
    source.direction = [1., 2., 0.];
    source.rotation = [s, 0., 0., s];
    let options = Options {
        marker_semantics: UnsupportedPolicy::ReportOnly,
        ..options()
    };
    let raw = source.clone();
    let mut gaps = vec![];
    let frame =
        attachment_marker_world(&source, &bones, options, "SourceSocket", &mut gaps).unwrap();
    let forward = direction(frame.rotation, [1., 0., 0.]).unwrap();
    let expected = unit([-2., 1., 0.]).unwrap();
    for i in 0..3 {
        assert!((forward[i] - expected[i]).abs() < 1e-5);
    }
    let up = direction(frame.rotation, [0., 0., 1.]).unwrap();
    assert!(dot(up, expected).abs() < 1e-5);
    assert!((dot(up, up) - 1.).abs() < 1e-5);
    for (actual, expected) in frame.translation.into_iter().zip([9., -1., 13.]) {
        assert!((actual - expected).abs() < 1e-5);
    }
    assert_eq!(source, raw);
    assert!(
        gaps.iter()
            .any(|gap| gap.contains("quaternion-projected up"))
    );
    source.direction = [0.; 3];
    assert!(attachment_marker_world(&source, &bones, options, "SourceSocket", &mut gaps).is_err());
    source.direction = [0., -1., 0.]; // Parallel to this marker's quaternion up.
    assert!(attachment_marker_world(&source, &bones, options, "SourceSocket", &mut gaps).is_err());
}

fn bone(name: &str, parent: i32, translation: [f32; 3]) -> Bone {
    Bone {
        name: name.into(),
        parent,
        translation,
        rotation: [0., 0., 0., 1.],
        scale: [1.; 3],
    }
}
fn marker(node: u8, translation: [f32; 3]) -> Marker {
    Marker {
        region: None,
        permutation: None,
        node: Some(node),
        flags: 0,
        translation,
        rotation: [0., 0., 0., 1.],
        scale: 1.,
        direction: [1., 0., 0.],
    }
}

fn sample() -> (
    Streams,
    Vec<Section>,
    Vec<Bone>,
    SourceMarkers,
    Vec<Bone>,
    SourceMarkers,
) {
    let streams = Streams {
        indices: vec![0, 1, 2],
        positions: vec![[10., 0., 0.], [11., 0., 0.], [10., 1., 0.]],
        normals: vec![[1., 0., 0.]; 3],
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
        material: 2,
        first_index: 0,
        index_count: 3,
        first_vertex: 0,
        vertex_count: 3,
        bone_map: vec![1],
    }];
    let weapon = vec![
        bone("DeclaredHandle", -1, [10., 0., 0.]),
        bone("MechanicalPart", 0, [0., 2., 0.]),
    ];
    let weapon_markers = SourceMarkers {
        node_names: weapon.iter().map(|b| b.name.clone()).collect(),
        groups: vec![Group {
            name: "ActualMuzzle".into(),
            instances: vec![marker(1, [5., 0., 0.])],
        }],
    };
    let arm = vec![
        bone("ArmRoot", -1, [100., 0., 0.]),
        bone("ActualHand", 0, [0., 20., 0.]),
    ];
    let arm_markers = SourceMarkers {
        node_names: arm.iter().map(|b| b.name.clone()).collect(),
        groups: vec![Group {
            name: "DeclaredSocket".into(),
            instances: vec![marker(1, [1., 0., 0.])],
        }],
    };
    (streams, sections, weapon, weapon_markers, arm, arm_markers)
}

fn options() -> Options {
    Options {
        transform: TransformOptions {
            centimetres_per_unit: 1.,
            reflect_y: false,
        },
        policy: Policy::FrozenMechanicalPose,
        marker_semantics: UnsupportedPolicy::Refuse,
    }
}

#[test]
fn campaign_evolved_rest_weapon_attaches_actual_geometry_and_muzzle_to_proven_source_socket() {
    let (streams, sections, weapon, weapon_markers, arm, arm_markers) = sample();
    let result = attach(
        &streams,
        &sections,
        &weapon,
        &weapon_markers,
        Anchor::Node("DeclaredHandle"),
        &arm,
        &arm_markers,
        "DeclaredSocket",
        options(),
    )
    .unwrap();
    assert_eq!(
        result.streams.positions,
        [[101., 20., 0.], [102., 20., 0.], [101., 21., 0.]]
    );
    assert_eq!(result.streams.indices, streams.indices);
    assert_eq!(result.streams.uvs, streams.uvs);
    assert_eq!(result.sections[0].material, 2);
    assert_eq!(result.sections[0].bone_map, [1]);
    assert!(result.streams.bone_weights.iter().all(|weights| weights
        == &[Influence {
            bone: 0,
            weight: 1.
        }]));
    assert_eq!(result.weapon_markers.node_names, arm_markers.node_names);
    let muzzle = &result.weapon_markers.groups[0].instances[0];
    assert_eq!(muzzle.node, Some(1));
    assert_eq!(muzzle.translation, [6., 2., 0.]);
    assert_eq!(result.report.frozen_mechanical_bones, ["MechanicalPart"]);
    assert!(
        result
            .report
            .gaps
            .iter()
            .any(|gap| gap.contains("mechanical"))
    );
    assert_eq!(
        streams.positions[0],
        [10., 0., 0.],
        "actual source input remains unmodified"
    );
}

#[test]
fn campaign_evolved_attachment_uses_source_marker_rotation_not_an_ordinal_rig_alias() {
    let (streams, sections, weapon, weapon_markers, arm, mut arm_markers) = sample();
    arm_markers.groups[0].instances[0].rotation = [
        0.,
        0.,
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    let result = attach(
        &streams,
        &sections,
        &weapon,
        &weapon_markers,
        Anchor::Node("DeclaredHandle"),
        &arm,
        &arm_markers,
        "DeclaredSocket",
        options(),
    )
    .unwrap();
    for (a, b) in result.streams.positions[1].into_iter().zip([101., 21., 0.]) {
        assert!((a - b).abs() < 1e-4);
    }
    for (a, b) in result.streams.normals[0].into_iter().zip([0., 1., 0.]) {
        assert!((a - b).abs() < 1e-5);
    }
}

#[test]
fn campaign_evolved_rigid_attachment_requires_explicit_owed_policy_and_real_anchors() {
    let (streams, sections, weapon, weapon_markers, arm, arm_markers) = sample();
    let refused = Options {
        policy: Policy::Refuse,
        ..options()
    };
    assert!(
        attach(
            &streams,
            &sections,
            &weapon,
            &weapon_markers,
            Anchor::Node("DeclaredHandle"),
            &arm,
            &arm_markers,
            "DeclaredSocket",
            refused
        )
        .is_err()
    );
    assert!(
        attach(
            &streams,
            &sections,
            &weapon,
            &weapon_markers,
            Anchor::Node("missing"),
            &arm,
            &arm_markers,
            "DeclaredSocket",
            options()
        )
        .is_err()
    );
    assert!(
        attach(
            &streams,
            &sections,
            &weapon,
            &weapon_markers,
            Anchor::Node("DeclaredHandle"),
            &arm,
            &arm_markers,
            "missing",
            options()
        )
        .is_err()
    );
}

#[test]
fn campaign_evolved_attachment_keeps_source_scale_semantics_an_explicit_gap() {
    let (streams, sections, weapon, weapon_markers, arm, mut arm_markers) = sample();
    arm_markers.groups[0].instances[0].scale = 0.01;
    assert!(
        attach(
            &streams,
            &sections,
            &weapon,
            &weapon_markers,
            Anchor::Node("DeclaredHandle"),
            &arm,
            &arm_markers,
            "DeclaredSocket",
            options()
        )
        .is_err()
    );
    let result = attach(
        &streams,
        &sections,
        &weapon,
        &weapon_markers,
        Anchor::Node("DeclaredHandle"),
        &arm,
        &arm_markers,
        "DeclaredSocket",
        Options {
            marker_semantics: UnsupportedPolicy::ReportOnly,
            ..options()
        },
    )
    .unwrap();
    assert_eq!(result.streams.positions[0], [101., 20., 0.]);
    assert!(
        result
            .report
            .gaps
            .iter()
            .any(|gap| gap.contains("scale 0.01"))
    );
}
