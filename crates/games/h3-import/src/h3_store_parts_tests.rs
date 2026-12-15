use super::*;

/// The version text with one part's number replaced.
fn with(name: &str, v: u32) -> String {
    parts()
        .iter()
        .map(|&(n, cur, _)| format!("{n}.{}", if n == name { v } else { cur }))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_store_from_before_the_parts_reads_as_every_part_at_its_number() {
    let now = converter_version();
    let legacy = format!("h3.{CONVERTER}");
    // Every part starts at the single converter's last number.
    assert!(changed(&legacy, &now).is_empty(), "{:?}", changed(&legacy, &now));
    assert_eq!(redo(Some(&legacy), &now), Redo::Nothing);
    assert!(whole_change("h3.1", &now));
    assert_eq!(read("h1.22.4.51"), None);
    assert!(read(&now).is_some());
}

#[test]
fn a_hud_bump_redoes_the_hud_step_alone_and_keeps_the_cast() {
    let now = converter_version();
    let was = with("hud", HUD - 1);
    assert_eq!(changed(&was, &now), vec!["hud"]);
    assert_eq!(redo(Some(&was), &now), Redo::Steps(vec!["hud"]));
    assert!(!whole_change(&was, &now));
    assert!(cast_current(&was, &now));
    let both = format!("{} strings.{}", with("hud", HUD - 1).replace(&format!("strings.{STRINGS}"), ""), STRINGS - 1);
    assert_eq!(redo(Some(&both), &now), Redo::Steps(vec!["hud", "strings"]));
}

#[test]
fn a_level_bump_redoes_every_map_whole_and_the_cast() {
    let now = converter_version();
    let was = with("level", LEVEL - 1);
    assert_eq!(redo(Some(&was), &now), Redo::Whole);
    assert!(whole_change(&was, &now));
    assert!(!cast_current(&was, &now));
    // A cast bump alone redoes no map.
    let cast = with("cast", CAST - 1);
    assert_eq!(redo(Some(&cast), &now), Redo::Nothing);
    assert!(!cast_current(&cast, &now));
    // A map with no record converts whole.
    assert_eq!(redo(None, &now), Redo::Whole);
    assert_eq!(redo(Some("not a version"), &now), Redo::Whole);
}

#[test]
fn map_parts_take_the_store_version_for_a_source_with_no_line_and_write_through() {
    let dir = tempfile::tempdir().unwrap();
    let now = converter_version();
    let legacy = format!("h3.{CONVERTER}");
    let mut parts = MapParts::load(dir.path(), Some(&legacy), ["guardian".to_owned()]);
    assert_eq!(parts.of("guardian"), Some(legacy.as_str()));
    assert_eq!(parts.of("zanzibar"), None);
    parts.done("zanzibar", &now).unwrap();
    let again = MapParts::load(dir.path(), Some("h3.1"), ["guardian".to_owned(), "zanzibar".to_owned()]);
    assert_eq!(again.of("zanzibar"), Some(now.as_str()));
    // Guardian's line, taken from the store's version, was written as it
    // was taken: the store's later version does not make it current.
    assert_eq!(again.of("guardian"), Some(legacy.as_str()));
}
