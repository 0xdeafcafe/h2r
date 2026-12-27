//! Save and open of a level through its package, on the invented map. No
//! game data.
use std::path::PathBuf;

use scenario_edit::{BlockKind, Command, Value, fixture};

use super::*;
use crate::app::changes_rows::RowKey;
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

/// The key of the level's row on the pages of a package.
fn level_row() -> RowKey {
    RowKey::Item(level_doc::file("example"))
}

#[test]
fn a_level_is_saved_in_the_package_it_was_moved_to() {
    let t = Temp::new("moved");
    let mut app = t.open();
    t.package("other");
    app.packages_changed();
    move_flag(&mut app, 7.0);
    app.dispatch(Action::Save);
    let rows = app.package_rows("mine");
    assert_eq!(rows.items.iter().map(|i| i.key.clone()).collect::<Vec<_>>(), [level_row()]);

    let moved = app.move_rows("mine", "other", &[level_row()]).unwrap();
    assert_eq!((moved.rows, moved.left.len()), (1, 0), "{moved:?}");
    assert!(app.package_rows("mine").items.is_empty());
    move_flag(&mut app, 8.0);
    app.dispatch(Action::Save);
    assert!(said(&app).contains("placements in other"), "{}", said(&app));
    assert!(app.package_rows("mine").items.is_empty(), "it has one home");
    assert_eq!(flag_x(&t.open()), 8.0);

    // Back again, over the file it left there.
    let back = app.move_rows("other", "mine", &[level_row()]).unwrap();
    assert_eq!((back.rows, back.left.len()), (1, 0), "{back:?}");
    let again = t.open();
    assert_eq!(flag_x(&again), 8.0);
    assert_eq!(again.level_file.package.as_deref(), Some("mine"));
}

#[test]
fn a_level_taken_out_is_the_maps_own_when_it_opens_again() {
    let t = Temp::new("taken-out");
    let mut app = t.open();
    let was = flag_x(&app);
    move_flag(&mut app, 7.0);
    app.dispatch(Action::Save);
    assert_eq!(app.revert_rows("mine", &[level_row()]).unwrap(), 1);
    assert_eq!(flag_x(&t.open()), was);

    // The level is still open here, so a save goes to the write target.
    t.package("other");
    package_doc::edit_target(&app.data_root(), Some("other"), false).unwrap();
    app.packages_changed();
    move_flag(&mut app, 9.0);
    app.dispatch(Action::Save);
    assert!(said(&app).contains("placements in other"), "{}", said(&app));
    assert_eq!(flag_x(&t.open()), 9.0);
}

#[test]
fn a_level_takes_the_recipes_of_its_paths_to_another_package() {
    let t = Temp::new("moved-paths");
    let mut app = t.open();
    t.package("other");
    app.packages_changed();
    move_flag(&mut app, 7.0);
    app.dispatch(Action::Save);
    let recipes = |id: &str| t.level(id).with_file_name("example.paths.json");
    std::fs::write(recipes("mine"), "{}").unwrap();
    app.move_rows("mine", "other", &[level_row()]).unwrap();
    assert_eq!(std::fs::read_to_string(recipes("other")).unwrap(), "{}");

    // A level with no paths leaves none of another's.
    std::fs::write(recipes("mine"), "older").unwrap();
    std::fs::remove_file(recipes("other")).unwrap();
    app.move_rows("other", "mine", &[level_row()]).unwrap();
    assert!(!recipes("mine").exists());
}

/// The squads' names and how many starts each has.
fn squads(app: &App) -> Vec<(String, usize)> {
    let now = &app.session.encounters().unwrap().now;
    now.squads.iter().map(|s| (s.name(), s.starts.len())).collect()
}

