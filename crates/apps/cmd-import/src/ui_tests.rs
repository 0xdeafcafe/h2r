//! The screen and the flags, on invented scans and ratatui's `TestBackend`.

use std::path::PathBuf;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::KeyCode;

use crate::run::{Args, Event, Install, Installer, parse_args, yes_picks};
use crate::log::{self, Full, Row};
use crate::ui::{Action, Phase, State, render, spaced};
use crate::{Kind, Scan, Source, Unknown};

struct Fake;
impl Installer for Fake {
    fn state(&self, kind: Kind) -> Install {
        match kind {
            Kind::Halo1Pc => Install::UpToDate,
            Kind::Halo1Ce => Install::Stale,
            _ => Install::New,
        }
    }
    fn install(&mut self, _: &[Kind], _: &mut dyn FnMut(Event)) -> Result<Vec<String>, String> {
        Ok(vec![])
    }
}

fn src(kind: Kind, bytes: u64) -> Source {
    Source {
        kind,
        path: PathBuf::from("/d").join(format!("{kind:?}")),
        maps: vec![],
        bytes,
        mtime: 1,
    }
}

fn scan() -> Scan {
    Scan {
        sources: vec![
            src(Kind::Halo2Xbox, 7 << 30),
            src(Kind::Halo1Xbox, 3 << 30),
            src(Kind::Halo1Pc, 200 << 20),
            src(Kind::Halo1Ce, 100 << 20),
            src(Kind::Halo3Xbox, 6 << 30),
            src(Kind::Halo2Pc, 1 << 20),
        ],
        unknown: vec![Unknown {
            path: PathBuf::from("/d/mystery.iso"),
            reason: "not an Xbox image".into(),
        }],
    }
}

