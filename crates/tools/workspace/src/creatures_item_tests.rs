//! The `creatures` item on an invented scenario: the flocks and what they
//! point at, written into the block tree and read back from a built map.
use std::io::Cursor;

use content::creatures_doc::{MANNERS, N, Sink, Source, file};
use map::Map;
use map::build::{TagPayload, TagSet};
use tags::geometry::TagView;

use super::*;
use crate::tests::{base, cc, pkg, target};
use crate::{Loaded, build, check_package};

const SCENARIO: &str = "invented\\scenarios\\tiny";
const GULL: &str = "invented\\life\\gull";

/// A scenario with one creature, two trigger volumes and a flock of its
/// own.
fn set() -> TagSet {
    let mut set = base();
    for g in [b"scnr", b"crea"] {
        set.add_group(cc(g), None, None);
    }
    set.add_tag(cc(b"crea"), GULL, TagPayload::Built(Block::zeroed(0x180))).unwrap();
    let mut root = Block::zeroed(0x3e0);
    root.block(VOLUMES.0, 2, Block::zeroed(2 * VOLUMES.1 as usize))
        .block(FLOCKS, 1, Block::zeroed(FLOCK));
    let id = set.add_tag(cc(b"scnr"), SCENARIO, TagPayload::Built(root)).unwrap();
    set.scenario = id;
    set.globals = set.find(cc(b"matg"), "globals\\globals").unwrap();
    set
}

fn flock(name: &str, area: i16) -> Flock {
    let mut f = Flock {
        name: name.into(),
        creature: format!("crea:{GULL}"),
        area,
        count: [2, 5],
        sources: vec![Source { at: [1.0, 2.0, 3.0], ..Source::default() }; 2],
        sinks: vec![Sink { at: [9.0, 0.0, 0.0], radius: 4.0 }],
        ..Flock::default()
    };
    f.go_about(&MANNERS[0]);
    f
}

fn package(id: &str, flocks: Vec<Flock>) -> Loaded {
    let doc = CreaturesDoc { map: "tiny".into(), scenario: format!("scnr:{SCENARIO}"), flocks };
    pkg(
        id,
        &[],
        &[("creatures", &file("tiny"), None, "[\"tiny\"]")],
        &[(&file("tiny"), doc.to_toml().unwrap().as_bytes())],
    )
}

/// The flocks of a built map.
fn built(file: &[u8]) -> Vec<Flock> {
    let mut map = Map::from_reader(Cursor::new(file)).unwrap();
    let scenario = map.tags().iter().find(|t| t.group == cc(b"scnr")).unwrap().clone();
    let from = scenario.location.unwrap().address;
    let bytes = map.read_tag_bytes(scenario.id).unwrap();
    let view = TagView::new(&bytes, from);
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let list = view.block(view.at(0, 0x3e0).unwrap(), FLOCKS as usize, FLOCK).unwrap();
    let flocks = list.iter().map(|raw| Flock {
        name: map.strings()[(word(raw, at::NAME) & 0x00ff_ffff) as usize].clone().unwrap_or_default(),
        creature: map.tag(TagId(word(raw, at::CREATURE + 4))).ok().and_then(|t| t.name.as_ref()).map_or(String::new(), |n| format!("crea:{n}")),
        sources: view.block(raw, at::SOURCES, SOURCE).unwrap().iter().map(|r| Source::decode(r)).collect(),
        sinks: view.block(raw, at::SINKS, SINK).unwrap().iter().map(|r| Sink::decode(r)).collect(),
        ..Flock::decode(raw)
    });
    flocks.collect()
}

#[test]
fn the_flocks_of_a_document_are_the_built_maps() {
    let mut set = set();
    let bare = Flock { name: "bare".into(), ..Flock::default() };
    let want = vec![flock("gulls", 1), flock("crows", -1), bare];
    let mine = package("mine", want.clone());
    assert!(check_package(&mine).is_empty());
    build(&mut set, &[mine], &target(), None).unwrap();
    let back = built(&set.build().unwrap().0);
    assert_eq!(back, want);
    assert_eq!(back[0].numbers[N::Throttle], MANNERS[0].number(N::Throttle));
}

#[test]
fn a_document_with_no_flocks_takes_the_maps_own() {
    let mut set = set();
    build(&mut set, &[package("mine", Vec::new())], &target(), None).unwrap();
    assert!(built(&set.build().unwrap().0).is_empty());
}

#[test]
fn creatures_that_cannot_be_written_are_refused_by_name() {
    let refused = |mut set: TagSet, packages: &[Loaded], why: &str| {
        let e = build(&mut set, packages, &target(), None).unwrap_err();
        assert!(e.why.contains(why), "{e}");
    };
    let mine = package("mine", vec![flock("gulls", 0)]);
    let theirs = package("theirs", vec![flock("gulls", 0)]);
    refused(set(), &[mine.clone(), theirs], "a map takes one creatures document");
    refused(set(), &[package("mine", vec![flock("gulls", 2)])], "stays in trigger volume 2");
    let lost = Flock { creature: "crea:invented\\life\\lost".into(), ..flock("gulls", 0) };
    refused(set(), &[package("mine", vec![lost])], "which the map does not have");
    refused(base(), &[mine], "which the map does not have");
}

/// A play copy: the level's volumes outgrew the scenario, so their list is
/// past the map's tags with a new name, and the old one is left in it.
#[test]
fn a_scenario_an_edit_grew_takes_the_flocks() {
    let volumes = |n: usize| {
        let mut b = vec![0; n * VOLUMES.1 as usize];
        for row in b.chunks_mut(VOLUMES.1 as usize) {
            row[0x20..0x24].copy_from_slice(&1.0f32.to_le_bytes());
        }
        b
    };
    let mut map = Map::from_reader(Cursor::new(set().build().unwrap().0)).unwrap();
    let pair = map.scenario().unwrap().location.unwrap().address + VOLUMES.0;
    let offset = map.file_offset(pair + 4, 4).unwrap();
    let old = u32::from_le_bytes(map.read_file_range(offset, 4).unwrap().try_into().unwrap());
    let mut edit = map.edit();
    edit.patch_metadata(old, &volumes(2)).unwrap();
    edit.add_string("gulls_area").unwrap();
    let at = edit.append_metadata(&volumes(3), 16).unwrap();
    edit.patch_metadata(pair, &[3u32.to_le_bytes(), at.to_le_bytes()].concat()).unwrap();
    let mut copy = Cursor::new(Vec::new());
    edit.write_to(&mut copy).unwrap();

    let want = vec![flock("gulls", 2)];
    let (bytes, _) = crate::build_map(copy.get_ref(), &[package("mine", want.clone())], &target()).unwrap();
    assert_eq!(built(&bytes), want);
    let mut map = Map::from_reader(Cursor::new(&bytes)).unwrap();
    assert!(map.strings().iter().flatten().any(|s| s == "gulls_area"));
    let scenario = map.scenario().unwrap().clone();
    let tag = map.read_tag_bytes(scenario.id).unwrap();
    let view = TagView::new(&tag, scenario.location.unwrap().address);
    let list = view.block(view.at(0, 0x3e0).unwrap(), VOLUMES.0 as usize, VOLUMES.1 as usize).unwrap();
    assert_eq!(list.iter().collect::<Vec<_>>().concat(), volumes(3));
}
