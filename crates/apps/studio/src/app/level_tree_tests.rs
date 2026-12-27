//! What opening a level the game cannot walk says, on the invented map. No
//! game data.
use std::path::PathBuf;

use scenario_edit::fixture;

use super::*;
use crate::app::{Action, Status};

struct Temp(PathBuf);
impl Temp {
    /// The invented map with the collision `bsp`.
    fn new(tag: &str, bsp: &Bsp) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-tree-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("example.map"), fixture::fixture_with_tree(bsp)).unwrap();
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

fn rows(app: &App) -> Vec<&Problem> {
    app.problems.rows.iter().filter(|p| p.area == AREA).collect()
}

fn said(app: &App) -> Vec<String> {
    let of = |l: &crate::app::log::LogLine| match &l.status {
        Status::Error(m) if l.notice && m.contains(AGAIN) => Some(m.clone()),
        _ => None,
    };
    app.log.lines().iter().filter_map(of).collect()
}

#[test]
fn a_level_too_deep_for_the_game_says_so_when_it_opens() {
    let t = Temp::new("deep", &fixture::collision_chain(300));
    let mut app = t.open();
    let said = said(&app);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("room: ") && said[0].contains("300") && said[0].contains("256"), "{said:?}");
    let listed = rows(&app);
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].source, listed[0].severity, listed[0].code.as_str()), ("check", Severity::Error, CODE));
    assert_eq!(listed[0].target, "room");
    assert!(!app.session.is_dirty());
    // Reading the checks again lists it once.
    app.refresh_problems_over(Some("check"), &[]);
    assert_eq!(rows(&app).len(), 1);
}

#[test]
fn a_level_the_game_walks_says_nothing() {
    for (tag, bsp) in [("room", fixture::collision_room(fixture::ROOM_AT)), ("near", fixture::collision_chain(WALKED_DEPTH - 1))] {
        let app = Temp::new(tag, &bsp).open();
        assert!(said(&app).is_empty() && rows(&app).is_empty(), "{tag}: {:?}", said(&app));
    }
}

#[test]
fn an_instanced_object_too_deep_is_named() {
    let trees = [(None, fixture::collision_chain(40)), (Some(0), Bsp::default()), (Some(7), fixture::collision_chain(400))];
    let why = why(&trees).unwrap();
    assert!(why.starts_with("Instanced object 7: ") && why.contains("400"), "{why}");
    assert_eq!(super::why(&trees[..2]), None);
}
