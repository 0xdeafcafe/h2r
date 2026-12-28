//! The web editor's document and command set on a small built map, with a
//! registry of its own: no game data.

use super::*;
use crate::doc::WebDoc;
use map::build::{Block, TagPayload, TagSet};
use map::{CacheType, Map};
use std::collections::BTreeMap;
use std::io::Cursor;
use tags::registry::{Hint, Registry};

fn cc(b: &[u8; 4]) -> FourCC {
    FourCC(*b)
}

fn field(offset: u32, name: &str, named: bool, kind: Kind) -> Field {
    Field {
        offset,
        name: name.to_owned(),
        section: String::new(),
        named,
        kind,
        meaning: String::new(),
        doc: None,
        applies: None,
        label: None,
        unit: None,
        reserved: false,
        axes: Vec::new(),
        view: None,
        range: None,
    }
}

fn layout(name: &str, size: u32, fields: Vec<Field>) -> Arc<Layout> {
    Arc::new(Layout {
        name: name.to_owned(),
        size,
        align: 4,
        fields,
        title: None,
        section_titles: BTreeMap::new(),
        section_notes: BTreeMap::new(),
    })
}

/// A `thng` group: one field of each kind the editor writes, a list of
/// two `part` elements, a data reference, an unnamed word and padding.
pub(crate) fn registry() -> &'static Registry {
    let part = layout(
        "part",
        8,
        vec![
            field(0, "weight", true, Kind::Float { count: 1, hint: Hint::Plain }),
            field(4, "+0x4", false, Kind::Unknown { len: 4 }),
        ],
    );
    let thing = layout(
        "thng",
        0x30,
        vec![
            field(0, "speed", true, Kind::Float { count: 1, hint: Hint::Plain }),
            field(4, "count", true, Kind::Int { bytes: 2, signed: false, count: 1 }),
            field(6, "mode", true, Kind::Enum { bytes: 2, values: vec!["off".into(), "on".into(), "auto".into()] }),
            field(8, "flags", true, Kind::Flags { bytes: 4, bits: vec!["glows".into(), "_".into(), "hums".into()] }),
            field(0xc, "label", true, Kind::StringId),
            field(0x10, "target", true, Kind::TagRef { groups: vec![cc(b"matg")] }),
            field(0x18, "parts", true, Kind::Block(part)),
            field(0x20, "blob", true, Kind::Data),
            field(0x28, "+0x28", false, Kind::Unknown { len: 4 }),
            field(0x2c, "pad +0x2c", false, Kind::Pad { len: 4 }),
        ],
    );
    let mut r = Registry::default();
    r.groups.insert(cc(b"thng"), thing);
    Box::leak(Box::new(r))
}

pub(crate) const THING: &str = "thng:invented\\thing";

/// The built map's bytes.
pub(crate) fn tiny() -> Vec<u8> {
    let mut set = TagSet::new(CacheType::Multiplayer, "tiny", "invented\\scenarios\\tiny");
    for g in [b"matg", b"scnr", b"thng"] {
        set.add_group(cc(g), None, None);
    }
    set.strings = vec![Some(String::new()), Some("existing".into()), Some("other".into())];
    let globals = set.add_tag(cc(b"matg"), "globals\\globals", TagPayload::Built(Block::zeroed(0x40))).unwrap();
    let scenario =
        set.add_tag(cc(b"scnr"), "invented\\scenarios\\tiny", TagPayload::Built(Block::zeroed(0x3e0))).unwrap();
    let mut parts = Block::zeroed(0x10);
    parts.put_f32(0, 1.0).put_f32(8, 2.0);
    let mut thing = Block::zeroed(0x30);
    thing
        .put_f32(0, 1.5)
        .put_u16(4, 7)
        .put_u16(6, 1)
        .put_u32(8, 0b101)
        .string_id(0xc, "existing")
        .tag_ref(0x10, globals)
        .block(0x18, 2, parts)
        .data(0x20, Block::new(b"blob".to_vec()));
    set.add_tag(cc(b"thng"), "invented\\thing", TagPayload::Built(thing)).unwrap();
    set.scenario = scenario;
    set.globals = globals;
    set.build().unwrap().0
}

fn open(bytes: Vec<u8>) -> (Map<Cursor<Vec<u8>>>, WebDoc) {
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let doc = WebDoc::load(&mut map, registry()).unwrap();
    (map, doc)
}

