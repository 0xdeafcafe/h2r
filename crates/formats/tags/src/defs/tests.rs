//! Definitions on invented tags, and against the checked-in schema.

use super::*;
use crate::repo::{Body, LooseTag, Node, Region, TagFormat, TagKey, Tree, Value};
use crate::schema::Schema;
use map::TagId;

const TEXT: &str = r#"struct base 0x8
  0x0 i16 kind doc="Selects \"plain\" -- the default \\ preset." default=6 applies=use -- E: test
  0x2 flags16 flags bits=a|b|_|c default=b|c
  0x4 f32 radius default=1.5
group test 0x34
  0x0 struct base base
  0x8 tagref model groups=hlmt
  0x10 string name
  0x14 block parts 0xc align 4
    0x0 string name
    0x4 datum owner
    0x8 unknown 0x2 seen=zero
    0xa pad 0x2
  0x1c data blob align 16
  0x24 enum16 shape values=box|sphere default=sphere
  0x26 unknown 0x2
  0x28 f32[3] offset
"#;

fn defs() -> Defs {
    let mut d = Defs::default();
    d.parse_into("test", TEXT).unwrap();
    d
}

#[test]
fn a_label_distinguishes_a_numbered_field_from_an_offset_placeholder() {
    let mut defs = Defs::default();
    defs.parse_into("indexed", r#"group test 0x4
  0x0 i16 node_index_0 label="Node index 0"
  0x2 i16 value_2
"#).unwrap();
    let registry = crate::registry::Registry::build(&Schema::default(), &defs);
    let layout = registry.group(FourCC(*b"test")).unwrap();
    assert!(layout.fields[0].named);
    assert_eq!(layout.fields[0].name, "node_index_0");
    assert!(!layout.fields[1].named);
}

#[test]
fn field_descriptions_keep_quoted_text_separate_from_evidence() {
    let defs = defs();
    let kind = defs.structs["base"].field("kind").unwrap();
    assert_eq!(
        kind.doc.as_deref(),
        Some(r#"Selects "plain" -- the default \ preset."#)
    );
    assert_eq!(kind.meaning, "E: test");
    assert_eq!(kind.default.as_deref(), Some("6"));
    assert_eq!(kind.applies, Some("use"));
    assert!(defs.structs["base"].field("flags").unwrap().doc.is_none());
    let registry = crate::registry::Registry::build(&Schema::default(), &defs);
    let layout = registry.group(FourCC(*b"test")).unwrap();
    assert_eq!(layout.field_at(0).unwrap().doc, kind.doc);
}

#[test]
fn malformed_field_descriptions_report_the_line() {
    for attr in [
        "doc=bare",
        "doc=\"unfinished",
        "doc=\"one\"tail",
        "doc=\"one\" doc=\"two\"",
    ] {
        let text = format!("group zzzz 4\n  0x0 u32 invented {attr}");
        let error = Defs::default().parse_into("invented", &text).unwrap_err();
        assert_eq!(error.line, 2);
    }
}

#[test]
fn live_apply_classes_require_known_names_and_preserve_the_evidence() {
    for which in ["frame", "use", "creation"] {
        let mut defs = Defs::default();
        let text = format!(
            "group test 0x8\n  0x0 f32 rate applies={which} -- invented reader\n  0x4 u32 count\n"
        );
        defs.parse_into("invented", &text).unwrap();
        let group = defs.group(FourCC(*b"test")).unwrap();
        let field = group.field("rate").unwrap();
        assert_eq!(field.applies, Some(which));
        assert_eq!(field.meaning, "invented reader");
        assert_eq!(group.field("count").unwrap().applies, None);
    }
    assert!(
        Defs::default()
            .parse_into("invented", "group test 0x4\n  0x0 f32 rate applies=soon")
            .is_err()
    );
}

fn key(g: &[u8; 4], p: &str) -> TagKey {
    TagKey::new(FourCC(*g), p)
}

fn sample() -> LooseTag {
    let mut root = vec![0u8; 0x34];
    root[0..2].copy_from_slice(&3i16.to_le_bytes());
    root[4..8].copy_from_slice(&2.0f32.to_le_bytes());
    root[8..12].copy_from_slice(&u32::from_be_bytes(*b"hlmt").to_le_bytes());
    root[0x14..0x18].copy_from_slice(&2u32.to_le_bytes());
    root[0x1c..0x20].copy_from_slice(&3u32.to_le_bytes());
    root[0x26] = 0x7f;
    let mut parts = vec![0u8; 0x18];
    parts[0x8] = 1;
    parts[0xc + 4..0xc + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    LooseTag {
        key: key(b"test", "a\\b"),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![
                Node {
                    bytes: root,
                    count: 1,
                    size: 0x34,
                    align: 4,
                    fields: vec![
                        (0xc, Value::Ref(key(b"hlmt", "m"))),
                        (0x10, Value::String("thing".into())),
                        (0x14, Value::Block(1)),
                        (0x1c, Value::Data(2)),
                    ],
                },
                Node {
                    bytes: parts,
                    count: 2,
                    size: 0xc,
                    align: 4,
                    fields: vec![
                        (0x0, Value::String("p".into())),
                        (0x4, Value::Ref(key(b"mode", "x"))),
                    ],
                },
                Node {
                    bytes: vec![1, 2, 3],
                    count: 3,
                    size: 1,
                    align: 16,
                    fields: vec![],
                },
            ],
            raws: vec![],
            losses: vec![],
        }),
    }
}

#[test]
fn a_tag_decodes_and_encodes_back_exactly() {
    let d = defs();
    let def = d.group(FourCC(*b"test")).unwrap();
    let tag = sample();
    let rec = decode(def, &tag).unwrap();
    assert_eq!(rec.at("base.kind"), Some(&Val::Int(3)));
    assert_eq!(
        rec.at("model"),
        Some(&Val::Ref {
            group: u32::from_be_bytes(*b"hlmt"),
            target: Target::Key(key(b"hlmt", "m")),
        })
    );
    assert_eq!(rec.at("parts[0].name"), Some(&Val::text("p")));
    assert_eq!(rec.at("parts[1].owner"), Some(&Val::Datum(Target::Null)));
    assert_eq!(rec.at("parts[0].unknown_8"), Some(&Val::Bytes(vec![1, 0])));
    assert_eq!(rec.at("blob"), Some(&Val::Data(vec![1, 2, 3])));
    let back = encode(def, tag.key.clone(), &rec, Region::Metadata).unwrap();
    assert_eq!(back, tag);
    assert_eq!(canonical(&back), canonical(&tag));
}

/// A script node's data word (`nodedata`) holds plain bits, or the datum of
/// the tag a tag-typed atom names: the loose tag's reference there reads
/// as that tag and writes back, where a `u32` refuses it (converted a30's
/// `marine_armored` atom, `script_syntax_nodes[68].data`).
#[test]
fn script_node_data_carries_plain_bits_or_a_tag_datum() {
    let mut d = Defs::default();
    d.parse_into(
        "nodes",
        "group node 0x8\n  0x0 nodedata data\n  0x4 nodedata other\n",
    )
    .unwrap();
    let def = d.group(FourCC(*b"node")).unwrap();
    let biped = key(b"bipd", "marine");
    let mut bytes = vec![0u8; 8];
    bytes[4..8].copy_from_slice(&0x8001_0002u32.to_le_bytes());
    let tag = LooseTag {
        key: key(b"node", "n"),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node {
                bytes,
                count: 1,
                size: 8,
                align: 4,
                fields: vec![(0, Value::Ref(biped.clone()))],
            }],
            raws: vec![],
            losses: vec![],
        }),
    };
    let rec = decode(def, &tag).unwrap();
    assert_eq!(rec.at("data"), Some(&Val::Datum(Target::Key(biped.clone()))));
    assert_eq!(rec.at("other"), Some(&Val::Word(0x8001_0002)));
    let back = encode(def, tag.key.clone(), &rec, Region::Metadata).unwrap();
    assert_eq!(decode(def, &back).unwrap(), rec);

    // A builder tree: the datum is a relocated datum, the bits stay bits.
    let id = TagId(0xe175_0001);
    let built = to_built(def, &rec, &mut |k| (*k == biped).then_some(id)).unwrap();
    assert_eq!(built.fixups.len(), 1);
    assert_eq!(built.fixups[0].offset, 0);
    let read = from_built(def, &built).unwrap();
    assert_eq!(read.at("data"), Some(&Val::Datum(Target::Id(id))));
    assert_eq!(read.at("other"), Some(&Val::Word(0x8001_0002)));

    // A string ID atom's text reads as that text and writes back, as a
    // loose tag's field and as a builder's string-ID fixup.
    let mut named = tag.clone();
    let Body::Tree(t) = &mut named.body else {
        unreachable!()
    };
    t.nodes[0].fields = vec![(0, Value::String("pelican_p_l01".into()))];
    let rec = decode(def, &named).unwrap();
    assert_eq!(rec.at("data"), Some(&Val::text("pelican_p_l01")));
    let back = encode(def, named.key.clone(), &rec, Region::Metadata).unwrap();
    assert_eq!(decode(def, &back).unwrap(), rec);
    let built = to_built(def, &rec, &mut |_| None).unwrap();
    assert!(matches!(&built.fixups[0].kind, map::build::FixupKind::StringId(s) if s == "pelican_p_l01"));
    assert_eq!(from_built(def, &built).unwrap().at("data"), Some(&Val::text("pelican_p_l01")));

    // Anything else there is refused.
    let mut bad = tag.clone();
    let Body::Tree(t) = &mut bad.body else {
        unreachable!()
    };
    t.nodes[0].fields = vec![(0, Value::Raw(0))];
    assert!(decode(def, &bad).is_err());
}

