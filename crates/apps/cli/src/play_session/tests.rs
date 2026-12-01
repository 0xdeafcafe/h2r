use super::*;

fn ms(n: f64) -> Duration {
    Duration::from_secs_f64(n / 1e3)
}

#[test]
fn intervals_give_percentiles_worst_and_the_rate_of_each() {
    let mut m = MapStats::new("ascension");
    // 98 frames at 16 ms, one at 50, one at 200.
    for _ in 0..98 {
        m.shown(16.0);
    }
    m.shown(50.0);
    m.shown(200.0);
    let s = m.summary();
    assert_eq!(s.frames, 100);
    assert_eq!(s.p50_ms, 16.25);
    assert_eq!(s.p95_ms, 16.25);
    assert_eq!(s.p99_ms, 50.25);
    assert_eq!(s.fps_p50, 61.5);
    assert_eq!(s.worst_ms, vec![200.0, 50.0, 16.0, 16.0, 16.0]);
}

#[test]
fn no_frames_summarise_to_zero() {
    let s = MapStats::new("m").summary();
    assert_eq!((s.frames, s.p99_ms, s.fps_p50), (0, 0.0, 0.0));
}

#[test]
fn frames_and_time_go_to_the_map_the_game_is_on() {
    let mut s = State::new("abc", 7, 100);
    s.set_map(Some("ascension"));
    s.shown(ms(0.0));
    s.shown(ms(20.0));
    s.dropped(3);
    s.elapsed(30.0);
    s.set_map(Some("zanzibar"));
    s.shown(ms(40.0));
    s.dropped(5);
    s.elapsed(5.0);
    s.set_map(Some("ascension"));
    s.elapsed(1.0);
    let sum = s.summary(160, 4 << 30, true);
    let by = |n: &str| sum.maps.iter().find(|m| m.map == n).unwrap().clone();
    assert_eq!((by("ascension").frames, by("ascension").dropped, by("ascension").seconds), (1, 3, 31.0));
    assert_eq!((by("zanzibar").frames, by("zanzibar").dropped), (1, 2));
    assert_eq!((sum.dropped_frames, sum.seconds, sum.mem_peak_bytes, sum.ended), (5, 60.0, 4 << 30, true));
    // The menu had no frames and under a second.
    assert!(sum.maps.iter().all(|m| m.map != NO_MAP));
}

#[test]
fn gaps_and_warnings_count_by_distinct_line() {
    let mut s = State::new("abc", 7, 0);
    for _ in 0..3 {
        s.line("error", "gap", "hs builtin gap: `x`");
    }
    s.line("error", "gap", "other gap");
    s.line("warn", "sim", "slow");
    s.line("error", "sim", "slow");
    s.line("info", "sim", "fine");
    let sum = s.summary(1, 0, false);
    assert_eq!((sum.gaps, sum.warns), (4, 2));
    assert_eq!(sum.gap_lines[0], Issue { line: "gap: hs builtin gap: `x`".into(), count: 3 });
    assert_eq!(sum.warn_lines.len(), 1);
    assert_eq!(sum.warn_lines[0].count, 2);
}

#[test]
fn distinct_lines_stop_at_the_cap() {
    let mut l = Lines::default();
    for i in 0..DISTINCT_MAX + 10 {
        l.add(&format!("line {i}"));
    }
    l.add("line 0");
    assert_eq!(l.counts.len(), DISTINCT_MAX + 1);
    assert_eq!(l.counts[OTHER], 10);
    assert_eq!(l.counts["line 0"], 2);
    assert_eq!(l.total, DISTINCT_MAX as u64 + 11);
}

#[test]
fn prune_keeps_the_newest_sessions_and_all_their_files() {
    let d = std::env::temp_dir().join(format!("h2-play-prune-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    for unix in 1..=5u64 {
        fs::write(d.join(format!("{unix}-9.log")), "x").unwrap();
        if unix != 2 {
            fs::write(d.join(format!("{unix}-9.summary.json")), "{}").unwrap();
        }
    }
    fs::write(d.join("notes.txt"), "keep").unwrap();
    let removed = prune(&d, 3);
    assert_eq!(removed, vec!["1-9".to_owned(), "2-9".to_owned()]);
    let mut left: Vec<String> =
        fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    left.sort();
    assert_eq!(
        left,
        ["3-9.log", "3-9.summary.json", "4-9.log", "4-9.summary.json", "5-9.log", "5-9.summary.json", "notes.txt"]
    );
    assert_eq!(newest(&d, 2), vec![(5, 9), (4, 9)]);
    assert!(prune(&d, 3).is_empty());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn names_parse_and_ansi_goes() {
    assert_eq!(parse_name("1700000000-42.log"), Some((1700000000, 42)));
    assert_eq!(parse_name("1700000000-42.summary.json"), Some((1700000000, 42)));
    assert_eq!(parse_name("1700000000-42.summary.json.tmp"), None);
    assert_eq!(strip_ansi(b"\x1b[31mred\x1b[0m ok"), b"red ok");
}

#[test]
fn a_summary_round_trips_and_has_a_headline() {
    let mut s = State::new("0123456789abcdef", 7, 100);
    s.set_map(Some("ascension"));
    s.shown(ms(0.0));
    s.shown(ms(33.0));
    s.line("error", "gap", "a gap");
    let sum = s.summary(130, 3 << 30, true);
    let back: Summary = serde_json::from_str(&serde_json::to_string(&sum).unwrap()).unwrap();
    assert_eq!(back, sum);
    let h = sum.headline();
    assert!(h.contains("0123456789") && h.contains("ascension") && h.contains("gap x1 gap: a gap"), "{h}");
    assert!(h.contains("mem peak 3072 MB"), "{h}");
}