#[test]
fn squads_and_their_starts_are_kept_moved_and_taken_out() {
    let t = Temp::with("squads", &fixture::fixture_with_encounters_at_end());
    let mut app = t.open();
    let was = squads(&app);
    app.session
        .edit_encounters("add a squad", None, |e, _| {
            let squad = e.add_squad("brutes")?;
            e.add_start(squad, [1.0, 2.0, 3.0], 0.5)?;
            e.add_start(0, [4.0, 5.0, 6.0], 0.0)
        })
        .unwrap();
    let now = squads(&app);
    assert_ne!(now, was);
    assert!(app.edits_beyond_lines().is_empty(), "nothing needs a copy");
    app.dispatch(Action::Save);
    assert!(said(&app).contains("squads in mine"), "{}", said(&app));
    assert!(!app.is_dirty());
    let changes = app.session.scenario().unwrap().changes();

    let mut again = t.open();
    assert_eq!(squads(&again), now);
    assert_eq!(again.session.scenario().unwrap().changes(), changes);
    assert!(!again.is_dirty(), "what was opened is saved");
    let rows = again.package_rows("mine");
    assert_eq!(rows.items.iter().map(|i| i.key.clone()).collect::<Vec<_>>(), [level_row()]);

    t.package("other");
    again.packages_changed();
    let moved = again.move_rows("mine", "other", &[level_row()]).unwrap();
    assert_eq!((moved.rows, moved.left.len()), (1, 0), "{moved:?}");
    let mut there = t.open();
    assert_eq!(squads(&there), now);
    assert_eq!(there.level_file.package.as_deref(), Some("other"));
    assert_eq!(there.revert_rows("other", &[level_row()]).unwrap(), 1);
    assert_eq!(squads(&t.open()), was);
}

/// The source of script `name`, as the Scripts tool shows it.
fn script(app: &mut App, name: &str) -> String {
    app.sync_scripts();
    let entries = &app.scripts_loaded().unwrap().entries;
    entries.iter().find(|e| e.source.name == name).unwrap().source.source.clone()
}

#[test]
fn a_changed_script_is_kept_moved_and_taken_out() {
    use crate::app::script_edit::tests::NAMING;
    let t = Temp::new("scripts");
    crate::app::scripts::tests::scripted_source(&t.0, true);
    let mut app = t.open();
    let was = script(&mut app, "helper");
    let source = format!("{NAMING} (global short more 4)");
    app.script_compile(&source, None, true).unwrap();
    let now = script(&mut app, "helper");
    assert_ne!(now, was);
    assert!(app.edits_beyond_lines().is_empty(), "nothing needs a copy");
    app.dispatch(Action::Save);
    assert!(said(&app).contains("scripts in mine"), "{}", said(&app));
    assert!(!app.is_dirty());
    let text = std::fs::read_to_string(t.level("mine")).unwrap();
    assert!(text.contains("invented_all") && !text.contains("invented_spawn"), "only what changed: {text}");
    let changes = app.session.scenario().unwrap().changes();
    assert!(!changes.tag_grown.is_empty(), "the global grew its table");

    // It opens with growth off: the level has the room already.
    let mut again = t.open();
    assert_eq!(script(&mut again, "helper"), now);
    assert_eq!(again.session.scenario().unwrap().changes(), changes);
    assert!(!again.is_dirty(), "what was opened is saved");
    again.session.set_allow_growth(false);
    again.script_compile("(global short more 5)", None, true).unwrap();
    assert!(again.script_compile("(global short extra 5)", None, true).is_err(), "a table grows");
    assert!(again.script_step(false).unwrap());
    assert_eq!(script(&mut again, "helper"), now);
    assert!(!again.is_dirty(), "undone");

    t.package("other");
    again.packages_changed();
    let moved = again.move_rows("mine", "other", &[level_row()]).unwrap();
    assert_eq!((moved.rows, moved.left.len()), (1, 0), "{moved:?}");
    let mut there = t.open();
    assert_eq!(script(&mut there, "helper"), now);
    assert_eq!(there.revert_rows("other", &[level_row()]).unwrap(), 1);
    assert_eq!(script(&mut t.open(), "helper"), was);
}