#[test]
fn a_data_reference_given_as_a_block_of_bytes_reads_as_its_data() {
    // A converter's layout gives a data reference as a block of 1-byte
    // elements; the definition reads the same bytes.
    let d = defs();
    let def = d.group(FourCC(*b"test")).unwrap();
    let mut tag = sample();
    let Body::Tree(t) = &mut tag.body else {
        unreachable!()
    };
    t.nodes[0].fields.retain(|f| f.0 != 0x1c);
    t.nodes[0].fields.push((0x1c, Value::Block(2)));
    let rec = decode(def, &tag).unwrap();
    assert_eq!(rec.at("blob"), Some(&Val::Data(vec![1, 2, 3])));
}

#[test]
fn a_fixup_inside_a_plain_field_is_refused() {
    let d = defs();
    let def = d.group(FourCC(*b"test")).unwrap();
    let mut tag = sample();
    let Body::Tree(t) = &mut tag.body else {
        unreachable!()
    };
    t.nodes[0].fields.push((0x28, Value::String("x".into())));
    let e = decode(def, &tag).unwrap_err();
    assert_eq!(e.path, "offset");
}

#[test]
fn defaults_fill_every_field() {
    let d = defs();
    let def = d.group(FourCC(*b"test")).unwrap();
    let r = default_record(def);
    assert_eq!(r.at("base.kind"), Some(&Val::Int(6)));
    assert_eq!(r.at("base.flags"), Some(&Val::Flags(0b1010)));
    assert_eq!(r.at("base.radius"), Some(&Val::Float(1.5)));
    assert_eq!(r.at("shape"), Some(&Val::Enum(1)));
    assert_eq!(r.at("unknown_26"), Some(&Val::Bytes(vec![0, 0])));
    let t = encode(def, key(b"test", "fresh"), &r, Region::Metadata).unwrap();
    assert_eq!(decode(def, &t).unwrap(), r);
}

#[test]
fn shared_arrays_encode_once() {
    let mut d = Defs::default();
    d.parse_into(
        "t",
        "group twob 0x10\n  0x0 block a 0x4\n    0x0 u32 v\n  0x8 block b 0x4\n    0x0 u32 v\n",
    )
    .unwrap();
    let def = d.group(FourCC(*b"twob")).unwrap();
    let mut r = default_record(def);
    let elem = Record::new(vec![("v".into(), Val::Int(7))]);
    r.set("a", Val::Block(vec![elem.clone()])).unwrap();
    r.set("b", Val::Block(vec![elem])).unwrap();
    let t = encode(def, key(b"twob", "x"), &r, Region::Metadata).unwrap();
    assert_eq!(t.tree().unwrap().nodes.len(), 2);
}

#[test]
fn diff_lists_fields_by_path() {
    let d = defs();
    let def = d.group(FourCC(*b"test")).unwrap();
    let a = decode(def, &sample()).unwrap();
    let mut b = a.clone();
    b.set("base.radius", Val::Float(4.0)).unwrap();
    b.set("parts[1].name", Val::text("q")).unwrap();
    let c = diff(def, &a, &b);
    let paths: Vec<_> = c.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["base.radius", "parts[1].name"]);
    assert!(b.set("base.radius", Val::Int(1)).is_err());
}

#[test]
fn built_trees_round_trip() {
    let d = defs();
    let def = d.group(FourCC(*b"test")).unwrap();
    let mut r = decode(def, &sample()).unwrap();
    r.set("model", Val::tag(FourCC(*b"hlmt"), TagId(0xe0010002)))
        .unwrap();
    let mut owner = |k: &TagKey| (k.path == "x").then_some(TagId(0xe0020003));
    let b = to_built(def, &r, &mut owner).unwrap();
    let back = from_built(def, &b).unwrap();
    // The builder writes a reference's group word from its target.
    assert_eq!(
        back.at("model"),
        Some(&Val::Ref {
            group: 0,
            target: Target::Id(TagId(0xe0010002)),
        })
    );
    assert_eq!(
        back.at("parts[0].owner"),
        Some(&Val::Datum(Target::Id(TagId(0xe0020003))))
    );
    assert_eq!(back.at("parts[0].name"), Some(&Val::text("p")));
    assert_eq!(back.at("blob"), Some(&Val::Data(vec![1, 2, 3])));
    assert_eq!(back.at("unknown_26"), r.at("unknown_26"));
}

/// A bare datum's word of zero names no tag (retail's empty-block address
/// under `obje +0xa8`, `h1_movement`): it reads as [`ZERO_DATUM`] and both
/// writers put the zero back, with no reference or fixup. Any other bare
/// datum in a loose tag is still refused.
#[test]
fn a_zero_datum_writes_back_as_zero() {
    let mut d = Defs::default();
    d.parse_into("zero", "group zdat 0x8\n  0x0 datum owner\n  0x4 u32 other\n")
        .unwrap();
    let def = d.group(FourCC(*b"zdat")).unwrap();
    let tag = |owner: u32| LooseTag {
        key: key(b"zdat", "z"),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node {
                bytes: [owner.to_le_bytes(), 7u32.to_le_bytes()].concat(),
                count: 1,
                size: 8,
                align: 4,
                fields: vec![],
            }],
            raws: vec![],
            losses: vec![],
        }),
    };
    let zero = tag(0);
    let rec = decode(def, &zero).unwrap();
    assert_eq!(rec.at("owner"), Some(&Val::Datum(Target::Id(ZERO_DATUM))));
    assert_eq!(encode(def, zero.key.clone(), &rec, Region::Metadata).unwrap(), zero);

    let built = to_built(def, &rec, &mut |_| None).unwrap();
    assert!(built.fixups.is_empty(), "{:?}", built.fixups);
    assert_eq!(built.bytes[0..4], [0; 4]);
    let back = from_built(def, &built).unwrap();
    assert_eq!(back.at("owner"), rec.at("owner"));
    assert_eq!(back.at("other"), Some(&Val::Int(7)));

    let stray = decode(def, &tag(0xe174_0002)).unwrap();
    let e = encode(def, zero.key.clone(), &stray, Region::Metadata).unwrap_err();
    assert!(e.why.contains("a datum in a loose tag"), "{e}");
}

#[test]
fn gaps_and_overlaps_are_refused() {
    let mut d = Defs::default();
    let e = d
        .parse_into("t", "group gapp 0x8\n  0x0 u32 a\n  0x6 u16 b\n")
        .unwrap_err();
    assert!(e.why.contains("every byte"), "{e}");
    let e = d
        .parse_into("t", "group shrt 0x8\n  0x0 u32 a\n")
        .unwrap_err();
    assert!(e.why.contains("fields end"), "{e}");
}

/// The file text of every struct and then group `d` holds.
fn text_of(d: &Defs, group: FourCC) -> String {
    let mut text = String::new();
    for (name, st) in &d.structs {
        text.push_str(&format!(
            "struct {name} {:#x} align {}{}\n",
            st.size,
            st.align,
            st.header_attrs()
        ));
        st.fields_text(2, &mut text);
    }
    let s = &d.groups[&group];
    text.push_str(&format!(
        "group {} {:#x} align {}{}\n",
        fourcc_text(group),
        s.size,
        s.align,
        s.header_attrs()
    ));
    s.fields_text(2, &mut text);
    text
}

#[test]
fn fixed_text_round_trips_its_declared_size_and_all_stored_bytes() {
    let mut defs = Defs::default();
    defs.parse_into("text", "group test 0x8\n  0x0 char[8] name reserved=1\n").unwrap();
    let g = FourCC(*b"test");
    let layout = defs.group(g).unwrap();
    assert_eq!(layout.fields[0].kind, Kind::Text { len: 8 });
    let mut again = Defs::default();
    again.parse_into("again", &text_of(&defs, g)).unwrap();
    assert_eq!(again.group(g), Some(layout));

    let mut row = default_record(layout);
    let stored = b"all\0junk".to_vec();
    row.set("name", Val::Bytes(stored.clone())).unwrap();
    assert_eq!(row.bytes("name", 8), Some(stored));

    for ty in ["char", "char[0]"] {
        let bad = format!("group test 0x1\n  0x0 {ty} name\n");
        let error = Defs::default().parse_into("bad", &bad).unwrap_err();
        assert!(error.why.contains("positive byte count"));
    }
}

#[test]
fn the_text_form_round_trips() {
    let d = defs();
    for (g, s) in &d.groups {
        let text = text_of(&d, *g);
        let mut again = Defs::default();
        again.parse_into("again", &text).unwrap();
        assert_eq!(again.group(*g), Some(s));
    }
}

/// An invented group using every editor attribute.
const ATTRS: &str = r#"struct shared 0x8 title="Shared kind" applies=use
  0x0 f32 rate unit=world_units_per_second label="Rate (fast)"
  0x4 f32 flat applies=creation
group test 0x44 title="Test thing" applies=frame
  0x0 struct inner shared
  0x8 f32 delay unit=seconds min=0 step=0.5 label="Wait \"time\""
  0xc f32[3] offset axes=x|y|z unit=world_units
  0x18 i16 level unit=index min=-1
  0x1a i16 spare
  0x1c u32 percent_full unit=percent min=0 max=100 step=1
  0x20 f32[2] span axes=lo|hi
  0x28 f32 turn unit=degrees_per_second
  0x2c block parts 0x8 align 4 title=name applies=use
    0x0 string name
    0x4 f32 weight
  0x34 block bare 0x4 align 4
    0x0 f32 loose
  0x3c struct late shared applies=creation
"#;

fn attr_defs() -> Defs {
    let mut d = Defs::default();
    d.parse_into("attrs", ATTRS).unwrap();
    d
}

