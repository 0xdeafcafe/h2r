use super::*;

#[test]
fn a_line_every_map_says_is_printed_once_with_its_count() {
    let mut n = Notes::default();
    for stem in ["a10", "a30", "b30"] {
        n.add(stem, "  unresolved: ustr ui\\x: loc.map text tag");
    }
    n.add("a10", "  hmt  ui\\y: no text in any source");
    // Said twice by one map: still one map.
    n.add("a10", "hmt  ui\\y: no text in any source");
    let lines = n.lines(10);
    assert_eq!(
        lines,
        vec![
            "  unresolved: ustr ui\\x: loc.map text tag (3 maps)".to_owned(),
            "  hmt  ui\\y: no text in any source".to_owned(),
        ]
    );
}

#[test]
fn notes_over_the_cap_say_how_many_the_log_holds() {
    let mut n = Notes::default();
    for i in 0..5 {
        n.add("a10", &format!("line {i}"));
    }
    let lines = n.lines(3);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[2], "  ... and 3 more line(s) in import.log");
    assert!(Notes::default().lines(3).is_empty());
}

#[test]
fn a_map_is_one_short_line() {
    let l = map_line("bloodgulch", Duration::from_millis(12_340), 120, 40, 0, "level imported");
    assert_eq!(l, "bloodgulch: 12.3 s, new 120, reused 40, 0 error(s); level imported");
    assert!(!l.contains('\n'));
}

#[test]
fn the_log_keeps_every_line_under_its_map() {
    let mut log = Log::default();
    log.section("a10");
    log.push("  unresolved: x");
    log.section("a30");
    log.push("  unresolved: x");
    let dir = std::env::temp_dir().join(format!("h1-console-{}", std::process::id()));
    let file = dir.join("halo1").join("import.log");
    log.write(&file).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text.matches("unresolved: x").count(), 2, "{text}");
    assert!(text.contains("== a30 =="));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_second_is_said_once_before_the_lines_that_came_in_it() {
    let mut lines = Lines::default();
    let at = Duration::from_millis;
    lines.extend_at(at(5_000), ["== a10 ==".to_owned()]);
    lines.extend_at(at(5_900), [took(at(5_900)), "  row 1".to_owned()]);
    lines.extend_at(at(7_100), ["== a30 ==".to_owned()]);
    assert_eq!(lines.text("# log"), "# log\n  at 5\n== a10 ==\n  took 5.9 s\n  row 1\n  at 7\n== a30 ==\n");
}
