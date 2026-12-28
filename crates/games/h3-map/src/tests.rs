//! Tests on invented maps, then tests on the owner's disc. The disc tests
//! read `$H3_ISO` (default `disc/halo3.iso` in the main checkout) and skip,
//! printing why, when it is absent.

use std::io::Cursor;

use crate::resource::{MapSet, Page, PageSource, play_group, zone_group};
use crate::testing::*;
use crate::*;

fn fourcc(s: &str) -> FourCc {
    FourCc::new(s).unwrap()
}

fn pages() -> Vec<PageSpec> {
    vec![
        PageSpec { data: (0..=255u8).cycle().take(5000).collect(), deflate: true },
        PageSpec { data: b"stored page".to_vec(), deflate: false },
    ]
}

/// A tag map with two local pages and one in a shared map.
fn fixture() -> (Vec<u8>, Vec<u8>) {
    let (sblob, srecs) = pages_blob(&[PageSpec { data: vec![9; 300], deflate: true }], 0);
    let (blob, mut recs) = pages_blob(&pages(), -1);
    recs.extend(srecs);
    (tag_map(&blob, &recs, &["maps\\Shared.map"]), shared_map(&sblob))
}

#[test]
fn header_and_index() {
    let (main, _) = fixture();
    let m = H3Map::open(Cursor::new(main)).unwrap();
    let h = m.header();
    assert_eq!(h.version, 11);
    assert_eq!(h.map_type, MapType::Multiplayer);
    assert_eq!(h.build, "invented.build");
    assert_eq!(h.scenario, "levels\\invented\\invented");
    assert_eq!(m.groups().len(), 3);
    assert_eq!(m.tags().len(), 3);
    assert_eq!(m.groups()[0].code, fourcc("scnr"));
    assert_eq!(format!("{}", m.groups()[1].code), "zone");
    assert!(m.groups()[0].parent.is_none());
}

#[test]
fn names_and_lookup() {
    let (main, _) = fixture();
    let m = H3Map::open(Cursor::new(main)).unwrap();
    let id = m.find_tag("levels\\invented\\invented", fourcc("scnr")).unwrap();
    assert_eq!(id, TagId::new(0, 1));
    assert_eq!(m.tag_group(id).unwrap(), fourcc("scnr"));
    let zone = m.singleton(zone_group()).unwrap();
    assert_eq!(m.tag_name(zone), Some("zone-name"));
    let play = m.singleton(play_group()).unwrap();
    assert_eq!(m.tag_name(play), None, "a tag with no name");
    assert!(m.singleton(fourcc("bitm")).is_err());
    assert!(m.tags_of_group(fourcc("bitm")).is_empty());
}

#[test]
fn a_stale_salt_is_not_the_tag() {
    let (main, _) = fixture();
    let m = H3Map::open(Cursor::new(main)).unwrap();
    assert!(matches!(m.tag(TagId::new(0, 2)), Err(Error::TagNotFound)));
    assert!(matches!(m.tag(TagId::new(9, 1)), Err(Error::TagNotFound)));
    assert!(matches!(m.tag(TagId(u32::MAX)), Err(Error::TagNotFound)));
}

#[test]
fn reads_tag_bytes_by_datum() {
    let (main, _) = fixture();
    let mut m = H3Map::open(Cursor::new(main)).unwrap();
    let id = m.find_tag("levels\\invented\\invented", fourcc("scnr")).unwrap();
    let bytes = m.read_tag(id).unwrap();
    assert!(bytes.starts_with(b"scenario-bytes-here"));
    assert_eq!(bytes.len(), m.tag_extent(id).unwrap());
    assert!(bytes.len() >= 32);
    // A pointer outside the tag image is refused.
    assert!(matches!(m.read_tag_addr(0x1000, 4), Err(Error::Bounds { .. })));
    assert!(matches!(m.read_tag_addr(TAG_BASE + 0x00ff_ffff, 4), Err(Error::Bounds { .. })));
}

