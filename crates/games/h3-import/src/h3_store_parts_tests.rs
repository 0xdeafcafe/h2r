use super::*;

/// The version text with one part's number replaced.
fn with(name: &str, v: u32) -> String {
    parts()
        .iter()
        .map(|&(n, cur, _)| format!("{n}.{}", if n == name { v } else { cur }))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The version text of a store from before the parts, written out: every
/// part at the single converter's `number`, but `bitmaps` and `sounds`,
/// which such a text reads as their current versions.
fn original(number: u32) -> String {
    parts()
        .iter()
        .map(|&(n, cur, _)| format!("{n}.{}", if matches!(n, "bitmaps" | "sounds") { cur } else { number }))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_store_from_before_the_parts_reads_as_every_part_at_its_number() {
    let now = converter_version();
    let legacy = format!("h3.{CONVERTER}");
    // The short text and the one written out read the same.
    assert_eq!(read(&legacy), read(&original(CONVERTER)));
    assert_eq!(read(&legacy).unwrap().get("level"), Some(&CONVERTER));
    // The parts it differs from now are exactly those raised past the
    // converter's number since: no part it never had is reported.
    let raised: Vec<&str> = parts()
        .iter()
        .filter(|&&(n, cur, _)| !matches!(n, "bitmaps" | "sounds") && cur != CONVERTER)
        .map(|p| p.0)
        .collect();
    assert_eq!(changed(&legacy, &now), raised);
    assert_eq!(redo(Some(&legacy), &now), redo(Some(&original(CONVERTER)), &now));
    // A store whose parts are all current changes nothing.
    assert!(changed(&now, &now).is_empty());
    assert_eq!(redo(Some(&now), &now), Redo::Nothing);
    assert!(whole_change("h3.1", &now));
    assert_eq!(read("h1.22.4.51"), None);
    assert!(read(&now).is_some());
}

#[test]
fn a_store_from_before_the_level_bump_is_redone_whole_and_its_cast_exported_again() {
    let now = converter_version();
    // Made at the numbers before the level's last raise: only `level` is old.
    let before = with("level", LEVEL - 1);
    assert_eq!(changed(&before, &now), vec!["level"]);
    assert_eq!(redo(Some(&before), &now), Redo::Whole);
    assert!(whole_change(&before, &now));
    assert!(!cast_current(&before, &now));
}

/// A map imported before its water packs held volumes has those put in, and
/// nothing else of it is converted.
#[test]
fn a_store_with_no_water_part_gets_the_volumes_alone() {
    let now = converter_version();
    let before: Vec<&str> = now.split(' ').filter(|w| !w.starts_with("water.")).collect();
    assert_eq!(redo(Some(&before.join(" ")), &now), Redo::Steps(vec!["water"]));
    assert!(cast_current(&before.join(" "), &now));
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

#[test]
fn a_map_whose_packs_are_gone_rebuilds_them_alone_when_its_job_inputs_are_recorded() {
    let now = converter_version();
    let current = redo(Some(&now), &now);
    assert_eq!(without_packs(current.clone(), true), Redo::Steps(vec![PACKS]));
    // With no recorded inputs the packs' object maps are not known: whole.
    assert_eq!(without_packs(current, false), Redo::Whole);
    let hud = redo(Some(&with("hud", HUD - 1)), &now);
    assert_eq!(without_packs(hud, true), Redo::Steps(vec!["hud", PACKS]));
    assert_eq!(without_packs(Redo::Whole, true), Redo::Whole);
}

#[test]
fn job_inputs_write_through_and_read_back_with_and_without_object_methods() {
    let dir = tempfile::tempdir().unwrap();
    let mut jobs = JobInputs::load(dir.path());
    assert_eq!(jobs.of("guardian"), None);
    let guardian = MapJob { bsps: 1, objects: vec!["objects\\a\\shaders\\a".into(), "objects\\b\\shaders\\b".into()] };
    let sandbox = MapJob { bsps: 2, objects: Vec::new() };
    jobs.done("guardian", guardian.clone()).unwrap();
    jobs.done("sandbox", sandbox.clone()).unwrap();
    // A line that does not read is left out; the others stand.
    let path = dir.path().join(JOBS_FILE);
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("broken\tnot a count\n");
    std::fs::write(&path, text).unwrap();
    let again = JobInputs::load(dir.path());
    assert_eq!(again.of("guardian"), Some(&guardian));
    assert_eq!(again.of("sandbox"), Some(&sandbox));
    assert_eq!(again.of("broken"), None);
}
