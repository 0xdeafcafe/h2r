//! What a conversion is noted as having read, over an invented map.
use super::*;
use crate::testing::{BASE, Opts, SCNR_ID, Spec, build_with_extra_tags, group, put};
use crate::{HEADER_LEN, TagRef};

const GLOW: GlobalsRefs = GlobalsRefs { block: 0x10, row: 0x20, at: 0x10, first: false };

/// A map whose globals have two rows at `+0x40`, each naming the bitmap `glow`.
fn map() -> H1Map {
    let spec = |group, name, size| Spec { group, parent: None, name, data: Some(vec![0; size]) };
    let mut built = build_with_extra_tags(
        &Opts::default(),
        vec![spec(b"matg", "globals\\globals", 0x80), spec(b"bitm", "glow", 0x70), spec(b"scen", "tail", 0x10)],
    );
    let first = built.data_at.len() - 3;
    let at = built.data_at[first].unwrap();
    let b = &mut built.file;
    put(b, at + 0x10, 2);
    put(b, at + 0x14, BASE + (at + 0x40 - HEADER_LEN) as u32);
    for row in [0x40, 0x60] {
        put(b, at + row + 0x10, group(b"bitm"));
        put(b, at + row + 0x1c, SCNR_ID + first as u32 + 1);
    }
    H1Map::from_decompressed(built.file).unwrap()
}

#[test]
fn one_reference_of_the_globals_is_noted_and_no_more() {
    let map = map();
    map.reads_begin();
    let rows = map.globals_refs(GLOW).unwrap().unwrap();
    assert_eq!((rows.tags, rows.name, rows.count, rows.refs.len()), (1, "globals\\globals", 2, 2));
    let glow = map.tag(TagRef::read(rows.refs[1], 0).unwrap().id).unwrap();
    assert_eq!(glow.name, "glow");
    map.tag_data(glow).unwrap();
    let reads = map.reads_end();
    assert_eq!(reads.globals, [GLOW].into());
    assert_eq!(reads.tags, [glow.id].into(), "not the globals themselves");
    assert!(!reads.listed);
    // The first row alone, however many there are.
    let one = map.globals_refs(GlobalsRefs { first: true, ..GLOW }).unwrap().unwrap();
    assert_eq!((one.count, one.refs.len()), (2, 1));
    assert_eq!(map.reads_end(), Reads::default(), "nothing is noted outside a conversion");
}

#[test]
fn the_globals_bytes_the_list_of_tags_and_a_tag_not_there_are_noted() {
    let map = map();
    let globals = map.find(Group::new(b"matg"), "globals\\globals").unwrap().clone();
    let read = |f: &dyn Fn()| {
        map.reads_begin();
        f();
        map.reads_end()
    };
    assert_eq!(read(&|| { map.tag_data(&globals).unwrap(); }).tags, [globals.id].into());
    assert_eq!(read(&|| assert!(map.find(Group::new(b"matg"), "globals\\globals").is_some())).tags, [globals.id].into());
    assert!(read(&|| assert!(map.find(Group::new(b"matg"), "none").is_none())).listed);
    assert!(read(&|| assert!(!map.tags().is_empty())).listed);
    assert!(read(&|| assert_eq!(map.scenario().group, Group::new(b"scnr"))).listed);
    assert_eq!(read(&|| { map.holds(Group::new(b"matg"), "none"); }), Reads::default());
}

#[test]
fn a_reference_is_one_word_and_back() {
    for want in [GLOW, GlobalsRefs { first: true, ..GLOW }] {
        assert_eq!(GlobalsRefs::parse(&want.word()), Some(want));
    }
    assert_eq!(GLOW.word(), "10/20+10");
    for word in ["", "globals", "10/20", "10/20+10!!", "0x10/20+10"] {
        assert_eq!(GlobalsRefs::parse(word), None, "{word}");
    }
}
