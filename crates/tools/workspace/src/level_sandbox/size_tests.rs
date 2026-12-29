//! An invented map measured against its own build.
use super::*;
use map::{CacheType, FourCC};

/// Globals, a scenario that names a sound, a structure and a thing, and
/// raws of every kind: one the thing names, one the same, one of the
/// sound's, one nothing names.
fn invented(structure: bool) -> TagSet {
    let mut set = TagSet::new(CacheType::Campaign, "invented", "invented\\level");
    for group in [b"matg", b"scnr", b"sbsp", b"thng", b"snd!"] {
        set.add_group(FourCC(*group), None, None);
    }
    let add = |set: &mut TagSet, group: &[u8; 4], path: &str, block: Block| {
        set.add_tag(FourCC(*group), path, TagPayload::Built(block)).unwrap()
    };
    set.globals = add(&mut set, b"matg", "globals\\globals", Block::zeroed(0x40));
    let sound = add(&mut set, b"snd!", "invented\\sound", Block::zeroed(0x14));

    let varied: Vec<u8> = (0..0x1800u32).map(|i| (i.wrapping_mul(0x9e37_79b1) >> 24) as u8).collect();
    let first = set.add_raw(varied.clone(), 0x200);
    let same = set.add_raw(varied, 0x1000);
    set.add_raw(vec![7; 72], 0x200);
    set.add_raw(vec![9; 5], 4);
    let mut thing = Block::zeroed(0x10);
    thing.raw(0, RawRef::Local(first)).raw(4, RawRef::Local(same)).tag_id(8, sound);
    let thing = add(&mut set, b"thng", "invented\\thing", thing);

    let mut scenario = Block::zeroed(0x10);
    scenario.tag_ref(0, thing);
    if structure {
        let bsp = add(&mut set, b"sbsp", "invented\\level", Block::zeroed(0x20));
        set.add_bsp(bsp, None);
        scenario.tag_ref(8, bsp);
    }
    set.scenario = add(&mut set, b"scnr", "invented\\level", scenario);
    set
}

fn samples() -> Vec<(TagKey, std::ops::Range<usize>)> {
    vec![(TagKey::new(FourCC(*b"snd!"), "invented\\sound"), 2..3)]
}

#[test]
fn the_measure_is_the_length_of_the_build() {
    for structure in [false, true] {
        let set = invented(structure);
        let (bytes, layout) = set.build().unwrap();
        let size = of(set, &samples(), None).unwrap();
        assert_eq!(size.laid.total, bytes.len() as u64, "with a structure: {structure}");
        assert_eq!(size.laid.metadata, u64::from(layout.metadata_size));
        assert_eq!(size.laid.memory, u64::from(layout.memory_size));
        assert_eq!(size.local(), 0x1800 * 2 + 72 + 5);
    }
}

#[test]
fn a_map_over_its_limit_is_measured() {
    let mut set = invented(true);
    set.file_size_limit = Some(1);
    assert!(set.build().is_err());
    let size = of(set, &samples(), Some(1)).unwrap();
    assert_eq!(size.over(), Some(size.laid.total - 1));
    assert_eq!(size.by_group()[0], ("thng".to_owned(), 0x1800 * 2));
    let fits = of(invented(true), &samples(), Some(size.laid.total)).unwrap();
    assert_eq!(fits.over(), None, "a map of its limit's length fits");
}

#[test]
fn each_resource_is_the_tag_s_that_brought_it() {
    let size = of(invented(true), &samples(), None).unwrap();
    let owners: Vec<Vec<&str>> =
        size.pieces.iter().map(|p| p.owners.iter().map(|&t| size.tags[t].key.path.as_str()).collect()).collect();
    assert_eq!(owners, [vec!["invented\\thing"], vec!["invented\\thing"], vec!["invented\\sound"], vec![]]);
    assert_eq!(size.pieces[0].hash, size.pieces[1].hash);
    assert_eq!((size.pieces[0].repeated, size.pieces[1].repeated), (0, 0x1800));
}

#[test]
fn a_way_says_what_the_scenario_names_first() {
    let size = of(invented(false), &samples(), None).unwrap();
    let at = |group: &[u8; 4]| size.tags.iter().position(|t| t.key.group.0 == *group).unwrap();
    let ways = size.ways();
    assert_eq!(ways[at(b"snd!")], Some(Way { by: at(b"thng"), first: at(b"thng") }));
    assert_eq!(ways[at(b"thng")], Some(Way { by: at(b"scnr"), first: at(b"thng") }));
}