#[test]
fn editor_attributes_parse_into_the_model() {
    let d = attr_defs();
    let shared = &d.structs["shared"];
    assert_eq!(shared.title, Some(Title::Text("Shared kind".into())));
    assert_eq!(shared.applies, Some("use"));
    let rate = shared.field("rate").unwrap();
    assert_eq!(rate.unit, Some(Unit::WorldUnitsPerSecond));
    assert_eq!(rate.label.as_deref(), Some("Rate (fast)"));
    assert_eq!(rate.applies, None);
    let g = d.group(FourCC(*b"test")).unwrap();
    assert_eq!(g.title, Some(Title::Text("Test thing".into())));
    assert_eq!(g.applies, Some("frame"));
    let delay = g.field("delay").unwrap();
    assert_eq!(delay.unit, Some(Unit::Seconds));
    assert_eq!(delay.label.as_deref(), Some("Wait \"time\""));
    let offset = g.field("offset").unwrap();
    assert_eq!(offset.axes, ["x", "y", "z"]);
    assert_eq!(offset.unit, Some(Unit::WorldUnits));
    assert_eq!(g.field("span").unwrap().axes, ["lo", "hi"]);
    assert_eq!(g.field("spare").unwrap().unit, None);
    assert!(g.field("spare").unwrap().axes.is_empty());
    let Kind::Block(parts) = &g.field("parts").unwrap().kind else {
        panic!("parts is a block")
    };
    assert_eq!(parts.title, Some(Title::Field("name".into())));
    assert_eq!(g.field("parts").unwrap().applies, Some("use"));
    let Kind::Block(bare) = &g.field("bare").unwrap().kind else {
        panic!("bare is a block")
    };
    assert_eq!(bare.title, None);
    assert_eq!(g.field("late").unwrap().applies, Some("creation"));
}

#[test]
fn every_unit_word_parses_and_prints_back() {
    for unit in Unit::ALL {
        let text = format!("group test 0x4\n  0x0 f32 rate unit={}\n", unit.word());
        let mut d = Defs::default();
        d.parse_into("unit", &text).unwrap();
        let rate = d.group(FourCC(*b"test")).unwrap().field("rate").unwrap();
        assert_eq!(rate.unit, Some(unit));
        assert_eq!(Unit::from_word(unit.word()), Some(unit));
    }
    assert_eq!(Unit::ALL.len(), 11);
    assert_eq!(Unit::from_word("furlongs"), None);
    assert!(Unit::Degrees.is_angle() && Unit::DegreesPerSecond.is_angle());
    assert!(!Unit::Seconds.is_angle());
}

#[test]
fn editor_attributes_round_trip_through_the_text_form() {
    let d = attr_defs();
    let g = FourCC(*b"test");
    let text = text_of(&d, g);
    let mut again = Defs::default();
    again.parse_into("again", &text).unwrap();
    assert_eq!(again, d);
    // Printing what was parsed is stable, byte for byte.
    assert_eq!(text_of(&again, g), text);
    assert!(text.contains("unit=world_units_per_second"));
    assert!(text.contains("axes=x|y|z"));
    assert!(text.contains("title=name"));
    assert!(text.contains("label=\"Wait \\\"time\\\"\""));
}

#[test]
fn wrong_editor_attributes_are_refused_with_the_line() {
    let cases: &[(&str, &str)] = &[
        ("0x0 f32 a unit=furlongs", "unknown unit"),
        ("0x0 enum8 a values=x|y unit=seconds", "numeric"),
        ("0x0 f32 a axes=x|y", "array"),
        ("0x0 f32[3] a axes=x|y", "2 names for 3"),
        ("0x0 f32[2] a axes=x|", "each axis is a word"),
        ("0x0 f32[2] a axes=x|1y", "each axis is a word"),
        ("0x0 f32 a label=plain", "expected label=\""),
        ("0x0 f32 a label=\"\"", "label is empty"),
        ("0x0 f32 a label=\" x\"", "label has a space"),
        ("0x0 f32 a label=\"x  y\"", "label has a double space"),
        ("0x0 f32 a label=\"x\" label=\"y\"", "duplicate"),
        ("0x0 f32 a title=\"Thing\"", "title is for"),
        ("0x0 f32 a title=other", "title is for"),
        ("0x0 unknown 0x4 label=\"x\"", "takes no label"),
        ("0x0 f32 a applies=soon", "unknown applies"),
        (
            "0x0 block a 0x4 align 4 title=nothing\n    0x0 f32 b",
            "no such field",
        ),
        (
            "0x0 block a 0x4 align 4 title=\"Words\"\n    0x0 f32 b",
            "field name",
        ),
        (
            "0x0 block a 0x4 align 4 title=pad_0\n    0x0 pad 0x4",
            "needs a field with a value",
        ),
    ];
    for (line, why) in cases {
        let text = format!("group test 0x8\n  {line}\n  0x4 u32 tail");
        let error = Defs::default()
            .parse_into("invented", &text)
            .expect_err(line);
        assert!(error.why.contains(why), "{line}: {error}");
        assert_eq!(error.line, 2, "{line}");
    }
    for header in [
        "group test 0x4 title=Bare",
        "group test 0x4 title=\"\"",
        "group test 0x4 applies=soon",
        "group test 0x4 colour=red",
        "group test 0x4 title=\"A\" title=\"B\"",
        "group test 0x4 label=\"A\"",
    ] {
        let text = format!("{header}\n  0x0 u32 a");
        let error = Defs::default().parse_into("invented", &text).unwrap_err();
        assert_eq!(error.line, 1, "{header}");
    }
}

#[test]
fn every_builtin_field_description_is_nonempty_and_single_line() {
    fn check(def: &StructDef) {
        for field in &def.fields {
            if let Some(doc) = &field.doc {
                assert!(
                    !doc.is_empty() && doc.trim_end() == doc.as_str() && !doc.contains(['\n', '\r']),
                    "{}.{} needs a nonempty, single-line description without trailing whitespace",
                    def.name,
                    field.name
                );
            }
            if let Kind::Block(child) | Kind::Struct(child) = &field.kind {
                check(child);
            }
        }
    }

    let defs = Defs::builtin();
    for def in defs.groups.values().chain(defs.structs.values()) {
        check(def);
    }
}

/// Names are separated by `|`. A list written with commas reads as one name
/// that no package says, so none of its bits can be set.
#[test]
fn no_builtin_flag_or_enum_name_holds_a_comma() {
    fn check(at: &str, def: &StructDef, seen: &mut usize, bad: &mut Vec<String>) {
        for field in &def.fields {
            let path = format!("{at}.{}", field.name);
            match &field.kind {
                Kind::Flags { bits: names, .. } | Kind::Enum { values: names, .. } => {
                    *seen += names.len();
                    bad.extend(names.iter().filter(|n| n.contains(',')).map(|n| format!("{path}: {n:?}")));
                }
                Kind::Block(child) | Kind::Struct(child) => check(&path, child, seen, bad),
                _ => {}
            }
        }
    }

    let defs = Defs::builtin();
    let (mut seen, mut bad) = (0, Vec::new());
    for def in defs.groups.values().chain(defs.structs.values()) {
        check(&def.name, def, &mut seen, &mut bad);
    }
    assert!(seen > 0, "the definitions name flags and values");
    assert!(bad.is_empty(), "names are separated by `|`:\n{}", bad.join("\n"));
}

