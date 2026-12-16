use super::*;
use campaign_evolved_tags::{Field, TagRef};

fn s(fields: &[(&str, Value)]) -> Struct {
    Struct {
        fields: fields
            .iter()
            .map(|(name, value)| Field {
                name: (*name).into(),
                ty: String::new(),
                definition: String::new(),
                value: value.clone(),
            })
            .collect(),
    }
}

fn weapon_source() -> Tag {
    let firing = s(&[
        ("rounds per second", Value::Bounds([12.0, 12.0])),
        ("shots per fire", Value::Bounds([1.0, 1.0])),
        ("acceleration time", Value::Real(0.25)),
        ("deceleration time", Value::Real(0.0)),
    ]);
    Tag { group: "weap".into(), version: 2, root: s(&[
        ("ready time", Value::Real(0.3)),
        ("flags", Value::Flags((1 << 0) | (1 << 8) | (1 << 10))),
        ("magazines", Value::Block(vec![s(&[
            ("rounds loaded maximum", Value::Integer(36)),
            ("rounds total maximum", Value::Integer(252)),
            ("flags", Value::Flags(1)),
        ])])),
        ("new triggers", Value::Block(vec![s(&[
            ("behavior", Value::Integer(0)),
            ("primary barrel", Value::Integer(0)),
            ("secondary barrel", Value::Integer(-1)),
        ])])),
        ("barrels", Value::Block(vec![s(&[
            ("firing", Value::Struct(Box::new(firing))),
            ("magazine", Value::Integer(0)),
            ("flags", Value::Flags((1 << 0) | (1 << 5))),
            ("heat generated per round", Value::Real(0.02)),
            ("projectile", Value::TagReference(TagRef { path: "objects\\weapons\\rifle\\assault_rifle\\projectiles\\assault_rifle_bullet".into(), group: "proj".into() })),
        ])])),
    ]) }
}

fn donor() -> Block {
    let mut b = Block::zeroed(0x31c).shared(1);
    b.tag_ref(0x2b0, map::TagId(0x1234));
    let mut mag = Block::zeroed(0x5c).shared(2);
    mag.put_f32(0x10, 1.5).put_f32(0x18, 0.4);
    b.block(0x2c0, 1, mag);
    b.block(0x2c8, 1, Block::zeroed(0x40));
    let mut barrel = Block::zeroed(0xec);
    barrel.tag_ref(0x8c, map::TagId(0x4321));
    b.block(0x2d0, 1, barrel);
    b
}

fn child(block: &Block, at: u32) -> &Block {
    match &block.fixups.iter().find(|f| f.offset == at).unwrap().kind {
        FixupKind::Block { child, .. } => child,
        _ => panic!("expected block"),
    }
}

fn f32_at(block: &Block, at: usize) -> f32 {
    f32::from_le_bytes(block.bytes[at..at + 4].try_into().unwrap())
}

fn u16_at(block: &Block, at: usize) -> u16 {
    u16::from_le_bytes(block.bytes[at..at + 2].try_into().unwrap())
}

fn sid(text: &str) -> Value {
    Value::StringIdText {
        id: 0,
        bytes: text.as_bytes().to_vec(),
    }
}

fn identity_source() -> Tag {
    Tag {
        group: "weap".into(),
        version: 2,
        root: s(&[
            ("weapon class", sid("rifle")),
            ("weapon name", sid("assault_rifle")),
            ("handle node", sid("gun")),
            ("weapon class unit overrides", Value::Block(Vec::new())),
        ]),
    }
}

fn identity_text(block: &Block, at: u32) -> &str {
    let rows: Vec<_> = block.fixups.iter().filter(|f| f.offset == at).collect();
    assert_eq!(rows.len(), 1, "one relocation per identity field");
    match &rows[0].kind {
        FixupKind::StringId(text) => text,
        _ => panic!("expected string relocation"),
    }
}