#[test]
fn zone_and_play() {
    let (main, _) = fixture();
    let mut m = H3Map::open(Cursor::new(main)).unwrap();
    let zone = m.zone().unwrap();
    assert_eq!(zone.types.len(), 1);
    assert_eq!(zone.resources.len(), 2);
    assert_eq!(zone.resources[0].parent, TagId::new(0, 1));
    assert!(!zone.resources[0].is_empty());
    assert!(zone.resources[1].is_empty());
    let play = m.play().unwrap();
    assert_eq!(play.externals, ["maps\\Shared.map"]);
    assert_eq!(play.pages.len(), 3);
    assert_eq!(play.segments.len(), 1);
    assert_eq!(play.source(&play.pages[0]).unwrap(), PageSource::Local);
    assert_eq!(play.source(&play.pages[2]).unwrap(), PageSource::External("shared.map".into()));
}

/// Each texture and model of a map asks for both, thousands of times for a
/// level, so they are taken out of the map once.
#[test]
fn the_zone_and_play_tags_are_read_once_for_a_map() {
    let (main, _) = fixture();
    let mut m = H3Map::open(Cursor::new(main)).unwrap();
    let (zone, play) = (m.zone().unwrap(), m.play().unwrap());
    for _ in 0..3 {
        assert!(std::sync::Arc::ptr_eq(&zone, &m.zone().unwrap()), "the zone tag was read again");
        assert!(std::sync::Arc::ptr_eq(&play, &m.play().unwrap()), "the play tag was read again");
    }
}

#[test]
fn reads_stored_deflate_and_shared_pages() {
    let (main, shared) = fixture();
    let main = H3Map::open(Cursor::new(main)).unwrap();
    let shared = H3Map::open(Cursor::new(shared)).unwrap();
    let mut set = MapSet::new(main).with("Shared.map", shared);
    let play = set.main.play().unwrap();
    let want = pages();
    assert_eq!(set.read_page(&play, &play.pages[0]).unwrap(), want[0].data);
    assert_eq!(play.pages[0].codec, Page::DEFLATE);
    assert!(play.pages[0].stored_size < play.pages[0].size, "the cycle compresses");
    assert_eq!(set.read_page(&play, &play.pages[1]).unwrap(), want[1].data);
    assert_eq!(play.pages[1].codec, Page::STORED);
    assert_eq!(set.read_page(&play, &play.pages[2]).unwrap(), vec![9; 300]);
}

#[test]
fn a_missing_shared_map_is_an_error() {
    let (main, _) = fixture();
    let mut set = MapSet::new(H3Map::open(Cursor::new(main)).unwrap());
    let play = set.main.play().unwrap();
    assert!(matches!(set.read_page(&play, &play.pages[2]), Err(Error::Page(m)) if m.contains("shared.map")));
}

#[test]
fn a_page_of_the_wrong_size_is_refused() {
    let (main, _) = fixture();
    let mut m = H3Map::open(Cursor::new(main)).unwrap();
    let play = m.play().unwrap();
    let mut longer = play.pages[0];
    longer.size += 1;
    assert!(matches!(m.read_page_here(&longer), Err(Error::Page(_))));
    let mut shorter = play.pages[0];
    shorter.size -= 1;
    assert!(matches!(m.read_page_here(&shorter), Err(Error::Page(_))));
    let mut stored = play.pages[1];
    stored.size -= 1;
    assert!(matches!(m.read_page_here(&stored), Err(Error::Page(_))));
    let mut codec = play.pages[1];
    codec.codec = 5;
    assert!(matches!(m.read_page_here(&codec), Err(Error::Page(_))));
    let mut off = play.pages[1];
    off.offset = i32::MAX;
    assert!(matches!(m.read_page_here(&off), Err(Error::Bounds { .. })));
    off.offset = -1;
    assert!(matches!(m.read_page_here(&off), Err(Error::Page(_))));
}

#[test]
fn a_resource_only_map_opens_without_tags() {
    let (_, shared) = fixture();
    let m = H3Map::open(Cursor::new(shared)).unwrap();
    assert_eq!(m.header().map_type, MapType::Shared);
    assert!(m.tags().is_empty() && m.groups().is_empty());
    assert!(m.singleton(zone_group()).is_err());
}

