use super::*;

#[test]
fn scenario_row_shows_empty_and_keeps_its_payload_in_bytes() {
    use crate::app::byte_map::{self, Query};
    use crate::fields::row::{self, Context, Link};
    use crate::play::issues::IssueIndex;
    use scenario_edit::fixture;
    use std::io::Cursor;
    use tags::registry::Registry;

    let mut image = fixture::fixture_at_end();
    fixture::block(&mut image, 0x1b0, 1024, 0xc00);
    image[fixture::sfile(0xc00)..fixture::sfile(0x1000)].fill(0xcd);
    let mut map = map::Map::from_reader(Cursor::new(image)).unwrap();
    let mut doc = TagDoc::new(Registry::builtin());
    doc.load(&mut map).unwrap();
    let tag = fixture::id(1);
    let at = doc.tag(tag).unwrap().address;
    let layout = doc.layout(tag).unwrap();
    let context = Context {
        link: Link::Off,
        issues: IssueIndex::empty(),
        prefix: "",
    };
    let rows = row::rows(&doc, tag, at, layout, &context);
    let r = rows.iter().find(|r| r.path == "script_strings").unwrap();
    assert_eq!(r.label, "Script strings");
    assert_eq!(r.drawn().summary.as_deref(), Some("Empty"));
    assert_eq!(r.json(&doc, tag, at)["summary"], "Empty");
    assert!(r.read_only.is_some());
    let q = Query {
        path: "script_strings#data",
        ..Default::default()
    };
    let bytes = byte_map::bytes_json(&doc, tag, &q).unwrap();
    assert_eq!(bytes["size"], 1024);
    assert!(bytes["hex"].as_str().unwrap().starts_with("cdcdcdcd"));
}

fn payload(format: Format, bytes: &[u8]) -> Data {
    Data {
        length: bytes.len() as u32,
        start: 0,
        edited: false,
        format,
        contents: describe(format, bytes, |_, _| None),
    }
}

#[test]
fn the_scenario_string_reservation_is_empty() {
    let kind = format(*b"scnr", "script_strings", false);
    let data = payload(kind, &[0xcd; 1024]);
    assert_eq!(data.summary(), "Empty");
    assert_eq!(data.detail().as_deref(), Some("1,024 bytes set aside."));
    assert_eq!(data.jump().map(|(_, _, page)| page), Some("scripts"));
    for bytes in [&[][..], &[0; 32], &[0xcd, 0, 0xcd, 0]] {
        assert_eq!(payload(kind, bytes).summary(), "Empty");
    }
}

#[test]
fn script_strings_keep_order_and_search_the_whole_payload() {
    let bytes = b"door_open\0squad_a\0\0Trigger\0machine_b\0\xcd\xcd\0\xcd";
    let data = payload(Format::ScriptStrings, bytes);
    assert_eq!(data.summary(), "4 strings: door_open, squad_a, Trigger, …");
    let Contents::Text(strings) = data.contents else {
        panic!("expected strings")
    };
    assert_eq!(matching(&strings, "  MACH  "), [(3, "machine_b")]);
    assert_eq!(matching(&strings, "trigger"), [(2, "Trigger")]);
    assert!(matching(&strings, "squad_b").is_empty());
    assert_eq!(matching(&strings, "").len(), 4);
}

#[test]
fn text_is_recognized_from_complete_printable_runs_only() {
    let data = payload(Format::Unknown, "plate\0Étage\0".as_bytes());
    assert_eq!(data.summary(), "2 strings: plate, Étage");
    for bytes in [
        &b"not terminated"[..],
        b"valid\0bad\xff\0",
        b"valid\0\x01\0",
        b"valid\xcd\0",
    ] {
        assert!(matches!(
            payload(Format::Unknown, bytes).contents,
            Contents::Bytes(_)
        ));
    }
    assert!(matches!(
        payload(Format::Binary, b"flag\0").contents,
        Contents::Bytes(_)
    ));
}

#[test]
fn hud_text_is_little_endian_utf16() {
    let bytes: Vec<_> = "Étage\0🗝\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let data = payload(Format::HudText, &bytes);
    assert_eq!(data.summary(), "2 strings: Étage, 🗝");
    assert_eq!(data.jump().map(|(_, _, page)| page), Some("strings"));
    assert!(matches!(
        payload(Format::HudText, &[0, 0xd8, 0, 0]).contents,
        Contents::Bytes(_)
    ));
}

