//! An invented layout and data tree with no external assets.

use campaign_evolved_tags::{Definition, Value, decode};

const DEFINITION: &str = r#"{
    "name": "sample", "tag": "test", "version": 1, "block": "root_block",
    "blocks": {
        "root_block": {"max_count": 1, "struct": "root"},
        "elements": {"max_count": 2, "struct": "element"}
    },
    "arrays": {"pair": {"count": 2, "struct": "element"}},
    "structs": {
        "root": {"size": 113, "fields": [
            {"type": "long_integer", "name": "number:wu#metadata"},
            {"type": "pad", "name": "padding", "definition": 2},
            {"type": "block", "name": "items", "definition": "elements"},
            {"type": "struct", "name": "inner", "definition": "element"},
            {"type": "array", "name": "pair", "definition": "pair"},
            {"type": "tag_reference", "name": "reference", "definition": {}},
            {"type": "data", "name": "blob", "definition": "blob_data"},
            {"type": "mystery", "name": "unknown"},
            {"type": "string_id", "name": "id"},
            {"type": "real_rgb_color", "name": "rgb"},
            {"type": "real_argb_color", "name": "argb"},
            {"type": "tag", "name": "group"},
            {"type": "rectangle_2d", "name": "rectangle"},
            {"type": "terminator"}
        ]},
        "element": {"size": 4, "fields": [
            {"type": "long_integer", "name": "number"},
            {"type": "terminator"}
        ]}
    }
}"#;

fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn chunk(into: &mut Vec<u8>, magic: &[u8; 4], header: u32, body: &[u8]) {
    into.extend(magic);
    into.extend(words(&[header, body.len() as u32]));
    into.extend(body);
}

fn string(table: &mut Vec<u8>, value: &str) -> u32 {
    let offset = table.len() as u32;
    table.extend(value.as_bytes());
    table.push(0);
    offset
}

fn payload(count: u32) -> Vec<u8> {
    payload_with_string_id(count, 42, b"example")
}

fn payload_with_string_id(count: u32, id: u32, id_text: &[u8]) -> Vec<u8> {
    let mut strings = Vec::new();
    let mut types = Vec::new();
    let mut fields = Vec::new();
    for (index, (ty, width, children, name, arg)) in [
        ("long integer", 4, 0, "number", 0),
        ("pad", 0, 0, "padding", 2),
        ("block", 12, 1, "items", 0),
        ("struct", 0, 1, "inner", 1),
        ("array", 0, 0, "pair", 0),
        ("tag reference", 16, 1, "reference", 0),
        ("data", 20, 1, "blob", 0),
        ("mystery", 3, 0, "unknown", 0),
        ("string id", 4, 1, "id", 0),
        ("real rgb color", 12, 0, "rgb", 0),
        ("real argb color", 16, 0, "argb", 0),
        ("tag", 4, 0, "group", 0),
        ("rectangle 2d", 8, 0, "rectangle", 0),
        ("terminator X", 0, 0, "", 0),
    ]
    .into_iter()
    .enumerate()
    {
        types.extend(words(&[string(&mut strings, ty), width, children]));
        fields.extend(words(&[string(&mut strings, name), index as u32, arg]));
    }
    // Both structs share the terminator type and number's layout.
    fields.extend_from_within(..12);
    fields.extend_from_within(13 * 12..14 * 12);
    let mut structs = vec![0; 16];
    structs.extend(words(&[string(&mut strings, "root"), 0, 0]));
    structs.extend([0; 16]);
    structs.extend(words(&[string(&mut strings, "element"), 14, 0]));
    let array_name = string(&mut strings, "pair");
    let elements = string(&mut strings, "elements");
    let root_block = string(&mut strings, "root_block");
    let mut layout = Vec::new();
    chunk(&mut layout, b"*rts", 0, &strings);
    for magic in [b"x+zs", b"][zs", b"nbsc", b"mntd"] {
        chunk(&mut layout, magic, 0, &[]);
    }
    chunk(&mut layout, b"!rra", 0, &words(&[array_name, 2, 1]));
    chunk(&mut layout, b"tfgt", 0, &types);
    chunk(&mut layout, b"sarg", 0, &fields);
    chunk(
        &mut layout,
        b"2vlb",
        0,
        &words(&[elements, 2, 1, root_block, 1, 0]),
    );
    chunk(&mut layout, b"2vcr", 0, &[]);
    chunk(&mut layout, b"[==]", 0, &[]);
    chunk(&mut layout, b"4vts", 0, &structs);

    let mut top = words(&[1, 0, (-17_i32) as u32]);
    top.extend([0; 2]);
    top.extend(words(&[count, 0, 0, 4, 5, 6]));
    top.extend([0; 16]);
    top.extend(words(&[4, 0, 0, 0, 0]));
    top.extend([11, 12, 13]);
    top.extend(words(&[id]));
    for channel in [0.125_f32, 0.25, 0.5, 1.0, 0.25, 0.5, 0.75] {
        top.extend(channel.to_le_bytes());
    }
    top.extend(b"paew");
    for coordinate in [-2_i16, 3, 21, 33] {
        top.extend(coordinate.to_le_bytes());
    }

    let mut children = Vec::new();
    let mut block = words(&[count, 1]);
    block.extend((0..count.min(2)).flat_map(|value| (7 + value).to_le_bytes()));
    chunk(&mut children, b"lbgt", 0, &block);
    chunk(&mut children, b"tsgt", 0, &[]);
    chunk(&mut children, b"frgt", 0, b"tsetexample\\tag");
    chunk(&mut children, b"adgt", 0, &[1, 2, 3, 4]);
    chunk(&mut children, b"isgt", 0, id_text);
    chunk(&mut top, b"tsgt", children.len() as u32, &children);
    let mut data = Vec::new();
    chunk(&mut data, b"lbgt", 0, &top);
    let mut payload = vec![0; 0xa4];
    payload[0x30..0x38].copy_from_slice(b"tset\x01\x00\x00\x00");
    payload[0x3c..0x44].copy_from_slice(b"MALB!gat");
    chunk(&mut payload, b"ylgt", 4, &layout);
    chunk(&mut payload, b"tadb", 1, &data);
    payload
}

