//! The screen and the flags, on invented scans and ratatui's `TestBackend`.

use std::path::PathBuf;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::KeyCode;

use crate::run::{Args, Event, Install, Installer, only_picks, parse_args, yes_picks};
use crate::ui::{Action, Phase, State, render};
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
    assert!(s.lines().next().unwrap().contains("HALO: COMBAT EVOLVED"), "{s}");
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
    for want in [
        "HALO: COMBAT EVOLVED",
        "HALO 3",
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
        "Not recognised",
        "mystery.iso  (not an Xbox image)",
        "enter install",
    ] {
        assert!(s.contains(want), "missing {want:?}:\n{s}");
    }
    // Halo 2 comes between Halo 1 and Halo 3.
    let at = |t: &str| s.find(t).unwrap();
    assert!(at("HALO: COMBAT") < at("installed with the game"));
    assert!(at("installed with the game") < at("HALO 3"));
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
    assert!(s.contains("Installing") && s.contains("Log"), "{s}");
    assert!(s.contains("Halo: Combat Evolved (Xbox disc)  50%"), "{s}");
    assert!(s.contains("Halo 2 (Xbox disc) 100%"), "{s}");
    assert!(s.contains("a10 converted"), "{s}");
    st.finish(Err("boom".into()));
    assert!(draw(&st, 90, 30).contains("failed: boom"));
    assert_eq!(st.key(KeyCode::Char('x')), Action::Quit);
}

fn words(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_flags_read() {
    let a = parse_args(&words(&["--disc", "/x", "--only", "halo1,halo3", "--list"])).unwrap();
    assert_eq!(a.disc, Some(PathBuf::from("/x")));
    assert!(a.list && !a.yes);
    assert_eq!(
        a.only,
        Some(vec![
            Kind::Halo1Xbox,
            Kind::Halo1Pc,
            Kind::Halo1Ce,
            Kind::Halo3Xbox
        ])
    );
    assert_eq!(
        parse_args(&words(&["-y"])).unwrap(),
        Args {
            yes: true,
            ..Args::default()
        }
    );
    assert!(
        parse_args(&words(&["--only", "halo9"]))
            .unwrap_err()
            .contains("halo9")
    );
    assert!(parse_args(&words(&["--only"])).is_err());
    assert!(parse_args(&words(&["--disc"])).is_err());
    assert!(
        parse_args(&words(&["--what"]))
            .unwrap_err()
            .contains("--what")
    );
}

#[test]
fn yes_and_only_choose_from_what_is_there() {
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
    assert_eq!(
        only_picks(&s, &[Kind::Halo3Xbox, Kind::MapPack, Kind::Halo2Pc]),
        vec![Kind::Halo3Xbox]
    );
}
