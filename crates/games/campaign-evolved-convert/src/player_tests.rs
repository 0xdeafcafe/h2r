use super::*;
use campaign_evolved_tags::{Field, Value};

fn field(name: &str, value: Value) -> Field {
    Field {
        name: name.into(),
        ty: String::new(),
        definition: String::new(),
        value,
    }
}

fn record(fields: Vec<Field>) -> Value {
    Value::Struct(Box::new(Struct { fields }))
}

fn source(fields: Vec<Field>) -> Tag {
    Tag {
        group: "bipd".into(),
        version: 1,
        root: Struct { fields },
    }
}

fn number(block: &Block, offset: usize) -> f32 {
    f32::from_le_bytes(block.bytes[offset..offset + 4].try_into().unwrap())
}

#[test]
fn source_default_aim_and_look_rates_keep_host_control() {
    let mut donor = Block::zeroed(0x314);
    for offset in [0x144, 0x148, 0x150, 0x154] {
        donor.put_f32(offset, 3.0);
    }
    let tag = source(vec![
        field("jump velocity", Value::Real(2.3)),
        field(
            "unit",
            record(
                [
                    "aiming velocity maximum",
                    "aiming acceleration maximum",
                    "looking velocity maximum",
                    "looking acceleration maximum",
                ]
                .into_iter()
                .map(|name| field(name, Value::Real(0.0)))
                .collect(),
            ),
        ),
    ]);
    let converted = player(&tag, &donor).unwrap();
    for offset in [0x144, 0x148, 0x150, 0x154] {
        assert_eq!(number(&converted.block, offset), 3.0);
    }
    assert_eq!(converted.applied, ["jump velocity"]);
    assert!(
        converted
            .gaps
            .iter()
            .any(|gap| gap.contains("unit.looking velocity maximum"))
    );
}

#[test]
fn default_source_pitch_preserves_the_donors_look_range() {
    let mut donor = Block::zeroed(0x314);
    donor.put_f32(0xe0, -1.3).put_f32(0xe4, 1.2);
    let tag = source(vec![
        field("jump velocity", Value::Real(2.3)),
        field(
            "unit",
            record(vec![field(
                "unit camera",
                record(vec![field("pitch range", Value::Bounds([0.0, 0.0]))]),
            )]),
        ),
    ]);
    let converted = player(&tag, &donor).unwrap();
    assert_eq!(number(&converted.block, 0xe0), -1.3);
    assert_eq!(number(&converted.block, 0xe4), 1.2);
    assert!(
        converted
            .gaps
            .iter()
            .any(|gap| gap.contains("unit.unit camera.pitch range"))
    );
}

#[test]
fn source_camera_and_jump_keep_the_donor_body_graph_and_relocations() {
    let mut donor = Block::zeroed(0x314);
    donor.put_f32(0x268, 2.0).put_f32(0x270, 0.3);
    donor.tag_ref(0x34, map::TagId(0x1234));
    donor.block(0x28c, 1, Block::zeroed(0x50));
    donor.share = Some(7);
    let original = donor.clone();
    let tag = source(vec![
        field("standing camera height", Value::Real(1.7)),
        field("crouching camera height", Value::Real(1.1)),
        field("jump velocity", Value::Real(4.5)),
        field(
            "physics",
            record(vec![field("height standing", Value::Real(3.0))]),
        ),
    ]);
    let converted = player(&tag, &donor).unwrap();
    assert_eq!(number(&converted.block, 0x218), 1.7);
    assert_eq!(number(&converted.block, 0x21c), 1.1);
    assert_eq!(number(&converted.block, 0x1f8), 4.5);
    assert_eq!(number(&converted.block, 0x268), 2.0);
    assert_eq!(number(&converted.block, 0x270), 0.3);
    assert_eq!(converted.block.fixups, donor.fixups);
    assert_eq!(converted.block.share, None);
    assert_eq!(donor, original);
    assert!(
        converted
            .gaps
            .iter()
            .any(|gap| gap.contains("physics.height standing"))
    );
    assert!(
        converted
            .routes
            .iter()
            .any(|route| route.facet == "unit.animation")
    );
}

