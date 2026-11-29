//! The boot load's stages over built maps and fonts: no game data.

use super::*;
use map::CacheType;
use map::build::{Block, TagPayload, TagSet};
use std::io::Cursor;

type Src = Cursor<Arc<[u8]>>;

fn cc(b: &[u8; 4]) -> FourCC {
    FourCC(*b)
}

fn part(name: &str, bytes: Vec<u8>) -> Part<Src> {
    let length = bytes.len() as u64;
    Part { name: name.to_owned(), reader: Cursor::new(Arc::from(bytes)), base: 0, length }
}

/// A map with a scenario of `bsp_entries` zeroed BSP entries (no storage,
/// null BSP and lightmap), and `bitmaps` zeroed `bitm` tags.
fn built(kind: CacheType, name: &str, bsp_entries: u32, bitmaps: usize) -> Vec<u8> {
    let mut set = TagSet::new(kind, name, &format!("invented\\{name}"));
    for g in [b"matg", b"scnr", b"bitm"] {
        set.add_group(cc(g), None, None);
    }
    let globals = set.add_tag(cc(b"matg"), "globals\\globals", TagPayload::Built(Block::zeroed(0x40))).unwrap();
    let mut scenario = Block::zeroed(0x3e0);
    if bsp_entries > 0 {
        let mut entries = Block::zeroed(0x44 * bsp_entries as usize);
        for k in 0..bsp_entries as usize {
            entries.put_u32(k * 0x44 + 0x14, u32::MAX).put_u32(k * 0x44 + 0x1c, u32::MAX);
        }
        scenario.block(0x210, bsp_entries, entries);
    }
    let scenario = set.add_tag(cc(b"scnr"), &format!("invented\\{name}"), TagPayload::Built(scenario)).unwrap();
    for k in 0..bitmaps {
        set.add_tag(cc(b"bitm"), &format!("invented\\bitmap{k}"), TagPayload::Built(Block::zeroed(0x60))).unwrap();
    }
    set.scenario = scenario;
    set.globals = globals;
    set.build().unwrap().0
}

/// The smallest font that validates: one empty glyph record, every
/// character mapped to it.
fn tiny_font() -> Vec<u8> {
    let mut f = vec![0u8; font::RECORDS_OFFSET + font::RECORD_LEN];
    f[font::HEADER_OFFSET..font::HEADER_OFFSET + 4].copy_from_slice(&font::MAGIC.to_le_bytes());
    f[font::HEADER_OFFSET + 0xc..font::HEADER_OFFSET + 0x10].copy_from_slice(&1u32.to_le_bytes());
    f
}

fn menu_only(bsp_entries: u32, bitmaps: usize, fonts: Vec<Part<Src>>) -> Boot<Src> {
    Boot::new(Sources {
        mainmenu: part("mainmenu.map", built(CacheType::MainMenu, "mainmenu", bsp_entries, bitmaps)),
        shared: None,
        single_player_shared: None,
        fonts,
    })
}

/// The stages run in order, each step inside one, and the last answers
/// finished; the counts add up.
#[test]
fn the_stages_run_in_order_to_the_end() {
    let fonts = vec![part("CONDUIT-13", tiny_font()), part("font_table.txt", b"CONDUIT-13\n".to_vec())];
    let mut boot = menu_only(0, 6, fonts);
    let mut seen = Vec::new();
    let mut last = None;
    for _ in 0..100 {
        let p = boot.step().unwrap();
        assert!(p.finished || p.done <= p.total, "{p:?}");
        if seen.last() != Some(&p.stage) {
            seen.push(p.stage);
        }
        if p.finished {
            last = Some(p);
            break;
        }
    }
    let last = last.expect("the load finishes");
    assert_eq!(last.index, STAGES.len());
    // No BSPs: structure, lightmaps and shaders have nothing to do.
    assert_eq!(seen, [Stage::Fonts, Stage::Maps, Stage::Scenario, Stage::Bitmaps, Stage::Done]);
    let s = boot.summary();
    assert_eq!((s.fonts, s.glyphs, s.font_tables), (1, 1, 1));
    assert_eq!(s.maps.len(), 3);
    assert!(s.maps[0].present && s.maps[0].tags == 8, "{:?}", s.maps[0]);
    assert!(!s.maps[1].present && !s.maps[2].present);
    assert_eq!(s.tags_indexed, 8);
    assert_eq!(s.scenario, "invented\\mainmenu");
    assert_eq!(s.bitmaps, 6);
    assert_eq!(s.bitmaps_decoded + s.bitmaps_failed, 6);
    assert!(s.tags_resolved >= 2, "the scenario and globals");
    assert!(s.bytes_read > font::RECORDS_OFFSET as u64, "the font and the map were read: {}", s.bytes_read);
    // Finished stays finished.
    assert!(boot.step().unwrap().finished);
}