#[test]
fn decodes_typed_children_and_keeps_unknown_bytes() {
    let def = Definition::from_json(DEFINITION).unwrap();
    let root_def = def.root_struct().unwrap();
    assert_eq!(root_def.fields[0].full_name, "number:wu#metadata");
    assert_eq!(root_def.fields[0].name, "number");
    assert_eq!(def.block_struct("elements").unwrap().size, 4);
    let tag = decode(&payload(2), &def).unwrap();
    assert_eq!((tag.group.as_str(), tag.version), ("test", 1));
    let root = tag.root;
    assert_eq!(root.fields.len(), 12);
    assert_eq!(root.integer("number"), Some(-17));
    assert_eq!(root.field("items").unwrap().definition, "elements");
    assert_eq!(root.block("items").unwrap()[1].integer("number"), Some(8));
    assert_eq!(root.structure("inner").unwrap().integer("number"), Some(4));
    assert_eq!(root.array("pair").unwrap()[1].integer("number"), Some(6));
    let reference = root.reference("reference").unwrap();
    assert_eq!(
        (reference.group.as_str(), reference.path.as_str()),
        ("test", r"example\tag")
    );
    assert_eq!(root.data("blob"), Some([1, 2, 3, 4].as_slice()));
    assert_eq!(root.string_id("id"), Some(42));
    assert_eq!(root.string_id_text("id"), Some("example"));
    assert!(matches!(
        root.get("rgb"),
        Some(Value::RealRgb([0.125, 0.25, 0.5]))
    ));
    assert!(matches!(
        root.get("argb"),
        Some(Value::RealArgb([1.0, 0.25, 0.5, 0.75]))
    ));
    assert!(matches!(root.get("group"), Some(Value::TagGroup(code)) if code == b"weap"));
    assert!(matches!(
        root.get("rectangle"),
        Some(Value::Rectangle2([-2, 3, 21, 33]))
    ));
    assert!(matches!(root.get("unknown"), Some(Value::Raw(bytes)) if bytes == &[11, 12, 13]));
    let empty = decode(&payload(0), &def).unwrap();
    assert!(empty.root.block("items").unwrap().is_empty());
}

#[test]
fn campaign_evolved_string_id_text_preserves_zero_ids_empty_unicode_and_non_utf8_children() {
    let def = Definition::from_json(DEFINITION).unwrap();
    for (bytes, expected) in [
        (b"body".as_slice(), Some("body")),
        (b"".as_slice(), Some("")),
        ("épaule".as_bytes(), Some("épaule")),
        ([0xff, 0x80, 0].as_slice(), None),
        (b"body\0trailing".as_slice(), Some("body\0trailing")),
    ] {
        let tag = decode(&payload_with_string_id(2, 0, bytes), &def).unwrap();
        assert_eq!(tag.root.string_id("id"), Some(0));
        assert_eq!(tag.root.string_id_text("id"), expected);
        let Some(Value::StringIdText {
            id,
            bytes: retained,
        }) = tag.root.get("id")
        else {
            panic!("expected a text-bearing string ID");
        };
        assert_eq!(*id, 0);
        assert_eq!(retained, bytes);
        assert_eq!(tag.root.string_id("number"), None);
        assert_eq!(tag.root.string_id_text("missing"), None);
    }
}

#[test]
fn campaign_evolved_inline_only_string_ids_keep_the_numeric_api() {
    let root = campaign_evolved_tags::Struct {
        fields: vec![campaign_evolved_tags::Field {
            name: "node".into(),
            ty: "string_id".into(),
            definition: String::new(),
            value: Value::StringId(42),
        }],
    };
    assert_eq!(root.string_id("node"), Some(42));
    assert_eq!(root.string_id_text("node"), None);
}

#[test]
fn rejects_bad_counts_and_trailing_or_truncated_payloads() {
    let def = Definition::from_json(DEFINITION).unwrap();
    assert!(decode(&payload(3), &def).is_err());
    let mut bytes = payload(2);
    for end in 0..bytes.len() {
        assert!(
            decode(&bytes[..end], &def).is_err(),
            "accepted prefix of {end} bytes"
        );
    }
    bytes.push(0);
    assert!(decode(&bytes, &def).is_err());
}
