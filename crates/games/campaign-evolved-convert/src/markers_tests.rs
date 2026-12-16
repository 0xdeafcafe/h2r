use super::*;
use campaign_evolved_tags::{Field, Value};
use map::build::FixupKind;

fn field(name: &str, value: Value) -> Field {
    Field {
        name: name.into(),
        ty: String::new(),
        definition: String::new(),
        value,
    }
}
fn label(name: &str) -> Value {
    Value::StringIdText {
        id: 0,
        bytes: name.as_bytes().to_vec(),
    }
}

fn sample() -> Tag {
    Tag {
        group: "skel".into(),
        version: 1,
        root: Struct {
            fields: vec![
                field(
                    "nodes",
                    Value::Block(vec![Struct {
                        fields: vec![field("name", label("root_m"))],
                    }]),
                ),
                field(
                    "regions",
                    Value::Block(vec![Struct {
                        fields: vec![field("permutations", Value::Block(vec![Struct::default()]))],
                    }]),
                ),
                field(
                    "marker groups",
                    Value::Block(vec![Struct {
                        fields: vec![
                            field("name", label("Primary_Trigger")),
                            field(
                                "markers",
                                Value::Block(vec![Struct {
                                    fields: vec![
                                        field("region index", Value::Integer(-1)),
                                        field("permutation index", Value::Integer(-1)),
                                        field("node index", Value::Integer(0)),
                                        field("flags", Value::Flags(1)),
                                        field("translation", Value::Point3([1., 2., 3.])),
                                        field("rotation", Value::Quaternion([0., 0., 0., 1.])),
                                        field("scale", Value::Real(0.01)),
                                        field("direction", Value::Point3([1., 0., 0.])),
                                    ],
                                }]),
                            ),
                        ],
                    }]),
                ),
            ],
        },
    }
}

fn child(block: &Block, at: u32) -> &Block {
    match &block.fixups.iter().find(|f| f.offset == at).unwrap().kind {
        FixupKind::Block { child, .. } => child,
        _ => panic!("expected a child block"),
    }
}

fn value(block: &Block, at: usize) -> f32 {
    f32::from_le_bytes(block.bytes[at..at + 4].try_into().unwrap())
}
fn report_only() -> Options {
    Options {
        direction: UnsupportedPolicy::ReportOnly,
        scale: UnsupportedPolicy::ReportOnly,
        regions: vec![],
    }
}

#[test]
fn campaign_evolved_source_markers_keep_actual_node_position_quaternion_scale_and_direction() {
    let source = read(&sample()).unwrap();
    let marker = &source.groups[0].instances[0];
    assert_eq!(source.node_names, ["root_m"]);
    assert_eq!(marker.node, Some(0));
    assert_eq!(marker.translation, [1., 2., 3.]);
    assert_eq!(marker.scale, 0.01);
    assert_eq!(marker.flags, 1);
    assert_eq!(marker.direction, [1., 0., 0.]);
    let mut mode = Block::zeroed(0x84);
    let report = install(&mut mode, &source, &["ROOT_M".into()], &report_only()).unwrap();
    assert_eq!(report.instances, 1);
    assert_eq!(report.gaps.len(), 2);
    let instance = child(child(&mode, 0x58), 4);
    assert_eq!(&instance.bytes[..3], &[255, 255, 0]);
    assert_eq!(
        [value(instance, 4), value(instance, 8), value(instance, 12)],
        [1., 2., 3.]
    );
    assert_eq!(
        value(instance, 0x20),
        0.,
        "source .01 is not treated as an established host effect scale"
    );
}

#[test]
fn campaign_evolved_marker_install_refuses_semantic_gaps_and_donor_rig_atomically() {
    let source = read(&sample()).unwrap();
    let mut mode = Block::zeroed(0x84);
    mode.share = Some(3);
    let original = mode.clone();
    assert!(install(&mut mode, &source, &["root_m".into()], &Options::default()).is_err());
    assert_eq!(mode, original);
    assert!(install(&mut mode, &source, &["donor_node".into()], &report_only()).is_err());
    assert_eq!(mode, original);
    let mut source = source;
    source.groups[0].instances[0].flags = 0;
    assert!(
        install(&mut mode, &source, &["root_m".into()], &Options::default())
            .unwrap_err()
            .contains("scale")
    );
    assert_eq!(mode, original);
}

#[test]
fn campaign_evolved_marker_variant_filters_require_actual_canonical_bindings() {
    let mut source = read(&sample()).unwrap();
    source.groups[0].instances[0].region = Some(0);
    source.groups[0].instances[0].permutation = Some(0);
    let mut mode = Block::zeroed(0x84);
    assert!(install(&mut mode, &source, &["root_m".into()], &report_only()).is_err());
    let options = Options {
        regions: vec![RegionBinding {
            source: (0, 0),
            target: (3, 2),
        }],
        ..report_only()
    };
    install(&mut mode, &source, &["root_m".into()], &options).unwrap();
    let instance = child(child(&mode, 0x58), 4);
    assert_eq!(&instance.bytes[..3], &[3, 2, 0]);
}

#[test]
fn campaign_evolved_source_marker_reader_refuses_invalid_flags_nodes_and_transforms() {
    for (field_name, invalid) in [
        ("flags", Value::Flags(2)),
        ("node index", Value::Integer(1)),
        ("scale", Value::Real(f32::NAN)),
        ("rotation", Value::Quaternion([0.; 4])),
    ] {
        let mut source = sample();
        let Value::Block(groups) = &mut source.root.fields[2].value else {
            unreachable!()
        };
        let Value::Block(markers) = &mut groups[0].fields[1].value else {
            unreachable!()
        };
        markers[0]
            .fields
            .iter_mut()
            .find(|f| f.name == field_name)
            .unwrap()
            .value = invalid;
        assert!(read(&source).is_err(), "accepted invalid {field_name}");
    }
}

#[test]
fn campaign_evolved_actual_assault_rifle_markers_supply_source_attachment_positions() {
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
    let tag = campaign_evolved_tags::read_tag(&mut container, "Meteorite/Content/Tags/objects/Weapons/rifle/assault_rifle/assault_rifle-skeleton_model.uasset", &definitions).unwrap();
    let source = read(&tag).unwrap();
    assert!(!source.groups.is_empty());
    let groups: Vec<_> = source
        .groups
        .iter()
        .filter(|g| {
            g.instances
                .iter()
                .all(|i| i.region.is_none() && i.permutation.is_none())
        })
        .cloned()
        .collect();
    assert!(
        !groups.is_empty(),
        "actual weapon has no unrestricted attachment markers"
    );
    let subset = SourceMarkers {
        node_names: source.node_names.clone(),
        groups,
    };
    let mut mode = Block::zeroed(0x84);
    let report = install(&mut mode, &subset, &source.node_names, &report_only()).unwrap();
    assert!(report.instances > 0);
    eprintln!(
        "source AR marker groups={} installed_unrestricted={} instances={} semantic_gaps={}",
        source.groups.len(),
        report.groups,
        report.instances,
        report.gaps.len()
    );
}