#[test]
fn builtin_definitions_agree_with_the_schema() {
    let defs = Defs::builtin();
    let schema = Schema::builtin();
    let mut bad = Vec::new();
    for (g, def) in &defs.groups {
        let s = schema.groups.get(g).expect("schema has the group");
        let a = agree(def, s).unwrap();
        bad.extend(a.missing);
        // A definition-only field is fine (always null in retail); the
        // disc test checks that it is.
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn builtin_definitions_round_trip_their_defaults() {
    for (g, def) in &Defs::builtin().groups {
        let r = default_record(def);
        let t = encode(def, TagKey::new(*g, "fresh"), &r, Region::Metadata).unwrap();
        assert_eq!(decode(def, &t).unwrap(), r, "{g}");
    }
}

#[test]
fn retail_colour_edits_preserve_neighbouring_fields_and_float_bits() {
    let defs = Defs::builtin();
    let scenario = defs.group(FourCC(*b"scnr")).unwrap();
    for block in ["scenery", "bipeds", "vehicles", "weapons", "crates"] {
        let placement = scenario.child(block).unwrap();
        let colour = placement.field("primary_color").unwrap();
        assert_eq!((colour.offset, colour.view), (0x3c, Some(FieldView::Xrgb8)));
        let mut row = default_record(placement);
        row.set("@0x38", Val::Bytes(vec![0xaa; 20])).unwrap();
        row.set("primary_color", Val::Int(0xaa112233)).unwrap();
        let mut expected = vec![0xaa; 20];
        expected[4..8].copy_from_slice(&0xaa112233u32.to_le_bytes());
        assert_eq!(row.bytes("active_change_colors", 20), Some(expected), "{block}");
    }

    // The converters copy this entire span in one write, including both
    // colours. An edit to the lower bound must leave the other one intact.
    let point = defs.group(FourCC(*b"cont")).unwrap().child("points").unwrap();
    let mut row = default_record(point);
    let mut bytes: Vec<u8> = (0..40).collect();
    bytes[20..24].copy_from_slice(&0x7fc0_1234u32.to_le_bytes());
    row.set("width", Val::Bytes(bytes.clone())).unwrap();
    assert_eq!(point.field("color_lower_bound").unwrap().view, Some(FieldView::Argb));
    let argb = [0.5_f32, 1.25, -0.25, 0.0];
    row.set("color_lower_bound", Val::floats(&argb)).unwrap();
    for (dst, value) in bytes[4..20].chunks_exact_mut(4).zip(argb) {
        dst.copy_from_slice(&value.to_le_bytes());
    }
    assert_eq!(row.bytes("@0x18", 40), Some(bytes));
}

#[test]
fn campaign_fields_keep_the_xbox_layout_and_unverified_bytes() {
    let defs = Defs::builtin();
    let character = defs.group(FourCC(*b"char")).unwrap();
    let variant = character.child("variants").unwrap();
    assert_eq!(variant.field("variant_name").unwrap().offset, 0);
    assert_eq!(variant.field("variant_designator").unwrap().offset, 8);
    let movement = character.child("movement").unwrap();
    assert_eq!(movement.field("pathfinding_radius").unwrap().offset, 4);
    assert_eq!(movement.field("movement_hints").unwrap().offset, 0x1c);
    let mut row = default_record(movement);
    row.set("@0x18", Val::Bytes(vec![0xca, 0xfe, 3, 0])).unwrap();
    assert_eq!(row.get("jump_height"), Some(&Val::Enum(3)));
    row.set("jump_height", Val::Enum(4)).unwrap();
    assert_eq!(row.bytes("@0x18", 4), Some(vec![0xca, 0xfe, 4, 0]));

    let model = defs.group(FourCC(*b"hlmt")).unwrap();
    let state = model.child("variants.regions.permutations.states").unwrap();
    assert_eq!(state.field("permutation_name").unwrap().offset, 0);
    assert_eq!(state.field("looping_effect").unwrap().offset, 8);
    assert_eq!(state.field("initial_probability").unwrap().offset, 0x14);
}

#[test]
fn raw_bytes_fill_typed_fields_and_read_back() {
    let mut defs = Defs::default();
    defs.parse_into(
        "invented",
        "group rawb 0x1c
  0x0 i16 low
  0x2 enum16 mode values=a|b
  0x4 f32[2] range
  0xc unknown 0x4
  0x10 string label
  0x14 block parts 0x8 align 4
    0x0 f32 weight
    0x4 u16 first
    0x6 u16 second
",
    )
    .unwrap();
    let d = defs.group(FourCC(*b"rawb")).unwrap();
    let mut r = default_record(d);
    // One word over two fields, each read back as its own type.
    r.set("low", Val::Bytes(vec![1, 0, 2, 0])).unwrap();
    assert_eq!(r.get("low"), Some(&Val::Int(1)));
    assert_eq!(r.get("mode"), Some(&Val::Enum(2)));
    // A name and an offset into it, then an element offset.
    r.set("range+0x4", Val::Bytes(1.5f32.to_le_bytes().to_vec())).unwrap();
    assert_eq!(r.get("range"), Some(&Val::floats(&[0.0, 1.5])));
    r.set("@0xc", Val::Bytes(vec![9; 4])).unwrap();
    assert_eq!(r.get("unknown_c"), Some(&Val::Bytes(vec![9; 4])));
    // An unknown span by its own name is a plain write, as before.
    r.set("unknown_c", Val::Bytes(vec![7; 4])).unwrap();
    assert_eq!(r.bytes("@0xc", 4), Some(vec![7; 4]));
    // Float bits survive, NaN payload included.
    let nan = 0x7fc0_1234u32.to_le_bytes().to_vec();
    r.set("range", Val::Bytes(nan.clone())).unwrap();
    assert_eq!(r.bytes("range", 4), Some(nan));
    // Through a block element.
    let parts = d.child("parts").unwrap();
    r.set("parts", Val::Block(vec![default_record(parts)])).unwrap();
    r.set("parts[0].first", Val::Bytes(vec![3, 0, 4, 0])).unwrap();
    assert_eq!(r.at("parts[0].second"), Some(&Val::Int(4)));
    assert_eq!(r.bytes("parts[0].@0x4", 4), Some(vec![3, 0, 4, 0]));
    // Over a string, or past the element, is refused and changes nothing.
    let before = r.clone();
    assert!(r.set("@0xc", Val::Bytes(vec![0; 8])).is_err());
    assert!(r.set("parts[0].@0x6", Val::Bytes(vec![0; 4])).is_err());
    assert!(r.set("range+0x8", Val::Bytes(vec![0; 4])).is_err());
    // Compared as text: the NaN written above is never equal to itself.
    assert_eq!(format!("{r:?}"), format!("{before:?}"));
    assert_eq!(r.bytes("@0x10", 4), None);
    // A record built without a definition has no layout.
    let mut bare = Record::new(vec![("x".into(), Val::Int(0))]);
    assert!(bare.set("x", Val::Bytes(vec![0; 4])).is_err());
}

/// An invented group with one `view=` word of each kind.
const VIEWS: &str = "group test 0x3c\n  \
  0x0 f32[3] tint view=rgb\n  \
  0xc f32[4] glow view=argb\n  \
  0x1c u32 edge view=rgb8\n  \
  0x20 u32 paint view=argb8\n  \
  0x24 u32 fill view=xrgb8\n  \
  0x28 f32[3] light view=hdr_rgb\n  \
  0x34 data curve align 4 view=function\n";

#[test]
fn every_view_word_parses_prints_back_and_reaches_the_field() {
    let mut d = Defs::default();
    d.parse_into("views", VIEWS).unwrap();
    let g = d.group(FourCC(*b"test")).unwrap();
    let views: Vec<_> = g.fields.iter().map(|f| f.view).collect();
    assert_eq!(
        views,
        FieldView::ALL.map(Some).to_vec(),
        "one word of each kind, in the list's order"
    );
    for v in FieldView::ALL {
        assert_eq!(FieldView::from_word(v.word()), Some(v));
    }
    assert_eq!(FieldView::from_word("rgba"), None);
    assert!(FieldView::Rgb.is_colour() && !FieldView::Function.is_colour());
    let text = text_of(&d, FourCC(*b"test"));
    assert!(text.contains("view=hdr_rgb") && text.contains("view=function"));
    let mut again = Defs::default();
    again.parse_into("again", &text).unwrap();
    assert_eq!(again, d);
    assert_eq!(text_of(&again, FourCC(*b"test")), text);
}

#[test]
fn an_unknown_view_word_or_a_wrong_type_fails_with_the_line() {
    let cases: &[(&str, u32, &str)] = &[
        ("0x0 f32[3] a view=purple", 0xc, "unknown view=purple"),
        ("0x0 f32[3] a view=", 0xc, "unknown view="),
        ("0x0 f32[3] a view=argb", 0xc, "f32[4]"),
        ("0x0 f32[4] a view=rgb", 0x10, "f32[3]"),
        ("0x0 f32 a view=rgb", 4, "f32[3]"),
        ("0x0 u16 a view=rgb8", 2, "4-byte integer"),
        ("0x0 u32 a view=function", 4, "data reference"),
        ("0x0 data a align 4 view=rgb", 8, "does not fit"),
        ("0x0 enum8 a values=x|y view=rgb8", 1, "does not fit"),
    ];
    for (line, size, why) in cases {
        let text = format!("group test {size:#x}\n  {line}\n");
        let error = Defs::default()
            .parse_into("invented", &text)
            .expect_err(line);
        assert!(error.why.contains(why), "{line}: {error}");
        assert_eq!(error.line, 2, "{line}");
    }
}

/// Every `applies=` in the checked-in definitions carries the engine or
/// disc evidence it rests on: an `E` or a `V` word in the meaning.
#[test]
fn builtin_applies_lines_carry_evidence() {
    fn walk(path: &str, def: &StructDef, found: &mut u32, bad: &mut Vec<String>) {
        for field in &def.fields {
            let here = format!("{path}.{}", field.name);
            if field.applies.is_some() {
                *found += 1;
                let evidenced = field
                    .meaning
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|w| w == "E" || w == "V");
                if !evidenced {
                    bad.push(here.clone());
                }
            }
            if let Kind::Block(child) | Kind::Struct(child) = &field.kind {
                walk(&here, child, found, bad);
            }
        }
    }
    let defs = Defs::builtin();
    let (mut found, mut bad) = (0, Vec::new());
    for (g, def) in &defs.groups {
        walk(&fourcc_text(*g), def, &mut found, &mut bad);
    }
    assert!(bad.is_empty(), "applies without evidence: {bad:?}");
    assert!(found > 100, "the realtime coverage definitions are present");
}

/// The covered groups hold their timings: HUD widgets and particle
/// draw fields per frame, emitter and effect-part fields when used,
/// object creation fields at creation, a projectile's by its launch, its
/// flight and its hit, and a damage effect's when it is dealt. A field read
/// at more than one of them has none.
#[test]
fn builtin_applies_timings_for_the_covered_groups() {
    let defs = Defs::builtin();
    let at = |g: &[u8; 4], path: &str| {
        let mut def = defs.group(FourCC(*g)).unwrap();
        let mut parts = path.split('.').peekable();
        while let Some(name) = parts.next() {
            let field = def.field(name).unwrap_or_else(|| panic!("{path}"));
            if parts.peek().is_none() {
                return field.applies;
            }
            def = match &field.kind {
                Kind::Block(c) | Kind::Struct(c) => c.as_ref(),
                _ => panic!("{path}"),
            };
        }
        None
    };
    assert_eq!(at(b"nhdt", "bitmap_widgets.offset_full"), Some("frame"));
    assert_eq!(at(b"nhdt", "text_widgets.font_full"), Some("frame"));
    assert_eq!(at(b"nhdt", "bitmap_widgets.name"), None);
    assert_eq!(at(b"prt3", "color"), Some("frame"));
    assert_eq!(at(b"prt3", "postprocess.colors.color"), Some("frame"));
    assert_eq!(at(b"prt3", "death_effect"), Some("use"));
    assert_eq!(at(b"effe", "events.parts.reference"), Some("use"));
    assert_eq!(at(b"effe", "events.parts.location"), Some("use"));
    assert_eq!(at(b"effe", "events.accelerations.acceleration"), None);
    assert_eq!(at(b"ligh", "diffuse_colour_lower"), Some("frame"));
    assert_eq!(at(b"proj", "inverse_velocity_change_distance"), Some("frame"));
    assert_eq!(at(b"matg", "player_control.slowdown"), Some("frame"));
    assert_eq!(at(b"matg", "player_representations.unit"), Some("creation"));
    assert_eq!(at(b"proj", "initial_velocity"), Some("creation"));
    assert_eq!(at(b"proj", "timer"), Some("creation"));
    assert_eq!(at(b"proj", "final_velocity"), Some("frame"));
    assert_eq!(at(b"proj", "air_gravity_scale"), Some("frame"));
    assert_eq!(at(b"proj", "impact_damage"), Some("use"));
    assert_eq!(at(b"proj", "material_responses.chance"), Some("use"));
    assert_eq!(at(b"proj", "flags"), None);
    assert_eq!(at(b"jpt!", "damage_upper_bound"), Some("use"));
    assert_eq!(at(b"jpt!", "player_responses.duration"), Some("use"));
}

/// A projectile's speeds, turn rates and times and a stun's time carry
/// their units.
#[test]
fn builtin_projectile_and_damage_fields_carry_units() {
    let defs = Defs::builtin();
    let unit = |g: &[u8; 4], name: &str| {
        let def = defs.group(FourCC(*g)).unwrap();
        def.field(name).unwrap_or_else(|| panic!("{name}")).unit.map(Unit::word)
    };
    assert_eq!(unit(b"proj", "initial_velocity"), Some("world_units_per_second"));
    assert_eq!(unit(b"proj", "final_velocity"), Some("world_units_per_second"));
    assert_eq!(unit(b"proj", "guided_angular_velocity_lower"), Some("degrees_per_second"));
    assert_eq!(unit(b"proj", "arming_time"), Some("seconds"));
    assert_eq!(unit(b"jpt!", "stun_time"), Some("seconds"));
}

/// Every `view=` in the checked-in definitions cites its source: an `E`
/// or `V` word in the meaning, or the retail reference
/// (`docs/apps/studio/rich-editors.md`, "Colours"). The colour forms of slice
/// C2 are on their fields.
#[test]
fn builtin_view_lines_cite_their_source() {
    fn walk(
        path: &str,
        def: &StructDef,
        found: &mut Vec<(String, FieldView)>,
        bad: &mut Vec<String>,
    ) {
        for field in &def.fields {
            let here = format!("{path}.{}", field.name);
            if let Some(v) = field.view {
                found.push((here.clone(), v));
                let cited = field
                    .meaning
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|w| w == "E" || w == "V")
                    || field.meaning.contains("retail reference");
                if !cited {
                    bad.push(here.clone());
                }
            }
            if let Kind::Block(child) | Kind::Struct(child) = &field.kind {
                walk(&here, child, found, bad);
            }
        }
    }
    let defs = Defs::builtin();
    let (mut found, mut bad) = (Vec::new(), Vec::new());
    for (g, def) in &defs.groups {
        walk(&fourcc_text(*g), def, &mut found, &mut bad);
    }
    for (name, def) in &defs.structs {
        walk(name, def, &mut found, &mut bad);
    }
    assert!(bad.is_empty(), "view= without a source: {bad:?}");
    for want in [
        "deca.colour_lower",
        "deca.colour_upper",
        "lens.reflections.tint_colour",
        "fog_a.color",
        "fog_b.color",
        "sky_fog.color",
        "lights.parameters.color",
        "obje.change_colors.initial_permutations.color_lower_bound",
        "obje.change_colors.initial_permutations.color_upper_bound",
        "obje.change_colors.functions.color_lower_bound",
        "obje.change_colors.functions.color_upper_bound",
    ] {
        assert!(
            found.iter().any(|(p, v)| p.ends_with(want) && *v == FieldView::Rgb),
            "{want} has view=rgb; found {found:?}"
        );
    }
}

