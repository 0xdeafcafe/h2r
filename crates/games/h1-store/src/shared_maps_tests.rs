//! Shared maps brought in beside invented levels.
use super::*;
use h1_map::BLOCK_LEN;
use h1_map::bitmap::{IMAGE_LEN, IMAGES};
use h1_map::testing::{Opts, build, resource_map};

/// The one bitmap of `testing::build`'s levels.
const FLOOR: &str = "levels\\test\\tiny\\bitmaps\\floor";

/// A folder with the level `tiny`, which uses `bitmaps.map` and has none.
fn levels() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("Tiny.map"), build(&Opts { ce: true, ..Opts::default() }).file).unwrap();
    d
}

fn pictures(of: &str) -> Vec<u8> {
    let blob = vec![0u8; IMAGES + BLOCK_LEN + IMAGE_LEN];
    resource_map(ResourceKind::Bitmaps, &[(of, blob)]).0
}

#[test]
fn a_missing_map_is_found_deeper_in_a_folder_and_copied_whole() {
    let (to, from) = (levels(), tempfile::tempdir().unwrap());
    let deep = from.path().join("Halo Custom Edition/MAPS");
    std::fs::create_dir_all(&deep).unwrap();
    // The nearer one is not a shared map at all, and is passed over.
    std::fs::write(from.path().join("bitmaps.map"), b"daeh").unwrap();
    std::fs::write(deep.join("Bitmaps.map"), pictures(FLOOR)).unwrap();
    let tiny = ["tiny".to_owned()];
    assert_eq!(bring(to.path(), &tiny, from.path()).unwrap(), ["bitmaps.map"]);
    assert_eq!(std::fs::read(to.path().join("bitmaps.map")).unwrap(), pictures(FLOOR));
    assert_eq!(std::fs::read_dir(to.path()).unwrap().count(), 2, "and nothing else");
    assert!(bring(to.path(), &tiny, from.path()).unwrap_err().contains("Nothing is missing"), "it is not written over");
}

#[test]
fn one_that_does_not_serve_the_level_is_not_copied() {
    let (to, from) = (levels(), tempfile::tempdir().unwrap());
    let file = from.path().join("bitmaps.map");
    let tiny = ["tiny".to_owned()];
    let bring = || bring(to.path(), &tiny, &file);
    std::fs::write(&file, pictures("levels\\other\\floor")).unwrap();
    assert!(bring().unwrap_err().contains("has not got 1 of the 1 parts tiny uses"));
    let whole = pictures(FLOOR);
    std::fs::write(&file, &whole[..whole.len() - 8]).unwrap();
    assert!(bring().unwrap_err().contains("not a whole one"));
    std::fs::write(&file, resource_map(ResourceKind::Sounds, &[]).0).unwrap();
    assert!(bring().unwrap_err().contains("There is no bitmaps.map"), "its header says what it is");
    assert!(!to.path().join("bitmaps.map").exists());
}

/// A level's own bitmap has its pixels in the shared map by place alone.
#[test]
fn pictures_read_by_place_are_only_taken_from_the_release_that_has_them_there() {
    let filler = |n: usize| vec![7u8; n];
    let (bytes, at) = resource_map(ResourceKind::Bitmaps, &[("a", filler(8)), ("floor__pixels", filler(0x40)), ("wall__pixels", filler(0x40))]);
    let map = ResourceMap::parse(ResourceKind::Bitmaps, bytes).unwrap();
    let uses = |tag: &str, from: u32, size| Uses { level: "tiny".into(), paths: vec![], places: vec![(tag.into(), from, size)] };
    assert!(check(&map, "here", &uses("floor", at[1], 0x40)).is_ok());
    assert!(check(&map, "here", &uses("another name", at[2], 0x20)).is_ok(), "the tag was given another name");
    for (tag, from, size) in [("floor", at[2], 0x40), ("another name", at[1], 0x44), ("another name", at[0], 8)] {
        assert!(check(&map, "here", &uses(tag, from, size)).unwrap_err().contains("another version of Halo than tiny"));
    }
}

#[test]
fn a_few_missing_parts_are_the_levels_own_fault() {
    let names: Vec<String> = (0..20).map(|n| format!("t{n}")).collect();
    let entries: Vec<(&str, Vec<u8>)> = names[..19].iter().map(|n| (n.as_str(), vec![0u8; 4])).collect();
    let map = ResourceMap::parse(ResourceKind::Bitmaps, resource_map(ResourceKind::Bitmaps, &entries).0).unwrap();
    let mut uses = Uses { level: "tiny".into(), paths: names.clone(), places: vec![] };
    assert!(check(&map, "here", &uses).is_ok(), "one in twenty");
    uses.paths = names[16..].to_vec();
    assert!(check(&map, "here", &uses).is_err(), "one in four");
}