#[test]
fn radians_and_slope_runtime_terms_are_consistent() {
    let angle = std::f32::consts::FRAC_PI_4;
    let tag = source(vec![
        field("stationary turning threshold", Value::Real(angle)),
        field(
            "physics",
            record(vec![field(
                "ground physics",
                record(vec![
                    field("maximum slope angle", Value::Real(angle)),
                    field("downhill falloff angle", Value::Real(angle)),
                    field("uphill cutoff angle", Value::Real(angle)),
                ]),
            )]),
        ),
    ]);
    let converted = player(&tag, &Block::zeroed(0x314)).unwrap();
    assert_eq!(number(&converted.block, 0x1f4), angle);
    assert_eq!(number(&converted.block, 0x24c), angle.cos());
    assert_eq!(number(&converted.block, 0x2b8), angle.cos());
    assert_eq!(number(&converted.block, 0x2bc), -angle.sin());
    assert_eq!(number(&converted.block, 0x2c8), angle.sin());
}

#[test]
fn zero_fov_override_keeps_global_donor_fov_and_reports_it() {
    let mut donor = Block::zeroed(0x314);
    donor.put_f32(0xcc, 1.2);
    let tag = source(vec![
        field("jump velocity", Value::Real(4.0)),
        field(
            "unit",
            record(vec![field(
                "unit camera",
                record(vec![
                    field("override fov", Value::Real(0.0)),
                    field("pitch range", Value::Bounds([-1.0, 1.0])),
                ]),
            )]),
        ),
    ]);
    let converted = player(&tag, &donor).unwrap();
    assert_eq!(number(&converted.block, 0xcc), 1.2);
    assert_eq!(number(&converted.block, 0xe0), -1.0);
    assert_eq!(number(&converted.block, 0xe4), 1.0);
    assert!(
        converted
            .gaps
            .iter()
            .any(|gap| gap.contains("unit.unit camera.override fov"))
    );
}

#[test]
fn invalid_source_never_returns_a_partially_filled_body() {
    let donor = Block::zeroed(0x314);
    for bad in [
        Value::Real(f32::NAN),
        Value::Real(f32::INFINITY),
        Value::Integer(3),
    ] {
        let tag = source(vec![field("jump velocity", bad)]);
        assert!(player(&tag, &donor).is_err());
    }
    let mut tag = source(vec![field("jump velocity", Value::Real(4.0))]);
    tag.group = "vehi".into();
    assert!(player(&tag, &donor).unwrap_err().contains("bipd"));
    tag.group = "bipd".into();
    assert!(player(&tag, &Block::zeroed(8)).is_err());
    assert!(player(&source(vec![]), &donor).is_err());
}

#[test]
fn source_transition_function_is_not_replaced_by_an_unverified_reciprocal() {
    let mut donor = Block::zeroed(0x314);
    donor.put_f32(0x220, 0.5).put_f32(0x250, 2.0);
    let tag = source(vec![
        field("jump velocity", Value::Real(4.0)),
        field("crouch transition time", Value::Real(0.25)),
        field("runtime crouch transition velocity", Value::Real(100.0)),
    ]);
    let converted = player(&tag, &donor).unwrap();
    assert_eq!(number(&converted.block, 0x220), 0.5);
    assert_eq!(number(&converted.block, 0x250), 2.0);
    assert!(
        converted
            .gaps
            .iter()
            .any(|gap| gap.contains("crouch transition time"))
    );
}

fn named(value: &str) -> Value {
    Value::StringIdText {
        id: 0,
        bytes: value.as_bytes().to_vec(),
    }
}

