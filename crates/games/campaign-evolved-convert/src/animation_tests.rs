use super::*;
use tags::anim_write::{Transform, flag_set_selected, static_stream_selected};

fn member(data: &[u8]) -> Member<'_> {
    Member {
        group: 0,
        member: 0,
        nodes: 1,
        frames: 3,
        movement_type: 0,
        codec_pack: 0,
        sizes: BTreeMap::from([
            ("default_data".into(), data.len() - 24),
            ("uncompressed_data".into(), 0),
            ("compressed_data".into(), 0),
            ("static_node_flags".into(), 12),
            ("animated_node_flags".into(), 12),
        ]),
        data,
    }
}

fn static_blob() -> Vec<u8> {
    let channels = [vec![0], vec![0], vec![0]];
    let pose = Transform {
        translation: [1., 2., 3.],
        ..Transform::default()
    };
    let mut blob = static_stream_selected(&channels, |_, kind| match kind {
        tags::anim_keys::Kind::Rotation => pose.rotation,
        tags::anim_keys::Kind::Translation => [1., 2., 3., 0.],
        tags::anim_keys::Kind::Scale => [1., 0., 0., 0.],
    });
    blob.extend(flag_set_selected(&channels, 1));
    blob.extend(flag_set_selected(&Default::default(), 1));
    blob
}

#[test]
fn source_node_channels_sample_with_original_values() {
    let blob = static_blob();
    let clip = node_clip(&member(&blob), AnimationType::Base).unwrap();
    assert_eq!(
        clip.sampled.sample_frame(2).unwrap().nodes[0].translation,
        [1., 2., 3.]
    );
    assert!(clip.gaps.is_empty());
}

#[test]
fn extra_source_streams_are_named_instead_of_sampled_as_nodes() {
    let mut blob = static_blob();
    blob.extend([9; 16]);
    let mut source = member(&blob);
    *source.sizes.get_mut("default_data").unwrap() -= 16;
    source.sizes.insert("ik_chain_event_data".into(), 16);
    let clip = node_clip(&source, AnimationType::Base).unwrap();
    assert!(clip.gaps[0].contains("ik_chain_event_data: 16 bytes"));
    assert_eq!(
        clip.sampled.sample_frame(0).unwrap().nodes[0].translation,
        [1., 2., 3.]
    );
}

#[test]
fn unsupported_and_truncated_streams_are_refused() {
    let blob = static_blob();
    let mut source = member(&blob);
    source.sizes.insert("uncompressed_data".into(), 4);
    assert!(
        node_clip(&source, AnimationType::Base)
            .unwrap_err()
            .contains("uncompressed")
    );
    source.sizes.insert("uncompressed_data".into(), 0);
    source.data = &blob[..blob.len() - 1];
    assert!(node_clip(&source, AnimationType::Base).is_err());
}

#[test]
fn frame_markers_map_meanings_and_refuse_invalid_timing() {
    use campaign_evolved_tags::{Field, Value};
    let mut event = Struct {
        fields: vec![
            Field {
                name: "type".into(),
                ty: "short_enum".into(),
                definition: "frame_event_type_new".into(),
                value: Value::Integer(0),
            },
            Field {
                name: "frame".into(),
                ty: "short_integer".into(),
                definition: String::new(),
                value: Value::Integer(2),
            },
            Field {
                name: "frame offset".into(),
                ty: "short_integer".into(),
                definition: String::new(),
                value: Value::Integer(-1),
            },
        ],
    };
    let mut gaps = Vec::new();
    assert_eq!(
        frame_event(&event, 3, "idle", &mut gaps).unwrap(),
        None,
        "source none is not host primary"
    );
    event.fields[0].value = Value::Integer(1);
    assert_eq!(
        frame_event(&event, 3, "idle", &mut gaps).unwrap(),
        Some((0, 1))
    );
    event.fields[0].value = Value::Integer(3);
    assert_eq!(
        frame_event(&event, 3, "idle", &mut gaps).unwrap(),
        None,
        "tertiary has no host meaning"
    );
    assert!(gaps[0].contains("type 3"));
    event.fields[0].value = Value::Integer(2);
    event.fields[2].value = Value::Integer(2);
    assert!(
        frame_event(&event, 3, "idle", &mut gaps)
            .unwrap_err()
            .contains("outside")
    );
}