fn run(doc: &mut WebDoc, method: &str, params: Value) -> Value {
    call(Some(doc), method, &params).unwrap_or_else(|e| panic!("{method} {params}: {e}"))
}

fn refused(doc: &mut WebDoc, method: &str, params: Value) -> String {
    call(Some(doc), method, &params).expect_err("refused")
}

/// The row named `name` of a `tag.data` answer.
fn row<'a>(fields: &'a Value, name: &str) -> &'a Value {
    fields["fields"].as_array().unwrap().iter().find(|r| r["name"] == name).unwrap_or_else(|| panic!("no row {name}"))
}

#[test]
fn fixed_text_is_read_and_written_as_a_string() {
    let (_, doc) = open(tiny());
    let name = field(0, "name", true, Kind::Text { len: 4 });
    assert_eq!(value_of(&doc, &name, b"all\0"), json!("all"));
    let (_, bytes) = encode(&doc, &name, 0, &json!("a")).unwrap();
    assert_eq!(bytes, b"a\0\0\0");
    assert!(encode(&doc, &name, 0, &json!("full")).is_err());
}

#[test]
fn fields_read_through_the_registry() {
    let (_, mut doc) = open(tiny());
    let f = run(&mut doc, method::TAG_DATA, json!({ "tag": THING }));
    assert_eq!(row(&f, "speed")["value"], json!(1.5));
    assert_eq!(row(&f, "count")["value"], json!(7));
    assert_eq!(row(&f, "mode")["value"], json!("on"));
    assert_eq!(row(&f, "mode")["choices"][2]["name"], json!("auto"));
    assert_eq!(row(&f, "flags")["value"], json!(["glows", "hums"]));
    assert_eq!(row(&f, "flags")["bits"], json!([{ "bit": 0, "name": "glows" }, { "bit": 2, "name": "hums" }]));
    assert_eq!(row(&f, "label")["value"], json!("existing"));
    assert_eq!(row(&f, "target")["value"], json!("matg:globals\\globals"));
    assert_eq!(row(&f, "parts")["count"], json!(2));
    assert_eq!(row(&f, "parts")["read_only"], json!(STRUCTURAL));
    assert_eq!(row(&f, "blob")["value"], json!(hex(b"blob")));
    assert_eq!(row(&f, "speed")["editable"], json!(true));
    // Named rows first, padding last.
    let names: Vec<&str> = f["fields"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names.first(), Some(&"speed"));
    assert_eq!(names.last(), Some(&"pad +0x2c"));
    let named = run(&mut doc, method::TAG_DATA, json!({ "tag": THING, "unnamed": false }));
    assert!(named["fields"].as_array().unwrap().iter().all(|r| r["named"] == true));
}

#[test]
fn a_set_is_one_undo_step() {
    let (_, mut doc) = open(tiny());
    let set = run(&mut doc, method::TAG_SET, json!({ "tag": THING, "path": "speed", "value": 2.25 }));
    assert_eq!(set["value"], json!(2.25));
    let status = run(&mut doc, method::STATUS, json!({}));
    assert_eq!((status["edited"].clone(), status["can_undo"].clone()), (json!(1), json!(true)));
    let speed = |doc: &mut WebDoc| row(&run(doc, method::TAG_DATA, json!({ "tag": THING })), "speed").clone();
    assert_eq!(speed(&mut doc)["edited"], json!(true));
    assert_eq!(speed(&mut doc)["file_value"], json!(1.5));
    let undone = run(&mut doc, method::DOC_UNDO, json!({}));
    assert_eq!((undone["done"].clone(), undone["can_redo"].clone()), (json!(true), json!(true)));
    assert_eq!(speed(&mut doc)["value"], json!(1.5));
    assert_eq!(speed(&mut doc)["edited"], json!(false));
    assert!(doc.patches().is_empty());
    run(&mut doc, method::DOC_REDO, json!({}));
    assert_eq!(speed(&mut doc)["value"], json!(2.25));
}

