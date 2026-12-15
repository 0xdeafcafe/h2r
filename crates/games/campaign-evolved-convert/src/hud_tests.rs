use super::*;
use campaign_evolved_tags::Field;

fn fields(values: Vec<(&str, Value)>) -> Struct {
    Struct { fields: values.into_iter().map(|(name, value)| Field {
        name: name.into(), ty: String::new(), definition: String::new(), value,
    }).collect() }
}
fn nested(value: Struct) -> Value { Value::Struct(Box::new(value)) }
fn globals() -> Tag {
    let view = fields(vec![
        ("res flags", Value::Flags(1)),
        ("virtual width", Value::Integer(1280)),
        ("virtual height", Value::Integer(720)),
        ("sensor origin", Value::Point2([88.0, 656.0])),
        ("sensor radius", Value::Real(72.0)),
    ]);
    let skin = fields(vec![("type", Value::Integer(0)), ("curvature infos", Value::Block(vec![view]))]);
    Tag { group: "chgd".into(), version: 1, root: fields(vec![("skins", Value::Block(vec![skin]))]) }
}
fn placement(anchor: i64, offset: [f32; 2]) -> Struct {
    fields(vec![("placement data", Value::Block(vec![fields(vec![
        ("window state", Value::Flags(1)),
        ("anchor type", Value::Integer(anchor)),
        ("anchor flags", Value::Flags(0)),
        ("widget origin", Value::Point2([-1.0, -1.0])),
        ("origin offset", Value::Point2(offset)),
        ("widget scale", Value::Point2([1.0, 1.0])),
    ])]))])
}
fn number(role: i64) -> Struct {
    fields(vec![
        ("flags", Value::Flags(1)),
        ("base", nested(fields(vec![
            ("external input A", Value::Integer(role)),
            ("placement data", nested(placement(0, [-80.0, 50.0]))),
        ]))),
    ])
}
fn chud(numbers: Vec<Struct>) -> Tag {
    let collection = fields(vec![
        ("base", nested(fields(vec![("placement data", nested(placement(3, [-20.0, 0.0])))]))),
        ("text widgets", Value::Block(numbers)),
    ]);
    Tag { group: "chdt".into(), version: 1, root: fields(vec![("widget collections", Value::Block(vec![collection]))]) }
}
fn donor(inputs: &[u8]) -> Block {
    let mut child = Block::new(vec![0; inputs.len() * 0x54]);
    for (i, input) in inputs.iter().enumerate() {
        let at = i * 0x54;
        child.bytes[at + 4] = *input;
        child.put_u16(at + 0x1e, 1);
        child.string_id((at + 0x28) as u32, "hud_input1");
        child.string_id(at as u32, "donor counter");
        // Split-screen offsets and flags are sentinels. The fill has no
        // license to move them while updating the fullscreen point.
        child.bytes[at + 0x44..at + 0x4c].fill(0x7d);
        child.bytes[at + 0x50..at + 0x54].fill(0xa6);
    }
    child.share = Some(41);
    let mut root = Block::new(vec![0; 0x28]);
    root.share = Some(42);
    root.block(0x10, inputs.len() as u32, child);
    root
}
fn text_child(root: &Block) -> &Block {
    let FixupKind::Block { child, .. } = &root.fixups.iter().find(|f| f.offset == 0x10).unwrap().kind else { panic!("text child") };
    child
}

#[test]
fn sensor_uses_semantic_skin_and_view_and_normalizes_each_axis_explicitly() {
    let mut source = globals();
    let skin = source.root.block("skins").unwrap()[0].clone();
    let mut other = skin.clone();
    other.fields[0].value = Value::Integer(2);
    source.root.fields[0].value = Value::Block(vec![other, skin]);
    let layout = sensor_layout(&source, 0, View::FullscreenWide).unwrap();
    assert_eq!(layout.centre, [37, -36]);
    assert!((layout.radius[0] - 30.6).abs() < 0.001);
    assert!((layout.radius[1] - 40.8).abs() < 0.001);
    assert_eq!(layout.virtual_size, [1280.0, 720.0]);
    assert!(sensor_layout(&source, 0, View::FullscreenStandard).is_err());
    let duplicate = source.root.block("skins").unwrap()[1].clone();
    source.root.fields[0].value = Value::Block(vec![duplicate.clone(), duplicate]);
    assert!(sensor_layout(&source, 0, View::FullscreenWide).unwrap_err().contains("multiple"));
}