#[test]
fn bad_files_are_refused() {
    let (main, _) = fixture();
    let mut bad = main.clone();
    bad[..4].copy_from_slice(b"nope");
    assert!(matches!(H3Map::open(Cursor::new(bad)), Err(Error::Invalid(_))));
    let mut bad = main.clone();
    bad[4..8].copy_from_slice(&8u32.to_be_bytes());
    assert!(matches!(H3Map::open(Cursor::new(bad)), Err(Error::Unsupported(_))));
    let mut bad = main.clone();
    bad.pop();
    assert!(matches!(H3Map::open(Cursor::new(bad)), Err(Error::Invalid(_))), "length differs from the header");
    assert!(matches!(H3Map::open(Cursor::new(vec![0u8; 100])), Err(Error::Invalid(_))));
}

#[test]
fn a_corrupt_tag_index_is_refused() {
    let (main, _) = fixture();
    // Point the index header outside the tag image.
    let mut bad = main.clone();
    bad[0x10..0x14].copy_from_slice(&0x1234u32.to_be_bytes());
    assert!(matches!(H3Map::open(Cursor::new(bad)), Err(Error::Bounds { .. })));
}

#[test]
fn fourcc_forms() {
    assert_eq!(FourCc::new("zone").unwrap().0, 0x7a6f_6e65);
    assert!(FourCc::new("zon").is_none());
    assert_eq!(format!("{:?}", FourCc::new("snd!").unwrap()), "'snd!'");
    assert_eq!(format!("{}", FourCc(0xffff_ffff)), "none");
}

#[test]
fn fixup_addresses_name_their_space() {
    use crate::resource::Target;
    assert_eq!(Target::decode(0x2000_00a0).unwrap(), Target::Definition(0xa0));
    assert_eq!(Target::decode(0x4012_3456).unwrap(), Target::Primary(0x12_3456));
    assert_eq!(Target::decode(0x6000_0010).unwrap(), Target::Secondary(0x10));
    assert!(Target::decode(0x8000_0000).is_err());
    assert!(Target::decode(0).is_err());
}

#[test]
fn segment_fields_parse() {
    use crate::resource::Segment;
    let mut raw = [0u8; 16];
    raw[0..2].copy_from_slice(&3i16.to_be_bytes());
    raw[2..4].copy_from_slice(&(-1i16).to_be_bytes());
    raw[4..8].copy_from_slice(&0x1234i32.to_be_bytes());
    raw[8..12].copy_from_slice(&(-1i32).to_be_bytes());
    raw[12..16].copy_from_slice(&[0xff; 4]);
    let s = Segment::parse(raw);
    assert_eq!((s.primary_page, s.secondary_page, s.primary_offset, s.secondary_offset), (3, -1, 0x1234, -1));
    assert_eq!(s.size_indices, [-1, -1]);
}

#[test]
fn resource_data_follows_blocks_into_definition_and_page() {
    use std::collections::HashMap;
    use std::sync::Arc;

    use crate::resource::{ResourceData, Target};
    let mut definition = vec![0u8; 0x20];
    definition[0..4].copy_from_slice(&2u32.to_be_bytes());
    definition[0xc..0x10].copy_from_slice(&3u32.to_be_bytes());
    definition[0x18..0x1c].copy_from_slice(&1u32.to_be_bytes());
    let fixups = HashMap::from([(4, Target::Definition(0x10)), (0x10, Target::Primary(2))]);
    let r = ResourceData {
        definition,
        root: 0,
        fixups,
        primary: Some((Arc::new(b"..abcdef".to_vec()), 2)),
        secondary: None,
    };
    assert_eq!(r.block(0).unwrap(), (2, Some(Target::Definition(0x10))));
    assert_eq!(r.word(0x18).unwrap(), 1);
    assert_eq!(r.bytes(Target::Primary(2), 3).unwrap(), b"cde");
    assert_eq!(r.bytes(Target::Definition(0x18), 4).unwrap(), &[0, 0, 0, 1]);
    // A count with no fixup, a range past the page and a missing page are errors.
    assert_eq!(r.block(0xc).unwrap(), (3, Some(Target::Primary(2))));
    assert!(r.block(0x18).is_err());
    assert!(r.bytes(Target::Primary(4), 3).is_err());
    assert!(r.bytes(Target::Secondary(0), 1).is_err());
    assert!(r.word(0x1e).is_err());
}

// ---------------------------------------------------------------------------
// The owner's disc.