fn identity_source(with_pelvis: bool) -> (Tag, Tag, Vec<String>) {
    let names = [
        "base",
        "root_m",
        "Head_M",
        if with_pelvis { "Pelvis_M" } else { "unused" },
        "hand_r",
        "hand_l",
    ]
    .map(str::to_owned)
    .to_vec();
    let marker = |name: &str, node| Struct {
        fields: vec![
            field("name", named(name)),
            field(
                "markers",
                Value::Block(vec![Struct {
                    fields: vec![
                        field("region index", Value::Integer(-1)),
                        field("permutation index", Value::Integer(-1)),
                        field("node index", Value::Integer(node)),
                        field("flags", Value::Flags(0)),
                        field("translation", Value::Point3([0.; 3])),
                        field("rotation", Value::Quaternion([0., 0., 0., 1.])),
                        field("scale", Value::Real(1.)),
                        field("direction", Value::Point3([0.; 3])),
                    ],
                }]),
            ),
        ],
    };
    let skeleton = Tag {
        group: "skel".into(),
        version: 1,
        root: Struct {
            fields: vec![
                field(
                    "nodes",
                    Value::Block(
                        names
                            .iter()
                            .map(|name| Struct {
                                fields: vec![field("name", named(name))],
                            })
                            .collect(),
                    ),
                ),
                field("regions", Value::Block(vec![])),
                field(
                    "marker groups",
                    Value::Block(vec![
                        marker("head", 2),
                        marker("primary_weapon", 4),
                        marker("secondary_weapon", 5),
                        marker("left_foot", 1),
                    ]),
                ),
            ],
        },
    };
    let biped = source(vec![
        field("runtime physics control node index", Value::Integer(0)),
        field("runtime pelvis node index", Value::Integer(0)),
        field("runtime head node index", Value::Integer(0)),
        field(
            "unit",
            record(vec![
                field(
                    "unit camera",
                    record(vec![field("camera marker name", named(""))]),
                ),
                field("right_hand_node", named("primary_weapon")),
                field("left_hand_node", named("secondary_weapon")),
                field(
                    "additional nodes",
                    record(vec![
                        field("preferred_gun_node", named("right_hand_spartan")),
                        field("preferred_grenade_marker", named("grenade")),
                    ]),
                ),
            ]),
        ),
        field(
            "contact points",
            Value::Block(vec![Struct {
                fields: vec![field("marker name", named("left_foot"))],
            }]),
        ),
    ]);
    (biped, skeleton, names)
}

fn cache(block: &Block, at: usize) -> i16 {
    i16::from_le_bytes(block.bytes[at..at + 2].try_into().unwrap())
}

#[test]
fn campaign_evolved_player_source_rig_rebuilds_cached_indices_and_source_attachment_names() {
    use map::build::FixupKind;
    let (biped, skeleton, names) = identity_source(true);
    let mut canonical = Block::zeroed(0x314);
    canonical
        .put_u16(0x248, 77)
        .put_u16(0x254, 88)
        .put_u16(0x256, 99);
    canonical.put_u32(0x1f0, (1 << 4) | (1 << 11) | 2);
    canonical.string_id(0xd4, "donor_camera");
    canonical.string_id(0xd8, "invalid_submerged_marker");
    canonical.block(0x94, 1, Block::zeroed(0x18));
    canonical.block(0x28c, 1, Block::zeroed(0x50));
    let result = source_rig_identity(&biped, &canonical, &skeleton, &names).unwrap();
    assert_eq!(
        [
            cache(&result.block, 0x248),
            cache(&result.block, 0x254),
            cache(&result.block, 0x256)
        ],
        [3, 3, 2]
    );
    let string = |offset| {
        result.block.fixups.iter().find_map(|f| {
            if f.offset == offset {
                match &f.kind {
                    FixupKind::StringId(value) => Some(value.as_str()),
                    _ => None,
                }
            } else {
                None
            }
        })
    };
    assert_eq!(string(0xd4), Some("head"));
    assert_eq!(string(0x158), Some("primary_weapon"));
    assert_eq!(string(0x15c), Some("secondary_weapon"));
    assert_eq!(string(0x160), Some("right_hand_spartan"));
    assert!(!result.block.fixups.iter().any(|f| f.offset == 0xd8));
    assert_eq!(&result.block.bytes[0xd8..0xdc], &0_u32.to_le_bytes());
    assert!(!result.block.fixups.iter().any(|f| f.offset == 0x94));
    assert_eq!(&result.block.bytes[0x1f0..0x1f4], &2_u32.to_le_bytes());
    assert_eq!(
        result.block.fixups.iter().find(|f| f.offset == 0x28c),
        canonical.fixups.iter().find(|f| f.offset == 0x28c),
        "host inline capsule stays explicitly borrowed"
    );
    assert_eq!(cache(&canonical, 0x256), 99, "input is unchanged");
}