#[test]
fn binary_fallback_has_a_short_preview_after_its_size() {
    let mut bytes = vec![0xcd; 42_000];
    bytes[41_999] = 4;
    let data = payload(Format::Unknown, &bytes);
    assert_eq!(data.summary(), "42 KB");
    assert!(matches!(data.contents, Contents::Bytes(preview) if preview == "CD CD CD CD CD CD …"));
    assert_eq!(byte_size(1), "1 byte");
    assert_eq!(byte_size(999), "999 bytes");
    assert_eq!(byte_size(1_500_000), "1.5 MB");
}

#[test]
fn a_curve_is_decoded_and_its_filler_is_empty() {
    let mut bytes = [0; 20];
    bytes[8..12].copy_from_slice(&1.0_f32.to_le_bytes());
    let function = Function::parse(&bytes).unwrap();
    let data = payload(Format::Function, &bytes);
    assert_eq!(data.summary(), curve::well_words(&function));
    assert_eq!(data.curve_json()["type"], function.kind.word());
    let filler = payload(Format::Function, &[0; 20]);
    assert_eq!(filler.summary(), "Empty");
    assert!(filler.curve_json().is_null());
}

#[test]
fn picture_dimensions_are_taken_from_the_record() {
    let pixels = [0x90; 64];
    let sibling = |name: &str, _: u32| match name {
        "width" => Some(8_u16.to_le_bytes().to_vec()),
        "height" => Some(4_u16.to_le_bytes().to_vec()),
        _ => None,
    };
    assert!(
        matches!(describe(Format::Picture, &pixels, sibling), Contents::Known(s) if s == "Picture pixels, 8 × 4")
    );
    assert!(
        matches!(describe(Format::Picture, &pixels[..5], sibling), Contents::Known(s) if s == "Picture pixels, 5 bytes")
    );
}

#[test]
fn compiled_script_steps_count_live_nodes() {
    let mut bytes = [0; hs::Node::SIZE * 3];
    bytes[0] = 1;
    bytes[2 * hs::Node::SIZE] = 1;
    assert_eq!(script_steps(&bytes), 2);
}

#[test]
fn external_resource_summaries_use_their_descriptors() {
    use scenario_edit::fixture;
    use std::io::Cursor;
    use tags::registry::Registry;

    let mut sound = [0; tags::sound::Chunk::SIZE];
    fixture::put(&mut sound, 0, 0x4000_1000);
    fixture::put(&mut sound, 4, 0x8000_0000 | 42_000);
    let mut animation = [0; tags::anim::RESOURCE_SIZE];
    fixture::put(&mut animation, 4, 8_000);
    fixture::put(&mut animation, 8, 0x2000);
    let mut vertex = [0; tags::geometry::BlockResource::SIZE];
    vertex[0] = 2;
    fixture::put(&mut vertex, 8, 64_000);
    let mut picture = [0; 0x74];
    fixture::put(&mut picture, 0, FourCC(*b"bitm").as_u32());
    picture[4..6].copy_from_slice(&16_u16.to_le_bytes());
    picture[6..8].copy_from_slice(&8_u16.to_le_bytes());
    fixture::put(&mut picture, 0x1c, 0x2000);
    fixture::put(&mut picture, 0x34, 128);

    for (group, list, record, expected) in [
        (*b"ugh!", "chunks", sound.as_slice(), "Sound, 42 KB"),
        (
            *b"jmad",
            "data_resources",
            animation.as_slice(),
            "Animation data, 8 KB",
        ),
        (
            *b"mode",
            "resources",
            vertex.as_slice(),
            "Vertex data, 64 KB",
        ),
        (
            *b"bitm",
            "images",
            picture.as_slice(),
            "Picture pixels, 16 × 8, 128 bytes",
        ),
    ] {
        let mut bytes = fixture::fixture_at_end();
        let mut classes = fixture::CLASSES;
        classes[2] = group;
        fixture::tag_index(&mut bytes, &classes, &fixture::PAYLOADS);
        let record_offset = 0x1800;
        let file = fixture::META_FILE + record_offset;
        bytes[file..file + record.len()].copy_from_slice(record);
        let mut map = map::Map::from_reader(Cursor::new(bytes)).unwrap();
        let mut doc = TagDoc::new(Registry::builtin());
        doc.load(&mut map).unwrap();
        let at = fixture::META + record_offset as u32;
        let found = resource_fact(&doc, fixture::id(2), list, at, record.len() as u32);
        assert_eq!(found.as_deref(), Some(expected));
    }
}