/// An invented group with an engine extension area past its retail
/// `0xc` bytes, and display groups on both sides of it.
const EXTENDED: &str = "group extn 0x1c retail=0xc
  0x0 f32 speed
  0x4 f32 turn
  0x8 f32 drag
  0xc u32 extension_signature
  0x10 f32 lag beside=speed
  0x14 string marker beside=turn
  0x18 f32 push beside=speed
";

fn extended() -> Defs {
    let mut d = Defs::default();
    d.parse_into("extended", EXTENDED).unwrap();
    d
}

/// A retail record (the extension at its defaults) writes the retail
/// root, and a retail root reads back with the extension at its defaults.
#[test]
fn a_record_without_its_extension_writes_and_reads_the_retail_root() {
    let d = extended();
    let def = d.group(FourCC(*b"extn")).unwrap();
    assert_eq!(def.retail, Some(0xc));
    let mut r = default_record(def);
    r.set("speed", Val::Float(9.0)).unwrap();
    let t = encode(def, TagKey::new(FourCC(*b"extn"), "a"), &r, Region::Metadata).unwrap();
    let Body::Tree(tree) = &t.body else { panic!("a tree") };
    assert_eq!(tree.nodes[0].size, 0xc, "the retail root");
    assert_eq!(tree.nodes[0].bytes.len(), 0xc);
    assert_eq!(decode(def, &t).unwrap(), r);
    // The builder tree too.
    let b = to_built(def, &r, &mut |_: &TagKey| None).unwrap();
    assert_eq!(b.bytes.len(), 0xc);
    assert_eq!(from_built(def, &b).unwrap(), r);
}

/// A Halo 3 record that uses its extension writes the whole root with
/// the signature and the Halo 3 marker, and reads every field back.
#[test]
fn a_record_with_its_extension_writes_the_signature_and_reads_back() {
    let d = extended();
    let def = d.group(FourCC(*b"extn")).unwrap();
    let mut r = default_record(def);
    r.set("speed", Val::Float(9.0)).unwrap();
    r.set("lag", Val::Float(0.15)).unwrap();
    r.set("marker", Val::text("thrust")).unwrap();
    let t = encode_as(def, TagKey::new(FourCC(*b"extn"), "a"), &r, Region::Metadata, TagFormat::Halo3).unwrap();
    let Body::Tree(tree) = &t.body else { panic!("a tree") };
    assert_eq!(tree.format, TagFormat::Halo3);
    assert_eq!(tree.nodes[0].size, 0x1c);
    assert!(def.extension_present(TagFormat::Halo3, &tree.nodes[0].bytes));
    let back = decode(def, &t).unwrap();
    assert_eq!(back.at("extension_signature"), Some(&Val::Int(i64::from(EXTENSION_SIGNATURE))));
    assert_eq!(back.at("lag"), Some(&Val::Float(0.15)));
    assert_eq!(back.at("marker"), Some(&Val::text("thrust")));
    let b = to_built(def, &r, &mut |_: &TagKey| None).unwrap();
    assert_eq!(b.bytes.len(), 0x1c);
    assert_eq!(b.bytes[0xc..0x10], EXTENSION_SIGNATURE.to_le_bytes());
    assert_eq!(from_built(def, &b).unwrap().at("lag"), Some(&Val::Float(0.15)));
    // The marker decides, not the signature word: the same bytes in a
    // Halo 2 or Halo 1 tag carry none, a Halo 3 root without the signature
    // still does, and a retail-size root never does.
    let mut bytes = tree.nodes[0].bytes.clone();
    assert!(!def.extension_present(TagFormat::Halo2, &bytes));
    assert!(!def.extension_present(TagFormat::Halo1, &bytes));
    bytes[0xc..0x10].fill(0);
    assert!(def.extension_present(TagFormat::Halo3, &bytes));
    assert!(!def.extension_present(TagFormat::Halo3, &bytes[..0xc]));
}

/// A Halo 3 tag of a group with an extension always has the whole root,
/// even with every extension field at its default, so a reader that goes
/// by the marker never reads past a retail root; a tag of another format
/// that sets an extension field is refused, naming it.
#[test]
fn the_extension_follows_the_format_marker() {
    let d = extended();
    let def = d.group(FourCC(*b"extn")).unwrap();
    let key = TagKey::new(FourCC(*b"extn"), "a");
    let mut r = default_record(def);
    r.set("speed", Val::Float(9.0)).unwrap();
    let t = encode_as(def, key.clone(), &r, Region::Metadata, TagFormat::Halo3).unwrap();
    let tree = t.tree().unwrap();
    assert_eq!(tree.nodes[0].size, 0x1c, "a Halo 3 tag has the whole root");
    assert_eq!(decode(def, &t).unwrap().at("speed"), Some(&Val::Float(9.0)));
    for format in [TagFormat::Halo2, TagFormat::Halo1] {
        let t = encode_as(def, key.clone(), &r, Region::Metadata, format).unwrap();
        assert_eq!((t.tree().unwrap().nodes[0].size, t.format()), (0xc, format), "{format}");
    }
    r.set("lag", Val::Float(0.15)).unwrap();
    for format in [TagFormat::Halo2, TagFormat::Halo1] {
        let e = encode_as(def, key.clone(), &r, Region::Metadata, format).unwrap_err();
        assert_eq!(e.path, "lag", "{format}: {e}");
        assert!(e.why.contains("halo3"), "{format}: {e}");
    }
    assert!(encode(def, key, &r, Region::Metadata).is_err(), "encode writes a Halo 2 tag");
}