#[test]
fn action_references_preserve_nulls_and_only_treat_zero_as_self_without_inheritance() {
    use campaign_evolved_tags::{Field, Value};
    let action = |graph, animation| Struct {
        fields: vec![Field {
            name: "animation".into(),
            ty: "struct".into(),
            definition: String::new(),
            value: Value::Struct(Box::new(Struct {
                fields: vec![
                    Field {
                        name: "graph index".into(),
                        ty: "short_integer".into(),
                        definition: String::new(),
                        value: Value::Integer(graph),
                    },
                    Field {
                        name: "animation".into(),
                        ty: "short_integer".into(),
                        definition: String::new(),
                        value: Value::Integer(animation),
                    },
                ],
            })),
        }],
    };
    assert_eq!(action_reference(&action(0, 7), 8, 0).unwrap(), (-1, 7));
    assert_eq!(action_reference(&action(-1, -1), 8, 0).unwrap(), (-1, -1));
    assert_eq!(action_reference(&action(0, -1), 8, 0).unwrap(), (-1, -1));
    assert!(
        action_reference(&action(0, 7), 8, 1)
            .unwrap_err()
            .contains("external graph")
    );
    assert!(
        action_reference(&action(-1, 8), 8, 0)
            .unwrap_err()
            .contains("outside")
    );
    assert!(action_reference(&action(-2, 0), 8, 0).is_err());
}

#[test]
fn resampling_preserves_duration_endpoints_and_bounds_marker_quantization() {
    for source_frames in 1..512 {
        let timeline = Timeline::new(source_frames, 60).unwrap();
        assert!(timeline.frames > 0);
        let duration_error = (timeline.frames as f64 / 30. - source_frames as f64 / 60.).abs();
        assert!(
            duration_error <= 1. / 60. + 1e-12,
            "{source_frames}: {duration_error}"
        );
        assert_eq!(
            timeline.source_frame(timeline.frames - 1),
            (source_frames - 1) as f32
        );
        if timeline.frames > 1 {
            assert_eq!(timeline.source_frame(0), 0.);
        }
        for marker in 0..source_frames {
            let target = timeline.marker(marker);
            assert!(target < timeline.frames);
            let time_error = (target as f64 / 30. - marker as f64 / 60.).abs();
            assert!(
                time_error <= 1. / 60. + 1e-12,
                "{source_frames}/{marker}: {time_error}"
            );
        }
        let native = Timeline::new(source_frames, 30).unwrap();
        assert_eq!(native.frames, source_frames);
        for marker in 0..source_frames {
            assert_eq!(native.marker(marker), marker);
        }
    }
}

#[test]
fn empty_new_codec_is_normalized_only_when_no_channel_is_driven() {
    let mut blob = static_blob();
    let static_size = blob.len() - 24;
    let mut header = vec![0u8; 32];
    header[0] = 9;
    blob.splice(static_size..static_size, header);
    let mut source = member(&blob);
    source.sizes.insert("default_data".into(), static_size);
    source.sizes.insert("compressed_data".into(), 32);
    let clip = node_clip(&source, AnimationType::Base).unwrap();
    assert_eq!(
        clip.sampled.sample_frame(2).unwrap().nodes[0].translation,
        [1., 2., 3.]
    );
    assert!(clip.gaps.iter().any(|g| g.contains("empty source codec-9")));
    blob[static_size + 1] = 1;
    let mut source = member(&blob);
    source.sizes.insert("default_data".into(), static_size);
    source.sizes.insert("compressed_data".into(), 32);
    assert!(node_clip(&source, AnimationType::Base).is_err());
}