#[test]
fn a_moved_camera_point_is_kept_moved_and_taken_out() {
    let t = Temp::new("cameras");
    crate::app::cinematics::tests::cutscene_source(&t.0, true);
    let points = |app: &mut App| {
        app.sync_cinematics();
        app.cinematics.level().unwrap().points.clone()
    };
    let mut app = t.open();
    let was = points(&mut app);
    app.cinematic_point_set(1, Some([4.0, 5.0, 6.0]), Some([0.25, 0.5, 0.75]), false).unwrap();
    let now = points(&mut app);
    assert_ne!(now, was);
    assert!(app.edits_beyond_lines().is_empty(), "nothing needs a copy");
    app.dispatch(Action::Save);
    assert!(said(&app).contains("camera points in mine"), "{}", said(&app));
    assert!(!app.is_dirty());
    let changes = app.session.scenario().unwrap().changes();

    let mut again = t.open();
    assert_eq!(points(&mut again), now);
    assert_eq!(again.session.scenario().unwrap().changes(), changes);
    assert!(!again.is_dirty(), "what was opened is saved");
    // The point is still one of the map's: put back, the level has none.
    again.cinematic_point_set(1, Some(was[1].position), Some(was[1].orientation), false).unwrap();
    assert!(again.session.scenario().unwrap().cinematic_changes().is_empty());
    assert!(again.is_dirty());
    assert!(again.cinematic_step(false).unwrap());
    assert!(!again.is_dirty(), "undone");

    t.package("other");
    again.packages_changed();
    let moved = again.move_rows("mine", "other", &[level_row()]).unwrap();
    assert_eq!((moved.rows, moved.left.len()), (1, 0), "{moved:?}");
    let mut there = t.open();
    assert_eq!(points(&mut there), now);
    assert_eq!(there.revert_rows("other", &[level_row()]).unwrap(), 1);
    assert_eq!(points(&mut t.open()), was);
}

/// A multiplayer level opens on its first camera point, where its document
/// has it.
#[test]
fn a_level_opens_on_the_camera_point_its_author_moved() {
    let t = Temp::new("cameras-opening");
    crate::app::cinematics::tests::cutscene_source(&t.0, true);
    let mut app = t.open();
    let was = *app.session.camera();
    // Another point than the first leaves the view as it is.
    app.sync_cinematics();
    app.cinematic_point_set(1, Some([4.0, 5.0, 6.0]), None, false).unwrap();
    app.dispatch(Action::Save);
    assert_eq!(*t.open().session.camera(), was);

    let (at, turn) = ([14.0, 15.0, 16.0], [0.25, 0.5, 0.0]);
    app.cinematic_point_set(0, Some(at), Some(turn), false).unwrap();
    app.dispatch(Action::Save);
    assert!(!app.is_dirty(), "{}", said(&app));
    let mut again = t.open();
    let camera = *again.session.camera();
    assert_eq!(camera, crate::app::cinematics::camera_at(at, turn).unwrap());
    assert_eq!(camera.eye(), at);
    again.sync_bench();
    assert_eq!(*again.session.camera(), camera, "the first frame keeps it");
    assert!(!again.is_dirty());

    assert_eq!(again.revert_rows("mine", &[level_row()]).unwrap(), 1);
    assert_eq!(*t.open().session.camera(), was, "the map's own again");
}