/// A root of neither size is refused.
#[test]
fn a_root_of_another_size_is_refused() {
    let d = extended();
    let def = d.group(FourCC(*b"extn")).unwrap();
    let mut tree = Tree::default();
    tree.nodes.push(Node {
        bytes: vec![0; 0x10],
        count: 1,
        size: 0x10,
        align: 4,
        fields: Vec::new(),
    });
    let t = LooseTag { key: TagKey::new(FourCC(*b"extn"), "a"), body: Body::Tree(tree) };
    assert!(decode(def, &t).unwrap_err().why.contains("root is"));
}

/// The extension agrees with the schema on its retail part only.
#[test]
fn the_schema_sees_the_retail_part() {
    let d = extended();
    let def = d.group(FourCC(*b"extn")).unwrap();
    let mut layout = def.retail_part().schema_fields().unwrap();
    assert_eq!(layout.size, 0xc);
    let a = agree(def, &layout).unwrap();
    assert!(a.missing.is_empty(), "{:?}", a.missing);
    layout.size = 0x1c;
    assert!(!agree(def, &layout).unwrap().missing.is_empty());
}

/// `beside=` lists a field after the one it names, in byte order among
/// those beside the same field; the bytes keep their order.
#[test]
fn display_groups_list_a_field_beside_the_one_it_names() {
    let d = extended();
    let def = d.group(FourCC(*b"extn")).unwrap();
    let names: Vec<&str> = def.display_order().iter().map(|&i| def.fields[i].name.as_str()).collect();
    assert_eq!(names, ["speed", "lag", "push", "turn", "marker", "drag", "extension_signature"]);
    let offsets: Vec<u32> = def.fields.iter().map(|f| f.offset).collect();
    assert_eq!(offsets, [0, 4, 8, 0xc, 0x10, 0x14, 0x18]);
    // The text form keeps both attributes.
    let text = text_of(&d, FourCC(*b"extn"));
    assert!(text.contains("retail=0xc") && text.contains("beside=speed"), "{text}");
    let mut again = Defs::default();
    again.parse_into("again", &text).unwrap();
    assert_eq!(again, d);
}

#[test]
fn bad_extensions_and_display_groups_are_refused() {
    let refuse = |text: &str, why: &str| {
        let e = Defs::default().parse_into("t", text).unwrap_err();
        assert!(e.why.contains(why), "{text}: {e}");
    };
    refuse("group extn 0x8 retail=0x4\n  0x0 f32 a\n  0x4 f32 b\n", "opens with");
    refuse("group extn 0x8 retail=0x2\n  0x0 f32 a\n  0x4 u32 extension_signature\n", "crosses");
    refuse("group extn 0x8 retail=0x8\n  0x0 f32 a\n  0x4 f32 b\n", "not below");
    refuse("struct inner 0x4 retail=0x0\n  0x0 f32 a\n", "for a group line");
    refuse("struct inner 0x4 h1=0x0\n  0x0 f32 a\n", "for a group line");
    refuse("group extn 0x10 h1=0x8\n  0x0 f32 a\n  0x4 f32 b\n  0x8 u32 h1_extension_signature\n  0xc f32 c\n", "needs retail");
    refuse("group extn 0x10 retail=0x8 h1=0x4\n  0x0 f32 a\n  0x4 f32 b\n  0x8 u32 extension_signature\n  0xc f32 c\n", "not within");
    refuse("group extn 0x10 retail=0x4 h1=0x8\n  0x0 f32 a\n  0x4 u32 extension_signature\n  0x8 f32 b\n  0xc f32 c\n", "opens with");
    refuse("group extn 0x8\n  0x0 f32 a beside=c\n  0x4 f32 b\n", "no field of that name");
    refuse("group extn 0x8\n  0x0 f32 a beside=a\n  0x4 f32 b\n", "beside itself");
    refuse("group extn 0xc\n  0x0 f32 a\n  0x4 f32 b beside=a\n  0x8 f32 c beside=b\n", "itself beside");
}

/// `vehi`'s extension: past the retail `0x300`, every field beside a
/// retail field, and a retail vehicle round-trips unchanged.
#[test]
fn the_vehi_extension_is_past_every_retail_byte() {
    let def = Defs::builtin().group(FourCC(*b"vehi")).unwrap();
    assert_eq!((def.retail, def.size), (Some(0x300), 0x3d8));
    for f in def.fields.iter().filter(|f| f.offset > 0x300) {
        let b = f.beside.as_deref().unwrap_or_else(|| panic!("{} has no display group", f.name));
        assert!(def.field(b).unwrap().offset < 0x300, "{} beside {b}", f.name);
    }
    let mut r = default_record(def);
    r.set("vehicle_type", Val::Enum(1)).unwrap();
    r.set("maximum_forward_speed", Val::Float(9.0)).unwrap();
    let t = encode(def, TagKey::new(FourCC(*b"vehi"), "v"), &r, Region::Metadata).unwrap();
    let Body::Tree(tree) = &t.body else { panic!("a tree") };
    assert_eq!(tree.nodes[0].size, 0x300, "a retail vehicle keeps the retail root");
    let back = decode(def, &t).unwrap();
    assert_eq!(back, r);
    let again = encode(def, TagKey::new(FourCC(*b"vehi"), "v"), &back, Region::Metadata).unwrap();
    assert_eq!(again, t, "decode and encode again change nothing");
}

/// One group's Halo 3 engine extension (`bipd`, `hlmt`, `jpt!`): past the
/// retail root, every field beside a retail field; a retail tag keeps its
/// retail root and round-trips unchanged; a Halo 3 tag writes the whole
/// root and reads the extension back; any other format that sets an
/// extension field is refused.
fn check_h3_extension(code: &[u8; 4], retail: u32, size: u32, retail_field: (&str, Val), extension: (&str, Val)) {
    // Halo 3's area ends where Halo 1's begins (`jpt!`), else at the size.
    let h3_end = Defs::builtin().group(FourCC(*code)).unwrap().h1.unwrap_or(size);
    let (extension_field, extension_val) = extension;
    let fc = FourCC(*code);
    let def = Defs::builtin().group(fc).unwrap();
    assert_eq!((def.retail, def.size), (Some(retail), size), "{fc:?}");
    let sig = def.fields.iter().find(|f| f.name == EXTENSION_SIGNATURE_FIELD).unwrap();
    assert_eq!(sig.offset, retail, "{fc:?}: the signature opens the area");
    for f in def.fields.iter().filter(|f| f.offset > retail && f.offset < h3_end) {
        if f.name == EXTENSION_SIGNATURE_FIELD || matches!(f.kind, Kind::Pad { .. }) {
            continue;
        }
        let b = f.beside.as_deref().unwrap_or_else(|| panic!("{} has no display group", f.name));
        assert!(def.field(b).unwrap().offset < retail, "{} beside {b}", f.name);
    }
    let (retail_name, retail_val) = retail_field;
    let key = TagKey::new(fc, "t");
    let mut r = default_record(def);
    r.set(retail_name, retail_val.clone()).unwrap();
    // A retail tag keeps the retail root and round-trips.
    let t = encode(def, key.clone(), &r, Region::Metadata).unwrap();
    let Body::Tree(tree) = &t.body else { panic!("a tree") };
    assert_eq!(tree.nodes[0].size, retail, "{fc:?}: a retail tag keeps the retail root");
    let back = decode(def, &t).unwrap();
    assert_eq!(back, r);
    assert_eq!(encode(def, key.clone(), &back, Region::Metadata).unwrap(), t);
    // An extended one reads its extension.
    r.set(extension_field, extension_val.clone()).unwrap();
    let t = encode_as(def, key.clone(), &r, Region::Metadata, TagFormat::Halo3).unwrap();
    let tree = t.tree().unwrap();
    assert_eq!(tree.nodes[0].size, h3_end, "{fc:?}: a Halo 3 tag has the root to the end of its area");
    assert!(def.extension_present(TagFormat::Halo3, &tree.nodes[0].bytes));
    let back = decode(def, &t).unwrap();
    assert_eq!(back.at(extension_field), Some(&extension_val));
    assert_eq!(back.at(retail_name), Some(&retail_val));
    assert_eq!(back.at("extension_signature"), Some(&Val::Int(i64::from(EXTENSION_SIGNATURE))));
    // Another format never carries it.
    for format in [TagFormat::Halo2, TagFormat::Halo1] {
        let e = encode_as(def, key.clone(), &r, Region::Metadata, format).unwrap_err();
        assert_eq!(e.path, extension_field, "{format}: {e}");
    }
}

/// `bipd`'s extension, `0x314..0x39c` (docs/games/h3/bipeds.md, "The
/// extension bytes").
#[test]
fn the_bipd_extension_is_past_every_retail_byte() {
    check_h3_extension(b"bipd", 0x314, 0x39c, ("jump_velocity", Val::Float(0.75)), ("gravity_scale", Val::Float(0.15)));
}

/// `scen`'s extension, `0xc4..0x104`, and `eqip`'s, `0x13c..0x1c8`: the
/// water values (docs/games/h3/objects.md, "Buoyancy").
#[test]
fn the_scen_and_eqip_extensions_are_past_every_retail_byte() {
    check_h3_extension(b"scen", 0xc4, 0x104, ("flags", Val::Flags(1)), ("water_density", Val::Float(0.5)));
    check_h3_extension(b"eqip", 0x13c, 0x1c8, ("powerup_type", Val::Int(2)), ("water_density", Val::Float(0.5)));
}

/// `bloc`'s extension, `0xc0..0x100`: the water values
/// (docs/games/h3/objects.md, "Buoyancy").
#[test]
fn the_bloc_extension_is_past_every_retail_byte() {
    check_h3_extension(b"bloc", 0xc0, 0x100, ("flags", Val::Flags(1)), ("water_density", Val::Float(0.5)));
}