#[test]
fn curve_primary_uses_the_matching_original_full_frame_encoding() {
    let original = static_blob();
    let static_size = original.len() - 24;
    let channels = [vec![], vec![0], vec![]];
    let mut uncompressed =
        tags::anim_write::animated_stream_selected(3, &channels, false, |_, _, frame| {
            [frame as f32, 2., 3., 0.]
        });
    uncompressed[0] = 2; // Float translations share this layout in codecs 2/3.
    let mut primary = vec![0u8; 32];
    primary[..4].copy_from_slice(&[9, 0, 1, 0]);
    let mut blob = original[..static_size].to_vec();
    blob.extend(primary);
    blob.extend(&original[static_size..static_size + 12]);
    blob.extend(flag_set_selected(&channels, 1));
    let fallback_at = blob.len();
    blob.extend(&uncompressed);
    let mut source = member(&blob);
    source.codec_pack = 6;
    source.sizes.extend([
        ("default_data".into(), static_size),
        ("compressed_data".into(), 32),
        ("uncompressed_data".into(), uncompressed.len()),
        ("movement_data".into(), 0),
        ("pill_offset_data".into(), 0),
    ]);
    let clip = node_clip(&source, AnimationType::Base).unwrap();
    assert_eq!(
        clip.sampled.sample_frame(2).unwrap().nodes[0].translation,
        [2., 2., 3.]
    );
    assert!(
        clip.gaps
            .iter()
            .any(|g| g.contains("supplied uncompressed codec-2"))
    );
    blob[fallback_at + 2] = 0;
    let mut wrong = member(&blob);
    wrong.codec_pack = 6;
    wrong.sizes.extend([
        ("default_data".into(), static_size),
        ("compressed_data".into(), 32),
        ("uncompressed_data".into(), uncompressed.len()),
        ("movement_data".into(), 0),
        ("pill_offset_data".into(), 0),
    ]);
    assert!(
        node_clip(&wrong, AnimationType::Base)
            .unwrap_err()
            .contains("matching channel counts")
    );
}