fn draw(st: &State, w: u16, h: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| render(f, st)).unwrap();
    let b = t.backend().buffer();
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| b[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn state() -> State {
    State::new(&PathBuf::from("/d"), &scan(), &Fake)
}

#[test]
fn a_short_terminal_drops_the_banner_not_the_list() {
    let s = draw(&state(), 90, 24);
    assert!(!s.contains("█▀▀"), "{s}");
    assert!(
        s.lines().next().unwrap().contains(&spaced("HALO: COMBAT EVOLVED")),
        "{s}"
    );
}

#[test]
fn the_ring_turns_and_passes_in_front_of_the_2r() {
    use crate::ring::{Cell, H, W, frame, text};
    let glyphs = |a: f32| frame(a).iter().flatten().filter(|c| matches!(c, Cell::Glyph(_))).count();
    let face = text(0.0);
    assert_eq!(face.len(), H);
    assert!(face.iter().all(|l| l.chars().count() == W));
    // Facing, the whole 2r shows inside the ring; edge-on the near band
    // crosses it.
    assert_eq!(glyphs(0.0), 19, "{}", face.join("\n"));
    assert!(glyphs(std::f32::consts::FRAC_PI_2) < 10, "{}", text(1.57).join("\n"));
    assert_ne!(text(0.0), text(0.6));
    // Both faces of the band show somewhere in a turn.
    let all: Vec<Cell> = (0..12).flat_map(|i| frame(i as f32 * 0.5).into_iter().flatten()).collect();
    assert!(all.iter().any(|c| matches!(c, Cell::Ring { inner: true, .. })));
    assert!(all.iter().any(|c| matches!(c, Cell::Ring { inner: false, .. })));
}

#[test]
fn two_folders_of_one_kind_are_one_row() {
    let mut sc = scan();
    let mut a = src(Kind::Halo1Ce, 96 << 20);
    a.path = PathBuf::from("/d/h1pc");
    a.maps = (0..7).map(|i| format!("m{i}")).collect();
    let mut b = src(Kind::Halo1Ce, 96 << 20);
    b.path = PathBuf::from("/d/h1pcce");
    b.maps = vec!["one".into()];
    sc.sources.retain(|s| s.kind != Kind::Halo1Ce);
    sc.sources.extend([a, b]);
    let st = State::new(&PathBuf::from("/d"), &sc, &Fake);
    let ce: Vec<_> = st.rows.iter().filter(|r| r.kind == Kind::Halo1Ce).collect();
    assert_eq!(ce.len(), 1);
    assert_eq!((ce[0].maps, ce[0].bytes), (8, 192 << 20));
}

#[test]
fn one_map_is_singular() {
    let mut sc = scan();
    sc.sources.retain(|s| s.kind == Kind::Halo1Pc);
    sc.sources[0].maps = vec!["a10".into()];
    let s = draw(&State::new(&PathBuf::from("/d"), &sc, &Fake), 90, 40);
    assert!(s.contains("1 map ") && !s.contains("1 maps"), "{s}");
}

#[test]
fn the_picker_shows_art_rows_and_status() {
    let s = draw(&state(), 90, 40);
    assert!(s.contains("█▀▀") && s.contains("█████"), "the 2r:\n{s}");
    assert!(s.lines().take(13).any(|l| l.contains('@')), "the lit ring:\n{s}");
    let (h1, h3, unknown) = (
        spaced("HALO: COMBAT EVOLVED"),
        spaced("HALO 3"),
        spaced("NOT RECOGNISED"),
    );
    for want in [
        h1.as_str(),
        h3.as_str(),
        unknown.as_str(),
        "█ 1 █",
        "█ 3 █",
        "Halo 2 (Xbox disc)",
        "automatic",
        "[x] Halo: Combat Evolved (Xbox disc)",
        "[ ] Halo PC levels",
        "up to date",
        "stale",
        "new",
        "3.0 GB",
        "not supported yet",
        "mystery.iso  (not an Xbox image)",
        "enter install",
    ] {
        assert!(s.contains(want), "missing {want:?}:\n{s}");
    }
    // Halo 2 comes between Halo 1 and Halo 3.
    let at = |t: &str| s.find(t).unwrap();
    assert!(at(&h1) < at("installed with the game"));
    assert!(at("installed with the game") < at(&h3));
    // Thin rule lines under the headings, no boxes.
    assert!(s.contains("────") && !s.contains('│'), "{s}");
}

#[test]
fn keys_move_toggle_and_pick() {
    let mut st = state();
    let first = st.cursor;
    assert_eq!(st.rows[first].kind, Kind::Halo1Xbox);
    assert!(st.rows[first].checked);
    st.key(KeyCode::Char(' '));
    assert!(!st.rows[st.cursor].checked);
    st.key(KeyCode::Down);
    assert_eq!(st.rows[st.cursor].kind, Kind::Halo1Pc);
    st.key(KeyCode::Up);
    st.key(KeyCode::Up);
    assert_eq!(st.cursor, first, "the cursor stops at the first add-on");
    // `a` ticks all, then clears all.
    st.key(KeyCode::Char('a'));
    assert!(
        st.rows
            .iter()
            .filter(|r| r.role == crate::ui::Role::Addon)
            .all(|r| r.checked)
    );
    st.key(KeyCode::Char('a'));
    assert!(
        st.rows
            .iter()
            .filter(|r| r.role == crate::ui::Role::Addon)
            .all(|r| !r.checked)
    );
    // The cursor never rests on an automatic or unsupported row.
    for _ in 0..10 {
        st.key(KeyCode::Down);
    }
    assert_eq!(st.rows[st.cursor].kind, Kind::Halo3Xbox);
    // Enter: the ticked add-on and the automatic disc.
    st.key(KeyCode::Char(' '));
    let a = st.key(KeyCode::Enter);
    assert_eq!(a, Action::Install(vec![Kind::Halo2Xbox, Kind::Halo3Xbox]));
    assert_eq!(st.phase, Phase::Installing);
    assert_eq!(
        st.key(KeyCode::Char('q')),
        Action::None,
        "no quitting mid-install"
    );
}

#[test]
fn quit_and_empty_enter() {
    let mut st = State::new(&PathBuf::from("/d"), &Scan::default(), &Fake);
    assert_eq!(st.key(KeyCode::Enter), Action::None);
    assert!(draw(&st, 80, 20).contains("Nothing found in /d"));
    assert_eq!(st.key(KeyCode::Char('q')), Action::Quit);
}

#[test]
fn the_install_screen_shows_gauges_and_log() {
    let mut st = state();
    st.key(KeyCode::Enter);
    st.apply(Event::Start(Kind::Halo1Xbox));
    st.apply(Event::Progress(Kind::Halo1Xbox, 1, 2));
    st.apply(Event::Log("a10 converted".into()));
    st.apply(Event::Done(Kind::Halo2Xbox));
    let s = draw(&st, 90, 30);
    assert!(
        s.contains(&spaced("INSTALLING")) && s.contains(&spaced("LOG")),
        "{s}"
    );
    assert!(s.contains("┌─") && s.contains("─┘") && !s.contains('│'), "corner brackets:\n{s}");
    let row = |name: &str| {
        s.lines()
            .find(|l| l.contains(name) && l.contains('%'))
            .unwrap_or("")
            .to_owned()
    };
    let h1 = row("Halo: Combat Evolved (Xbox disc)");
    assert!(h1.contains('━') && h1.contains('─') && h1.ends_with(" 50%"), "{s}");
    assert!(row("Halo 2 (Xbox disc)").ends_with("100%"), "{s}");
    assert!(s.contains("a10 converted"), "{s}");
    st.finish(Err("boom".into()));
    // `failed: boom` is drawn as the log draws every entry: prefix, then message.
    let done = draw(&st, 90, 30);
    assert!(done.lines().any(|l| l.contains("failed") && l.contains("boom")), "{done}");
    assert_eq!(st.key(KeyCode::Char('x')), Action::Quit);
}

fn words(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_flags_read() {
    let a = parse_args(&words(&["--disc", "/x", "--list"])).unwrap();
    assert_eq!(a.disc, Some(PathBuf::from("/x")));
    assert!(a.list && !a.yes);
    assert_eq!(
        parse_args(&words(&["-y"])).unwrap(),
        Args {
            yes: true,
            ..Args::default()
        }
    );
    // One source is `h2 import halo1|halo2|halo3`, not a flag.
    assert!(parse_args(&words(&["--only", "halo1"])).is_err());
    assert!(parse_args(&words(&["--disc"])).is_err());
    assert!(
        parse_args(&words(&["--what"]))
            .unwrap_err()
            .contains("--what")
    );
}

#[test]
fn yes_chooses_from_what_is_there() {
    let s = scan();
    // Up-to-date Halo PC and unsupported Vista maps are left out.
    assert_eq!(
        yes_picks(&s, &Fake),
        vec![
            Kind::Halo2Xbox,
            Kind::Halo1Xbox,
            Kind::Halo1Ce,
            Kind::Halo3Xbox
        ]
    );
}

/// The install screen with `lines` in its log, `w` by `h`.
fn logged(lines: &[&str], w: u16, h: u16) -> (State, String) {
    let mut st = state();
    st.key(KeyCode::Enter);
    for l in lines {
        st.apply(Event::Log((*l).to_owned()));
    }
    let s = draw(&st, w, h);
    (st, s)
}

/// The character column `pat` starts at in `line`.
fn col(line: &str, pat: &str) -> Option<usize> {
    line.find(pat).map(|b| line[..b].chars().count())
}

#[test]
fn wrapping_keeps_the_indent() {
    let row = Row {
        prefix: "halo3 · chill".into(),
        indent: 2,
        text: "one two three four five six seven eight nine ten eleven twelve".into(),
    };
    let lines = log::wrap(&row, 40);
    assert!(lines.len() > 1, "{lines:?}");
    assert_eq!(lines[0].0, "halo3 · chill    ");
    // Every later line hangs at the message's column, not the margin.
    for (lead, text) in &lines[1..] {
        assert_eq!(lead, &" ".repeat(row.lead()), "{lines:?}");
        assert!(!text.starts_with(' ') && lead.len() + text.chars().count() <= 40);
    }
    let all: Vec<&str> = lines.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(all.join(" "), row.text);

    // On the screen too: the wrapped part starts under the message.
    let long = format!("halo3: chill: {}", ["word"; 40].join(" "));
    let (_, s) = logged(&[&long], 60, 30);
    let v: Vec<&str> = s.lines().collect();
    let first = v.iter().position(|l| l.contains("halo3 · chill")).unwrap();
    let at = col(v[first], "word").unwrap();
    assert_eq!(col(v[first + 1], "word"), Some(at), "{s}");
    assert_eq!(col(v[first + 2], "word"), Some(at), "{s}");
}

#[test]
fn a_semicolon_list_groups_by_message_with_counts() {
    let bump = "the detail bump map (bump_detail_map): drawn with bump_map alone";
    let mut items: Vec<String> = (0..63)
        .map(|i| format!("halo3\\shaders\\s{i}@none.rmsh: {bump}"))
        .collect();
    items.extend((0..4).map(|i| format!("halo3\\p{i}.rmsh: parallax (height_map offset): drawn flat")));
    items.push("halo3\\odd.rmsh: the meter's colour functions: drawn at their first values".into());
    let entry = format!("halo3: chill:   objects: {}", items.join("; "));
    let rows = log::rows(&entry);
    let texts: Vec<String> = rows.iter().map(|r| r.text.clone()).collect();
    assert_eq!(
        texts,
        vec![
            "objects: 68 items (keys in the full log)".to_owned(),
            format!("{bump} ×63"),
            "parallax (height_map offset): drawn flat ×4".to_owned(),
            "halo3\\odd.rmsh: the meter's colour functions: drawn at their first values".to_owned(),
        ]
    );
    assert_eq!(rows[0].prefix, "halo3 · chill");
    assert_eq!(rows[0].indent, 2);
    // The groups hang under the headline's message.
    assert!(
        rows[1..]
            .iter()
            .all(|r| r.prefix.is_empty() && r.indent == rows[0].lead() + 2)
    );

    // A summary joined by `; ` without keys is left whole.
    let sum = "halo3: chill: bitmaps new 3 reused 0 left out 0; sounds 2 looping; 0 conversion error(s)";
    assert_eq!(log::rows(sum).len(), 1);

    // The plain terminal prints the same rows, and the screen shows them.
    let plain = log::plain(&entry, None);
    assert_eq!(plain.len(), 4, "{plain:?}");
    assert!(plain[0].starts_with("halo3 · chill    objects: 68 items"), "{plain:?}");
    assert!(plain[1].ends_with("×63") && plain[1].starts_with("     "), "{plain:?}");
    let (_, s) = logged(&[&entry], 120, 30);
    assert!(s.contains("drawn with bump_map alone ×63"), "{s}");
    assert!(!s.contains("s7@none"), "{s}");
}

#[test]
fn two_writes_never_join_on_one_line() {
    // The full log: each write ends its line.
    let mut f = Full::new(Vec::new());
    f.line("converting 1 of 1 from disc/halo3.iso");
    f.line("halo3: chill: done");
    f.line("two\nlines");
    assert_eq!(
        String::from_utf8(f.into_inner()).unwrap(),
        "converting 1 of 1 from disc/halo3.iso\nhalo3: chill: done\ntwo\nlines\n"
    );
    // The screen: one line per entry; an embedded newline splits one.
    let (st, s) = logged(
        &["converting 1 of 1 from disc/halo3.iso", "halo3: chill: done", "a\nb"],
        90,
        30,
    );
    assert_eq!(
        st.log[st.log.len() - 4..],
        ["converting 1 of 1 from disc/halo3.iso", "halo3: chill: done", "a", "b"]
    );
    assert!(!s.contains("halo3.isohalo3"), "{s}");
    let iso = s.lines().find(|l| l.contains("disc/halo3.iso")).unwrap();
    assert!(!iso.contains("chill"), "{s}");
}

#[test]
fn the_log_follows_the_tail_and_scrolls() {
    let lines: Vec<String> = (0..80).map(|i| format!("line {i:02}")).collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (mut st, s) = logged(&refs, 90, 30);
    assert!(s.contains("line 79") && !s.contains("line 10"), "{s}");
    st.key(KeyCode::PageUp);
    let s = draw(&st, 90, 30);
    assert!(!s.contains("line 79") && s.contains("line 69"), "{s}");
    st.key(KeyCode::End);
    assert!(draw(&st, 90, 30).contains("line 79"));
    // The footer names the full log.
    st.log_path = Some(PathBuf::from("/data/logs/import-1.log"));
    assert!(draw(&st, 90, 30).contains("/data/logs/import-1.log"));
}

#[test]
fn automatic_import_finishes_current_work_and_reports_a_failed_probe_after_other_picks() {
    use std::cell::Cell;
    #[derive(Default)]
    struct Probes {
        finished: Cell<bool>,
        ran: Vec<Kind>,
    }
    impl Installer for Probes {
        fn state(&self, kind: Kind) -> Install {
            match kind {
                Kind::Halo2Xbox => Install::UpToDate,
                Kind::Halo3Xbox => Install::Failed,
                _ => Install::New,
            }
        }
        fn install(&mut self, picks: &[Kind], _: &mut dyn FnMut(Event)) -> Result<Vec<String>, String> {
            self.ran.extend_from_slice(picks);
            Ok(Vec::new())
        }
        fn finish_pending(&self, _: &mut dyn FnMut(Event)) -> Vec<String> {
            self.finished.set(true);
            vec!["index rebuilt".into()]
        }
    }
    let mut probes = Probes::default();
    let yes = Args { yes: true, ..Args::default() };
    let dir = std::path::Path::new("input");
    let mut scan = Scan::default();
    scan.sources.push(src(Kind::Halo2Xbox, 1));
    crate::run(yes.clone(), dir, scan.clone(), &mut probes).unwrap();
    assert!(probes.finished.get());
    assert!(probes.ran.is_empty());

    scan.sources.extend([src(Kind::Halo3Xbox, 1), src(Kind::MapPack, 1)]);
    let error = crate::run(yes, dir, scan, &mut probes).unwrap_err();
    assert!(error.contains("probe failed"));
    assert_eq!(probes.ran, [Kind::MapPack]);
}