#[test]
fn canonical_number_match_ignores_row_order_and_preserves_every_other_byte_and_fixup() {
    let source = chud(vec![number(48)]);
    let original = donor(&[0x30, 0x33]);
    let converted = hud(&source, &globals(), &original, 0, View::FullscreenWide).unwrap();
    let mut expected = original.clone();
    expected.share = None;
    let FixupKind::Block { child, .. } = &mut expected.fixups[0].kind else { panic!("text child") };
    child.share = None;
    let at = 0x54;
    child.bytes[at + 0x40..at + 0x42].copy_from_slice(&(-43i16).to_le_bytes());
    child.bytes[at + 0x42..at + 0x44].copy_from_slice(&(28i16).to_le_bytes());
    assert_eq!(converted.block, expected);
    assert_eq!(original.share, Some(42));
    assert_eq!(text_child(&original).share, Some(41));
    assert_eq!(converted.copied.len(), 1);
    assert!(converted.gaps.iter().any(|g| g.contains("donor bitmaps")));
}

#[test]
fn duplicate_source_or_donor_roles_never_choose_a_counter_by_index() {
    let source = chud(vec![number(48), number(48)]);
    let p = plan(&source, &globals(), 0, View::FullscreenWide).unwrap();
    assert!(p.texts.is_empty());
    assert!(p.gaps.iter().any(|g| g.contains("ambiguous")));
    assert!(hud(&source, &globals(), &donor(&[0x33]), 0, View::FullscreenWide).is_err());
    assert!(hud(&chud(vec![number(48)]), &globals(), &donor(&[0x33, 0x33]), 0, View::FullscreenWide).is_err());
}

#[test]
fn an_unsupported_duplicate_does_not_make_another_source_role_unique() {
    let mut unsupported = number(48);
    unsupported.fields[0].value = Value::Flags(0);
    let p = plan(&chud(vec![number(48), unsupported]), &globals(), 0, View::FullscreenWide).unwrap();
    assert!(p.texts.is_empty());
    assert!(p.gaps.iter().any(|g| g.contains("ambiguous")));
}

#[test]
fn changing_shared_anchor_or_donor_text_alignment_is_refused() {
    let mut original = donor(&[0x33]);
    let FixupKind::Block { child, .. } = &mut original.fixups[0].kind else { panic!("text child") };
    child.put_u16(0x1c, 1);
    assert!(hud(&chud(vec![number(48)]), &globals(), &original, 0, View::FullscreenWide).unwrap_err().contains("shared anchor"));
    let FixupKind::Block { child, .. } = &mut original.fixups[0].kind else { panic!("text child") };
    child.put_u16(0x1c, 0).put_u16(0x2c, 2);
    assert!(hud(&chud(vec![number(48)]), &globals(), &original, 0, View::FullscreenWide).unwrap_err().contains("start-justified"));
}

#[test]
fn nonfinite_source_geometry_and_donor_topology_are_refused() {
    let mut source = globals();
    let Value::Block(skins) = &mut source.root.fields[0].value else { panic!("skins") };
    let Value::Block(views) = &mut skins[0].fields[1].value else { panic!("views") };
    views[0].fields[3].value = Value::Point2([f32::NAN, 1.0]);
    assert!(sensor_layout(&source, 0, View::FullscreenWide).is_err());
    let mut original = donor(&[0x33]);
    let FixupKind::Block { count, .. } = &mut original.fixups[0].kind else { panic!("text child") };
    *count = 2;
    assert!(hud(&chud(vec![number(48)]), &globals(), &original, 0, View::FullscreenWide).unwrap_err().contains("count/stride"));
}