#[test]
fn named_graph_clip_resolves_its_source_member_and_refuses_missing_members() {
    use campaign_evolved_tags::{Field, Value};
    let structure = |fields: Vec<(&str, Value)>| Struct {
        fields: fields
            .into_iter()
            .map(|(name, value)| Field {
                name: name.into(),
                ty: String::new(),
                definition: String::new(),
                value,
            })
            .collect(),
    };
    let blob = static_blob();
    let source = member(&blob);
    let size_fields = Struct {
        fields: source
            .sizes
            .iter()
            .map(|(name, &value)| Field {
                name: name.clone(),
                ty: "long_integer".into(),
                definition: String::new(),
                value: Value::Integer(value as i64),
            })
            .collect(),
    };
    let resource = structure(vec![
        ("node count", Value::Integer(1)),
        ("frame count", Value::Integer(3)),
        ("movement_data_type", Value::Integer(0)),
        ("data sizes", Value::Struct(Box::new(size_fields))),
        ("animation_data", Value::Data(blob)),
    ]);
    let shared = structure(vec![
        ("resource_group", Value::Integer(0)),
        ("resource_group_member", Value::Integer(0)),
        ("node count", Value::Integer(1)),
        ("frame count", Value::Integer(3)),
        ("animation type", Value::Integer(1)),
    ]);
    let animation = structure(vec![
        (
            "name",
            Value::StringIdText {
                id: 0,
                bytes: b"first_person:idle".to_vec(),
            },
        ),
        ("shared animation data", Value::Block(vec![shared])),
        ("loop frame index", Value::Integer(0)),
        ("parent animation", Value::Integer(-1)),
        ("next animation", Value::Integer(-1)),
    ]);
    let mut tag = Tag {
        group: "jmad".into(),
        version: 1,
        root: structure(vec![
            (
                "definitions",
                Value::Struct(Box::new(structure(vec![(
                    "animations",
                    Value::Block(vec![animation]),
                )]))),
            ),
            (
                "tag resource groups",
                Value::Block(vec![structure(vec![(
                    "tag_resource",
                    Value::Struct(Box::new(structure(vec![(
                        "group_members",
                        Value::Block(vec![resource]),
                    )]))),
                )])]),
            ),
        ]),
    };
    let decoded = clips(&tag).unwrap();
    assert_eq!(decoded[0].name, "first_person:idle");
    assert_eq!(
        decoded[0].clip.sampled.sample_frame(2).unwrap().nodes[0].translation,
        [1., 2., 3.]
    );
    let node = structure(vec![
        (
            "name",
            Value::StringIdText {
                id: 0,
                bytes: b"root".to_vec(),
            },
        ),
        ("next sibling node index", Value::Integer(-1)),
        ("first child node index", Value::Integer(-1)),
        ("parent node index", Value::Integer(-1)),
        ("model flags", Value::Flags(1)),
        ("base vector", Value::Point3([0.; 3])),
        ("vector range", Value::Real(0.)),
    ]);
    if let Value::Struct(definitions) = &mut tag.root.fields[0].value {
        definitions.fields.push(Field {
            name: "skeleton nodes".into(),
            ty: String::new(),
            definition: String::new(),
            value: Value::Block(vec![node]),
        });
        if let Value::Block(animations) = &mut definitions.fields[0].value {
            animations[0].fields.extend(
                structure(vec![
                    ("weight", Value::Real(1.)),
                    ("user flags", Value::Flags(0)),
                ])
                .fields,
            );
        }
    }
    let label = || Value::StringIdText {
        id: 0,
        bytes: Vec::new(),
    };
    let reference = structure(vec![
        ("graph index", Value::Integer(-1)),
        ("animation", Value::Integer(0)),
    ]);
    let action = structure(vec![
        (
            "label",
            Value::StringIdText {
                id: 0,
                bytes: b"idle".to_vec(),
            },
        ),
        ("animation", Value::Struct(Box::new(reference.clone()))),
    ]);
    let transition = structure(vec![
        (
            "state name",
            Value::StringIdText {
                id: 0,
                bytes: b"idle".to_vec(),
            },
        ),
        (
            "destinations",
            Value::Block(vec![structure(vec![
                (
                    "mode name",
                    Value::StringIdText {
                        id: 0,
                        bytes: b"first_person".to_vec(),
                    },
                ),
                (
                    "state name",
                    Value::StringIdText {
                        id: 0,
                        bytes: b"idle".to_vec(),
                    },
                ),
                ("animation", Value::Struct(Box::new(reference))),
            ])]),
        ),
    ]);
    let set = structure(vec![
        ("actions", Value::Block(vec![action])),
        ("overlay animations", Value::Block(Vec::new())),
        ("death and damage", Value::Block(Vec::new())),
        ("transitions", Value::Block(vec![transition])),
    ]);
    let weapon = structure(vec![("label", label()), ("sets", Value::Block(vec![set]))]);
    let class = structure(vec![
        ("label", label()),
        ("weapon type", Value::Block(vec![weapon])),
    ]);
    let mode = structure(vec![
        (
            "label",
            Value::StringIdText {
                id: 0,
                bytes: b"first_person".to_vec(),
            },
        ),
        ("weapon class", Value::Block(vec![class])),
    ]);
    tag.root.fields.push(Field {
        name: "content".into(),
        ty: String::new(),
        definition: String::new(),
        value: Value::Struct(Box::new(structure(vec![(
            "modes",
            Value::Block(vec![mode]),
        )]))),
    });
    let written = write(&tag, "source", &["root".into()]).unwrap();
    fn transition_block(root: &map::build::Block) -> Option<&map::build::Block> {
        for fixup in &root.fixups {
            if let map::build::FixupKind::Block { count, child } = &fixup.kind {
                if fixup.offset == 0x1c && *count == 1 && child.bytes.len() == 0x14 {
                    return Some(child);
                }
                if let Some(found) = transition_block(child) {
                    return Some(found);
                }
            }
        }
        None
    }
    let transition = transition_block(&written.root).expect("source transition is carried");
    assert_eq!(transition.bytes[0xa..0xc], [255, 255]);
    assert!(transition.fixups.iter().any(|f| f.offset == 0
        && matches!(&f.kind,map::build::FixupKind::StringId(name) if name=="first_person:idle")));
    let destination = transition.fixups.iter().find(|f| f.offset == 0xc).unwrap();
    let map::build::FixupKind::Block { child, .. } = &destination.kind else {
        panic!("transition destination block");
    };
    assert_eq!(child.bytes[0xc..0x14], [0, 0, 255, 255, 255, 255, 0, 0]);
    assert_eq!(written.nodes, ["root"]);
    assert!(!written.raw.is_empty());
    assert!(written.root.fixups.iter().any(
        |f| f.offset == 0x34 && matches!(f.kind, map::build::FixupKind::Block { count: 1, .. })
    ));
    assert!(
        write(&tag, "source", &["wrong_root".into()])
            .err()
            .unwrap()
            .contains("required node \"wrong_root\" is absent")
    );
    if let Value::Struct(definitions) = &mut tag.root.fields[0].value {
        definitions.fields.extend(
            structure(vec![(
                "imported events",
                Value::TagReference(campaign_evolved_tags::TagRef {
                    group: "frms".into(),
                    path: "source/events".into(),
                }),
            )])
            .fields,
        );
    }
    assert!(
        write(&tag, "source", &["root".into()])
            .unwrap()
            .gaps
            .iter()
            .any(|g| g.contains("keyframe timing is unverified"))
    );
    let mut event = structure(vec![
        ("type", Value::Integer(1)),
        ("frame", Value::Integer(0)),
        ("frame offset", Value::Integer(1)),
    ]);
    event.fields[0].definition = "frame_event_type_new".into();
    let mut events = Tag {
        group: "frms".into(),
        version: 1,
        root: structure(vec![(
            "frame events",
            Value::Block(vec![structure(vec![
                (
                    "animation name",
                    Value::StringIdText {
                        id: 0,
                        bytes: b"first_person:idle".to_vec(),
                    },
                ),
                ("animation frame count", Value::Integer(3)),
                ("animation events", Value::Block(vec![event.clone(), event])),
            ])]),
        )]),
    };
    if let Value::Block(rows) = &mut events.root.fields[0].value {
        rows.push(structure(vec![
            (
                "animation name",
                Value::StringIdText {
                    id: 0,
                    bytes: Vec::new(),
                },
            ),
            ("animation frame count", Value::Integer(0)),
            ("animation events", Value::Block(Vec::new())),
        ]));
    }
    let with_events = write_with_events(&tag, "source", &["root".into()], Some(&events)).unwrap();
    assert!(
        with_events
            .gaps
            .iter()
            .any(|g| g.contains("unreachable imported event record"))
    );
    let animations = with_events
        .root
        .fixups
        .iter()
        .find(|f| f.offset == 0x2c)
        .unwrap();
    let map::build::FixupKind::Block { child, .. } = &animations.kind else {
        panic!("animations block");
    };
    let frame_events = child.fixups.iter().find(|f| f.offset == 0x4c).unwrap();
    let map::build::FixupKind::Block { count, child } = &frame_events.kind else {
        panic!("frame events block");
    };
    assert_eq!(
        *count, 1,
        "duplicate legacy/imported frame markers are stored once"
    );
    assert_eq!(
        child.bytes,
        [0, 0, 1, 0],
        "source primary keyframe plus frame offset"
    );
    assert!(
        !with_events
            .gaps
            .iter()
            .any(|g| g.contains("keyframe timing is unverified"))
    );
    tag.root.fields[1].value = Value::Block(Vec::new());
    assert!(
        clips(&tag)
            .unwrap_err()
            .contains("resource member 0/0 is absent")
    );
}

