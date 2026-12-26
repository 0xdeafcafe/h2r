//! Writing the open map on the worker, without a window: what is written,
//! what stays unsaved, and what waits (`app::saves`).
use std::path::PathBuf;

use scenario_edit::{BlockKind, Command, Value, fixture};

use super::*;
use crate::app::{Answer, ToolKind};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2-saves-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app on `alpha` of a folder that also has `beta`, writing in the
/// background.
fn app(t: &Temp) -> App {
    for name in ["alpha", "beta"] {
        std::fs::write(t.0.join(format!("{name}.map")), fixture::fixture()).unwrap();
    }
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(t.0.clone()));
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    app
}

/// Move the first netgame flag to `x`.
fn place(app: &mut App, x: f32) {
    let to = Value::Vec3([x, 3.0, 3.0]);
    app.session.apply(Command::set(BlockKind::NetgameFlags, 0, "position", to)).unwrap();
}

/// Where the first netgame flag is in the map at `path`.
fn placed(path: &Path) -> Option<Value> {
    let mut s = scenario_edit::Session::new();
    s.open(scenario_edit::MapSource::file(path)).unwrap();
    s.scenario().unwrap().get(BlockKind::NetgameFlags, 0, "position").ok()
}

#[test]
fn a_save_writes_the_map_as_it_was_and_an_edit_made_meanwhile_stays_unsaved() {
    let t = Temp::new("meanwhile");
    let out = t.0.join("out.map");
    let mut app = app(&t);
    place(&mut app, 4.0);
    app.dispatch(Action::SaveMapAs(out.clone()));
    assert!(app.saves.busy());
    assert!(app.session.is_dirty(), "not saved until it is written");
    assert_eq!(app.saves.running(), None, "a short save never flashes in the footer");
    app.saves.running.as_mut().unwrap().started -= SHOWS;
    assert_eq!(app.saves.running(), Some("Saving alpha"));
    place(&mut app, 9.0);

    app.wait_loads();
    assert_eq!(app.save_target(), SaveTarget::File(out.clone()));
    assert_eq!(placed(&out), Some(Value::Vec3([4.0, 3.0, 3.0])));
    assert!(app.session.is_dirty(), "the edit made meanwhile");
    // Undoing it is the map as saved.
    app.session.undo();
    assert!(!app.session.is_dirty());
}

#[test]
fn a_save_asked_for_during_one_follows_it_with_the_newest_edits() {
    let t = Temp::new("again");
    let out = t.0.join("out.map");
    let mut app = app(&t);
    place(&mut app, 4.0);
    app.dispatch(Action::SaveMapAs(out.clone()));
    place(&mut app, 5.0);
    app.dispatch(Action::SaveMapAs(out.clone()));
    app.wait_loads();
    assert!(!app.session.is_dirty());
    assert_eq!(placed(&out), Some(Value::Vec3([5.0, 3.0, 3.0])));
}

#[test]
fn another_level_and_quitting_wait_for_the_save() {
    let t = Temp::new("waits");
    let out = t.0.join("out.map");
    let mut app = app(&t);
    place(&mut app, 4.0);
    app.dispatch(Action::SaveMapAs(out.clone()));
    app.dispatch(Action::SelectMap("beta".into()));
    assert_eq!(app.loaded_map(), Some("alpha"), "it waits");
    assert!(app.pending().is_none(), "and asks nothing: the edits are being saved");
    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("beta"));
    assert!(out.is_file());

    app.dispatch(Action::ExportMap(t.0.join("copy.map")));
    app.dispatch(Action::Quit);
    assert!(!app.should_quit(), "the process outlives the write");
    app.wait_loads();
    assert!(app.should_quit());
    assert!(t.0.join("copy.map").is_file());
}

#[test]
fn a_save_that_fails_leaves_the_edits_and_the_held_action_asks() {
    let t = Temp::new("fails");
    let mut app = app(&t);
    place(&mut app, 4.0);
    app.dispatch(Action::SaveMapAs(t.0.join("no-such-folder/out.map")));
    app.dispatch(Action::SelectMap("beta".into()));
    app.wait_loads();
    assert!(app.session.is_dirty());
    assert_eq!(app.loaded_map(), Some("alpha"));
    assert!(app.pending().is_some(), "the unsaved edits are asked about");
    app.resolve(Answer::Cancel);
    assert!(app.tool_dirty(ToolKind::Scenario));
}

#[test]
fn a_save_writes_the_recipes_of_the_paths_it_wrote() {
    let t = Temp::new("paths");
    let out = t.0.join("out.map");
    let mut app = app(&t);
    // Two pieces in the room the two placed weapons leave: nothing grows.
    app.dispatch(Action::DeleteEntry(BlockKind::Weapons, 0));
    app.dispatch(Action::DeleteEntry(BlockKind::Weapons, 0));
    let (piece, spec) = app.desk().path_piece(BlockKind::Weapons, 0).unwrap();
    let recipe = path_array::PathRecipe {
        points: [[0.0; 3], [3.0, 0.0, 0.0]].map(path_array::ControlPoint::corner).into(),
        pieces: vec![spec],
        spacing: path_array::Spacing::Count { count: 2 },
        ..Default::default()
    };
    app.desk_mut().path_add(Some("fence"), path_tool::PathDoc { recipe, pieces: vec![piece] }).unwrap();
    app.dispatch(Action::SaveMapAs(out.clone()));
    assert!(app.saves.busy());
    app.desk_mut().path_remove("fence").unwrap();
    app.wait_loads();
    assert!(app.session.is_dirty(), "removing it is not saved");

    let mut again = App::new();
    again.set_data_root(t.0.join("data"));
    again.dispatch(Action::OpenSource(out));
    again.desk_mut().paths_follow();
    let placed: Vec<_> = again.path_tool.placed().iter().map(|p| (p.id.as_str(), p.entries.len())).collect();
    assert_eq!(placed, [("fence", 2)]);
}

#[test]
fn an_export_is_a_copy_and_an_inline_caller_has_its_file_at_once() {
    let t = Temp::new("inline");
    let (own, copy) = (t.0.join("own.map"), t.0.join("copy.map"));
    let mut app = app(&t);
    place(&mut app, 4.0);
    app.inline(|app| app.dispatch(Action::SaveMapAs(own.clone())));
    assert!(!app.saves.busy() && own.is_file() && !app.session.is_dirty());

    place(&mut app, 5.0);
    app.dispatch(Action::ExportMap(copy.clone()));
    app.wait_loads();
    assert!(copy.is_file());
    assert!(app.session.is_dirty(), "Save still writes its own file");
    // An inline save behind one in flight waits for it, then writes.
    place(&mut app, 6.0);
    app.dispatch(Action::SaveMapAs(own.clone()));
    app.inline(|app| app.dispatch(Action::SaveMapAs(own.clone())));
    assert!(!app.saves.busy() && !app.session.is_dirty());
    assert_eq!(placed(&own), Some(Value::Vec3([6.0, 3.0, 3.0])));
}