#[test]
fn campaign_evolved_player_does_not_guess_root_m_is_a_pelvis_or_reuse_donor_indices() {
    let (biped, skeleton, names) = identity_source(false);
    let result = source_rig_identity(&biped, &Block::zeroed(0x314), &skeleton, &names).unwrap();
    assert_eq!(cache(&result.block, 0x248), -1);
    assert_eq!(cache(&result.block, 0x254), -1);
    assert_eq!(cache(&result.block, 0x256), 2);
    assert!(
        result
            .gaps
            .iter()
            .any(|gap| gap.contains("pelvis node cache cleared"))
    );
    let mut wrong = names.clone();
    wrong.swap(0, 1);
    assert!(source_rig_identity(&biped, &Block::zeroed(0x314), &skeleton, &wrong).is_err());
}

#[test]
fn campaign_evolved_player_graph_declared_roles_prove_root_named_control_and_pelvis() {
    let (biped, skeleton, names) = identity_source(false);
    let mut graph = Tag {
        group: "jmad".into(),
        version: 1,
        root: Struct {
            fields: vec![field(
                "definitions",
                record(vec![
                    field(
                        "skeleton nodes",
                        Value::Block(
                            names
                                .iter()
                                .map(|name| Struct {
                                    fields: vec![field("name", named(name))],
                                })
                                .collect(),
                        ),
                    ),
                    field(
                        "node usage",
                        Value::Block(
                            [0, 8]
                                .into_iter()
                                .map(|usage| Struct {
                                    fields: vec![
                                        field("usage", Value::Integer(usage)),
                                        field("node to use", Value::Integer(1)),
                                    ],
                                })
                                .collect(),
                        ),
                    ),
                ]),
            )],
        },
    };
    let result =
        source_rig_identity_with_graph(&biped, &Block::zeroed(0x314), &skeleton, &names, &graph)
            .unwrap();
    assert_eq!(cache(&result.block, 0x248), 1);
    assert_eq!(cache(&result.block, 0x254), 1);
    assert!(
        result
            .applied
            .iter()
            .any(|field| field.contains("declared source graph usage") && field.contains("root_m"))
    );
    let Value::Struct(definitions) = &mut graph.root.fields[0].value else {
        unreachable!()
    };
    let Value::Block(nodes) = &mut definitions.fields[0].value else {
        unreachable!()
    };
    nodes.swap(0, 1);
    assert!(
        source_rig_identity_with_graph(&biped, &Block::zeroed(0x314), &skeleton, &names, &graph)
            .is_err()
    );
}

#[test]
fn campaign_evolved_actual_player_source_rig_identity_uses_its_own_markers_and_head() {
    let (Some(paks), Some(defs)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };
    let mut container = campaign_evolved_map::Container::open(
        &std::path::PathBuf::from(paks).join("pakchunk0-Windows.utoc"),
    )
    .unwrap();
    let definitions =
        campaign_evolved_tags::Definitions::load_dir(&std::path::PathBuf::from(defs)).unwrap();
    let skeleton = campaign_evolved_tags::read_tag(
        &mut container,
        "Meteorite/Content/Tags/objects/Characters/spartans/spartans-skeleton_model.uasset",
        &definitions,
    )
    .unwrap();
    let biped = campaign_evolved_tags::read_tag(
        &mut container,
        "Meteorite/Content/Tags/objects/Characters/spartans/spartans-biped.uasset",
        &definitions,
    )
    .unwrap();
    let names = skeleton
        .root
        .block("nodes")
        .unwrap()
        .iter()
        .map(|node| node.string_id_text("name").unwrap().to_owned())
        .collect::<Vec<_>>();
    let result = source_rig_identity(&biped, &Block::zeroed(0x314), &skeleton, &names).unwrap();
    let head = cache(&result.block, 0x256);
    assert!(head >= 0);
    assert_eq!(names[head as usize].to_ascii_lowercase(), "head_m");
    assert!(
        result
            .applied
            .iter()
            .any(|field| field.contains("primary_weapon"))
    );
    eprintln!(
        "actual source player rig caches: physics={} pelvis={} head={} gaps={:?}",
        cache(&result.block, 0x248),
        cache(&result.block, 0x254),
        head,
        result.gaps
    );
}