#[test]
fn animation_source_census() {
    let (Some(paks), Some(definitions)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };
    let defs =
        campaign_evolved_tags::Definitions::load_dir(std::path::Path::new(&definitions)).unwrap();
    let mut container = campaign_evolved_map::Container::open(
        &std::path::Path::new(&paks).join("pakchunk0-Windows.utoc"),
    )
    .unwrap();
    let suffix = "objects/characters/spartans_fp/weapons/rifle/assault_rifle/spartans_fp_assault_rifle-model_animation_graph.uasset";
    let name = container
        .packages()
        .iter()
        .find(|p| p.name.to_ascii_lowercase().ends_with(suffix))
        .unwrap()
        .name
        .clone();
    let graph = campaign_evolved_tags::read_tag(&mut container, &name, &defs).unwrap();
    let members = members(&graph).unwrap();
    let mut decoded = 0;
    for member in &members {
        eprintln!(
            "member {}/{}: {} nodes {} frames {:?}; prefix {:02x?}",
            member.group,
            member.member,
            member.nodes,
            member.frames,
            member.sizes,
            &member.data[..member.data.len().min(32)]
        );
        match node_clip(member, AnimationType::Base) {
            Ok(clip) => {
                decoded += 1;
                eprintln!("sampled {:?}; gaps {:?}", clip.sampled.codecs(), clip.gaps);
            }
            Err(error) => eprintln!("REFUSED: {error}"),
        }
    }
    assert!(!members.is_empty());
    assert!(decoded > 0, "no real source member could be sampled");
    let definitions = graph.root.structure("definitions").unwrap();
    let rig = definitions
        .block("skeleton nodes")
        .unwrap()
        .iter()
        .map(|n| n.string_id_text("name").unwrap().to_owned())
        .collect::<Vec<_>>();
    let written = write(&graph, "campaign-evolved/source-fp-animation", &rig);
    if let Some(content) = graph.root.structure("content") {
        for mode in content.block("modes").unwrap_or_default() {
            for class in mode.block("weapon class").unwrap_or_default() {
                for weapon in class.block("weapon type").unwrap_or_default() {
                    eprintln!(
                        "source weapon type fields: {:?}",
                        weapon.fields.iter().map(|f| &f.name).collect::<Vec<_>>()
                    );
                    for set in weapon.block("sets").unwrap_or_default() {
                        eprintln!(
                            "source set fields: {:?}",
                            set.fields.iter().map(|f| &f.name).collect::<Vec<_>>()
                        );
                    }
                }
            }
        }
    }
    let written = written.expect("actual source FP graph must convert completely");
    assert_eq!(written.nodes.len(), 76);
    assert!(!written.raw.is_empty());
    for (offset, minimum) in [(0xc, 76), (0x2c, 1), (0x34, 1)] {
        assert!(
            written.root.fixups.iter().any(|f| f.offset == offset
                && matches!(f.kind,map::build::FixupKind::Block{count,..} if count>=minimum)),
            "canonical graph needs source nodes, animations and modes"
        );
    }
    eprintln!(
        "canonical graph: {} nodes, {} resources, {} gaps",
        written.nodes.len(),
        written.raw.len(),
        written.gaps.len()
    );
}