pub(crate) fn iso_path() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("H3_ISO") {
        return Some(p.into());
    }
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    // The checkout's own disc/, or the main checkout's when this is a
    // worktree under .claude/worktrees/.
    [here.join("../../../disc/halo3.iso"), here.join("../../../../../../disc/halo3.iso")]
        .into_iter()
        .find(|p| p.exists())
}

pub(crate) fn image() -> Option<std::io::BufReader<std::fs::File>> {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    Some(std::io::BufReader::new(std::fs::File::open(path).expect("open the disc image")))
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_lists_the_maps() {
    let Some(img) = image() else { return };
    let maps = disc::list_maps(img).unwrap();
    for want in ["guardian.map", "shared.map", "mainmenu.map", "campaign.map"] {
        assert!(maps.iter().any(|(n, _)| n.eq_ignore_ascii_case(want)), "{want}");
    }
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_opens() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/guardian.map").unwrap();
    let h = m.header().clone();
    assert_eq!(h.version, 11);
    assert_eq!(h.map_type, MapType::Multiplayer);
    assert_eq!(h.file_size as u64, m.file_len());
    assert!(!m.tags().is_empty() && !m.groups().is_empty());
    let scnr = m.singleton(fourcc("scnr")).unwrap();
    assert_eq!(m.tag_name(scnr), Some(h.scenario.as_str()));
    assert_eq!(m.tag_group(scnr).unwrap(), fourcc("scnr"));
    // Every tag has data, and the singletons parse.
    assert!(m.tags().iter().all(|t| t.group >= 0 && t.vaddr != 0));
    assert!(m.read_tag(scnr).unwrap().len() > 0x100);
    let zone = m.zone().unwrap();
    assert!(!zone.types.is_empty() && !zone.resources.is_empty());
    let play = m.play().unwrap();
    assert!(!play.pages.is_empty() && !play.externals.is_empty());
    // Every resource's owner is a tag of this map.
    for r in zone.resources.iter().filter(|r| !r.is_empty()) {
        m.tag(r.parent).unwrap_or_else(|e| panic!("resource parent {:?}: {e}", r.parent));
    }
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_resource_only_maps_open() {
    let Some(img) = image() else { return };
    let m = disc::open_map(img, "maps/shared.map").unwrap();
    assert_eq!(m.header().map_type, MapType::Shared);
    assert!(m.tags().is_empty());
    let Some(img) = image() else { return };
    let m = disc::open_map(img, "maps/mainmenu.map").unwrap();
    assert_eq!(m.header().map_type, MapType::MainMenu);
    assert!(!m.tags().is_empty());
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_guardian_page_decompresses_to_its_recorded_size() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let play = set.main.play().unwrap();
    let mut deflated = 0;
    for (i, page) in play.pages.iter().enumerate() {
        let bytes = set.read_page(&play, page).unwrap_or_else(|e| panic!("page {i}: {e}"));
        assert_eq!(bytes.len(), page.size as usize, "page {i}");
        deflated += (page.codec == Page::DEFLATE) as usize;
    }
    eprintln!("{} pages, {deflated} deflated", play.pages.len());
    assert!(deflated > 0);
}

#[test]
fn only_the_maps_whose_header_says_multiplayer_are_multiplayer() {
    let m = |stem: &str, kind: std::result::Result<MapType, String>| disc::DiscMap { stem: stem.into(), kind };
    let maps = [
        m("010_jungle", Ok(MapType::Campaign)),
        m("campaign", Ok(MapType::SinglePlayerShared)),
        m("chill", Ok(MapType::Multiplayer)),
        m("broken", Err("no head/foot tags".into())),
        m("guardian", Ok(MapType::Multiplayer)),
        m("mainmenu", Ok(MapType::MainMenu)),
        m("shared", Ok(MapType::Shared)),
    ];
    assert_eq!(disc::multiplayer(&maps), ["chill", "guardian"]);
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_has_the_eleven_multiplayer_maps() {
    let Some(img) = image() else { return };
    let maps = disc::multiplayer_maps(img).unwrap();
    let want = [
        "chill", "construct", "cyberdyne", "deadlock", "guardian", "isolation", "riverworld", "salvation", "shrine",
        "snowbound", "zanzibar",
    ];
    assert_eq!(maps, want);
}
