use super::*;
use std::time::Duration;
use h1_store::key::Game;
use map::FourCC;
use tags::repo::TagKey;

fn key(path: &str) -> TagKey {
    TagKey::new(FourCC(*b"bitm"), format!("{}{path}", Game::Halo3.prefix()))
}

fn report(stem: &str) -> MapReport {
    let mut r = MapReport { stem: stem.into(), ..MapReport::default() };
    r.bitmaps_left.push((key("levels\\a\\decal_red"), "no pixels in the map (resource 9 is empty)".into()));
    r.bitmaps_left.push((key("shaders\\default_bitmaps\\bitmaps\\color_green"), "no pixels in the map (resource 10 is empty)".into()));
    r.bitmaps_left.push((key("rasterizer\\invalid"), "no pixels in the map (resource 11 is empty)".into()));
    r.bitmaps_left.push((key("levels\\a\\arr"), "array bitmap: Halo 2 has no texture array; read by the lightmap bundle".into()));
    r.errors.push((key("a"), "texture pack: no pixel data: resource 4 is empty".into()));
    r.errors.push((key("b"), "did not convert".into()));
    r.sounds.notes.push("halo3\\s.snd!: mixed 4 channels to 2".into());
    r.sounds.notes.push("halo3\\s.lsnd: a track's alternate transitions and crossfade: not carried".into());
    r.sounds.notes.push("halo3\\x.lsnd: halo3\\s.snd! did not convert; its reference is left out".into());
    r.level.rows.push("halo3\\objects\\w.weap: weapon.x: halo2 a, halo1 b".into());
    r
}

#[test]
fn an_error_is_printed_once_per_import() {
    let mut c = Console::default();
    let first = c.digest(&report("guardian"), false);
    let second = c.digest(&report("chill"), false);
    let text = |d: &Digest| d.console.join("\n");
    assert!(!text(&first).contains("decal_red"), "{first:?}");
    assert!(!text(&second).contains("decal_red"), "{second:?}");
    assert!(text(&first).contains("texture pack: no pixel data"));
    assert!(!text(&second).contains("texture pack: no pixel data"));
    // The log keeps what the console dropped.
    assert!(second.log.iter().any(|l| l.contains("decal_red")));
}

#[test]
fn the_log_says_how_long_a_map_took_under_its_heading() {
    let mut c = Console::default();
    c.took("guardian", Duration::from_millis(312_400));
    let log = c.digest(&report("guardian"), false).log;
    assert_eq!(log[..2], ["== guardian ==", "  took 312.4 s"]);
    assert_ne!(c.digest(&report("chill"), false).log[1], "  took 312.4 s", "a map with no time says none");
}

#[test]
fn a_different_reason_for_the_same_tag_is_new() {
    let mut c = Console::default();
    let mut a = report("a");
    a.errors.clear();
    a.errors.push((key("t"), "one".into()));
    let mut b = report("b");
    b.errors.clear();
    b.errors.push((key("t"), "two".into()));
    c.digest(&a, false);
    assert!(c.digest(&b, false).console.iter().any(|l| l.contains("two")));
}

#[test]
fn non_losses_never_reach_the_console_and_always_reach_the_log() {
    let mut c = Console::default();
    let d = c.digest(&report("guardian"), false);
    let text = d.console.join("\n");
    for quiet in ["color_green", "rasterizer\\invalid", "texture array", "mixed 4 channels", "its reference is left out", "row halo3", "weapon.x"] {
        assert!(!text.contains(quiet), "{quiet} on the console: {text}");
        assert!(d.log.join("\n").contains(quiet), "{quiet} missing from the log");
    }
}

#[test]
fn verbose_prints_every_line_repeats_included() {
    let mut c = Console::default();
    c.digest(&report("guardian"), false);
    let d = c.digest(&report("chill"), true);
    let text = d.console.join("\n");
    assert!(text.contains("decal_red") && text.contains("row halo3") && text.contains("mixed 4 channels"), "{text}");
}

#[test]
fn successful_maps_have_no_extra_console_output() {
    let mut c = Console::default();
    let mut map = report("chill");
    map.errors.clear();
    let d = c.digest(&map, false);
    assert!(d.console.is_empty(), "{d:?}");
    assert_eq!(d.log[0], "== chill ==");
    assert_eq!(d.log[1], map.line());
    assert!(d.log.iter().any(|l| l.contains("crossfade")));
    assert!(c.digest(&map, true).console.iter().any(|l| l.contains("crossfade")));
}

#[test]
fn level_errors_and_refusals_are_actionable() {
    let mut map = report("guardian");
    map.errors.clear();
    map.level.unmapped.push((key("missing"), "unresolved placement".into()));
    map.level.refused.push("scenario refused".into());
    let d = Console::default().digest(&map, false);
    assert_eq!(d.console.len(), 2);
    assert!(d.console[0].contains("unresolved placement"));
    assert!(d.console[1].contains("scenario refused"));
}