#[test]
fn installed_selected_object_animation_graphs_write_source_routes() {
    use campaign_evolved_tags::{TagRef, Value};
    use std::sync::Arc;
    let (Some(paks), Some(definitions)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };
    let defs =
        campaign_evolved_tags::Definitions::load_dir(std::path::Path::new(&definitions)).unwrap();
    let mut container = campaign_evolved_map::Container::open(
        &std::path::Path::new(&paks).join("pakchunk0-Windows.utoc"),
    )
    .unwrap();
    let mut cache = BTreeMap::<String, Arc<Tag>>::new();
    fn read(
        container: &mut campaign_evolved_map::Container,
        defs: &campaign_evolved_tags::Definitions,
        cache: &mut BTreeMap<String, Arc<Tag>>,
        reference: &TagRef,
    ) -> Arc<Tag> {
        let class = &defs
            .get(&reference.group)
            .unwrap_or_else(|| panic!("missing class for {}", reference.group))
            .name;
        let suffix =
            format!("{}-{class}.uasset", reference.path.replace('\\', "/")).to_ascii_lowercase();
        if let Some(tag) = cache.get(&suffix) {
            return Arc::clone(tag);
        }
        let package = container
            .packages()
            .iter()
            .find(|p| p.name.to_ascii_lowercase().ends_with(&suffix))
            .unwrap_or_else(|| panic!("missing source {suffix}"))
            .name
            .clone();
        let tag = Arc::new(
            campaign_evolved_tags::read_tag(container, &package, defs)
                .unwrap_or_else(|e| panic!("{package}: {e}")),
        );
        cache.insert(suffix, Arc::clone(&tag));
        tag
    }
    fn references(row: &Struct, group: &str, out: &mut Vec<TagRef>) {
        for field in &row.fields {
            match &field.value {
                Value::TagReference(r) if r.group == group && !r.path.is_empty() => {
                    out.push(r.clone())
                }
                Value::Struct(s) => references(s, group, out),
                Value::Block(items) | Value::Array(items) => {
                    for item in items {
                        references(item, group, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut graphs = BTreeMap::<String, TagRef>::new();
    for (group, path) in [
        ("weap", r"objects\weapons\rifle\assault_rifle\assault_rifle"),
        ("weap", r"objects\weapons\pistol\magnum\magnum"),
        ("weap", r"objects\weapons\rifle\shotgun\shotgun"),
        ("weap", r"objects\weapons\rifle\sniper_rifle\sniper_rifle"),
        ("bipd", r"objects\characters\spartans\spartans"),
    ] {
        let object = read(
            &mut container,
            &defs,
            &mut cache,
            &TagRef {
                group: group.into(),
                path: path.into(),
            },
        );
        let mut models = Vec::new();
        references(&object.root, "hlmt", &mut models);
        assert_eq!(models.len(), 1, "{path}: one source object model");
        let model = read(&mut container, &defs, &mut cache, &models[0]);
        let graph = model
            .root
            .reference("animation")
            .unwrap_or_else(|| panic!("{path}: source model has no animation reference"));
        assert!(
            !graph.path.is_empty(),
            "{path}: source animation graph absent"
        );
        graphs.insert(graph.path.clone(), graph.clone());
        if let Some(interface) = object.root.structure("player interface") {
            for entry in interface.block("first person").unwrap_or_default() {
                // A simulation-only representation with no source render rig
                // is not a request for a first-person visual graph.
                if entry
                    .reference("first person skeleton model")
                    .is_some_and(|r| !r.path.is_empty())
                {
                    let graph = entry
                        .reference("first person animations")
                        .expect("source first-person animations");
                    assert!(!graph.path.is_empty());
                    graphs.insert(graph.path.clone(), graph.clone());
                }
            }
        }
    }
    let mut failures = Vec::new();
    for (_, reference) in graphs {
        let graph = read(&mut container, &defs, &mut cache, &reference);
        let rig = graph
            .root
            .structure("definitions")
            .unwrap()
            .block("skeleton nodes")
            .unwrap()
            .iter()
            .map(|n| n.string_id_text("name").unwrap().to_owned())
            .collect::<Vec<_>>();
        let event_ref = graph
            .root
            .structure("definitions")
            .unwrap()
            .reference("imported events")
            .filter(|r| !r.path.is_empty());
        let events = event_ref.map(|reference| read(&mut container, &defs, &mut cache, reference));
        match write_with_events(
            &graph,
            &format!("campaign-evolved\\{}", reference.path),
            &rig,
            events.as_deref(),
        ) {
            Ok(written) => {
                assert!(
                    !written.raw.is_empty(),
                    "{}: source clips must have raw resources",
                    reference.path
                );
                eprintln!(
                    "{}: {} source nodes, {} resources, {} explicit gaps",
                    reference.path,
                    written.nodes.len(),
                    written.raw.len(),
                    written.gaps.len()
                );
            }
            Err(error) => failures.push(format!("{}: {error}", reference.path)),
        }
    }
    assert!(
        failures.is_empty(),
        "actual selected source animation graphs failed:\n{}",
        failures.join("\n")
    );
}

#[test]
fn lossless_fp_animation_compaction_preserves_every_retained_channel_frame() {
    use h3_convert::animation::{Clip, Stream};
    let stream = Stream {
        codec: 3,
        channels: [vec![0, 1, 2], vec![0, 1, 2], vec![0, 1, 2]],
        values: std::array::from_fn(|kind| {
            (0..3)
                .map(|node| {
                    (0..5)
                        .map(|frame| [kind as f32, node as f32, frame as f32, 1.])
                        .collect()
                })
                .collect()
        }),
    };
    let mut clip = Clip {
        frames: 5,
        nodes: 3,
        static_stream: None,
        animated_stream: Some(stream),
        movement: vec![1, 2, 3, 4],
    };
    let before = clip.clone();
    compact_clip(&mut clip, &[Some(0), None, Some(1)], 2);
    assert_eq!(clip.nodes, 2);
    assert_eq!(clip.frames, before.frames);
    assert_eq!(clip.movement, before.movement);
    for (old, new) in [(0, 0), (2, 1)] {
        for kind in [
            tags::anim_keys::Kind::Rotation,
            tags::anim_keys::Kind::Translation,
            tags::anim_keys::Kind::Scale,
        ] {
            for frame in 0..5 {
                assert_eq!(clip.value(new, kind, frame), before.value(old, kind, frame));
            }
        }
    }
}

#[test]
fn source_semantic_nodes_follow_declared_usage_indices_not_names() {
    use campaign_evolved_tags::{Field, Value};
    fn row(fields: Vec<(&str, Value)>) -> Struct {
        Struct {
            fields: fields
                .into_iter()
                .map(|(name, value)| Field {
                    name: name.into(),
                    ty: String::new(),
                    definition: String::new(),
                    value,
                })
                .collect(),
        }
    }
    let graph = |usage, node| Tag {
        group: "jmad".into(),
        version: 1,
        root: row(vec![(
            "definitions",
            Value::Struct(Box::new(row(vec![
                (
                    "skeleton nodes",
                    Value::Block(vec![row(vec![(
                        "name",
                        Value::StringIdText {
                            id: 0,
                            bytes: b"arbitrary_semantic_bone".to_vec(),
                        },
                    )])]),
                ),
                (
                    "node usage",
                    Value::Block(vec![row(vec![
                        ("usage", Value::Integer(usage)),
                        ("node to use", Value::Integer(node)),
                    ])]),
                ),
            ]))),
        )]),
    };
    assert_eq!(
        semantic_nodes(&graph(5, 0)).unwrap(),
        vec!["arbitrary_semantic_bone"]
    );
    assert!(semantic_nodes(&graph(1, -1)).unwrap().is_empty());
    assert!(semantic_nodes(&graph(1, 1)).is_err());
    assert!(semantic_nodes(&graph(22, 0)).is_err());
}
