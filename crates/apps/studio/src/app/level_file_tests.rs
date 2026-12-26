//! Save and open of a level through its package, on the invented map. No
//! game data.
use std::path::PathBuf;

use scenario_edit::{BlockKind, Command, Value, fixture};

use super::*;
use crate::app::{Action, SaveTarget, Status};

/// A folder with the map `example` and Studio's data.
pub(in crate::app) struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        Self::with(tag, &fixture::fixture_at_end())
    }

    /// [`Self::new`] with other bytes for the map.
    pub(in crate::app) fn with(tag: &str, map: &[u8]) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-level-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("example.map"), map).unwrap();
        Temp(dir)
    }

    pub(in crate::app) fn data(&self) -> PathBuf {
        self.0.join("data")
    }

    /// The map open in a Studio whose edits go to package `mine`.
    pub(in crate::app) fn open(&self) -> App {
        let mut app = App::new();
        app.set_data_root(self.data());
        app.edits_to_target();
        self.package("mine");
        package_doc::edit_target(&app.data_root(), Some("mine"), false).unwrap();
        app.packages_changed();
        app.dispatch(Action::OpenSource(self.0.join("example.map")));
        assert_eq!(app.save_target(), SaveTarget::EditTarget("mine".into()));
        app
    }

    /// Local package `id`, made when it is not there.
    pub(in crate::app) fn package(&self, id: &str) -> PathBuf {
        let data = self.data();
        let dir = data.join("packages").join(id);
        if !dir.exists() {
            package_doc::new(&data, id, id).unwrap();
        }
        dir
    }

    pub(in crate::app) fn level(&self, id: &str) -> PathBuf {
        self.package(id).join(level_doc::file("example"))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn move_flag(app: &mut App, x: f32) {
    app.session
        .apply(Command::set(
            BlockKind::NetgameFlags,
            0,
            "position",
            Value::Vec3([x, 3.0, 3.0]),
        ))
        .unwrap();
}

fn flag_x(app: &App) -> f32 {
    app.session
        .scenario()
        .unwrap()
        .get(BlockKind::NetgameFlags, 0, "position")
        .unwrap()
        .as_vec3()
        .unwrap()[0]
}

/// Every line the app has said, in order.
pub(in crate::app) fn said(app: &App) -> String {
    let text = |s: &Status| match s {
        Status::Info(m) => m.clone(),
        Status::Error(m) => format!("error: {m}"),
    };
    app.log.lines().iter().map(|l| text(&l.status) + "\n").collect()
}

#[test]
fn save_keeps_the_level_in_the_package_and_it_opens_again() {
    let t = Temp::new("round");
    let disc = std::fs::read(t.0.join("example.map")).unwrap();
    let mut app = t.open();
    move_flag(&mut app, 7.0);
    let flag = app
        .session
        .scenario()
        .unwrap()
        .new_entry(BlockKind::NetgameFlags, Some(0), Some([1.0, 2.0, 3.0]))
        .unwrap();
    app.session
        .apply(Command {
            label: "add a flag".into(),
            ops: vec![scenario_edit::edit::Op::Add {
                block: BlockKind::NetgameFlags,
                entry: flag,
            }],
            merge: None,
        })
        .unwrap();
    assert!(
        app.edits_beyond_lines().is_empty(),
        "nothing needs an export"
    );
    app.dispatch(Action::Save);
    assert!(said(&app).contains("placements in mine"), "{}", said(&app));
    assert!(!app.is_dirty());
    assert!(!app.take_export_offer());
    let changes = app.session.scenario().unwrap().changes();

    let mut again = t.open();
    assert_eq!(flag_x(&again), 7.0);
    assert_eq!(again.session.scenario().unwrap().changes(), changes);
    assert!(!again.is_dirty(), "what was opened is saved");
    assert_eq!(again.level_file.package.as_deref(), Some("mine"));
    let text = std::fs::read_to_string(t.level("mine")).unwrap();
    again.dispatch(Action::Save);
    assert!(
        said(&again).contains("example has no edits to save"),
        "{}",
        said(&again)
    );
    assert_eq!(std::fs::read_to_string(t.level("mine")).unwrap(), text);
    assert_eq!(std::fs::read(t.0.join("example.map")).unwrap(), disc);
}

#[test]
fn a_level_put_back_as_the_map_has_it_leaves_the_package() {
    let t = Temp::new("back");
    let mut app = t.open();
    let was = flag_x(&app);
    move_flag(&mut app, 7.0);
    app.dispatch(Action::Save);
    assert!(t.level("mine").exists());
    assert!(app.session.undo());
    assert_eq!(flag_x(&app), was);
    app.dispatch(Action::Save);
    assert!(!t.level("mine").exists(), "{:?}", app.status());
    assert_eq!(flag_x(&t.open()), was);
}

#[test]
fn a_level_that_does_not_open_is_said_and_never_written_over() {
    let t = Temp::new("unread");
    let mut app = t.open();
    move_flag(&mut app, 7.0);
    app.dispatch(Action::Save);
    let text = std::fs::read_to_string(t.level("mine")).unwrap();
    let newer = text.replacen("version = 1", "version = 99", 1);
    assert_ne!(newer, text);
    std::fs::write(t.level("mine"), &newer).unwrap();

    let mut app = t.open();
    assert!(said(&app).contains("version 99"), "{}", said(&app));
    assert_ne!(flag_x(&app), 7.0, "the map's own level is shown");
    move_flag(&mut app, 9.0);
    app.dispatch(Action::Save);
    assert!(said(&app).contains("Not saved"), "{}", said(&app));
    assert!(app.is_dirty());
    assert_eq!(std::fs::read_to_string(t.level("mine")).unwrap(), newer);
}

#[test]
fn a_level_stays_in_the_package_that_has_it() {
    let t = Temp::new("home");
    let mut app = t.open();
    move_flag(&mut app, 7.0);
    app.dispatch(Action::Save);
    // Another package is the write target now.
    t.package("other");
    package_doc::edit_target(&app.data_root(), Some("other"), false).unwrap();
    app.packages_changed();
    move_flag(&mut app, 8.0);
    app.dispatch(Action::Save);
    assert!(said(&app).contains("placements in mine"), "{}", said(&app));
    assert!(!t.level("other").exists());
    assert_eq!(flag_x(&t.open()), 8.0);
}