/// Halo 2's damage information block names every field it types, down to
/// its sub-blocks: only untyped spans and padding keep a placeholder.
#[test]
fn hlmt_damage_information_is_named() {
    fn walk(path: &str, def: &StructDef, bad: &mut Vec<String>, named: &mut u32) {
        for f in &def.fields {
            let here = format!("{path}.{}", f.name);
            match &f.kind {
                Kind::Unknown { .. } | Kind::Pad { .. } => continue,
                Kind::Block(child) => walk(&here, child, bad, named),
                _ => {}
            }
            if f.typed_only() {
                bad.push(here);
            } else {
                *named += 1;
            }
        }
    }
    let def = Defs::builtin().group(FourCC(*b"hlmt")).unwrap();
    let info = def.child("new_damage_info").expect("the damage information block");
    let (mut bad, mut named) = (Vec::new(), 0);
    walk("new_damage_info", info, &mut bad, &mut named);
    assert!(bad.is_empty(), "typed but unnamed: {bad:?}");
    assert!(named >= 70, "{named} named fields");
    for (name, offset) in [
        ("maximum_vitality", 0x28),
        ("shield_damaged_first_person_shader", 0x7c),
        ("maximum_shield_vitality", 0x8c),
        ("damage_sections", 0xbc),
        ("shield_global_material_index", 0xcc),
        ("health_recharge_velocity", 0xd4),
        ("damage_constraints", 0xe0),
        ("overshield_shader", 0xf0),
    ] {
        assert_eq!(info.field(name).unwrap_or_else(|| panic!("{name}")).offset, offset, "{name}");
    }
}

/// `hlmt`'s damage extension, `0xfc..0x108`.
#[test]
fn the_hlmt_extension_is_past_every_retail_byte() {
    check_h3_extension(b"hlmt", 0xfc, 0x108, ("animation_group", Val::Int(7)), ("h3_damage_flags", Val::Flags(0x5)));
}

/// `matg`'s Halo 3 extension, `0x284..0x304`.
#[test]
fn the_matg_extension_is_past_every_retail_byte() {
    check_h3_extension(b"matg", 0x284, 0x304, ("english_index_count", Val::Int(5)), ("h3_stun_movement_penalty", Val::Float(0.8)));
}

/// `weap`'s Halo 3 extension, `0x31c..0x3a0` (docs/games/h3/weapon-sim.md,
/// "The extension bytes").
#[test]
fn the_weap_extension_is_past_every_retail_byte() {
    check_h3_extension(b"weap", 0x31c, 0x3a0, ("turn_on_time", Val::Float(0.5)), ("h3_weapon_type", Val::Enum(7)));
}

/// `proj`'s Halo 3 extension, `0x1a4..0x1ec`.
#[test]
fn the_proj_extension_is_past_every_retail_byte() {
    check_h3_extension(b"proj", 0x1a4, 0x1ec, ("arming_time", Val::Float(1.5)), ("fire_bomb_projection_offset", Val::Float(1.0)));
}

/// A Halo 3 record whose sidecar blocks hold one element per retail
/// element writes them and reads them back; any other format that uses a
/// block is refused. `weap`'s hold one element per trigger and barrel,
/// `matg`'s four grenade slots (docs/games/h3/weapon-sim.md, choices 2 and 4).
#[test]
fn the_sidecar_blocks_round_trip_in_a_halo3_tag() {
    let defs = Defs::builtin();
    let weap = defs.group(FourCC(*b"weap")).unwrap();
    let key = TagKey::new(FourCC(*b"weap"), "w");
    let mut r = default_record(weap);
    r.set("triggers", Val::Block(vec![default_record(weap.child("triggers").unwrap())])).unwrap();
    r.set("barrels", Val::Block(vec![default_record(weap.child("barrels").unwrap()); 2])).unwrap();
    r.set("h3_triggers", Val::Block(vec![default_record(weap.child("h3_triggers").unwrap())])).unwrap();
    r.set("h3_barrels", Val::Block(vec![default_record(weap.child("h3_barrels").unwrap()); 2])).unwrap();
    r.set("h3_triggers[0].behavior_h3", Val::Enum(6)).unwrap();
    r.set("h3_triggers[0].lock_on_hold_time", Val::Float(0.5)).unwrap();
    r.set("h3_barrels[1].look_pitch_error_power", Val::Float(2.0)).unwrap();
    let t = encode_as(weap, key.clone(), &r, Region::Metadata, TagFormat::Halo3).unwrap();
    let back = decode(weap, &t).unwrap();
    // A decoded block carries its node (`share`); compare the bytes.
    assert_eq!(encode_as(weap, key.clone(), &back, Region::Metadata, TagFormat::Halo3).unwrap(), t);
    assert_eq!(back.at("h3_triggers[0].behavior_h3"), Some(&Val::Enum(6)));
    assert_eq!(back.at("h3_barrels[1].look_pitch_error_power"), Some(&Val::Float(2.0)));
    for format in [TagFormat::Halo2, TagFormat::Halo1] {
        assert!(encode_as(weap, key.clone(), &r, Region::Metadata, format).is_err(), "{format}");
    }

    let matg = defs.group(FourCC(*b"matg")).unwrap();
    let key = TagKey::new(FourCC(*b"matg"), "g");
    let slot = default_record(matg.child("h3_grenades").unwrap());
    let mut r = default_record(matg);
    r.set("h3_grenades", Val::Block(vec![slot; 2])).unwrap();
    for (i, count) in [3, 2].into_iter().enumerate() {
        r.set(&format!("h3_grenades[{i}].maximum_count"), Val::Int(count)).unwrap();
    }
    let t = encode_as(matg, key.clone(), &r, Region::Metadata, TagFormat::Halo3).unwrap();
    let back = decode(matg, &t).unwrap();
    assert_eq!(encode_as(matg, key.clone(), &back, Region::Metadata, TagFormat::Halo3).unwrap(), t);
    assert_eq!(back.at("h3_grenades[1].maximum_count"), Some(&Val::Int(2)));
    assert!(encode_as(matg, key, &r, Region::Metadata, TagFormat::Halo2).is_err());
}

/// `jpt!`'s Halo 3 extension, `0xc8..0x114` (Halo 1's follows it).
#[test]
fn the_jpt_extension_is_past_every_retail_byte() {
    check_h3_extension(b"jpt!", 0xc8, 0x120, ("cutoff_scale", Val::Float(0.75)), ("h3_area_of_effect_spike_radius", Val::Float(0.15)));
}

/// `jpt!` has Halo 1's and Halo 3's extensions side by side: a Halo 1 tag
/// has the whole root and reads its own area (Halo 2's `stun` words stay
/// stun's); a Halo 3 tag's root stops before Halo 1's; a Halo 2 tag has
/// neither; a record that sets the other format's fields is refused; and
/// each format reads only its own area back.
#[test]
fn jpt_extensions_are_per_format() {
    let def = Defs::builtin().group(FourCC(*b"jpt!")).unwrap();
    assert_eq!((def.retail, def.h1, def.size), (Some(0xc8), Some(0x114), 0x120));
    assert_eq!(def.extension_area(TagFormat::Halo3), Some((0xc8, 0x114)));
    assert_eq!(def.extension_area(TagFormat::Halo1), Some((0x114, 0x120)));
    assert_eq!(def.extension_area(TagFormat::Halo2), None);
    assert_eq!(def.field("stun").unwrap().offset, 0x34);
    assert_eq!(def.field("maximum_stun").unwrap().offset, 0x38);
    assert_eq!(def.field("h1_damage_category").unwrap().offset, 0x118);
    assert_eq!(def.field("h1_death_impulse").unwrap().offset, 0x11c);
    for f in def.fields.iter().filter(|f| f.offset >= 0x114) {
        if f.name == H1_EXTENSION_SIGNATURE_FIELD {
            continue;
        }
        let b = f.beside.as_deref().unwrap_or_else(|| panic!("{} has no display group", f.name));
        assert!(def.field(b).unwrap().offset < 0xc8, "{} beside {b}", f.name);
    }
    let key = TagKey::new(FourCC(*b"jpt!"), "t");
    let mut r = default_record(def);
    r.set("stun", Val::Float(0.25)).unwrap();
    r.set("maximum_stun", Val::Float(0.75)).unwrap();
    // A Halo 1 tag: the whole root, Halo 1's signature only.
    let mut h1 = r.clone();
    h1.set("h1_damage_category", Val::Int(0x4831_0005)).unwrap();
    h1.set("h1_death_impulse", Val::Float(2.5)).unwrap();
    let t = encode_as(def, key.clone(), &h1, Region::Metadata, TagFormat::Halo1).unwrap();
    let tree = t.tree().unwrap();
    assert_eq!(tree.format, TagFormat::Halo1);
    assert_eq!(tree.nodes[0].size, 0x120);
    assert!(def.extension_present(TagFormat::Halo1, &tree.nodes[0].bytes));
    assert_eq!(tree.nodes[0].bytes[0xc8..0xcc], [0; 4], "Halo 3's signature is not in a Halo 1 tag");
    assert_eq!(tree.nodes[0].bytes[0x114..0x118], EXTENSION_SIGNATURE.to_le_bytes());
    let back = decode(def, &t).unwrap();
    assert_eq!(back.at("h1_damage_category"), Some(&Val::Int(0x4831_0005)));
    assert_eq!(back.at("h1_death_impulse"), Some(&Val::Float(2.5)));
    assert_eq!(back.at("stun"), Some(&Val::Float(0.25)));
    assert_eq!(back.at("maximum_stun"), Some(&Val::Float(0.75)));
    assert_eq!(back.at("h3_flags"), Some(&Val::Flags(0)));
    let e = encode_as(def, key.clone(), &h1, Region::Metadata, TagFormat::Halo2).unwrap_err();
    assert_eq!(e.path, "h1_damage_category", "{e}");
    let e = encode_as(def, key.clone(), &h1, Region::Metadata, TagFormat::Halo3).unwrap_err();
    assert_eq!(e.path, "h1_damage_category", "{e}");
    // A Halo 3 tag: the root ends before Halo 1's area; Halo 2's own stun
    // fields hold its stun.
    let mut h3 = r.clone();
    h3.set("h3_flags", Val::Flags(0x4)).unwrap();
    let t = encode_as(def, key.clone(), &h3, Region::Metadata, TagFormat::Halo3).unwrap();
    let tree = t.tree().unwrap();
    assert_eq!(tree.nodes[0].size, 0x114);
    assert!(def.extension_present(TagFormat::Halo3, &tree.nodes[0].bytes));
    assert!(!def.extension_present(TagFormat::Halo1, &tree.nodes[0].bytes));
    assert_eq!(tree.nodes[0].bytes[0xc8..0xcc], EXTENSION_SIGNATURE.to_le_bytes());
    let back = decode(def, &t).unwrap();
    assert_eq!(back.at("h3_flags"), Some(&Val::Flags(0x4)));
    assert_eq!(back.at("stun"), Some(&Val::Float(0.25)));
    assert_eq!(back.at("h1_damage_category"), Some(&Val::Int(0)));
    h3.set("h1_death_impulse", Val::Float(2.5)).unwrap();
    let e = encode_as(def, key.clone(), &h3, Region::Metadata, TagFormat::Halo3).unwrap_err();
    assert_eq!(e.path, "h1_death_impulse", "{e}");
    // A Halo 2 tag: the retail root, and stun is stun.
    let t = encode(def, key.clone(), &r, Region::Metadata).unwrap();
    assert_eq!(t.tree().unwrap().nodes[0].size, 0xc8);
    assert_eq!(decode(def, &t).unwrap(), r);
    assert!(!def.extension_present(TagFormat::Halo2, &[0; 0x120]));
    // The built root of each format ends where its area does.
    let none = &mut |_: &TagKey| None;
    assert_eq!(to_built_as(def, &r, TagFormat::Halo1, none).unwrap().bytes.len(), 0x120);
    assert_eq!(to_built_as(def, &r, TagFormat::Halo3, none).unwrap().bytes.len(), 0x114);
    assert_eq!(to_built_as(def, &r, TagFormat::Halo2, none).unwrap().bytes.len(), 0xc8);
    let built = to_built_as(def, &h1, TagFormat::Halo1, none).unwrap();
    assert_eq!(from_built(def, &built).unwrap().at("h1_damage_category"), Some(&Val::Int(0x4831_0005)));
    let mut short = built.clone();
    short.bytes.truncate(0x114);
    assert_eq!(from_built(def, &short).unwrap().at("h1_damage_category"), Some(&Val::Int(0)));
}