/// Six bitmaps take two steps of four and two.
#[test]
fn bitmaps_go_a_batch_a_step() {
    let mut boot = menu_only(0, 6, Vec::new());
    let mut batches = Vec::new();
    loop {
        let p = boot.step().unwrap();
        if p.finished {
            break;
        }
        if p.stage == Stage::Bitmaps {
            batches.push((p.done, p.total));
        }
    }
    assert_eq!(batches, [(BITMAPS_PER_STEP, 6), (6, 6)]);
}

/// A BSP entry that names no BSP is a counted problem in each BSP stage,
/// and the load carries on.
#[test]
fn a_bsp_that_does_not_read_is_a_problem_not_the_end() {
    let s = menu_only(1, 0, Vec::new()).run().unwrap();
    assert_eq!(s.bsps, 1);
    assert_eq!(s.sections, 0);
    assert!(s.problems.iter().any(|p| p.contains("did not read") || p.contains("not found") || p.contains("BSP")), "{:?}", s.problems);
}

/// The shared maps are optional; when there they open and count.
#[test]
fn the_shared_maps_open_when_present() {
    let mut boot = Boot::new(Sources {
        mainmenu: part("mainmenu.map", built(CacheType::MainMenu, "mainmenu", 0, 0)),
        shared: Some(part("shared.map", built(CacheType::Shared, "shared", 0, 2))),
        single_player_shared: Some(part("single_player_shared.map", b"not a map".to_vec())),
        fonts: Vec::new(),
    });
    let s = boot.run().unwrap();
    assert!(s.maps[1].present && s.maps[1].tags == 4, "{:?}", s.maps[1]);
    assert!(!s.maps[2].present, "a broken optional map is skipped");
    assert_eq!(s.tags_indexed, 2 + 4);
    assert!(s.problems.iter().any(|p| p.starts_with("single_player_shared.map")), "{:?}", s.problems);
    // Only the main menu's bitmaps are loaded.
    assert_eq!(s.bitmaps, 0);
}

/// The main menu is the one map the boot needs.
#[test]
fn a_main_menu_that_does_not_open_ends_the_load() {
    let mut boot = Boot::new(Sources {
        mainmenu: part("mainmenu.map", b"not a map at all".to_vec()),
        shared: None,
        single_player_shared: None,
        fonts: Vec::new(),
    });
    let err = boot.run().unwrap_err();
    assert!(err.starts_with("mainmenu.map did not open"), "{err}");
}

/// A file in the fonts folder that is not a font is a problem, not the end.
#[test]
fn a_bad_font_is_a_problem() {
    let s = menu_only(0, 0, vec![part("JUNK-12", vec![0u8; 0x1000])]).run().unwrap();
    assert_eq!(s.fonts, 0);
    assert!(s.problems.iter().any(|p| p.starts_with("font JUNK-12")), "{:?}", s.problems);
}

#[test]
fn the_spec_reads_from_the_pages_json() {
    let spec: Spec = serde_json::from_str(
        r#"{"mainmenu":{"handle":2,"inside":"/maps/mainmenu.map","name":"mainmenu.map"},"shared":null,"fonts":[],"fonts_in":2}"#,
    )
    .unwrap();
    assert_eq!(spec.mainmenu.handle, 2);
    assert_eq!(spec.mainmenu.inside.as_deref(), Some("/maps/mainmenu.map"));
    assert!(spec.shared.is_none() && spec.single_player_shared.is_none());
    assert_eq!(spec.fonts_in, Some(2));
}

#[test]
fn stages_serialize_by_name() {
    assert_eq!(serde_json::to_string(&Stage::Lightmaps).unwrap(), r#""lightmaps""#);
    assert_eq!(Stage::Done.index(), STAGES.len());
}