#[test]
fn a_changed_recording_is_kept_moved_and_taken_out() {
    use crate::app::recordings::Op;
    let t = Temp::new("recordings");
    crate::app::scripts::tests::scripted_source(&t.0, true);
    let rows = |app: &mut App| -> Vec<_> {
        app.sync_scripts();
        app.recordings_loaded().unwrap().iter().map(|r| r.recorded.clone()).collect()
    };
    let mut app = t.open();
    let was = rows(&mut app);
    // `arrive` grows by an event, and `empty` goes.
    let ops = [Op::Insert { index: 0, kind: 9, delay: 2, payload: vec![0xff, 2] }];
    app.recording_write(0, &ops).unwrap();
    app.recording_remove(2).unwrap();
    let now = rows(&mut app);
    assert_eq!(now.len(), 2);
    assert!(now[0].stream.len() > was[0].stream.len());
    assert!(app.edits_beyond_lines().is_empty(), "nothing needs a copy");
    app.dispatch(Action::Save);
    assert!(said(&app).contains("recordings in mine"), "{}", said(&app));
    assert!(!app.is_dirty());
    let changes = app.session.scenario().unwrap().changes();
    assert!(!changes.tag_grown.is_empty(), "the stream outgrew its place");

    // It opens with growth off: the level has the room already.
    let mut again = t.open();
    assert_eq!(rows(&mut again), now);
    assert_eq!(again.session.scenario().unwrap().changes(), changes);
    assert!(!again.is_dirty(), "what was opened is saved");
    again.session.set_allow_growth(false);
    let shorter = [Op::Remove { index: 0 }];
    again.recording_write(0, &shorter).unwrap();
    assert!(again.recording_step(false).unwrap());
    assert!(!again.is_dirty(), "undone");
    assert!(again.recording_write(0, &ops).is_err(), "a stream grows");
    assert_eq!(rows(&mut again), now);

    t.package("other");
    again.packages_changed();
    let moved = again.move_rows("mine", "other", &[level_row()]).unwrap();
    assert_eq!((moved.rows, moved.left.len()), (1, 0), "{moved:?}");
    let mut there = t.open();
    assert_eq!(rows(&mut there), now);
    assert_eq!(there.revert_rows("other", &[level_row()]).unwrap(), 1);
    assert_eq!(rows(&mut t.open()), was);
}

/// A script can play a take, and is kept with it. The take stays where the
/// script looks for it.
#[test]
fn a_script_that_plays_a_new_take_is_kept_with_it() {
    use crate::app::scripts::tests as scripts;
    const PLAYS: &str = "(script static void cut (invented_play fresh))";
    let t = Temp::new("scripts-take");
    scripts::playing_source(&t.0);
    let mut app = t.open();
    let why = format!("{:?}", app.script_compile(PLAYS, None, false).unwrap_err());
    assert!(why.contains("fresh"), "no such recording yet: {why}");
    // No script plays `broken`, so the take is recorded over it.
    let arrive = scripts::recordings().remove(0);
    let slot = app.recording_take("fresh", |_| Ok((arrive.stream.clone(), 5))).unwrap();
    assert_eq!((slot.index, slot.replaced.as_deref()), (1, Some("broken")));
    app.script_compile(PLAYS, None, true).unwrap();
    // The place `cut` has for the recording it says.
    let plays = |app: &mut App| -> (String, Vec<u32>) {
        let source = script(app, "cut");
        let tables = &app.scripts_loaded().unwrap().tables;
        let says = |n: &&hs::Node| n.live() && n.atom() && tables.string(n.string_offset()).is_ok_and(|t| t == "fresh");
        let at = tables.nodes().iter().filter(says).map(hs::Node::data).collect();
        (source, at)
    };
    let now = plays(&mut app);
    assert!(now.0.contains("fresh"), "{}", now.0);
    assert_eq!(now.1, [1]);
    // Neither half is undone from under the other.
    let why = format!("{:?}", app.recording_step(false).unwrap_err());
    assert!(why.contains("cut plays recording fresh"), "{why}");
    assert!(app.script_step(false).unwrap());
    assert!(app.recording_step(false).unwrap());
    let why = format!("{:?}", app.script_step(true).unwrap_err());
    assert!(why.contains("the script names fresh"), "{why}");
    assert!(app.recording_step(true).unwrap());
    assert!(app.script_step(true).unwrap());
    assert_eq!(plays(&mut app), now);

    assert!(app.edits_beyond_lines().is_empty(), "nothing needs a copy");
    app.dispatch(Action::Save);
    assert!(!app.is_dirty(), "{}", said(&app));
    let mut again = t.open();
    assert_eq!(plays(&mut again), now);
    assert!(!again.is_dirty(), "what was opened is saved");
    // `arrive` is played by none, but `fresh` would move into its place.
    let why = format!("{:?}", again.recording_remove(0).unwrap_err());
    assert!(why.contains("cut plays recording fresh"), "{why}");
    again.recording_remove(2).unwrap();
}