#[test]
fn source_weapon_identity_uses_serialized_text_and_keeps_unrelated_bindings() {
    let mut existing = donor();
    existing
        .string_id(0x288, "donor_class")
        .string_id(0x28c, "donor_type");
    existing.put_u16(0x292, 7);
    let fp = Block::zeroed(0x10);
    existing.block(0x2a8, 1, fp);
    let result = source_identity(&identity_source(), &existing).unwrap();
    assert_eq!(identity_text(&result.block, 0x288), "rifle");
    assert_eq!(identity_text(&result.block, 0x28c), "assault_rifle");
    assert!(!result.block.fixups.iter().any(|f| f.offset == 0x284));
    assert_eq!(&result.block.bytes[0x284..0x288], &0_u32.to_le_bytes());
    assert!(result.gaps.iter().any(|gap| gap.contains("handle node \"gun\"")));
    assert_eq!(
        u16_at(&result.block, 0x292),
        7,
        "numeric weapon type is a separate enum"
    );
    assert_eq!(child(&result.block, 0x2a8), child(&existing, 0x2a8));
    assert_eq!(child(&result.block, 0x2c0), child(&existing, 0x2c0));
    assert!(result.copied.iter().any(|name| name == "weapon name"));
    assert!(!result.gaps.iter().any(|gap| gap.contains("source unit label")));
}

#[test]
fn source_weapon_identity_selects_only_the_named_unit_class_override() {
    let mut source = identity_source();
    source
        .root
        .fields
        .iter_mut()
        .find(|f| f.name == "weapon class unit overrides")
        .unwrap()
        .value = Value::Block(vec![
        s(&[
            ("unit label", sid("elite")),
            ("weapon class", sid("alien_rifle")),
        ]),
        s(&[
            ("unit label", sid("spartan")),
            ("weapon class", sid("rifle_ready")),
        ]),
    ]);
    let base = source_identity(&source, &donor()).unwrap();
    assert_eq!(identity_text(&base.block, 0x288), "rifle");
    assert!(
        base.gaps
            .iter()
            .any(|gap| gap.contains("source unit label"))
    );
    let selected = source_identity_for_unit(&source, &donor(), Some("spartan")).unwrap();
    assert_eq!(identity_text(&selected.block, 0x288), "rifle_ready");
    assert!(
        selected
            .copied
            .iter()
            .any(|field| field == "weapon class unit overrides[1].weapon class")
    );
    assert!(!selected.gaps.iter().any(|gap| gap.contains("source unit label")));
}

#[test]
fn source_weapon_marker_and_variant_names_replace_only_equivalent_bindings() {
    let mut source = identity_source();
    source.root.fields.extend(
        s(&[
            (
                "item",
                Value::Struct(Box::new(s(&[(
                    "object",
                    Value::Struct(Box::new(s(&[
                        ("default model variant", sid("twenty_001")),
                        (
                            "attachments",
                            Value::Block(vec![s(&[("marker", sid("muzzle_fx"))])]),
                        ),
                    ]))),
                )]))),
            ),
            (
                "barrels",
                Value::Block(vec![
                    s(&[("optional barrel marker name", sid("muzzle_a"))]),
                    s(&[("optional barrel marker name", sid(""))]),
                ]),
            ),
        ])
        .fields,
    );
    let mut canonical = donor();
    canonical.string_id(0x30, "donor_variant");
    let barrel = canonical
        .fixups
        .iter_mut()
        .find(|f| f.offset == 0x2d0)
        .unwrap();
    let mut barrels = Block::zeroed(0xec * 2);
    barrels.put_f32(4, 17.).put_f32(0xec + 4, 29.);
    barrels
        .string_id(0x30, "old_a")
        .string_id(0xec + 0x30, "old_b");
    barrel.kind = FixupKind::Block {
        count: 2,
        child: barrels,
    };
    let output = source_identity(&source, &canonical).unwrap();
    assert_eq!(identity_text(&output.block, 0x30), "twenty_001");
    let barrels = child(&output.block, 0x2d0);
    assert_eq!(identity_text(barrels, 0x30), "muzzle_a");
    assert_eq!(identity_text(barrels, 0xec + 0x30), "");
    assert_eq!(f32_at(barrels, 4), 17.);
    assert_eq!(f32_at(barrels, 0xec + 4), 29.);
    assert!(
        output
            .copied
            .iter()
            .any(|field| field == "barrels[1].optional barrel marker name")
    );
    assert!(
        output
            .gaps
            .iter()
            .any(|gap| gap.contains("attachment/effect dependency conversion"))
    );
}

