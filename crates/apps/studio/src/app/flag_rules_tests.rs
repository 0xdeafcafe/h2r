//! The warning for netgame flags the game leaves out, on the invented map.
//! No game data.
use std::path::PathBuf;

use scenario_edit::{BlockKind, Value, fixture, layout::flag_rules};

use super::*;
use crate::app::{Action, Status};

struct Temp(PathBuf);
impl Temp {
    /// The invented map with `flags` in its one flag, a bomb spawn.
    fn new(tag: &str, flags: u16) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-flags-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut map = fixture::fixture_at_end();
        let at = fixture::sfile(fixture::FLAGS_AT) + flag_rules::FLAGS as usize;
        map[at..at + 2].copy_from_slice(&flags.to_le_bytes());
        std::fs::write(dir.join("example.map"), map).unwrap();
        Temp(dir)
    }

    fn open(&self) -> App {
        let mut app = App::new();
        app.set_data_root(self.0.join("data"));
        app.dispatch(Action::OpenSource(self.0.join("example.map")));
        assert!(app.session.scenario().is_some());
        app
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn flags(app: &App) -> Option<i64> {
    app.session.scenario().unwrap().get(BlockKind::NetgameFlags, 0, "flags").ok().and_then(Value::as_int)
}

fn rows(app: &App) -> Vec<&Problem> {
    app.problems.rows.iter().filter(|p| p.area == AREA).collect()
}

fn warned(app: &App) -> bool {
    app.log.lines().iter().any(|l| l.notice && matches!(&l.status, Status::Error(m) if m.contains("left out of every game")))
}

#[test]
fn a_map_with_a_left_out_flag_warns_when_it_opens_and_lists_it() {
    let t = Temp::new("warn", 0);
    let mut app = t.open();
    assert!(warned(&app));
    let listed = rows(&app);
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].source, listed[0].severity), ("check", Severity::Warning));
    assert!(listed[0].target.ends_with("Netgame flags #0"), "{}", listed[0].target);
    // Opening the map changes nothing in it.
    assert_eq!(flags(&app), Some(0));
    assert!(!app.session.is_dirty());
    // Reading the checks again lists it once.
    app.refresh_problems_over(Some("check"), &[]);
    assert_eq!(rows(&app).len(), 1);
    // The row opens the flag.
    let index = app.problems.rows.iter().position(|p| p.area == AREA).unwrap();
    app.dispatch(Action::OpenProblem(index));
    assert_eq!(app.session.selected(), Some((BlockKind::NetgameFlags, 0)));
}

#[test]
fn the_fix_is_one_undo_step_and_takes_the_row_away() {
    let t = Temp::new("fix", 0);
    let mut app = t.open();
    app.dispatch(Action::FixLeftOutFlags);
    assert_eq!(flags(&app), Some(i64::from(flag_rules::EACH_TEAM | flag_rules::ONE)));
    assert!(rows(&app).is_empty());
    app.dispatch(Action::Undo);
    assert_eq!(flags(&app), Some(0));
    assert!(!app.session.is_dirty(), "one step took it all back");
}

#[test]
fn a_map_whose_flags_are_all_in_play_says_nothing() {
    let t = Temp::new("quiet", 3);
    let mut app = t.open();
    assert!(!warned(&app));
    assert!(rows(&app).is_empty());
    app.dispatch(Action::FixLeftOutFlags);
    assert!(!app.session.is_dirty());
}

/// The census of the level check, as the start gate reads it.
fn bomb_spawns(app: &App) -> usize {
    let layout = crate::app::playtest_static::layout_of(&app.session, Err("no mesh".into())).unwrap();
    assert_eq!(layout.flags.len(), 1, "it is still a placement to check");
    layout.census.labels.get("assault_bomb_spawn").map_or(0, Vec::len)
}

#[test]
fn the_level_check_counts_a_left_out_flag_once_it_is_put_in_play() {
    use crate::app::playtest_static::Fix;
    let t = Temp::new("ready", 0);
    let mut app = t.open();
    assert_eq!(bomb_spawns(&app), 0);
    // The invented flag is a bomb spawn of team 1. The card's fix for it
    // puts that flag in play and adds none.
    app.readiness_fix(Fix::AddFlag { flag_type: 2, team: Some(1) });
    let count = |app: &App| app.session.scenario().unwrap().block(BlockKind::NetgameFlags).len();
    assert_eq!((count(&app), bomb_spawns(&app)), (1, 1));
    assert_eq!(app.session.selected(), Some((BlockKind::NetgameFlags, 0)));
    let t = Temp::new("ready-in-play", 3);
    assert_eq!(bomb_spawns(&t.open()), 1);
}

#[test]
fn the_problems_link_repairs_flags_and_removes_the_row() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("problem-link", 0);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = t.open();
    app.leave_home();
    app.frame.drawer = Some(crate::app::frame::Drawer::Problems);
    let i = app.problems.rows.iter().position(|p| p.area == AREA).unwrap();
    let link = format!("###problem-{i}-fix");
    for _ in 0..4 { h.frame(&mut app, 1.0 / 60.0).unwrap(); }
    h.step(&mut app, &Step::Click(link.clone(), Button::Left)).unwrap();
    assert!(rows(&app).is_empty());
    assert_ne!(flags(&app), Some(0));
    h.frame(&mut app, 1.0 / 60.0).unwrap();
    assert!(h.scene.find(&link).is_err());
    app.dispatch(Action::Undo);
    assert_eq!(flags(&app), Some(0));
}
