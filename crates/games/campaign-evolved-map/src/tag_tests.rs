//! Tests on invented tag payloads and the owner's E10 tags.

use super::testing::build_tag;
use super::*;

#[test]
fn reads_an_invented_tag() {
    let payload = build_tag("scnr", 2, &["type", "char enum", "solo"]);
    let framing = TagFraming::read(&payload).unwrap();
    assert_eq!(framing.group_name(), "scnr");
    assert_eq!(framing.version, 2);
    assert_eq!(framing.strings, vec!["type", "char enum", "solo"]);
}

#[test]
fn string_table_length_not_magic_inside_a_name_sets_its_end() {
    let payload = build_tag("scnr", 2, &["prefix x+zs suffix", "last"]);
    let framing = TagFraming::read(&payload).unwrap();
    assert_eq!(framing.strings, ["prefix x+zs suffix", "last"]);
}

#[test]
fn rejects_payloads_without_the_lead_words() {
    assert!(matches!(TagFraming::read(b"junk"), Err(Error::Truncated(_))));
    let mut payload = build_tag("sbsp", 5, &["x"]);
    payload[0x24] = 9; // the 1 lead word
    assert!(matches!(TagFraming::read(&payload), Err(Error::Format(_))));
}

#[test]
fn e10_tags_read_their_framing() {
    let Some(paks) = paks() else { return };
    let mut c = Container::open(&paks.join("pakchunk510-Windows.utoc")).unwrap();
    let scenario = c
        .read_package("Tags/Levels/Halo1/Solo/Extra/E10/_Generated_/E10-scenario.ubulk")
        .unwrap();
    let framing = TagFraming::read(&scenario).unwrap();
    assert_eq!(framing.group_name(), "scnr");
    assert_eq!(framing.version, 2);
    assert!(framing.strings.contains(&"scenario_type_enum".to_string()));
    assert!(framing.strings.contains(&"don't strip pathfinding".to_string()));
    assert!(!framing.meta.is_empty());
    // The offset directory: one row per block or field section, pointing
    // into the records; its size is the metadata's 668-word run.
    assert_eq!(framing.directory.len(), 668);
    assert!(framing.directory.iter().all(|o| (*o as usize) < scenario.len()));

    let bsp = c
        .read_package("Tags/Levels/Halo1/Solo/Extra/E10/_Generated_/BSP_9_LiftRoom-scenario_structure_bsp.ubulk")
        .unwrap();
    let framing = TagFraming::read(&bsp).unwrap();
    assert_eq!(framing.group_name(), "sbsp");
    assert_eq!(framing.version, 5);
    assert!(framing.strings.contains(&"build identifier".to_string()));
}

/// The real tier's gate, shared with the other test modules.
fn paks() -> Option<std::path::PathBuf> {
    std::env::var_os("CAMPAIGN_EVOLVED_PAKS").map(std::path::PathBuf::from)
}