/// `to_built_as` writes a Halo 3 tag's whole root with its signature, even
/// with the extension at its defaults, and a Halo 2 tag's retail root.
#[test]
fn a_halo3_built_root_always_has_its_extension() {
    let d = extended();
    let def = d.group(FourCC(*b"extn")).unwrap();
    let r = default_record(def);
    let none = &mut |_: &TagKey| None;
    let h3 = to_built_as(def, &r, TagFormat::Halo3, none).unwrap();
    assert_eq!(h3.bytes.len(), 0x1c);
    assert_eq!(h3.bytes[0xc..0x10], EXTENSION_SIGNATURE.to_le_bytes());
    assert_eq!(to_built_as(def, &r, TagFormat::Halo2, none).unwrap().bytes.len(), 0xc);
    assert_eq!(to_built(def, &r, none).unwrap().bytes.len(), 0xc);
    let mut used = r.clone();
    used.set("lag", Val::Float(1.0)).unwrap();
    assert!(to_built_as(def, &used, TagFormat::Halo2, none).is_err(), "Halo 2 has no extension");
    assert_eq!(to_built_as(def, &used, TagFormat::Halo3, none).unwrap().bytes.len(), 0x1c);
}

/// `mach` and `ctrl` end in an extension past every retail byte, shown
/// beside a retail field; Halo 3's machine flag bits 3 to 5 are named in the
/// retail word; a retail device round-trips unchanged
/// (docs/engine/sim-objects/devices.md).
#[test]
fn the_device_extensions_are_past_every_retail_byte() {
    for (group, retail, size, beside) in [(b"mach", 0x134, 0x178, "machine_flags"), (b"ctrl", 0x140, 0x148, "control_trigger")] {
        let def = Defs::builtin().group(FourCC(*group)).unwrap();
        assert_eq!((def.retail, def.size), (Some(retail), size));
        let f = def.field("h3_device_flags").unwrap();
        assert_eq!((f.offset, f.beside.as_deref()), (retail + 4, Some(beside)));
        assert_eq!(def.field("extension_signature").unwrap().offset, retail);
        let mut r = default_record(def);
        let key = TagKey::new(FourCC(*group), "d");
        let t = encode(def, key.clone(), &r, Region::Metadata).unwrap();
        let Body::Tree(tree) = &t.body else { panic!("a tree") };
        assert_eq!(tree.nodes[0].size, retail, "a retail device keeps the retail root");
        assert_eq!(decode(def, &t).unwrap(), r);
        r.set("h3_device_flags", Val::Flags(4)).unwrap();
        let h3 = encode_as(def, key, &r, Region::Metadata, TagFormat::Halo3).unwrap();
        let Body::Tree(tree) = &h3.body else { panic!("a tree") };
        assert_eq!(tree.nodes[0].size, size);
        assert_eq!(decode(def, &h3).unwrap().at("h3_device_flags"), Some(&Val::Flags(4)));
    }
    let def = Defs::builtin().group(FourCC(*b"mach")).unwrap();
    let Kind::Flags { bits, .. } = &def.field("machine_flags").unwrap().kind else { panic!("flags") };
    let names: Vec<&str> = bits.iter().map(String::as_str).collect();
    assert_eq!(
        names,
        ["pathfinding_obstacle", "but_not_when_open", "elevator", "h3_portal_blocker", "h3_not_pathfinding_mobile", "h3_default_occlusion_bounds"]
    );
}

#[test]
fn reserved_storage_survives_a_definition_round_trip() {
    let group = FourCC(*b"test");
    let mut defs = Defs::default();
    defs.parse_into("test", "group test 0x8\n  0x0 u8[8] descriptor reserved=1\n").unwrap();
    let field = defs.group(group).unwrap().field("descriptor").unwrap();
    assert!(field.reserved && !field.runtime && !field.typed_only());
    let mut copy = Defs::default();
    copy.parse_into("copy", &text_of(&defs, group)).unwrap();
    assert_eq!(copy, defs);
    for invalid in ["u32 value reserved=2", "datum owner reserved=1", "u32 tint view=argb8 reserved=1"] {
        let text = format!("group test 0x4\n  0x0 {invalid}\n");
        assert!(Defs::default().parse_into("test", &text).unwrap_err().to_string().contains("reserved"));
    }
}

#[test]
fn ranges_parse_print_back_and_name_what_is_out_of_them() {
    let d = attr_defs();
    let g = d.group(FourCC(*b"test")).unwrap();
    let delay = g.field("delay").unwrap().range.unwrap();
    assert_eq!(delay, Range { min: Some(0.0), max: None, step: Some(0.5) });
    let level = g.field("level").unwrap().range.unwrap();
    assert_eq!((level.min, level.max), (Some(-1.0), None));
    let full = g.field("percent_full").unwrap().range.unwrap();
    assert_eq!((full.min, full.max, full.step), (Some(0.0), Some(100.0), Some(1.0)));
    assert_eq!(g.field("spare").unwrap().range, None);
    let text = text_of(&d, FourCC(*b"test"));
    assert!(text.contains("min=0 max=100 step=1"), "{text}");
    assert!(text.contains("unit=index min=-1"), "{text}");
    // Out of range: below min or above max; a step is not checked.
    assert!(full.outside(101.0) && full.outside(-1.0) && !full.outside(50.5));
    assert!(level.outside(-2.0) && !level.outside(30000.0));
    assert_eq!(full.words(Some(Unit::Percent)), "0 to 100 percent");
    assert_eq!(level.words(None), "at least -1");
    assert_eq!(Range { min: None, max: Some(90.0), step: None }.words(Some(Unit::Degrees)), "at most 90 degrees");
    // The registry carries it to the editors.
    let reg = crate::registry::Registry::build(&crate::schema::Schema::default(), &d);
    let layout = reg.group(FourCC(*b"test")).unwrap();
    let f = layout.fields.iter().find(|f| f.name == "percent_full").unwrap();
    assert_eq!(f.range, Some(full));
}

#[test]
fn wrong_ranges_are_refused_with_the_line() {
    let cases: &[(&str, &str)] = &[
        ("0x0 f32 a min=low", "min=low: a number"),
        ("0x0 f32 a max=inf", "a finite number"),
        ("0x0 f32 a min=2 max=1", "above max"),
        ("0x0 f32 a step=0", "step needs a number above 0"),
        ("0x0 i16 a min=0.5", "whole numbers"),
        ("0x0 u8 a max=300", "outside the field's storage"),
        ("0x0 u16 a min=-1", "outside the field's storage"),
        ("0x0 enum8 a values=x|y max=1", "numeric"),
        ("0x0 string a min=0", "numeric"),
    ];
    for (line, why) in cases {
        let text = format!("group test 0x8\n  {line}\n  0x4 u32 tail");
        let error = Defs::default().parse_into("invented", &text).expect_err(line);
        assert!(error.why.contains(why), "{line}: {error}");
        assert_eq!(error.line, 2, "{line}");
    }
}