#[test]
fn values_take_the_forms_they_show() {
    let (_, mut doc) = open(tiny());
    let set = |doc: &mut WebDoc, path: &str, value: Value| {
        run(doc, method::TAG_SET, json!({ "tag": THING, "path": path, "value": value }))["value"].clone()
    };
    assert_eq!(set(&mut doc, "mode", json!("auto")), json!("auto"));
    assert_eq!(set(&mut doc, "mode", json!(0)), json!("off"));
    assert_eq!(set(&mut doc, "flags", json!(["hums", "bit5"])), json!(["hums", "bit5"]));
    assert_eq!(set(&mut doc, "label", json!("other")), json!("other"));
    assert_eq!(set(&mut doc, "target", Value::Null), Value::Null);
    assert_eq!(set(&mut doc, "+0x28", json!(0xdead_beef_u32)), json!(0xdead_beef_u32));
    assert_eq!(set(&mut doc, "blob", json!(hex(b"BLOB"))), json!(hex(b"BLOB")));
}

#[test]
fn bad_values_and_structural_fields_are_refused() {
    let (_, mut doc) = open(tiny());
    let no = |doc: &mut WebDoc, path: &str, value: Value| {
        refused(doc, method::TAG_SET, json!({ "tag": THING, "path": path, "value": value }))
    };
    assert!(no(&mut doc, "parts", json!(3)).contains("Set by the editor"));
    assert!(no(&mut doc, "count", json!(70000)).contains("out of range"));
    assert!(no(&mut doc, "count", json!(1.5)).contains("whole number"));
    assert!(no(&mut doc, "mode", json!("sideways")).contains("no value"));
    assert!(no(&mut doc, "label", json!("missing")).contains("does not add strings"));
    assert!(no(&mut doc, "target", json!(THING)).contains("allowed group"));
    assert!(no(&mut doc, "blob", json!("00")).contains("4 bytes wanted"));
    assert!(no(&mut doc, "nothing", json!(1)).contains("no field"));
    // The scenario belongs to a tool the web editor does not have; the
    // globals have no layout in this registry.
    let scenario = "scnr:invented\\scenarios\\tiny";
    assert!(refused(&mut doc, method::TAG_DATA, json!({ "tag": scenario })).contains("changed in World"));
    assert!(refused(&mut doc, method::TAG_DATA, json!({ "tag": "matg:globals\\globals" })).contains("no layout"));
    assert!(!doc.can_undo());
}

#[test]
fn list_elements_are_reached_by_path() {
    let (_, mut doc) = open(tiny());
    let list = run(&mut doc, method::TAG_ELEMENTS, json!({ "tag": THING, "path": "parts" }));
    assert_eq!(list["count"], json!(2));
    assert_eq!(list["elements"][1]["path"], json!("parts[1]"));
    let second = run(&mut doc, method::TAG_DATA, json!({ "tag": THING, "path": "parts[1]" }));
    assert_eq!(row(&second, "weight")["value"], json!(2.0));
    assert_eq!(row(&second, "weight")["path"], json!("parts[1].weight"));
    // By offset, as an unnamed field would be named.
    let set = run(&mut doc, method::TAG_SET, json!({ "tag": THING, "path": "+0x18[1].weight", "value": 3.0 }));
    assert_eq!(set["path"], json!("parts[1].weight"));
    let first = run(&mut doc, method::TAG_DATA, json!({ "tag": THING, "path": "parts[0]" }));
    assert_eq!(row(&first, "weight")["value"], json!(1.0));
    assert!(refused(&mut doc, method::TAG_DATA, json!({ "tag": THING, "path": "parts[2]" })).contains("2 elements"));
}

#[test]
fn the_save_writes_the_edits_and_nothing_else() {
    let source = tiny();
    let (mut map, mut doc) = open(source.clone());
    run(&mut doc, method::TAG_SET, json!({ "tag": THING, "path": "mode", "value": "auto" }));
    run(&mut doc, method::TAG_SET, json!({ "tag": THING, "path": "parts[1].weight", "value": 4.5 }));
    let diff = run(&mut doc, method::DOC_DIFF, json!({}));
    assert_eq!(diff["patches"].as_array().unwrap().len(), 2);
    let mut out = Cursor::new(Vec::new());
    let written = doc.save(&mut map, &mut out).unwrap();
    let saved = out.into_inner();
    assert_eq!(written as usize, saved.len());
    assert_eq!(saved.len(), source.len());
    // The edited bytes and the header checksum differ; nothing else.
    let changed = source.iter().zip(&saved).filter(|(a, b)| a != b).count();
    assert!((1..=2 + 4 + 4).contains(&changed), "{changed} bytes changed");
    let (mut reread, mut again) = open(saved);
    reread.validate_checksum().unwrap();
    let f = run(&mut again, method::TAG_DATA, json!({ "tag": THING }));
    assert_eq!(row(&f, "mode")["value"], json!("auto"));
    assert_eq!(row(&f, "mode")["edited"], json!(false));
    let part = run(&mut again, method::TAG_DATA, json!({ "tag": THING, "path": "parts[1]" }));
    assert_eq!(row(&part, "weight")["value"], json!(4.5));
}