#[test]
fn once_says_a_note_only_the_first_time() {
    let mut c = Console::default();
    assert_eq!(c.once("menu data: x".into()).as_deref(), Some("menu data: x"));
    assert_eq!(c.once("menu data: x".into()), None);
}

#[test]
fn timings_sum_a_phase_and_end_with_the_total() {
    let mut t = Timings::default();
    t.add("bitmaps", Duration::from_millis(1500));
    t.add("sounds", Duration::from_secs(1));
    t.add("bitmaps", Duration::from_millis(1000));
    assert_eq!(t.lines(Duration::from_secs(10)), vec!["timing:", "  bitmaps: 2.5 s", "  sounds: 1.0 s", "  total: 10.0 s"]);
}

#[test]
fn the_log_is_written_whole() {
    let mut c = Console::default();
    c.digest(&report("guardian"), false);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("halo3").join("import.log");
    c.write_log(&path, &Timings::default().lines(Duration::from_secs(1))).unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("== guardian ==") && text.contains("row halo3"));
    assert!(text.contains("total: 1.0 s"));
    assert!(text.lines().nth(1).is_some_and(|l| l.starts_with("  at ")), "each line's time is known: {text}");
}

#[test]
fn a_sound_index_is_local_to_the_map_but_the_missing_take_is_shared() {
    let mut console = Console::default();
    let mut r = MapReport::default();
    let sound = TagKey::new(FourCC(*b"snd!"), r"halo3\sound\voice");
    let missing = |n| format!("no sound samples: voice: empty resource {n}, no populated entry in the disc index");
    r.errors.push((sound, missing(786)));
    assert!(console.digest(&r, false).console.join("\n").contains("resource 786"));
    r.stem = "other".into();
    r.errors[0].1 = missing(1305);
    let next = console.digest(&r, false);
    assert!(!next.console.join("\n").contains("resource 1305"));
    assert!(next.log.join("\n").contains("resource 1305"));
    assert!(console.digest(&r, true).console.join("\n").contains("resource 1305"));
    r.errors[0].1 = "no sound samples: voice: empty resource 1305, no disc index".into();
    assert!(console.digest(&r, false).console.join("\n").contains("no disc index"));
    r.errors[0].1 = "XMA2: bitstream ends early (bit 798)".into();
    assert!(console.digest(&r, false).console.join("\n").contains("bit 798"));
    assert_eq!(r.errors.len(), 1);
}

#[test]
fn absent_takes_are_logged_with_each_local_slot_only() {
    let mut console = Console::default();
    let mut report = MapReport::default();
    let note = |slot| format!(r"halo3\sound\voice.snd!: empty resource {slot}, no populated entry in the disc index");
    report.sounds.notes.push(note(786));
    let first = console.digest(&report, false);
    assert!(first.console.is_empty());
    assert!(first.log.join("\n").contains(&note(786)));
    report.sounds.notes[0] = note(1305);
    let next = console.digest(&report, false);
    assert!(!next.console.join("\n").contains(&note(1305)));
    assert!(next.log.join("\n").contains(&note(1305)));
    assert!(console.digest(&report, true).console.join("\n").contains(&note(1305)));
    assert_eq!(report.rejection_count(), 0);
}

/// The imports of one run (one per map) share a console: a later map's
/// console says none of an earlier map's errors, counts them, and keeps all
/// of them in its log.
#[test]
fn a_run_says_each_error_once_across_its_imports() {
    let console = Console::default();
    let (first, second) = (report("docks"), report("chill"));
    assert_eq!(console.listed(&first), 0);
    let d1 = console.clone().digest(&first, false);
    assert_eq!(d1.console.len(), 2, "{:?}", d1.console);
    assert_eq!(console.listed(&second), 2);
    let d2 = console.clone().digest(&second, false);
    assert!(d2.console.is_empty(), "{:?}", d2.console);
    assert!(d2.log.iter().any(|l| l.contains("did not convert")), "the log keeps every error");
    let line = second.console_line(Duration::from_millis(16_600), console.listed(&second));
    assert_eq!(line, "chill: 16.6 s, new 0, reused 0, 2 error(s) (2 already listed); tags converted");
    assert_eq!(first.console_line(Duration::from_secs(1), 0), "docks: 1.0 s, new 0, reused 0, 2 error(s); tags converted");
}

#[test]
fn a_menu_note_that_differs_only_by_map_name_is_said_once() {
    let mut c = Console::default();
    let note = |stem: &str| format!("menu data: {stem}.mapinfo: disc: file not found: maps/info/{stem}.mapinfo");
    assert!(c.note(&note("docks"), "docks").is_some_and(|l| l.contains("docks.mapinfo")));
    assert_eq!(c.note(&note("chill"), "chill"), None);
    assert!(c.note("menu data: the disc: unreadable", "chill").is_some());
}