#[test]
fn source_weapon_marker_topology_is_checked_and_source_only_functions_are_named() {
    let mut source = identity_source();
    source.root.fields.extend(
        s(&[
            ("unit stow anchor name", sid("back_weapon")),
            (
                "barrels",
                Value::Block(vec![s(&[
                    ("optional barrel marker name", sid("primary_trigger")),
                    ("heat generated per round function", sid("heat_rate")),
                    (
                        "firing",
                        Value::Struct(Box::new(s(&[(
                            "rate of fire acceleration",
                            sid("source_fire_rate"),
                        )]))),
                    ),
                ])]),
            ),
        ])
        .fields,
    );
    let output = source_identity(&source, &donor()).unwrap();
    for field in [
        "heat generated per round function",
        "rate of fire acceleration",
        "unit stow anchor name",
    ] {
        assert!(output.gaps.iter().any(|gap| gap.contains(field)), "{field}");
    }
    source
        .root
        .fields
        .iter_mut()
        .find(|f| f.name == "barrels")
        .unwrap()
        .value = Value::Block(Vec::new());
    assert!(
        source_identity(&source, &donor())
            .unwrap_err()
            .contains("source 0 rows differs")
    );
}

#[test]
fn source_weapon_identity_refuses_missing_text_and_preserves_empty_defaults() {
    let mut source = identity_source();
    source
        .root
        .fields
        .iter_mut()
        .find(|f| f.name == "weapon name")
        .unwrap()
        .value = Value::StringId(0);
    assert!(
        source_identity(&source, &donor())
            .unwrap_err()
            .contains("source string-ID text")
    );
    source
        .root
        .fields
        .iter_mut()
        .find(|f| f.name == "weapon name")
        .unwrap()
        .value = sid("");
    assert_eq!(
        identity_text(&source_identity(&source, &donor()).unwrap().block, 0x28c),
        ""
    );
    source
        .root
        .fields
        .iter_mut()
        .find(|f| f.name == "weapon name")
        .unwrap()
        .value = sid("bad\0name");
    assert!(
        source_identity(&source, &donor())
            .unwrap_err()
            .contains("control characters")
    );
}

#[test]
fn installed_selected_weapon_lookup_names_reach_canonical_string_relocations() {
    let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
        return;
    };
    let Some(definitions) = std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS") else {
        return;
    };
    let defs =
        campaign_evolved_tags::Definitions::load_dir(std::path::Path::new(&definitions)).unwrap();
    let mut container = campaign_evolved_map::Container::open(
        &std::path::Path::new(&paks).join("pakchunk0-Windows.utoc"),
    )
    .unwrap();
    for suffix in [
        "objects/weapons/rifle/assault_rifle/assault_rifle-weapon.uasset",
        "objects/weapons/pistol/magnum/magnum-weapon.uasset",
        "objects/weapons/rifle/shotgun/shotgun-weapon.uasset",
        "objects/weapons/rifle/sniper_rifle/sniper_rifle-weapon.uasset",
    ] {
        let package = container
            .packages()
            .iter()
            .find(|p| p.name.to_ascii_lowercase().ends_with(suffix))
            .unwrap()
            .name
            .clone();
        let source = campaign_evolved_tags::read_tag(&mut container, &package, &defs).unwrap();
        let output =
            source_identity(&source, &donor()).unwrap_or_else(|error| panic!("{package}: {error}"));
        assert_eq!(
            identity_text(&output.block, 0x288),
            source.root.string_id_text("weapon class").unwrap()
        );
        assert_eq!(
            identity_text(&output.block, 0x28c),
            source.root.string_id_text("weapon name").unwrap()
        );
    }
}

