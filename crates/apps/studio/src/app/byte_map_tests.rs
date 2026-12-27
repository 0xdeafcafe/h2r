//! The Bytes lens's model on the invented weapon of `tag_tests`: speed
//! 2.5, flags, mode `auto`, two parts (an itmc reference and a value).
use super::*;
use crate::app::tag_tests::{self, PARTS, WEAP, weap_id};
use crate::app::{Action, App, byte_place};

struct Temp(std::path::PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-bytes-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app(name: &str) -> (App, Temp) {
    let t = Temp::new(name);
    let (app, ..) = tag_tests::app(&t.0);
    (app, t)
}

fn paths(m: &ByteMap) -> Vec<&str> {
    m.nodes.iter().map(|n| n.path.as_str()).collect()
}

#[test]
fn the_map_walks_fields_elements_and_their_fields_in_tree_order() {
    let (app, _t) = app("map");
    let doc = app.shown_tags();
    let m = ByteMap::build(doc, weap_id());
    assert_eq!((m.base, m.size), (WEAP, 0x40));
    assert_eq!(
        paths(&m),
        [
            "speed",
            "flags",
            "mode",
            "parts",
            "parts[0]",
            "parts[0].item",
            "parts[0].value",
            "parts[1]",
            "parts[1].item",
            "parts[1].value",
        ]
    );
    let parts = &m.nodes[3];
    assert_eq!((parts.target, parts.count, parts.end), (Some(PARTS), 2, 10));
    assert_eq!(m.nodes[7].kind, NodeKind::Element);
    assert_eq!((m.nodes[7].address, m.nodes[7].len), (PARTS + 0xc, 0xc));
    assert_eq!(m.nodes[3].tone(), Tone::Pointer);
    assert_eq!(m.nodes[5].tone(), Tone::Reference);
    assert_eq!(m.nodes[2].tone(), Tone::Choice);
    assert_eq!(m.nodes[0].tone(), Tone::Number);
    assert!(!m.truncated);
}

#[test]
fn a_byte_belongs_to_its_field_and_its_ancestors_lead_to_it() {
    let (app, _t) = app("leaf");
    let m = ByteMap::build(app.shown_tags(), weap_id());
    let path = |a: u32| m.leaf_at(a).map(|i| m.nodes[i].path.clone());
    assert_eq!(path(WEAP + 7).as_deref(), Some("mode"));
    assert_eq!(path(PARTS + 0xc + 9).as_deref(), Some("parts[1].value"));
    assert_eq!(path(PARTS + 0x18), None, "past the last element nothing claims a byte");
    let value = m.by_path("parts[1].value").unwrap();
    assert_eq!(m.ancestors(value), [3, 7, value]);
    let spanned: Vec<&str> = m.leaves_in(WEAP + 2, 6).map(|i| m.nodes[i].path.as_str()).collect();
    assert_eq!(spanned, ["speed", "flags", "mode"]);
}

#[test]
fn a_reference_names_its_tag_and_a_value_reads_as_the_fields_panel_does() {
    let (app, _t) = app("refs");
    let doc = app.shown_tags();
    let m = ByteMap::build(doc, weap_id());
    let item = m.by_path("parts[0].item").unwrap();
    let bytes = doc.read(weap_id(), m.nodes[item].address, 8).unwrap();
    assert_eq!(reference_target(doc, &m.nodes[item], &bytes), Some(scenario_edit::fixture::id(3)));
    let none = m.by_path("parts[1].item").unwrap();
    let bytes = doc.read(weap_id(), m.nodes[none].address, 8).unwrap();
    assert_eq!(reference_target(doc, &m.nodes[none], &bytes), None);
    assert_eq!(value_text(doc, weap_id(), &m.nodes[0]), "2.5");
    assert_eq!(value_text(doc, weap_id(), &m.nodes[2]), "auto");
    assert_eq!(value_text(doc, weap_id(), &m.nodes[3]), format!("2 elements at {PARTS:#010x}"));
}

#[test]
fn a_float_reads_with_the_digits_it_was_typed_with() {
    use scenario_edit::fixture::{META_FILE, putf};
    use tags::{defs::Defs, registry::Registry, schema::Schema};

    static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    let registry = REGISTRY.get_or_init(|| {
        let schema = Schema::parse("group scnr 0x10 align 4\ngroup weap 0x10 align 4\n").unwrap();
        let mut defs = Defs::default();
        defs.parse_into("test", "group weap 0x10\n  0x0 f32 radius\n  0x4 f32[3] offset\n").unwrap();
        Registry::build(&schema, &defs)
    });
    let t = Temp::new("float-precision");
    let mut source = tag_tests::map();
    let scalar = 0.4125_f32;
    let components = [0.9_f32, -0.0, f32::from_bits(1)];
    for (i, value) in [scalar].into_iter().chain(components).enumerate() {
        putf(&mut source, META_FILE + 0x1100 + i * 4, value);
    }
    let (app, ..) = tag_tests::app_with_registry(&t.0, source, registry);
    let doc = app.shown_tags();
    let id = weap_id();
    let map = ByteMap::build(doc, id);
    let radius = &map.nodes[map.by_path("radius").unwrap()];
    let read = |at: u32| read_in(doc, Reading::F32, &doc.read(id, map.base + at, 4).unwrap(), false).unwrap();
    assert_eq!(read(0), "0.4125");
    assert_eq!(value_text(doc, id, radius), "0.4124999940395355");
    // Typed back, each is the same bytes.
    for (n, value) in [scalar].into_iter().chain(components).enumerate() {
        let bytes = write_in(doc, Reading::F32, &read(n as u32 * 4), false, 4).unwrap();
        assert_eq!(bytes, value.to_le_bytes(), "{value}");
    }
}

#[test]
fn go_to_takes_offsets_moves_addresses_and_paths() {
    let (app, _t) = app("goto");
    let m = ByteMap::build(app.shown_tags(), weap_id());
    assert_eq!(go_to(&m, 0, "10"), Ok(0x10));
    assert_eq!(go_to(&m, 0, "0x10"), Ok(0x10));
    assert_eq!(go_to(&m, 0x10, "+4"), Ok(0x14));
    assert_eq!(go_to(&m, 0x10, "-4"), Ok(0xc));
    assert_eq!(go_to(&m, 0, &format!("{:#x}", WEAP + 6)), Ok(6));
    assert_eq!(go_to(&m, 0, "parts[1].value"), Ok(0x10 + 0xc + 8));
    assert!(go_to(&m, 0, "0x100").is_err());
    assert!(go_to(&m, 0, "nothing").is_err());
}

#[test]
fn readings_read_and_write_every_type() {
    let le = false;
    assert_eq!(read_as(Reading::I8, &[0xff], le).as_deref(), Some("-1"));
    assert_eq!(read_as(Reading::U16, &[0x02, 0x00], le).as_deref(), Some("2"));
    assert_eq!(read_as(Reading::U16, &[0x02, 0x00], true).as_deref(), Some("512"));
    assert_eq!(read_as(Reading::I64, &[0xfe; 8], le).as_deref(), Some("-72340172838076674"));
    assert_eq!(read_as(Reading::U64, &[1, 0, 0, 0, 0, 0, 0, 0], le).as_deref(), Some("1"));
    assert_eq!(read_as(Reading::F32, &2.5f32.to_le_bytes(), le).as_deref(), Some("2.5"));
    let half = read_as(Reading::Angle, &std::f32::consts::PI.to_le_bytes(), le).unwrap();
    assert!(half.starts_with("180") && half.ends_with('°'), "{half}");
    assert_eq!(read_as(Reading::U32, &[1, 2], le), None, "too few bytes");
    assert_eq!(read_as(Reading::Text, b"ab\0cd", le).as_deref(), Some("ab"));
    assert_eq!(write_as(Reading::U16, "0x1234", le, 0), Ok(vec![0x34, 0x12]));
    assert_eq!(write_as(Reading::I8, "-1", le, 0), Ok(vec![0xff]));
    assert!(write_as(Reading::U8, "256", le, 0).is_err());
    assert_eq!(write_as(Reading::U64, "1", true, 0), Ok(vec![0, 0, 0, 0, 0, 0, 0, 1]));
    assert_eq!(write_as(Reading::F32, "2.5", le, 0), Ok(2.5f32.to_le_bytes().to_vec()));
    let quarter = write_as(Reading::Angle, "90", le, 0).unwrap();
    assert!((f32::from_le_bytes(quarter.try_into().unwrap()) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    assert_eq!(write_as(Reading::Text, "ab", le, 4), Ok(vec![b'a', b'b', 0, 0]));
    assert_eq!(write_as(Reading::FourCC, "weap", le, 0), Ok(b"paew".to_vec()));
    for r in Reading::ALL {
        assert_eq!(Reading::by_id(r.id()), Some(r), "{r:?}");
    }
}

#[test]
fn a_reference_and_a_string_id_read_and_write_by_name() {
    let (app, _t) = app("names");
    let doc = app.shown_tags();
    let bytes = doc.read(weap_id(), PARTS, 8).unwrap();
    let name = read_in(doc, Reading::TagRef, &bytes, false).unwrap();
    assert!(name.starts_with("itmc:"), "{name}");
    assert_eq!(write_in(doc, Reading::TagRef, &name, false, 0), Ok(bytes));
    assert_eq!(write_in(doc, Reading::TagRef, "none", false, 0), Ok(vec![0xff; 8]));
    assert_eq!(read_in(doc, Reading::TagRef, &[0xff; 8], false).as_deref(), Some("none"));
    assert!(write_in(doc, Reading::TagRef, "itmc:no such tag", false, 0).is_err());
    assert_eq!(write_in(doc, Reading::StringId, "0x10", false, 0), Ok(vec![0x10, 0, 0, 0]));
}

#[test]
fn find_looks_for_hex_text_and_values() {
    let (app, _t) = app("find");
    let doc = app.shown_tags();
    let hay = doc.read(weap_id(), WEAP, 0x40).unwrap();
    let speed = needle(doc, FindMode::Value(Reading::F32), "2.5", false).unwrap();
    assert_eq!(find_all(&hay, &speed, 10), [0]);
    let nine = needle(doc, FindMode::Value(Reading::U32), "9", false).unwrap();
    assert_eq!(find_all(&hay, &nine, 10), [0x10 + 0xc + 8]);
    assert_eq!(needle(doc, FindMode::Hex, "de ad", false), Ok(vec![0xde, 0xad]));
    assert!(needle(doc, FindMode::Hex, "dea", false).is_err());
    assert_eq!(needle(doc, FindMode::Text, "hi", false), Ok(b"hi".to_vec()));
    assert_eq!(next_hit(&[2, 8], 2, true), Some(8));
    assert_eq!(next_hit(&[2, 8], 8, true), Some(2), "wraps round");
    assert_eq!(next_hit(&[2, 8], 2, false), Some(8));
    for m in FindMode::ALL {
        assert_eq!(FindMode::by_id(m.id()), Some(m));
    }
}

#[test]
fn diff_runs_join_neighbouring_bytes() {
    assert_eq!(diff_runs(&[1, 2, 3, 4, 5], &[1, 9, 9, 4, 0]), [(1, 2), (4, 1)]);
    assert!(diff_runs(&[1, 2], &[1, 2]).is_empty());
}

#[test]
fn copy_forms() {
    assert_eq!(hex_text(&[0xde, 0xad]), "DE AD");
    assert_eq!(c_name("parts[1].item"), "parts_1_item");
    assert_eq!(c_name("0x10"), "b_0x10");
    assert_eq!(c_array(&[1, 2], "x"), "unsigned char x[2] = {\n    0x01, 0x02,\n};\n");
    assert_eq!(type_nibble(0x12, true, 0xa), 0xa2);
    assert_eq!(type_nibble(0x12, false, 0xa), 0x1a);
}

/// A write is the tag editor's own command: one undo step, or merged
/// with the last one by its key (the two nibbles of a typed byte).
#[test]
fn writes_go_through_the_tag_editor_and_undo() {
    let (mut app, _t) = app("write");
    let tag = weap_id();
    let read = |app: &App| app.shown_tags().read(tag, WEAP + 6, 2).unwrap();
    let m = ByteMap::build(app.shown_tags(), tag);
    assert_eq!(write_label(&m, WEAP + 6), "mode (bytes)");
    assert_eq!(write_label(&m, WEAP + 0x30), "bytes +0x30");
    assert_eq!(refusal(app.shown_tags(), tag), None);

    app.dispatch(Action::Tag(write(tag, WEAP + 6, vec![0x10], write_label(&m, WEAP + 6), Some(7))));
    app.dispatch(Action::Tag(write(tag, WEAP + 6, vec![0x01], write_label(&m, WEAP + 6), Some(7))));
    assert_eq!(read(&app), [0x01, 0x00]);
    app.dispatch(Action::Undo);
    assert_eq!(read(&app), [0x02, 0x00], "both nibbles are one step");
    app.dispatch(Action::Redo);
    assert_eq!(read(&app), [0x01, 0x00]);
    let file = app.shown_tags().read_source(tag, WEAP, 0x10).unwrap().to_vec();
    let now = app.shown_tags().read(tag, WEAP, 0x10).unwrap();
    assert_eq!(diff_runs(&now, &file), [(6, 1)]);
}

/// Each step down to a field in words: a list by its name and count, an
/// entry by its number and title, the field by its label; a node's address
/// is its path and bytes.
#[test]
fn a_list_an_entry_and_a_field_have_their_words() {
    let (app, _t) = app("words");
    let doc = app.shown_tags();
    let m = ByteMap::build(doc, weap_id());
    let value = m.by_path("parts[1].value").unwrap();
    let words = |i: usize| m.words(doc, weap_id(), i);
    assert!(words(3).ends_with(" 2"), "{}", words(3));
    assert_eq!(words(7), element_words(1, &value_text(doc, weap_id(), &m.nodes[7])));
    assert!(words(7).starts_with('1'), "an entry is its number, not [1]: {}", words(7));
    assert_eq!(words(value), crate::fields::row::label(m.nodes[value].field().unwrap()));
    let addr = m.addr(value, region_of(doc, weap_id())).unwrap();
    assert_eq!((addr.path.as_str(), addr.at, addr.len), ("parts[1].value", PARTS + 0xc + 8, 4));
    assert_eq!(addr.region, crate::app::field_addr::Region::Metadata);
    assert_eq!(m.by_field_path(&addr.path), Some(value));
    assert_eq!(element_words(12, "reticle_sniper"), "12 reticle_sniper");
    assert_eq!(element_words(12, ""), "12");
}

/// Steps from one run that differs to the next, which stop at either end.
#[test]
fn change_steps_walk_the_runs_from_the_cursor() {
    let runs = [(4, 2), (10, 1), (20, 4)];
    assert_eq!(step_change(&runs, 0, true), Some((4, 2)));
    assert_eq!(step_change(&runs, 4, true), Some((10, 1)));
    assert_eq!(step_change(&runs, 5, true), Some((10, 1)), "from inside a run, the next");
    assert_eq!(step_change(&runs, 20, true), None);
    assert_eq!(step_change(&runs, 20, false), Some((10, 1)));
    assert_eq!(step_change(&runs, 22, false), Some((10, 1)), "from inside a run, the one before");
    assert_eq!(step_change(&runs, 4, false), None);
    assert_eq!(step_change(&[], 4, true), None);
}

/// An edit changes the tag's own bytes alone: the disc's and the saved
/// tag's stay, and a kept point has them as they were when it was kept.
#[test]
fn an_edit_leaves_the_other_copies_of_the_bytes() {
    let (mut app, _t) = app("copies");
    let tag = weap_id();
    let m = ByteMap::build(app.shown_tags(), tag);
    let write = |app: &mut App, v: f32| app.dispatch(Action::Tag(write(tag, WEAP, v.to_le_bytes().to_vec(), "speed".into(), None)));
    write(&mut app, 4.0);
    app.checkpoint_add(tag, "fast").unwrap();
    write(&mut app, 6.0);
    let doc = app.shown_tags();
    let saved = 2.5f32.to_le_bytes();
    assert_eq!(doc.read(tag, WEAP, 4).unwrap(), 6.0f32.to_le_bytes());
    assert_eq!(doc.read_source(tag, WEAP, 4).unwrap(), saved);
    assert_eq!(doc.read_disc(tag, WEAP, 4).unwrap(), saved);
    let kept = app.checkpoint_kept(tag, "fast").unwrap();
    assert_eq!(doc.read_kept(kept, WEAP, 4).unwrap(), 4.0f32.to_le_bytes());
    assert_eq!(doc.read_kept(kept, WEAP + 2, 4).unwrap()[..2], 4.0f32.to_le_bytes()[2..], "part of it");
    assert!(app.checkpoint_kept(tag, "slow").is_none());
    assert_eq!(byte_place::saved(doc, &m).differs.len(), 1);
}