/// Lines of the map's own script stay on this machine, as its geometry does.
#[test]
fn a_package_with_lines_of_the_maps_own_script_is_built_from_the_disc() {
    use crate::app::package_doc;
    use crate::app::script_edit::tests::NAMING;
    use content::disc_mark;
    let t = Temp::new("scripts-disc");
    crate::app::scripts::tests::scripted_source(&t.0, true);
    let mut app = t.open();
    let mut save = |source: &str| {
        app.script_compile(source, None, true).unwrap();
        app.dispatch(Action::Save);
        let data = app.data_root();
        let read = package_doc::read(&data, "mine").unwrap()["from_disc"].clone();
        let marked = disc_mark::holds(&std::fs::read(t.level("mine")).unwrap());
        assert_eq!(read, marked);
        package_doc::archive::exportable(&data, None, "mine").err().map(|why| why.to_string())
    };
    assert_eq!(save("(global short more 4)"), None, "all of it is the author's");
    // `helper` still picks the door, as the map's does.
    let why = save(NAMING).expect("the package stays here");
    assert!(why.contains("built from your own disc, so it can't be exported"), "{why}");
}

/// A level whose script no longer compiles is not saved, nor half of it.
#[test]
fn a_script_that_names_what_the_level_lost_stops_the_save() {
    use crate::app::script_edit::tests::NAMING;
    let t = Temp::new("scripts-lost");
    crate::app::scripts::tests::scripted_source(&t.0, true);
    let mut app = t.open();
    // `hatch` is the door's name while the script is written.
    let (kind, at) = app.session.scenario().unwrap().object_named(0).unwrap();
    let name = |app: &mut App, name: &str| app.session.name_object(kind, at, Some(name)).unwrap();
    name(&mut app, "hatch");
    app.script_compile(&NAMING.replace("door", "hatch"), None, true).unwrap();
    name(&mut app, "gate");
    app.dispatch(Action::Save);
    let lines = said(&app);
    assert!(lines.contains("the script helper does not compile") && lines.contains("hatch"), "{lines}");
    assert!(app.is_dirty());
    assert!(!t.level("mine").exists(), "nothing half");
    name(&mut app, "hatch");
    app.dispatch(Action::Save);
    assert!(!app.is_dirty(), "{}", said(&app));
    assert!(t.level("mine").exists());
}

#[test]
fn the_area_of_a_flag_is_kept_with_it() {
    use scenario_edit::marker_view::game_markers::Area;
    let t = Temp::new("areas");
    let mut app = t.open();
    let area = |app: &App| app.session.scenario().unwrap().area(0).cloned();
    app.dispatch(Action::SetArea { index: 0, area: Some(Area::radius(3.0)), merge: None });
    assert!(app.edits_beyond_lines().is_empty(), "nothing needs a copy");
    app.dispatch(Action::Save);
    assert!(said(&app).contains("areas in mine"), "{}", said(&app));
    let mut again = t.open();
    assert_eq!(area(&again), Some(Area::radius(3.0)));
    assert!(!again.is_dirty());
    again.dispatch(Action::SetArea { index: 0, area: None, merge: None });
    again.dispatch(Action::Save);
    assert!(again.package_rows("mine").items.is_empty(), "the level is the map's own again");
    assert_eq!(area(&t.open()), None);
}

#[test]
fn what_is_marked_for_the_ai_is_kept() {
    let t = Temp::new("marks");
    let mut app = t.open();
    let marks = |app: &App| app.session.scenario().unwrap().flag_labels();
    app.dispatch(Action::PlaceLabelAt {
        kind: scenario_edit::LabelKind::Line,
        at: [3.0, 4.0, 1.0],
        facing: 0.25,
        team: 1,
        phase: 2,
    });
    let placed = marks(&app);
    assert_eq!(placed.len(), 1);
    assert!(!said(&app).contains("not what it marks"), "{}", said(&app));
    assert!(app.edits_beyond_lines().is_empty());
    app.dispatch(Action::Save);
    assert!(said(&app).contains("placements and AI marks in mine"), "{}", said(&app));
    let again = t.open();
    assert_eq!(marks(&again), placed);
    assert!(!again.is_dirty());
}