#[test]
fn rifle_tuning_keeps_donor_links_and_animation_timing() {
    let donor = donor();
    let converted = weapon(&weapon_source(), &donor).unwrap();
    let magazine = child(&converted.block, 0x2c0);
    let barrel = child(&converted.block, 0x2d0);
    assert_eq!(u16_at(magazine, 0xa), 36);
    assert_eq!(u16_at(magazine, 8), 252);
    assert_eq!(f32_at(magazine, 0x10), 1.5);
    assert_eq!(f32_at(magazine, 0x18), 0.4);
    assert_eq!(f32_at(barrel, 4), 12.0);
    assert_eq!(f32_at(barrel, 8), 12.0);
    assert_eq!(f32_at(barrel, 0xd4), 4.0);
    assert_eq!(f32_at(barrel, 0xd8), 1000.0);
    assert_eq!(f32_at(barrel, 0xa4), 0.02);
    assert_eq!(barrel.fixups, child(&donor, 0x2d0).fixups);
    assert_eq!(
        converted.block.fixups.iter().find(|f| f.offset == 0x2b0),
        donor.fixups.iter().find(|f| f.offset == 0x2b0)
    );
    assert!(
        converted
            .gaps
            .iter()
            .any(|g| g.contains("projectile: not converted"))
    );
    assert!(
        converted
            .gaps
            .iter()
            .any(|g| g.contains("flags: unsupported source flags 0x100"))
    );
    assert!(
        converted
            .copied
            .iter()
            .any(|f| f == "barrels[0].firing.rounds per second")
    );
    // Source flag zero is host flag 3; source barrel bits 0/5 are host 1/7.
    assert_eq!(
        u32::from_le_bytes(converted.block.bytes[0x12c..0x130].try_into().unwrap()),
        1 << 3
    );
    assert_eq!(
        u32::from_le_bytes(barrel.bytes[..4].try_into().unwrap()),
        (1 << 1) | (1 << 7)
    );
    assert_eq!(u16_at(child(&converted.block, 0x2c8), 0xa), u16::MAX);
    assert_eq!(f32_at(&donor, 0x13c), 0.0);
    assert_eq!(converted.block.share, None);
    assert_eq!(magazine.share, None);
    assert_eq!(donor.share, Some(1));
}

#[test]
fn differing_barrel_topology_is_refused_before_it_can_borrow_wrong_dependencies() {
    let mut source = weapon_source();
    let Value::Block(rows) = &mut source
        .root
        .fields
        .iter_mut()
        .find(|f| f.name == "barrels")
        .unwrap()
        .value
    else {
        panic!()
    };
    rows.push(rows[0].clone());
    assert!(
        weapon(&source, &donor())
            .unwrap_err()
            .contains("source 2 rows differs from donor 1")
    );
}

#[test]
fn tether_trigger_needs_a_registered_step() {
    let mut source = weapon_source();
    let Value::Block(rows) = &mut source
        .root
        .fields
        .iter_mut()
        .find(|f| f.name == "new triggers")
        .unwrap()
        .value
    else {
        panic!()
    };
    rows[0].fields[0].value = Value::Integer(3);
    assert!(
        weapon(&source, &donor())
            .unwrap_err()
            .contains("requires an Evolved weapon step")
    );
}

#[test]
fn malformed_tuning_and_wrong_classes_are_refused() {
    let mut source = weapon_source();
    source.root.fields[0].value = Value::Real(f32::NAN);
    assert!(
        weapon(&source, &donor())
            .unwrap_err()
            .contains("not finite")
    );
    source.root.fields[0].value = Value::Integer(1);
    assert!(
        weapon(&source, &donor())
            .unwrap_err()
            .contains("not a real")
    );
    assert!(
        projectile(&source, &Block::zeroed(0x1a4))
            .unwrap_err()
            .contains("expected proj")
    );
    assert!(
        weapon(&weapon_source(), &Block::zeroed(4))
            .unwrap_err()
            .contains("shorter")
    );
}

#[test]
fn projectile_flight_ranges_and_flags_land_in_canonical_fields() {
    let source = Tag {
        group: "proj".into(),
        version: 1,
        root: s(&[
            ("initial velocity", Value::Real(120.0)),
            ("final velocity", Value::Real(90.0)),
            ("acceleration range", Value::Bounds([10.0, 30.0])),
            ("timer", Value::Bounds([1.0, 2.0])),
            ("air gravity scale", Value::Real(0.25)),
            ("flags", Value::Flags((1 << 3) | (1 << 21))),
            (
                "blah",
                Value::Struct(Box::new(s(&[(
                    "guided angular velocity (lower)",
                    Value::Real(0.75),
                )]))),
            ),
        ]),
    };
    let mut donor = Block::zeroed(0x1a4);
    donor.put_u32(0xbc, 1 << 5);
    donor.tag_ref(0x148, map::TagId(0x5678));
    let converted = projectile(&source, &donor).unwrap();
    assert_eq!(f32_at(&converted.block, 0x17c), 120.0);
    assert_eq!(f32_at(&converted.block, 0x180), 90.0);
    assert_eq!(f32_at(&converted.block, 0x194), 0.05);
    assert_eq!(f32_at(&converted.block, 0x184), 0.75);
    assert_eq!(f32_at(&converted.block, 0x164), 0.25);
    assert_eq!(f32_at(&converted.block, 0xd4), 1.0);
    assert_eq!(converted.block.fixups, donor.fixups);
    assert_eq!(
        u32::from_le_bytes(converted.block.bytes[0xbc..0xc0].try_into().unwrap()),
        1 << 4
    );
    assert!(
        converted
            .gaps
            .iter()
            .any(|g| g.contains("unsupported source flags 0x200000"))
    );
}