#[test]
fn tags_are_listed_and_found() {
    let (_, mut doc) = open(tiny());
    let all = run(&mut doc, method::TAG_LIST, json!({}));
    assert_eq!(all["total"], json!(3));
    let things = run(&mut doc, method::TAG_LIST, json!({ "group": "thng" }));
    assert_eq!(things["tags"][0]["name"], json!("invented\\thing"));
    assert_eq!(things["tags"][0]["access"], json!("edit"));
    let id = things["tags"][0]["id"].as_str().unwrap().to_owned();
    let by_id = run(&mut doc, method::TAG_DATA, json!({ "tag": id }));
    assert_eq!(row(&by_id, "count")["value"], json!(7));
    let named = run(&mut doc, method::TAG_LIST, json!({ "name": "THING" }));
    assert_eq!(named["total"], json!(1));
    assert!(refused(&mut doc, method::TAG_DATA, json!({ "tag": "thng:nothing" })).contains("no tag"));
}

#[test]
fn without_a_map_only_the_session_answers() {
    assert!(call(None, method::METHODS, &json!({})).unwrap()["methods"].as_array().unwrap().len() == METHODS.len());
    assert_eq!(call(None, method::STATUS, &json!({})).unwrap()["map"], Value::Null);
    assert!(call(None, method::TAG_LIST, &json!({})).is_err());
    let (_, mut doc) = open(tiny());
    assert!(refused(&mut doc, "tag.nonsense", json!({})).contains("session.methods"));
}

#[test]
fn requests_arrive_as_text() {
    let (_, mut doc) = open(tiny());
    let text = format!(r#"{{"method":"tag.set","params":{{"tag":{THING:?},"path":"count","value":9}}}}"#);
    assert_eq!(call_text(Some(&mut doc), &text).unwrap()["value"], json!(9));
    assert!(call_text(Some(&mut doc), r#"{"method":"session.status"}"#).unwrap()["can_undo"] == true);
    assert!(call_text(Some(&mut doc), "not json").unwrap_err().starts_with("request:"));
    assert!(call_text(Some(&mut doc), "{}").unwrap_err().contains("no method"));
}

#[test]
fn a_map_opens_from_a_region_of_a_reader() {
    // The map at an offset inside a larger file, as in a disc image.
    let map = tiny();
    let mut image = vec![0u8; 0x1000];
    image.extend_from_slice(&map);
    let doc = crate::doc_open(Cursor::new(image), 0x1000, map.len() as u64).unwrap();
    assert_eq!(doc.name, "tiny");
    assert_eq!(doc.tags().len(), 3);
}

#[test]
fn the_names_are_studios() {
    use studio_proto::method as m;
    let pairs = [
        (method::STATUS, m::STATUS),
        (method::METHODS, m::METHODS),
        (method::TAG_LIST, m::TAG_LIST),
        (method::TAG_DATA, m::TAG_DATA),
        (method::TAG_ELEMENTS, m::TAG_ELEMENTS),
        (method::TAG_SET, m::TAG_SET),
        (method::DOC_UNDO, m::DOC_UNDO),
        (method::DOC_REDO, m::DOC_REDO),
        (method::DOC_DIFF, m::DOC_DIFF),
    ];
    for (ours, studio) in pairs {
        assert_eq!(ours, studio);
    }
    assert_eq!(METHODS.len(), pairs.len());
}

#[test]
fn hex_round_trips() {
    assert_eq!(parse_hex(&hex(&[0, 0x7f, 0xff])), Some(vec![0, 0x7f, 0xff]));
    assert_eq!(parse_hex("0"), None);
    assert_eq!(parse_hex("zz"), None);
}