#[test]
fn reversed_projectile_acceleration_bounds_are_refused() {
    let source = Tag {
        group: "proj".into(),
        version: 1,
        root: s(&[("acceleration range", Value::Bounds([30.0, 10.0]))]),
    };
    assert!(
        projectile(&source, &Block::zeroed(0x1a4))
            .unwrap_err()
            .contains("reversed bounds")
    );
}

#[test]
fn source_dual_wield_and_binocular_permissions_replace_the_donors() {
    let mut source = weapon_source();
    let flags = source
        .root
        .fields
        .iter_mut()
        .find(|f| f.name == "flags")
        .unwrap();
    flags.value = Value::Flags((1 << 16) | (1 << 17));
    let result = weapon(&source, &donor()).unwrap();
    let word = u32::from_le_bytes(result.block.bytes[0x12c..0x130].try_into().unwrap());
    assert_eq!(word & ((1 << 22) | (1 << 23)), (1 << 22) | (1 << 23));
    assert_ne!(word & (1 << 16), 0);
    let flags = source
        .root
        .fields
        .iter_mut()
        .find(|f| f.name == "flags")
        .unwrap();
    flags.value = Value::Flags(1 << 10);
    let result = weapon(&source, &donor()).unwrap();
    let word = u32::from_le_bytes(result.block.bytes[0x12c..0x130].try_into().unwrap());
    assert_eq!(word & ((1 << 16) | (1 << 22) | (1 << 23)), 0);
}

#[test]
fn source_zoom_levels_use_the_canonical_camera_range() {
    let mut source = weapon_source();
    source.root.fields.push(Field {
        name: "zoom levels".into(),
        ty: "block".into(),
        definition: String::new(),
        value: Value::Block(vec![
            s(&[("magnification", Value::Real(4.0))]),
            s(&[("magnification", Value::Real(10.0))]),
        ]),
    });
    let result = weapon(&source, &donor()).unwrap();
    assert_eq!(u16_at(&result.block, 0x1fe), 2);
    assert_eq!(f32_at(&result.block, 0x200), 4.0);
    assert_eq!(f32_at(&result.block, 0x204), 10.0);
    assert!(result.gaps.iter().any(|g| g.contains("HUD scope widgets")));
}

#[test]
fn non_geometric_source_zoom_is_a_named_gap() {
    let mut source = weapon_source();
    source.root.fields.push(Field {
        name: "zoom levels".into(),
        ty: "block".into(),
        definition: String::new(),
        value: Value::Block(vec![
            s(&[("magnification", Value::Real(2.0))]),
            s(&[("magnification", Value::Real(3.0))]),
            s(&[("magnification", Value::Real(8.0))]),
        ]),
    });
    let mut donor = donor();
    donor
        .put_u16(0x1fe, 1)
        .put_f32(0x200, 2.0)
        .put_f32(0x204, 2.0);
    let result = weapon(&source, &donor).unwrap();
    assert_eq!(u16_at(&result.block, 0x1fe), 1);
    assert_eq!(f32_at(&result.block, 0x204), 2.0);
    assert!(result.gaps.iter().any(|g| g.contains("non-geometric")));
}

#[test]
fn unmapped_donor_flags_are_explicit_borrowed_gaps() {
    let mut donor = donor();
    donor.put_u32(0x12c, 1 << 2);
    let result = weapon(&weapon_source(), &donor).unwrap();
    assert!(
        result
            .gaps
            .iter()
            .any(|g| g.contains("donor-only canonical flags 0x4"))
    );
    let word = u32::from_le_bytes(result.block.bytes[0x12c..0x130].try_into().unwrap());
    assert_ne!(word & (1 << 2), 0);
}
