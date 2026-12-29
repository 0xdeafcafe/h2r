//! App state and commands without a window, on the scenario crate's
//! invented cache (no game data).
use super::*;
use super::edit_owner::EditOwner;
use scenario_edit::{Command, Value, fixture};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    fn map(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(format!("{name}.map"));
        std::fs::write(&p, bytes).unwrap();
        p
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An `App` is moved by value from the function that opens a level to the one
/// that asked, and so is a test's headless window. An unoptimised build has
/// two or three copies of each in every function on the way, on a stack of
/// 2 MB. A field that takes one over its limit is boxed where it is declared.
#[test]
fn an_app_is_small_enough_to_hand_on() {
    let app = std::mem::size_of::<App>();
    assert!(app <= 80 * 1024, "an App is {app} bytes: box a large field of it");
    let window = std::mem::size_of::<crate::headless::Headless>();
    assert!(window <= 32 * 1024, "a headless window is {window} bytes: box a large field of it");
}

fn app_with(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app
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

#[test]
fn a_loose_map_opens_straight_into_the_scenario_tool() {
    let t = Temp::new("loose");
    let p = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    assert_eq!(app.title(), crate::brand::PRODUCT);
    app.dispatch(Action::OpenSource(p));
    assert_eq!(app.maps(), ["example".to_string()]);
    assert_eq!(app.loaded_map(), Some("example"));
    assert!(app.session.is_open() && !app.is_dirty());
    assert_eq!(app.title(), crate::brand::title(Some("example")));
    assert!(matches!(app.status(), Some(Status::Info(m)) if m.starts_with("opened example")));
    move_flag(&mut app, 9.0);
    assert_eq!(app.title(), crate::brand::title(Some("* example")));
}

#[test]
fn a_folder_lists_its_maps_and_opens_the_picked_one() {
    let t = Temp::new("folder");
    t.map("beta", &fixture::fixture());
    t.map("alpha", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(t.0.clone()));
    assert_eq!(app.maps(), ["alpha".to_string(), "beta".to_string()]);
    assert_eq!(app.loaded_map(), None, "nothing is picked for the user");
    app.dispatch(Action::SelectMap("beta".into()));
    assert_eq!(app.loaded_map(), Some("beta"));
    app.dispatch(Action::SelectMap("nope".into()));
    assert!(matches!(app.status(), Some(Status::Error(_))));
    assert_eq!(app.loaded_map(), Some("beta"));
}

#[test]
fn a_bad_source_is_an_error_in_the_log() {
    let t = Temp::new("bad");
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(t.0.join("missing.iso")));
    assert!(matches!(app.status(), Some(Status::Error(_))));
    assert!(app.source().is_none());
    app.dispatch(Action::SelectMap("x".into()));
    assert!(matches!(app.status(), Some(Status::Error(m)) if m.contains("open a disc")));
}

#[test]
fn unsaved_edits_hold_switching_until_answered() {
    let t = Temp::new("guard");
    t.map("alpha", &fixture::fixture());
    t.map("beta", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(t.0.clone()));
    app.dispatch(Action::SelectMap("alpha".into()));
    move_flag(&mut app, 9.0);

    // Re-picking the open map is not a switch.
    app.dispatch(Action::SelectMap("alpha".into()));
    assert!(app.pending().is_none());

    app.dispatch(Action::SelectMap("beta".into()));
    assert_eq!(app.pending(), Some(&Action::SelectMap("beta".into())));
    app.resolve(Answer::Cancel);
    assert!(app.pending().is_none());
    assert_eq!(app.loaded_map(), Some("alpha"));
    assert!(app.is_dirty());

    app.dispatch(Action::SelectMap("beta".into()));
    app.resolve(Answer::Discard);
    assert_eq!(app.loaded_map(), Some("beta"));
    assert!(!app.is_dirty());

    // Quitting is guarded the same way; without edits it just quits.
    move_flag(&mut app, 4.0);
    app.dispatch(Action::Quit);
    assert!(!app.should_quit());
    app.resolve(Answer::Discard);
    assert!(app.should_quit());
    let mut clean = app_with(&t);
    clean.dispatch(Action::Quit);
    assert!(clean.should_quit());
}

#[test]
fn saving_from_the_prompt_writes_the_map_then_goes_on() {
    let t = Temp::new("saveprompt");
    t.map("alpha", &fixture::fixture());
    t.map("beta", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(t.0.clone()));
    app.dispatch(Action::SelectMap("alpha".into()));
    move_flag(&mut app, 9.0);
    app.dispatch(Action::SelectMap("beta".into()));
    let out = t.0.join("out").join("edited.map");
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();

    // A failing save keeps the question open.
    app.resolve(Answer::SaveAs(t.0.join("no-such-dir").join("x.map")));
    assert!(app.pending().is_some());
    assert_eq!(app.loaded_map(), Some("alpha"));

    app.resolve(Answer::SaveAs(out.clone()));
    assert!(app.pending().is_none());
    assert!(out.is_file());
    assert_eq!(app.loaded_map(), Some("beta"));

    // The saved file reads back with the edit.
    let mut check = app_with(&t);
    check.dispatch(Action::OpenSource(out));
    assert!((flag_x(&check) - 9.0).abs() < 1e-6);
}

#[test]
fn undo_and_redo_go_through_actions() {
    let t = Temp::new("undo");
    let p = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    let x0 = flag_x(&app);
    app.dispatch(Action::Undo);
    assert!(matches!(app.status(), Some(Status::Info(m)) if m == "nothing to undo"));
    move_flag(&mut app, x0 + 5.0);
    app.dispatch(Action::Undo);
    assert_eq!(flag_x(&app), x0);
    assert!(!app.is_dirty());
    app.dispatch(Action::Redo);
    assert_eq!(flag_x(&app), x0 + 5.0);
    app.dispatch(Action::Redo);
    assert!(matches!(app.status(), Some(Status::Info(m)) if m.starts_with("nothing to redo; unsaved changes in")));
}

#[test]
fn delete_duplicate_and_add_act_on_the_selection() {
    let t = Temp::new("dupdel");
    let p = t.map("example", &fixture::fixture_at_end());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    app.dispatch(Action::Delete);
    assert!(matches!(app.status(), Some(Status::Error(m)) if m.contains("select")));

    let weapons = |app: &App| {
        app.session
            .scenario()
            .unwrap()
            .block(BlockKind::Weapons)
            .len()
    };
    let n = weapons(&app);
    app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
    // Full block, growth off (it is on by default): refused with the reason.
    app.dispatch(Action::SetAllowGrowth(false));
    app.dispatch(Action::Duplicate);
    assert!(matches!(app.status(), Some(Status::Error(_))));
    assert_eq!(weapons(&app), n);

    app.dispatch(Action::Delete);
    assert_eq!(weapons(&app), n - 1);
    app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
    app.dispatch(Action::Duplicate);
    assert_eq!(weapons(&app), n);
    assert_eq!(app.session.selected(), Some((BlockKind::Weapons, n - 1)));

    app.dispatch(Action::SetAllowGrowth(true));
    app.dispatch(Action::Add(BlockKind::Weapons));
    assert_eq!(weapons(&app), n + 1);
    // Each was one step.
    for _ in 0..3 {
        app.dispatch(Action::Undo);
    }
    assert_eq!(weapons(&app), n);
    assert!(!app.is_dirty());
}

/// The keys' and the Edit menu's placement edits need World in front with
/// its viewport or Outliner holding the keys: behind a link page they are
/// off and the selection, one placement or several, waits for the return
/// to World.
#[test]
fn placement_edits_need_world_in_front_and_keep_the_selection_behind_a_page() {
    use super::commands::MenuCommand;
    use super::shell::{LinkPage, Page};
    let t = Temp::new("hidden-delete");
    let p = t.map("example", &fixture::fixture_at_end());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    assert_eq!(app.front_page(), Page::World);
    let weapons = |app: &App| app.session.scenario().unwrap().block(BlockKind::Weapons).len();
    let n = weapons(&app);
    let one = vec![(BlockKind::Weapons, 0)];
    let many = vec![(BlockKind::Weapons, 0), (BlockKind::NetgameFlags, 0)];
    for picked in [one, many] {
        app.dispatch(Action::SelectMany(picked.clone()));
        assert_eq!(app.session.selection(), picked);
        app.frame.placement_keys = true;
        for c in [MenuCommand::Delete, MenuCommand::Duplicate, MenuCommand::SnapToGround] {
            assert!(c.item(&app).action.is_some(), "{c:?} runs in World with the keys");
        }
        // No viewport or Outliner focus: off, with the reason.
        app.frame.placement_keys = false;
        assert_eq!(MenuCommand::Delete.item(&app).off, Some("Click the viewport or the Outliner first"));
        app.frame.placement_keys = true;

        app.dispatch(Action::OpenFonts);
        app.sync_pages();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Fonts));
        assert_eq!(app.placement_edit_refusal(true), Some("Switch to World"));
        for c in [MenuCommand::Delete, MenuCommand::Duplicate, MenuCommand::SnapToGround] {
            let item = c.item(&app);
            assert!(item.action.is_none(), "{c:?} is off behind Fonts");
            assert_eq!(item.off, Some("Switch to World"));
        }
        assert_eq!(app.session.selection(), picked, "the selection waits behind the page");
        assert_eq!(weapons(&app), n);

        app.dispatch(Action::OpenPage("world".into()));
        assert_eq!(app.front_page(), Page::World);
        assert_eq!(app.session.selection(), picked, "World comes back with its selection");
        assert!(MenuCommand::Delete.item(&app).action.is_some());
    }
}

/// The add menu places through the placing tool's own path
/// (`ViewportView::place_at_hit`): the new entry is where the cursor met
/// the level, selected, and one undo step takes it away.
#[test]
fn the_add_menu_places_at_the_hit_selects_and_undoes() {
    let t = Temp::new("addmenu");
    let p = t.map("example", &fixture::fixture_at_end());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    app.dispatch(Action::SetAllowGrowth(true));
    let weapons = |app: &App| app.session.scenario().unwrap().block(BlockKind::Weapons).len();
    let n = weapons(&app);
    let viewport = crate::viewport::ViewportView::new();
    let hit = crate::viewport::placing::Hit { point: [4.0, 5.0, 6.0], normal: [0.0, 0.0, 1.0] };
    for action in viewport.place_at_hit(&mut app, BlockKind::Weapons, None, hit) {
        app.stage_dispatch(action);
    }
    assert_eq!(weapons(&app), n + 1);
    assert_eq!(app.session.selected(), Some((BlockKind::Weapons, n)));
    let at = app.session.selected_transform().unwrap().position;
    assert!((at[0] - 4.0).abs() < 1e-4 && (at[1] - 5.0).abs() < 1e-4, "{at:?}");
    // A copy of an entry (an object type already in the level) is placed the same way.
    for action in viewport.place_at_hit(&mut app, BlockKind::Weapons, Some(0), hit) {
        app.stage_dispatch(action);
    }
    assert_eq!(weapons(&app), n + 2);
    assert_eq!(app.session.selected(), Some((BlockKind::Weapons, n + 1)));
    // Undo takes each away, whatever turned it after.
    while weapons(&app) > n {
        app.dispatch(Action::Undo);
    }
    assert!(!app.is_dirty());
}

/// Shift+D: the copies are one step, the grab that follows another, and a
/// cancelled grab (`viewport::modal`: end the gesture, undo it, undo the
/// copies) leaves the level as it was.
#[test]
fn a_duplicated_grab_is_two_steps_and_a_cancel_takes_both_away() {
    let t = Temp::new("dupgrab");
    let p = t.map("example", &fixture::fixture_at_end());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    app.dispatch(Action::SetAllowGrowth(true));
    let weapons = |app: &App| app.session.scenario().unwrap().block(BlockKind::Weapons).len();
    let n = weapons(&app);
    app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
    app.dispatch(Action::Duplicate);
    assert_eq!(app.session.selected(), Some((BlockKind::Weapons, n)));
    let start = app.session.selected_transform().unwrap();
    // The mouse moves the copy over several frames, then keeps it.
    for k in 1..=4 {
        let mut position = start.position;
        position[0] += k as f32;
        app.dispatch(Action::GestureSet { position, ypr: start.ypr() });
    }
    app.dispatch(Action::EndGesture);
    assert!((app.session.selected_transform().unwrap().position[0] - (start.position[0] + 4.0)).abs() < 1e-4);
    // Cancel: the move, then the copies.
    app.dispatch(Action::Undo);
    assert_eq!(app.session.selected_transform().unwrap(), start);
    assert_eq!(weapons(&app), n + 1);
    app.dispatch(Action::Undo);
    assert_eq!(weapons(&app), n);
    assert!(!app.is_dirty());
}

/// X and Delete delete the selection as one step; Undo brings it back
/// where it was.
#[test]
fn delete_by_key_is_one_step_and_undo_restores_the_placement() {
    let t = Temp::new("keydel");
    let p = t.map("example", &fixture::fixture_at_end());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    let weapons = |app: &App| app.session.scenario().unwrap().block(BlockKind::Weapons).len();
    let n = weapons(&app);
    app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
    let before = app.session.selected_transform().unwrap();
    app.dispatch(Action::Delete);
    assert_eq!(weapons(&app), n - 1);
    app.dispatch(Action::Undo);
    assert_eq!(weapons(&app), n);
    app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
    assert_eq!(app.session.selected_transform().unwrap(), before);
}

#[test]
fn a_gizmo_drag_is_one_undo_step() {
    let t = Temp::new("gizmo");
    let p = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    app.dispatch(Action::Select(Some((BlockKind::NetgameFlags, 0))));
    let start = app.session.selected_transform().unwrap();
    for k in 1..=5 {
        let mut pos = start.position;
        pos[0] += k as f32;
        let mut ypr = start.ypr();
        ypr[0] += 0.1 * k as f32;
        app.session.gesture_set(pos, ypr).unwrap();
    }
    app.session.end_gesture();
    let moved = app.session.selected_transform().unwrap();
    assert!((moved.position[0] - (start.position[0] + 5.0)).abs() < 1e-5);
    assert!((moved.ypr()[0] - (start.ypr()[0] + 0.5)).abs() < 1e-5);
    app.dispatch(Action::Undo);
    assert_eq!(app.session.selected_transform().unwrap(), start);
    assert!(!app.session.can_undo(), "the whole drag was one step");
    // A second gesture is a second step.
    app.dispatch(Action::Redo);
    let mut pos = moved.position;
    pos[1] += 1.0;
    app.session.gesture_set(pos, moved.ypr()).unwrap();
    app.session.end_gesture();
    app.dispatch(Action::Undo);
    assert_eq!(app.session.selected_transform().unwrap(), moved);
}

#[test]
fn packages_save_and_open_through_actions() {
    let t = Temp::new("pkg");
    let p = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    move_flag(&mut app, 7.0);
    let mut form = app.session.form_defaults();
    assert_eq!(form.dir, "example-edit");
    form.name = "ick test".into();
    form.dir = "example-studio".into();
    app.save_map_package(&form);
    assert!(!app.is_dirty());
    assert!(t.0.join("data/maps/example-studio").is_dir());
    move_flag(&mut app, 1.0);
    app.dispatch(Action::Undo);
    app.dispatch(Action::OpenPackage("example-studio".into()));
    assert!(matches!(app.status(), Some(Status::Info(m)) if m.contains("opened package")));
    assert!((flag_x(&app) - 7.0).abs() < 1e-6);
}

#[test]
fn the_log_is_bounded_and_suggests_save_names() {
    let mut app = App::new();
    for i in 0..LOG_LIMIT + 10 {
        app.info(format!("line {i}"));
    }
    assert_eq!(app.log().len(), LOG_LIMIT);
    assert_eq!(app.log()[0].status, Status::Info("line 10".into()));
    assert_eq!(app.suggested_save_name(), "untitled.map");
}

// ---------- playlists ----------

/// Blind review #35: the Playlists page with no file is the page, not an
/// untitled document: the tab says Playlists, Save is off with the same
/// reason as Save playlist file, and only the list shows the empty state.
#[test]
fn an_empty_playlists_page_is_no_document() {
    use crate::app::panel_state::{Panel, State};
    let mut app = App::new();
    app.open_page("playlists").unwrap();
    assert_eq!(app.doc_title(Doc::Playlists), "Playlists");
    assert_eq!(app.save_action().unwrap_err(), crate::app::shell::NO_PLAYLIST_FILE);
    let quiet = |s: State| matches!(s, State::Empty(e) if e.quiet);
    assert!(!quiet(app.panel_state(Panel::PlaylistEntries)), "the entries ask for the file, once");
    assert!(quiet(app.panel_state(Panel::PlaylistList)) && quiet(app.panel_state(Panel::PlaylistInspector)));
    app.dispatch(Action::NewDefaultHopper);
    assert_eq!(app.doc_title(Doc::Playlists), "untitled playlists");
    assert!(app.save_action().is_ok());
}

/// Blind review #41 and #42: a playlist's receipts name it and what
/// changed: removing it says so and how to bring it back, Undo removal
/// does, and Undo and Redo name the field and the playlist and bring that
/// playlist forward.
#[test]
fn playlist_receipts_name_the_playlist_and_the_change() {
    let mut app = App::new();
    app.dispatch(Action::NewDefaultHopper);
    let last = |app: &App| app.log().last().map(|l| l.status.text().to_owned()).unwrap_or_default();
    let was = app.hoppers.hoppers().unwrap()[0].clone();
    app.dispatch(Action::EditPlaylist(PlaylistEdit::Clear { playlist: 0 }));
    let said = last(&app);
    assert!(said.starts_with("Rumble Pit: removed when the file is saved") && said.contains("Undo removal"), "{said}");
    app.dispatch(Action::EditPlaylist(PlaylistEdit::Restore { playlist: 0 }));
    assert_eq!(last(&app), "Rumble Pit: brought back");
    assert_eq!(app.hoppers.hoppers().unwrap()[0], was, "back whole");
    app.dispatch(Action::EditPlaylist(PlaylistEdit::Description { playlist: 0, text: "AB".into() }));
    assert_eq!(last(&app), "Rumble Pit: description set");
    app.hopper_selected = 5;
    app.dispatch(Action::UndoIn(ToolKind::Playlists));
    assert_eq!(last(&app), "Undid Description change in Rumble Pit");
    assert_eq!(app.hopper_selected, 0, "the playlist it changed comes forward");
    app.dispatch(Action::RedoIn(ToolKind::Playlists));
    assert_eq!(last(&app), "Redid Description change in Rumble Pit");
}

fn hopper_file(t: &Temp) -> PathBuf {
    let p = t.0.join("multiplayer_hopper.dat");
    std::fs::write(&p, hopper_edit::fixture::sample().build()).unwrap();
    p
}

#[test]
fn playlists_open_edit_undo_and_save_through_actions() {
    let t = Temp::new("playlists");
    let mut app = app_with(&t);
    let path = hopper_file(&t);
    app.dispatch(Action::OpenHopper(path.clone()));
    assert_eq!(app.tool, ToolKind::Playlists);
    assert!(app.hoppers.is_open() && !app.is_dirty());
    assert_eq!(app.title(), crate::brand::title(Some("multiplayer_hopper.dat")));
    app.hoppers.edit(|h| h[0].title = "Edited".into());
    assert!(app.tool_dirty(ToolKind::Playlists));
    app.dispatch(Action::Undo);
    assert!(!app.is_dirty());
    app.dispatch(Action::Redo);
    app.dispatch(Action::SaveHopper);
    assert!(!app.is_dirty());
    let (back, _) = hopper_edit::read_file(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(back.text(0).unwrap().title, "Edited");

    // A new file over unsaved edits asks; Save as writes them first.
    app.hoppers.edit(|h| h[1].title = "Second".into());
    app.dispatch(Action::NewHopper);
    assert_eq!(app.pending_tool(), Some(ToolKind::Playlists));
    let other = t.0.join("other.dat");
    app.resolve(Answer::SaveAs(other.clone()));
    assert!(app.pending().is_none());
    let (back, _) = hopper_edit::read_file(&std::fs::read(&other).unwrap()).unwrap();
    assert_eq!(back.text(1).unwrap().title, "Second");
    assert!(
        app.hoppers
            .hoppers()
            .unwrap()
            .iter()
            .all(|h| h.records.is_empty()),
        "then new"
    );
    // Saving a file with no path yet is refused with a reason.
    app.dispatch(Action::SaveHopper);
    assert!(app.status().unwrap().is_error());
}

#[test]
fn playlist_entries_take_variants() {
    let t = Temp::new("playlists-variants");
    let mut app = app_with(&t);
    app.dispatch(Action::OpenHopper(hopper_file(&t)));
    let v = hopper_edit::fixture::good_variant("Linked");
    app.dispatch(Action::SetEntryVariant(0, 1, Box::new(v.clone())));
    assert_eq!(app.hoppers.entry_variant(0, 1).unwrap(), v);
    app.dispatch(Action::Undo);
    assert_ne!(app.hoppers.entry_variant(0, 1).unwrap(), v, "one undo step");
    app.dispatch(Action::Redo);
    // A variant the game would reject is refused and logged.
    let bad = GameVariant::blank(variants::GameType::Territories);
    app.dispatch(Action::SetEntryVariant(0, 0, Box::new(bad)));
    assert!(app.status().unwrap().is_error());
}

#[test]
fn quitting_asks_about_each_tool_with_unsaved_edits() {
    let t = Temp::new("quit-all");
    let mut app = app_with(&t);
    app.dispatch(Action::NewDefaultHopper);
    assert_eq!(app.tool, ToolKind::Playlists);
    app.hoppers.edit(|h| h[0].title = "Changed".into());
    app.dispatch(Action::Quit);
    assert_eq!(app.pending_tool(), Some(ToolKind::Playlists));
    assert!(!app.should_quit());
    app.resolve(Answer::Discard);
    assert!(app.pending().is_none() && app.should_quit());
}

/// Blind-5 ux #5: Undo on the Skulls page takes the skull set's newest
/// edit, never the playlist edit behind the page; with the set's history
/// spent it reaches the playlist, names it and brings it forward. A set
/// holding an edit it has no step for blocks Undo rather than letting a
/// hidden step jump ahead of it.
#[test]
fn undo_on_skulls_takes_the_set_first_then_names_the_editor_behind() {
    use super::game_setup::{SetupAction, skulls::SkullsEdit};
    use super::shell::Page;
    let t = Temp::new("undo-skulls-first");
    let mut app = app_with(&t);
    app.dispatch(Action::NewDefaultHopper);
    app.hoppers.edit(|h| h[0].title = "Changed".into());
    app.open_page("skulls").unwrap();
    assert_eq!(app.front_page(), Page::Doc(Doc::Skulls));
    app.dispatch(Action::GameSetup(SetupAction::Skulls(SkullsEdit::Switch { index: 11, on: true })));
    assert_eq!(app.edit_owner(true), Some(EditOwner::Doc(Doc::Skulls)));
    assert_eq!(app.edit_menu_text(true), "Undo Turn on Iron");
    app.dispatch(Action::Undo);
    assert!(app.game_setup.skulls.set.on.is_empty() && !app.doc_dirty(Doc::Skulls));
    assert!(app.tool_dirty(ToolKind::Playlists), "the playlist edit is untouched");
    assert_eq!(app.front_page(), Page::Doc(Doc::Skulls));
    app.dispatch(Action::Redo);
    assert_eq!(app.game_setup.skulls.set.on, ["iron"]);
    // A name typed letter by letter is one step.
    for name in ["W", "Wi", "Win"] {
        app.dispatch(Action::GameSetup(SetupAction::Skulls(SkullsEdit::Name(name.into()))));
    }
    app.dispatch(Action::Undo);
    assert_eq!(app.game_setup.skulls.set.name, "My skulls");
    assert_eq!(app.game_setup.skulls.set.on, ["iron"]);
    app.dispatch(Action::Undo);
    assert!(!app.doc_dirty(Doc::Skulls), "the Switch went back too");
    // An edit with no step: nothing behind the page is taken.
    app.game_setup.skulls.set.description = Some("untracked".into());
    assert_eq!(app.edit_owner(true), None, "the set's own edit comes before the playlist's");
    assert!(app.edit_menu_text(true).starts_with("Nothing to undo in Skulls"), "{}", app.edit_menu_text(true));
    app.game_setup.skulls.set.description = None;
    // The set clean and its history spent: Undo reaches the playlist.
    assert!(!app.doc_dirty(Doc::Skulls));
    assert_eq!(app.edit_owner(true), Some(EditOwner::Tool(ToolKind::Playlists)));
    app.dispatch(Action::Undo);
    assert!(!app.tool_dirty(ToolKind::Playlists));
    assert_eq!(app.front_page(), Page::Doc(Doc::Playlists), "the playlist comes forward");
}

/// Blind-5 ux #23: the unsaved list (the package page's) holds an unsaved playlist,
/// the row Quit asks about, rather than saying it holds nothing.
#[test]
fn the_pending_edits_drawer_lists_unsaved_documents() {
    use super::panel_state::{Panel, State};
    use super::pending_edits::{PendingEdit, Scope};
    let t = Temp::new("drawer-unsaved");
    let mut app = app_with(&t);
    assert!(app.unsaved_rows().is_empty());
    assert!(matches!(app.panel_state(Panel::Patches), State::Empty(_)));
    app.dispatch(Action::NewDefaultHopper);
    app.hoppers.edit(|h| h[0].title = "Changed".into());
    let rows = app.unsaved_rows();
    assert_eq!(rows.iter().map(|(e, _)| e.clone()).collect::<Vec<_>>(), app.pending_edits(Scope::Exit));
    assert_eq!(rows[0].0, PendingEdit::Tool(ToolKind::Playlists));
    assert_eq!(rows[0].1, "Playlists");
    assert_eq!(app.panel_state(Panel::Patches), State::Ready);
}

// ---------- packages and Halo 1 ----------

/// A converted Halo 1 map as the import writes it: one package holding
/// both sandbox variants (each a whole map, here the invented cache), and
/// an `[origin]` per variant.
fn converted_package(t: &Temp, source_sha256: &str) {
    let dir = t.0.join("data/maps/h1_bloodgulch");
    std::fs::create_dir_all(dir.join("h1")).unwrap();
    std::fs::create_dir_all(dir.join("h2")).unwrap();
    std::fs::write(dir.join("h1/h1_bloodgulch.map"), fixture::fixture()).unwrap();
    std::fs::write(dir.join("h2/h1_bloodgulch.map"), fixture::fixture()).unwrap();
    std::fs::write(
        dir.join("manifest.toml"),
        format!(
            r#"[package]
format = 1
name = "Blood Gulch"

[base]
map = "h1_bloodgulch"
derived = true

[[variant]]
file = "h1/h1_bloodgulch.map"
origin = {{ game = "halo1", map = "bloodgulch", sandbox = "h1", source_sha256 = "{source_sha256}" }}

[[variant]]
file = "h2/h1_bloodgulch.map"
origin = {{ game = "halo1", map = "bloodgulch", sandbox = "h2", source_sha256 = "{source_sha256}" }}
"#
        ),
    )
    .unwrap();
}

fn labels(app: &App) -> Vec<String> {
    app.packages().iter().map(|e| e.label()).collect()
}

#[test]
fn the_maps_list_groups_user_packages_and_both_halo1_variants() {
    let t = Temp::new("pkglist");
    let p = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    move_flag(&mut app, 7.0);
    let mut form = app.session.form_defaults();
    form.name = "Flag moved".into();
    app.save_map_package(&form);
    converted_package(&t, "00");
    app.refresh_packages();
    assert_eq!(
        labels(&app),
        [
            "Flag moved",
            "Blood Gulch (H1 sandbox)",
            "Blood Gulch (H2 sandbox)"
        ]
    );
    let own: Vec<_> = app
        .packages()
        .iter()
        .filter(|e| e.halo1.is_none())
        .collect();
    assert_eq!(own.len(), 1);
    assert!(!own[0].derived);
}

#[test]
fn a_user_package_opens_over_its_disc_map_from_the_list() {
    let t = Temp::new("pkgopen");
    let p = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    move_flag(&mut app, 7.0);
    let form = app.session.form_defaults();
    app.save_map_package(&form);
    assert_eq!(app.opened_package(), Some("example-edit"));
    // Back to the disc's map, then the package from the list.
    app.dispatch(Action::SelectMap("example".into()));
    assert_eq!(app.opened_package(), None);
    assert!((flag_x(&app) - 7.0).abs() > 1e-6, "the disc map, unedited");
    // A new light the last level was to have is not this one's.
    app.lighting_tool.own_edits = 3;
    app.dispatch(Action::OpenPackageEntry("example-edit".into()));
    assert_eq!(app.lighting_tool.own_edits, 0);
    assert_eq!(app.opened_package(), Some("example-edit"));
    assert_eq!(app.session.package_dir(), Some("example-edit"));
    assert!((flag_x(&app) - 7.0).abs() < 1e-6);
    // Closed again, Home has it, also in a run with no window to write down
    // what was in front.
    app.dispatch(Action::CloseDoc(Doc::Map));
    let list = app.work_list();
    let mine: Vec<_> = list.iter().filter(|i| i.entry == "example-edit").collect();
    assert_eq!(mine.len(), 1, "{list:?}");
    let id = mine[0].id();
    app.dispatch(Action::OpenWork { id, landed: false });
    app.wait_loads();
    assert_eq!(app.opened_package(), Some("example-edit"));
}

#[test]
fn save_rewrites_the_package_the_map_came_from() {
    let t = Temp::new("save-origin");
    let map = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(map.clone()));
    move_flag(&mut app, 7.0);
    let mut form = app.session.form_defaults();
    form.author = "Test author".into();
    form.description = "Test description".into();
    form.activate = true;
    let image = t.0.join("cover.png");
    std::fs::write(&image, b"\x89PNG\r\n\x1a\n").unwrap();
    form.image = Some(image.clone());
    let pkg = app.session.maps_dir().join(&form.dir);
    app.save_map_package(&form);
    let active = app.session.maps_dir().join("active.toml");
    let choice = std::fs::read(&active).unwrap();
    let mut manifest = app.session.packages().pop().unwrap().manifest;
    let mut pack = manifest.patches[0].clone();
    let pack_bytes = std::fs::read(pkg.join(&pack.file)).unwrap();
    pack.file = "extra.pack".into();
    std::fs::write(pkg.join(&pack.file), &pack_bytes).unwrap();
    manifest.packs.push(pack.clone());
    manifest
        .list
        .get_or_insert_with(Default::default)
        .name
        .insert("en".into(), "Fixture edit".into());
    let manifest_path = pkg.join("manifest.toml");
    let first = manifest.to_toml();
    std::fs::write(&manifest_path, &first).unwrap();
    std::fs::remove_file(image).unwrap();

    app.dispatch(Action::SelectMap("example".into()));
    app.dispatch(Action::OpenPackageEntry(form.dir.clone()));
    assert_eq!(app.save_target(), SaveTarget::Package(pkg.clone()));
    move_flag(&mut app, 9.0);
    app.dispatch(Action::Save);
    assert!(!app.is_dirty());
    assert_ne!(std::fs::read_to_string(manifest_path).unwrap(), first);
    assert_eq!(
        std::fs::read(pkg.join("preview.png")).unwrap().as_slice(),
        b"\x89PNG\r\n\x1a\n",
    );
    assert_eq!(std::fs::read(active).unwrap(), choice);
    let packages = app.session.packages();
    let saved = &packages[0].manifest;
    assert_eq!(saved.package.author.as_deref(), Some(form.author.as_str()));
    assert_eq!(
        saved.package.description.as_deref(),
        Some(form.description.as_str())
    );
    assert_eq!(saved.list, manifest.list);
    assert_eq!(saved.packs, [pack]);
    assert_eq!(std::fs::read(pkg.join("extra.pack")).unwrap(), pack_bytes);

    app.dispatch(Action::SelectMap("example".into()));
    app.dispatch(Action::OpenPackageEntry(form.dir));
    assert_eq!(flag_x(&app), 9.0);
    assert_eq!(std::fs::read(map).unwrap(), fixture::fixture());
}

#[test]
fn save_records_a_read_only_base_maps_edits_in_scratch() {
    let t = Temp::new("save-read-only");
    let map = t.map("example", &fixture::fixture());
    let mut permissions = std::fs::metadata(&map).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&map, permissions).unwrap();
    let mut app = app_with(&t);
    assert_eq!(app.save_target(), SaveTarget::Nothing);
    app.dispatch(Action::OpenSource(map));
    move_flag(&mut app, 7.0);
    assert_eq!(app.save_target(), SaveTarget::EditTarget("scratch".into()));
    app.dispatch(Action::Save);
    assert!(app.edits.picker.is_none(), "nothing was asked");
    assert!(app.is_dirty());
    assert!(!app.session.maps_dir().exists());
}

#[test]
fn export_map_writes_a_copy_and_save_keeps_its_destination() {
    let t = Temp::new("save-standalone");
    let map = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(map.clone()));
    let before = app.save_target();
    let output = t.0.join("mine.map");
    move_flag(&mut app, 7.0);
    app.dispatch(Action::ExportMap(output.clone()));
    assert_eq!(app.save_target(), before, "the export is a copy, not the next Save's file");
    let first = std::fs::read(&output).unwrap();
    move_flag(&mut app, 9.0);
    app.dispatch(Action::Save);
    assert_eq!(std::fs::read(&output).unwrap(), first, "Save leaves the exported copy alone");
    assert_eq!(std::fs::read(&map).unwrap(), fixture::fixture());

    // Save As is what moves the destination.
    let mine = t.0.join("save-as.map");
    app.dispatch(Action::SaveMapAs(mine.clone()));
    assert_eq!(app.save_target(), SaveTarget::File(mine.clone()));
    let saved = std::fs::read(&mine).unwrap();
    move_flag(&mut app, 5.0);
    app.dispatch(Action::Save);
    assert!(!app.is_dirty());
    assert_ne!(std::fs::read(&mine).unwrap(), saved);
    assert_eq!(std::fs::read(output).unwrap(), first);
}

#[test]
fn save_to_an_edit_target_names_a_move_it_cannot_hold_and_quit_offers_export() {
    let t = Temp::new("save-placement");
    let map = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(map.clone()));
    move_flag(&mut app, 7.0);
    let SaveTarget::EditTarget(id) = app.save_target() else {
        panic!("a disc map saves to the edit target: {:?}", app.save_target());
    };

    // Save does not claim the move: it names it and asks for Export map.
    app.dispatch(Action::Save);
    let said = match app.status() {
        Some(Status::Error(m)) => m.clone(),
        other => panic!("Save claimed success: {other:?}"),
    };
    assert!(said.starts_with("Not saved") && said.contains("placements"), "{said}");
    assert!(said.contains(patch_store::package_label(&id)) && said.contains("Export map"), "{said}");
    assert!(app.take_export_offer());
    assert!(!app.take_export_offer(), "the window opens it once");
    assert!(app.is_dirty(), "the move is still unsaved");
    assert_eq!(app.session.edits_beyond_lines(), ["placements"]);

    // Reopened as it is on disk, the flag is where the disc has it, as
    // Save said: nothing claimed the move.
    let mut reopened = app_with(&t);
    reopened.dispatch(Action::OpenSource(map.clone()));
    assert!((flag_x(&reopened) - 7.0).abs() > 1e-6);

    // Quitting: Save leaves the move, so the question stays and says why;
    // Export map writes it and Quit goes on.
    app.dispatch(Action::Quit);
    assert!(!app.should_quit());
    app.resolve(Answer::Save);
    assert!(!app.should_quit());
    assert_eq!(app.pending(), Some(&Action::Quit), "the move is not saved, so the question stays");
    let out = t.0.join("exported.map");
    app.resolve(Answer::SaveAs(out.clone()));
    assert!(app.should_quit());
    let mut check = app_with(&t);
    check.dispatch(Action::OpenSource(out));
    assert!((flag_x(&check) - 7.0).abs() < 1e-6, "the export holds the move");
    assert_eq!(std::fs::read(map).unwrap(), fixture::fixture());
}

#[test]
fn palette_counts_matches_beyond_its_per_kind_limit() {
    use commands::{Kind, PALETTE_LIMIT, palette};

    let t = Temp::new("palette-limit");
    for i in 0..PALETTE_LIMIT + 2 {
        t.map(&format!("invented-{i:02}"), &fixture::fixture());
    }
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(t.0.clone()));
    let result = palette(&app, "INVENTED .map");
    assert_eq!(result.total(Kind::Map), PALETTE_LIMIT + 2);
    assert_eq!(result.entries.len(), PALETTE_LIMIT);
    assert_eq!(result.entries[0].label, "invented-00");
}

#[test]
fn a_converted_variant_opens_and_saves_as_a_new_derived_package() {
    let t = Temp::new("h1pkg");
    let mut app = app_with(&t);
    converted_package(&t, "00");
    app.refresh_packages();
    app.dispatch(Action::OpenPackageEntry("h1_bloodgulch#H2".into()));
    assert_eq!(app.loaded_map(), Some("h1_bloodgulch"));
    assert!(app.session.is_derived());
    // Its Halo 1 source is not at hand: the overlay says why.
    let c = app.compare().unwrap();
    assert_eq!(c.origin.map, "bloodgulch");
    assert!(c.view.is_err());
    assert!(app.overlay().is_none());

    move_flag(&mut app, 9.0);
    let form = app.session.form_defaults();
    assert_eq!(
        form.dir, "h1_bloodgulch-edit",
        "not the import's own package"
    );
    app.save_map_package(&form);
    assert!(!app.is_dirty());
    // The new package is a derived map the resolver reads: the whole
    // converted map, then the edit.
    let pkgs = scenario_edit::package::packages_for(&app.session.maps_dir(), "h1_bloodgulch");
    let saved = pkgs
        .iter()
        .find(|p| p.dir_name() == "h1_bloodgulch-edit")
        .unwrap();
    assert!(saved.manifest.base.derived);
    assert_eq!(saved.manifest.patches.len(), 2);
    // The import's package is untouched.
    let import = std::fs::read_to_string(t.0.join("data/maps/h1_bloodgulch/manifest.toml"));
    assert!(import.unwrap().contains("[[variant]]"));
    // Reopened from the list, the edit is there.
    app.dispatch(Action::OpenPackageEntry("h1_bloodgulch#H1".into()));
    assert!((flag_x(&app) - 9.0).abs() > 1e-6);
    app.dispatch(Action::OpenPackageEntry("h1_bloodgulch-edit".into()));
    assert!((flag_x(&app) - 9.0).abs() < 1e-6);
    assert_eq!(app.session.package_dir(), Some("h1_bloodgulch-edit"));
}

#[test]
fn unsaved_edits_hold_opening_a_package() {
    let t = Temp::new("pkgguard");
    let mut app = app_with(&t);
    converted_package(&t, "00");
    app.refresh_packages();
    app.dispatch(Action::OpenPackageEntry("h1_bloodgulch#H1".into()));
    move_flag(&mut app, 4.0);
    app.dispatch(Action::OpenPackageEntry("h1_bloodgulch#H2".into()));
    assert_eq!(app.pending_tool(), Some(ToolKind::Scenario));
    app.resolve(Answer::Cancel);
    assert_eq!(app.opened_package(), Some("h1_bloodgulch#H1"));
    app.dispatch(Action::OpenPackageEntry("h1_bloodgulch#H2".into()));
    app.resolve(Answer::Discard);
    assert_eq!(app.opened_package(), Some("h1_bloodgulch#H2"));
    assert!(!app.is_dirty());
}

/// A folder holding one invented Halo 1 map, `bloodgulch`.
fn halo1_folder(t: &Temp) -> (PathBuf, String) {
    let dir = t.0.join("h1maps");
    std::fs::create_dir_all(&dir).unwrap();
    let map = h1_map::testing::tiny_map();
    std::fs::write(dir.join("bloodgulch.map"), &map).unwrap();
    (dir, content_hash::Sha256::of(&map).to_string())
}

#[test]
fn a_halo1_source_lists_its_maps_and_shows_one_read_only() {
    let t = Temp::new("h1src");
    let iso = t.0.join("halo1.iso");
    std::fs::write(&iso, h1_map::testing::campaign_disc()).unwrap();
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(iso));
    assert!(app.halo1_maps().contains(&"bloodgulch".to_string()));
    assert!(
        app.source().is_none(),
        "a Halo 1 disc is not a Halo 2 source"
    );
    app.dispatch(Action::SelectHalo1Map("bloodgulch".into()));
    assert_eq!(app.loaded_halo1(), Some("bloodgulch"));
    assert!(app.tabs().iter().any(|tab| tab.doc == Doc::Map));
    assert_eq!(app.doc_title(Doc::Map), "Blood Gulch");
    assert!(app.halo1_view().is_some());
    assert!(app.session.reference().is_some());
    assert!(!app.session.is_open(), "nothing to edit");
    assert!(!app.is_dirty());
    app.dispatch(Action::CloseDoc(Doc::Map));
    assert!(app.loaded_halo1().is_none());
    assert!(app.session.reference().is_none());
    assert!(app.tabs().iter().all(|tab| tab.doc != Doc::Map));
    app.dispatch(Action::SelectHalo1Map("bloodgulch".into()));
    // Opening a Halo 2 map leaves it.
    let p = t.map("example", &fixture::fixture());
    app.dispatch(Action::OpenSource(p));
    assert!(app.halo1_view().is_none());
    assert!(app.session.reference().is_none());
    assert_eq!(app.halo1_maps().len(), 12, "the Halo 1 source stays listed");
}

/// A tag store holding Halo 1 `bloodgulch` and nothing else; it builds
/// nothing (the test never opens it).
struct HeldHalo1;
impl super::store_levels::StoreLevels for HeldHalo1 {
    fn holds(&self, _: &std::path::Path, game: h1_store::key::Game, stem: &str) -> bool {
        game == h1_store::key::Game::Halo1 && stem == "bloodgulch"
    }
    fn store_file(&self, _: &std::path::Path, _: h1_store::key::Game, stem: &str) -> Result<tags::repo::StoreFile, String> {
        Err(format!("{stem} is not built in this test"))
    }
}

/// A Halo 1 map read from its disc has no level the game runs: the World
/// says so and names the way to a live view (`App::halo1_way`), the
/// imported level once the store holds it, and `world.get` reports both.
#[test]
fn a_halo1_map_names_the_way_to_its_live_view() {
    use super::world::Halo1Way;
    let t = Temp::new("h1way");
    let iso = t.0.join("halo1.iso");
    std::fs::write(&iso, h1_map::testing::campaign_disc()).unwrap();
    let mut app = app_with(&t);
    assert_eq!(app.halo1_way(), None, "no Halo 1 map open");
    app.dispatch(Action::OpenSource(iso));
    app.dispatch(Action::SelectHalo1Map("bloodgulch".into()));
    assert!(app.session.map_name().is_none(), "no level the game can run");
    assert_eq!(app.halo1_way(), Some(("bloodgulch".into(), Halo1Way::NoSource)), "the disc is not in the content folder");
    let w = app.world_json();
    assert_eq!(w["halo1"], serde_json::json!({"map": "bloodgulch", "way": "no_source"}), "{w}");
    assert!(w["why"].as_str().is_some_and(|why| why.contains("imported level")), "{w}");

    app.set_store_levels(std::sync::Arc::new(HeldHalo1));
    assert_eq!(app.halo1_way(), Some(("bloodgulch".into(), Halo1Way::Open)));
}

#[test]
fn halo1_placements_become_markers_in_their_blocks() {
    use h1_view::view::{H1Kind, H1Placement, H1Tri, H1View};
    let v = H1View {
        name: "x".into(),
        editor_tags: Vec::new(),
        tris: vec![H1Tri {
            p: [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            n: [0.0, 0.0, 1.0],
        }],
        placements: vec![H1Placement {
            kind: H1Kind::NetgameFlag,
            index: 2,
            position: [1.0, 2.0, 3.0],
            facing: std::f32::consts::FRAC_PI_2,
            label: "CTF flag 2".into(),
            fields: Vec::new(),
        }],
        art: Default::default(),
        notes: Vec::new(),
    };
    let m = library_markers(&v);
    assert_eq!(m[0].block, BlockKind::NetgameFlags);
    assert_eq!(m[0].index, 2);
    assert!((m[0].axes[0][1] - 1.0).abs() < 1e-6, "facing turns forward");
    assert_eq!(kind_of(BlockKind::NetgameFlags), Some(H1Kind::NetgameFlag));
    assert_eq!(kind_of(BlockKind::Scenery), None);
    let mut app = App::new();
    app.session.open_reference(scenario_edit::Reference {
        name: v.name.clone(),
        world: library_tris(&v),
        markers: m,
        scene: None,
    });
    app.dispatch(Action::Select(Some((BlockKind::NetgameFlags, 2))));
    app.dispatch(Action::FocusSelected);
    assert_eq!(app.session.camera().target, [1.0, 2.0, 3.0]);
    assert!(app.session.selected_transform().is_none(), "no gizmo");
}

#[test]
fn a_converted_map_finds_its_halo1_source_by_hash_for_the_overlay() {
    let t = Temp::new("h1cmp");
    let (dir, sha) = halo1_folder(&t);
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(dir));
    converted_package(&t, &sha);
    app.refresh_packages();
    let rev = app.overlay_rev();
    app.dispatch(Action::OpenPackageEntry("h1_bloodgulch#H1".into()));
    let c = app.compare().unwrap();
    assert!(c.view.is_ok(), "{:?}", c.view);
    assert!(app.overlay().is_some());
    assert!(app.overlay_rev() > rev);
    app.dispatch(Action::SetOverlay(false));
    assert!(app.overlay().is_none());
    // A different source hash is not this map's source.
    converted_package(&t, "0000");
    app.refresh_packages();
    app.dispatch(Action::OpenPackageEntry("h1_bloodgulch#H2".into()));
    let c = app.compare().unwrap();
    assert!(c.view.as_ref().unwrap_err().contains("another SHA-256"));
}

// ---------- the Map Pack ----------

impl Temp {
    /// A folder of maps standing in for the Halo 2 disc, and a folder shaped
    /// like the Map Pack disc beside it. Returns `(halo2, pack)`.
    fn halo2_and_pack(&self) -> (PathBuf, PathBuf) {
        let halo2 = self.0.join("halo2");
        let pack = self.0.join("pack");
        let dlc = pack.join("demos").join("dlc").join("00000001");
        std::fs::create_dir_all(&halo2).unwrap();
        std::fs::create_dir_all(&dlc).unwrap();
        for name in ["alpha", "beta"] {
            std::fs::write(halo2.join(format!("{name}.map")), fixture::fixture()).unwrap();
        }
        // The shared cache a pack map resolves from the Halo 2 side.
        std::fs::write(halo2.join("shared.map"), fixture::fixture()).unwrap();
        std::fs::write(dlc.join("ContentMeta.xbx"), b"meta").unwrap();
        std::fs::write(dlc.join("backwash.map"), fixture::fixture()).unwrap();
        (halo2, pack)
    }
}

#[test]
fn opening_a_map_pack_adds_it_and_keeps_the_halo_2_source() {
    let t = Temp::new("pack-add");
    let (halo2, pack) = t.halo2_and_pack();
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(halo2.clone()));
    assert_eq!(
        app.maps(),
        ["alpha".to_string(), "beta".to_string(), "shared".to_string()]
    );
    assert!(app.mappack().is_none());

    app.dispatch(Action::OpenSource(pack.clone()));
    assert!(
        matches!(app.status(), Some(Status::Info(m)) if m.contains("Map Pack")),
        "{:?}",
        app.status()
    );
    // The disc stays, with its own maps; the pack's are their own group.
    assert_eq!(app.source().unwrap().path(), halo2.as_path());
    assert_eq!(
        app.maps(),
        ["alpha".to_string(), "beta".to_string(), "shared".to_string()]
    );
    assert_eq!(app.mappack().unwrap().path(), pack.as_path());
    assert_eq!(app.mappack_maps(), ["backwash".to_string()]);
    assert!(app.is_mappack_map("BACKWASH"));
    assert_eq!(app.name_of_map("backwash"), "Backwash", "it is called by its name, not its file's");
    assert!(!app.is_mappack_map("alpha"));

    // Opening the Halo 2 side again keeps the pack.
    app.dispatch(Action::OpenSource(halo2));
    assert_eq!(app.mappack_maps(), ["backwash".to_string()]);
}

#[test]
fn a_map_pack_can_be_opened_before_the_disc_and_by_contents_only() {
    let t = Temp::new("pack-first");
    let (halo2, pack) = t.halo2_and_pack();
    // Under a name that says nothing about it.
    let renamed = t.0.join("some-folder");
    std::fs::rename(&pack, &renamed).unwrap();
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(renamed));
    assert!(app.source().is_none(), "the pack is not the Halo 2 source");
    assert_eq!(app.mappack_maps(), ["backwash".to_string()]);
    app.dispatch(Action::OpenSource(halo2.clone()));
    assert_eq!(app.source().unwrap().path(), halo2.as_path());
    assert_eq!(app.mappack_maps(), ["backwash".to_string()]);
    // A plain folder of maps is a source, not a pack.
    let mut plain = app_with(&t);
    plain.dispatch(Action::OpenSource(halo2));
    assert!(plain.mappack().is_none());
}

#[test]
fn a_map_pack_map_opens_edits_and_saves_over_the_halo_2_caches() {
    let t = Temp::new("pack-edit");
    let (halo2, pack) = t.halo2_and_pack();
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(halo2.clone()));
    app.dispatch(Action::OpenSource(pack));
    app.dispatch(Action::SelectMap("backwash".into()));
    assert_eq!(app.loaded_map(), Some("backwash"));
    assert!(app.session.is_open() && !app.is_dirty());
    // Its caches are the Halo 2 source's.
    let source = app.session.source().unwrap();
    assert_eq!(source.shared.as_deref(), Some(halo2.as_path()));

    // Edit, save as a package named for the map, reopen it over the pack's map.
    move_flag(&mut app, 7.0);
    let mut form = app.session.form_defaults();
    assert_eq!(form.dir, "backwash-edit");
    form.name = "Pack edit".into();
    app.save_map_package(&form);
    assert!(t.0.join("data/maps/backwash-edit").is_dir());
    move_flag(&mut app, 1.0);
    app.dispatch(Action::Undo);
    app.dispatch(Action::OpenPackage("backwash-edit".into()));
    assert!(matches!(app.status(), Some(Status::Info(m)) if m.contains("opened package")));
    assert!((flag_x(&app) - 7.0).abs() < 1e-6);
    // Save as a whole map file too.
    let out = t.0.join("backwash-out.map");
    app.dispatch(Action::SaveMapAs(out.clone()));
    assert!(out.is_file());
}

#[test]
fn a_map_pack_map_without_the_disc_says_what_it_needs() {
    let t = Temp::new("pack-alone");
    let (_, pack) = t.halo2_and_pack();
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(pack));
    app.dispatch(Action::SelectMap("backwash".into()));
    assert_eq!(app.loaded_map(), Some("backwash"));
    assert!(
        app.log()
            .iter()
            .any(|l| l.status.text().contains("needs the Halo 2 disc")),
        "{:?}",
        app.log()
    );
}

/// The user's Map Pack beside their Halo 2 disc: nine maps in their own
/// group, each opening with its shared caches from the Halo 2 disc, and one
/// saving as a package.
/// `cargo test -p studio real_map_pack -- --ignored` (reads `$H2_DISC` and
/// `$H2_MAPPACK_ISO`, else `disc/halo2.iso` and `disc/mappack.iso`).
#[test]
#[ignore = "needs disc/halo2.iso and disc/mappack.iso (or $H2_DISC, $H2_MAPPACK_ISO)"]
fn real_map_pack_opens_beside_the_disc_and_saves_a_package() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let disc = |var: &str, file: &str| {
        std::env::var_os(var).map_or_else(|| root.join("disc").join(file), PathBuf::from)
    };
    let (iso, pack) = (disc("H2_DISC", "halo2.iso"), disc("H2_MAPPACK_ISO", "mappack.iso"));
    let t = Temp::new("pack-real");
    let mut app = app_with(&t);
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(iso.clone()));
    app.dispatch(Action::OpenSource(pack));
    assert_eq!(app.source().unwrap().path(), iso.as_path(), "the disc stays");
    let names = app.mappack_maps();
    assert_eq!(names.len(), 9, "{names:?}");
    assert!(app.maps().iter().all(|m| !names.contains(m)));
    for name in &names {
        app.dispatch(Action::SelectMap(name.clone()));
        assert_eq!(app.loaded_map(), Some(name.as_str()), "{name}");
        assert!(app.session.scenario().is_some(), "{name}");
        let (world, failed) = app.session.world();
        assert!(!world.is_empty(), "{name}: a BSP");
        assert_eq!(failed, 0, "{name}: every section loaded from the shared caches");
    }
    let name = names[0].clone();
    app.dispatch(Action::SelectMap(name.clone()));
    let form = app.session.form_defaults();
    app.save_map_package(&form);
    assert!(t.0.join("data/maps").join(&form.dir).is_dir());
}

#[test]
fn go_to_anything_finds_every_voice_and_every_editor() {
    use commands::{Kind, palette};

    let t = Temp::new("palette-voices");
    let mut app = app_with(&t);
    // A voice is found by its name and by what it is for, under its own
    // kind, and the old window command is gone.
    for query in ["voices", "announcer", "character clone"] {
        let found = palette(&app, query);
        assert!(found.total(Kind::Voice) > 0, "{query}");
        assert_eq!(found.total(Kind::Command), 0, "{query}");
    }
    let found = palette(&app, "cortana");
    let entry = found
        .entries
        .iter()
        .find(|e| e.kind == Kind::Voice)
        .cloned()
        .expect("a voice row for cortana");
    assert!(matches!(&entry.action, Action::OpenAsset { asset, .. } if asset == "voice:cortana"));
    // Running it opens the voice document, on Setup: no dataset is built.
    app.dispatch(entry.action);
    assert_eq!(app.front_doc(), Some(Doc::Voice));
    assert_eq!(app.voices.doc.as_deref(), Some("cortana"));
    assert_eq!(app.voices.pane, voices::Pane::Setup);

    // Each editor has a command in the command pane, Playlists for a Live
    // admin only (`api::tests::playlists_tests`).
    app.live_account = crate::app::live_account::tests::admin();
    let editors = palette(&app, "open editor:");
    assert_eq!(editors.total(Kind::Command), Surface::EDITORS.len());
    let playlists = palette(&app, "open editor playlists").entries.remove(0);
    app.dispatch(playlists.action);
    assert_eq!(app.surface(), Surface::Playlists);
}

#[test]
fn a_sound_starts_one_line_row_that_targets_it() {
    let t = Temp::new("voices-line-for");
    let mut app = app_with(&t);
    let tag = r"sound\dialog\invented\line_one";
    let id = app.sound_new_line(tag);
    assert_eq!(app.voices.batch.rows.len(), 1);
    assert_eq!(app.voices.batch.rows[0].tag.as_deref(), Some(tag));
    assert_eq!(app.sound_lines(tag).len(), 1);
    // Asked again for the same sound: the same row, not a second one.
    assert_eq!(app.sound_new_line(tag), id);
    assert_eq!(app.voices.batch.rows.len(), 1);
    // Another sound is another row, and a sound's pane lists only its own.
    let other = r"sound\dialog\invented\line_two";
    assert_ne!(app.sound_new_line(other), id);
    assert_eq!(app.voices.batch.rows.len(), 2);
    assert_eq!(app.sound_lines(tag).len(), 1);
    assert_eq!(app.sound_lines(other).len(), 1);
    // No window is asked for: a line is made in the sound's own document.
    assert_eq!(app.front_doc(), None);
}

// ---------- the command pane over every asset ----------

/// The invented tags tree the palette's tag rows come from: one map,
/// `fixture`, holding the invented cache's own tags, so a tree row opens
/// on a map the app can open. The files hold placeholder bytes, which
/// the palette never decodes (as `api/tests/assets_tests.rs` builds).
fn palette_tree(root: &Path) {
    use map::FourCC;
    use tags::repo::store::Manifest;
    use tags::repo::{TagKey, TagRepo};
    let key = |g: [u8; 4], path: &str| TagKey::new(FourCC(g), path);
    let mut repo = TagRepo::create(root).unwrap();
    let place = |repo: &TagRepo, k: &TagKey| {
        let p = repo.path_of(k, None);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"placeholder").unwrap();
    };
    let scenario = key(*b"scnr", "levels\\test\\fixture");
    let blaster = key(*b"weap", "objects\\test\\blaster");
    let kit = key(*b"itmc", "objects\\test\\kit");
    for k in [&scenario, &blaster, &kit] {
        place(&repo, k);
    }
    repo.put_manifest(
        &Manifest {
            map: "fixture".to_owned(),
            name: "fixture".to_owned(),
            scenario: Some(scenario.clone()),
            tags: vec![(scenario, None), (blaster, None), (kit, None)],
            ..Default::default()
        },
        b"header",
    )
    .unwrap();
}

/// One local package, `map-kit`, whose item adds a weapon: a package and
/// an item for the palette to find.
fn palette_package(dir: &Path) {
    std::fs::create_dir_all(dir.join("tags")).unwrap();
    std::fs::write(
        dir.join("package.toml"),
        r#"[package]
format = 1
id = "map-kit"
name = "Map kit"

[[item]]
kind = "tag"
source = "tags/map_kit.weap.yaml"
tag = "objects\\weapons\\map_kit"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("tags/map_kit.weap.yaml"),
        "like: 'weap:objects\\test\\blaster'\n",
    )
    .unwrap();
}

/// The fixture map in a folder as the source (listed, nothing picked),
/// the tree and the package in place: everything the palette reads,
/// before any map is open.
fn palette_app(t: &Temp) -> App {
    let folder = t.0.join("maps");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("fixture.map"), fixture::fixture()).unwrap();
    let mut app = app_with(t);
    palette_tree(&app.tags_root());
    palette_package(&t.0.join("data/packages/map-kit"));
    app.dispatch(Action::OpenSource(folder));
    app
}

/// The palette's entry of one kind under one label.
fn palette_entry(found: &commands::Palette, kind: commands::Kind, label: &str) -> commands::Entry {
    found
        .entries
        .iter()
        .find(|e| e.kind == kind && e.label == label)
        .unwrap_or_else(|| panic!("no {label:?} under {}", kind.title()))
        .clone()
}

#[test]
fn go_to_anything_finds_a_tag_a_package_an_item_and_a_command_with_no_map_open() {
    use commands::{Kind, palette};

    let t = Temp::new("palette-assets");
    let mut app = palette_app(&t);
    assert_eq!(app.loaded_map(), None, "the map is listed, not open");

    // One query reaches all four kinds, with nothing open. The baked
    // packages are in the set too, so kinds are counted, not named.
    let found = palette(&app, "map");
    for kind in [Kind::Tag, Kind::Package, Kind::Item, Kind::Command] {
        assert!(found.total(kind) > 0, "{} has no entries", kind.title());
    }
    // The scenario tag of the tree (its kind is Maps), the package, its
    // item and the map editor's command, each under its kind.
    let scenario = palette_entry(&found, Kind::Tag, "fixture");
    let package = palette_entry(&found, Kind::Package, "Map kit");
    let item = palette_entry(&found, Kind::Item, "tags/map_kit.weap.yaml");
    let command = palette_entry(&found, Kind::Command, "Open editor: Level");

    // Running the command opens its editor.
    app.dispatch(command.action);
    assert_eq!(app.surface(), Surface::Scene);

    // Running the scenario tag opens the map: a scenario tag is the
    // map's own tab.
    app.dispatch(scenario.action);
    assert_eq!(app.loaded_map(), Some("fixture"));
    assert_eq!(app.front_doc(), Some(Doc::Map));

    app.perform(package.action, false).unwrap();
    assert_eq!(app.front_doc(), Some(Doc::Package));
    assert_eq!(app.doc_asset(Doc::Package).as_deref(), Some("package:map-kit"));
    app.perform(item.action, false).unwrap();
    let source = app.front_doc().and_then(|doc| app.source_asset(doc)).unwrap();
    assert_eq!(source.id, "item:map-kit:0");
}

#[test]
fn go_to_anything_opens_a_tree_tag_by_opening_its_map_first() {
    use commands::{Kind, palette};

    let t = Temp::new("palette-tree-tag");
    let mut app = palette_app(&t);
    let found = palette(&app, "blaster");
    let entry = palette_entry(&found, Kind::Tag, "blaster");
    assert!(matches!(entry.action, Action::OpenAsset { .. }));
    app.dispatch(entry.action);
    assert_eq!(
        app.loaded_map(),
        Some("fixture"),
        "the map holding the tag opened first"
    );
    assert!(
        matches!(app.front_doc(), Some(Doc::Tag(_))),
        "{:?}",
        app.front_doc()
    );
}

// ---------- Items open ----------

/// The map registry the items open on: the scenario, and the sound
/// (`crate::api::sound::tests::mouth_map` keeps the invented cache's own
/// tags, with the weapon's slot a `snd!` now).
fn items_registry() -> &'static tags::registry::Registry {
    static R: std::sync::OnceLock<tags::registry::Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema =
            tags::schema::Schema::parse("group scnr 0x10 align 4\ngroup snd! 0x14 align 4\n")
                .unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group snd! 0x14
  0x0 pad 0x6
  0x6 u16 playback_index
  0x8 pad 0xc
",
        )
        .unwrap();
        tags::registry::Registry::build(&schema, &defs)
    })
}

/// One local package, `items`, whose items open the editors of what they
/// build: a `rules` script, a `variant` of it, a `sound` item whose tag
/// the map holds, and an `edits` item naming that sound.
fn items_package(dir: &Path) {
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::create_dir_all(dir.join("edits")).unwrap();
    std::fs::create_dir_all(dir.join("sound/invented")).unwrap();
    let wave = ::sound_edit::Wave { channels: 1, rate: 22_050, pcm: vec![1000; 640] };
    std::fs::write(dir.join("sound/invented/line.wav"), wave.to_wav()).unwrap();
    std::fs::write(
        dir.join("package.toml"),
        r#"[package]
format = 1
id = "items"
name = "Items"

[[item]]
kind = "rules"
source = "scripts/hill.rules"

[[item]]
kind = "variant"
source = "scripts/hill.variant.rules"

[[item]]
kind = "sound"
source = "sound/invented/line.wav"
tag = "objects\\test\\blaster"

[[item]]
kind = "edits"
source = "edits/blaster.yaml"
"#,
    )
    .unwrap();
    // Both items use a buildable script so the variant can open its settings.
    for name in ["hill.rules", "hill.variant.rules"] {
        std::fs::write(
            dir.join("scripts").join(name),
            "rules \"Hill\" 1\ntype slayer\nuses slayer\n",
        )
        .unwrap();
    }
    std::fs::write(
        dir.join("edits/blaster.yaml"),
        "- tag: 'snd!:objects\\test\\blaster'\n  set:\n    - {path: playback_index, value: 1}\n",
    )
    .unwrap();
}

/// The invented sound open as the map (`mouth_map`'s `snd!` tag is the
/// weapon's slot), with the package in place: everything an item's
/// double-click reads.
fn items_app(t: &Temp) -> App {
    let (app, _, _) = tag_tests::app_with_registry(
        &t.0,
        crate::api::sound::tests::mouth_map(),
        items_registry(),
    );
    items_package(&t.0.join("data/packages/items"));
    app
}

/// An item row's double-click (`Action::OpenAsset`, the way in the
/// browser and the command pane push) opens the editor of what the item
/// builds, and the tab carries the item's id
/// (docs/apps/studio/studio-flow.md, "Everything is an asset").
#[test]
fn an_items_double_click_opens_the_editor_of_what_it_builds() {
    let t = Temp::new("items-open");
    let mut app = items_app(&t);
    let open = |asset: &str| Action::OpenAsset {
        asset: asset.to_owned(),
        map: None,
    };

    // The `rules` item opens the script editor on the package's file, as
    // a tab of the item.
    app.dispatch(open("item:items:0"));
    assert_eq!(app.front_doc(), Some(Doc::Rules));
    assert!(app.rules.opened);
    assert_eq!(app.doc_id(Doc::Rules), "item:items:0");
    // The tab is named by the script's `rules "Hill"` line.
    assert_eq!(app.doc_title(Doc::Rules), "Hill");
    assert_eq!(app.doc_tool(Doc::Rules), ToolKind::Playlists);

    // The `variant` item of the same script opens the script editor too,
    // as a tab of the item.
    app.dispatch(open("item:items:1"));
    assert_eq!(app.front_doc(), Some(Doc::Rules));
    assert_eq!(app.doc_id(Doc::Rules), "item:items:1");

    // The `sound` item opens its source in Sound, with the tag as its target.
    app.dispatch(open("item:items:2"));
    let Some(Doc::Sound(id)) = app.front_doc() else { panic!("expected Sound, got {:?}", app.front_doc()) };
    let mix = app.mixes.get(id).unwrap();
    assert_eq!(mix.opened_from, Some(super::mixes::MixInput::Package {
        id: "items".into(),
        path: "sound/invented/line.wav".into(),
    }));
    assert_eq!(mix.project().tracks.len(), 1);
    assert_eq!(mix.project().target.as_ref().map(|t| t.tag.as_str()), Some(r"objects\test\blaster"));

    // Asking for the item in this level still opens the cooked tag.
    let map = app.loaded_map().unwrap().to_owned();
    app.dispatch(Action::OpenAsset { asset: "item:items:2".into(), map: Some(map) });
    let Some(Doc::Tag(tag)) = app.front_doc() else { panic!("expected a sound tag, got {:?}", app.front_doc()) };
    let tag = app.tags.tag(tag).unwrap();
    assert_eq!(tag.group.0, *b"snd!");
    assert_eq!(tag.name, r"objects\test\blaster");
    assert_eq!(super::kinds::kind(tag.group).editor, super::kinds::Editor::Audition);

    // The `edits` item opens the tag its file names.
    app.dispatch(open("item:items:3"));
    let front = app.front_doc().unwrap();
    assert!(matches!(front, Doc::Tag(_)), "{front:?}");

    // An item whose tag no map holds refuses and names the item.
    let before = app.log().len();
    app.dispatch(open("item:items:99"));
    assert_eq!(app.front_doc(), Some(front), "the edits item stays in front");
    assert!(app.log().len() > before);
    assert!(
        app.status()
            .is_some_and(|s| s.text().contains("item:items:99")),
        "{:?}",
        app.status()
    );

    // The script keeps its item id after the other items opened.
    assert_eq!(app.doc_id(Doc::Rules), "item:items:1");
}

/// A script opened from the starters loses the item id: the tab answers
/// its tool name again, and the item id comes back only from the item.
#[test]
fn a_script_opened_another_way_answers_no_item() {
    let t = Temp::new("items-script-replaced");
    let mut app = items_app(&t);
    // The editor holds no file, and the tab's id says so.
    app.dispatch(Action::OpenAsset {
        asset: "item:items:0".into(),
        map: None,
    });
    assert_eq!(app.doc_id(Doc::Rules), "item:items:0");
    app.rules.open_starter("slayer").unwrap();
    app.dispatch(Action::FocusDoc(Doc::Rules));
    assert_eq!(
        app.doc_id(Doc::Rules),
        "rules",
        "a starter is no item's script"
    );
}


#[test]
fn tag_bookmarks_survive_restart_and_scope_visits_by_source_and_level() {
    let t = Temp::new("disc-bookmarks");
    let a = t.map("first", &fixture::fixture());
    t.map("second", &fixture::fixture());
    let id = fixture::id(2);
    let open = |app: &mut App, map: &str| {
        app.perform(Action::Disc(disc::DiscAction::Open {
            map: map.into(), tag: id, field: None,
        }), false).unwrap();
    };
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(t.0.clone()));
    // Mounted maps are searchable by Cmd+P before workspace extraction.
    let found = commands::palette(&app, "group:weap in:second blstr");
    let quick = found.entries.iter().find(|e| e.kind == commands::Kind::Tag && e.label == "blaster").unwrap();
    app.perform(quick.action.clone(), false).unwrap();
    assert_eq!(app.browsing(), Some("second"));
    app.set_tag_favourite(id, true).unwrap();
    open(&mut app, "first");
    assert!(!app.tag_is_favourite(id), "both maps reused the same datum");
    open(&mut app, "second");
    drop(app);
    let mut again = app_with(&t);
    again.dispatch(Action::OpenSource(t.0.clone()));
    {
        let mut cache = again.disc_index.borrow_mut();
        let index = cache.index(&again);
        assert_eq!(again.disc_saved_tags(true, index), [("second".into(), id), ("first".into(), id)]);
        assert_eq!(again.disc_saved_tags(false, index), [("second".into(), id)]);
    }
    open(&mut again, "second");
    again.set_tag_favourite(id, false).unwrap();
    assert!(again.saved_tags(false).is_empty());
    again.dispatch(Action::OpenSource(a));
    assert!(again.saved_tags(false).is_empty());
    assert!(again.saved_tags(true).iter().all(|&t| t != id));
}

/// The rows of the unsaved-edits list the held action shows.
fn pending_labels(app: &App) -> Vec<String> {
    app.pending_list().map(|l| l.edits.iter().map(|e| e.label(app)).collect()).unwrap_or_default()
}

#[test]
fn quit_and_restart_protect_inactive_pixels_fonts_and_other_drafts() {
    let t = Temp::new("exit-drafts");
    let mut app = app_with(&t);
    assert!(!app.is_dirty(), "a fresh workspace has no drafts");
    let png = ::workspace::pixels::encode_png(1, 1, &[1, 2, 3, 255]).unwrap();
    app.pixels_import("ui/paint", &png, None).unwrap();
    app.pixels_open("ui/other", None).unwrap();
    assert!(app.pixels.doc.is_none());
    assert!(app.is_dirty());
    assert!(app.perform(Action::Quit, false).is_err());
    assert!(!app.should_quit());
    app.dispatch(Action::RestartStudio);
    assert_eq!(app.pending(), Some(&Action::RestartStudio));
    assert!(pending_labels(&app).iter().any(|name| name.contains("paint")));
    app.resolve(Answer::Cancel);
    assert!(!app.should_quit());
    app.pixels_open("ui/paint", None).unwrap();
    assert!(app.pixels_doc().unwrap().is_edited());
    app.pixels_doc().unwrap().mark_saved();

    let mut font = font_edit::OpenFont::new("test-8".into(),
        font_edit::Origin::File(t.0.join("test-8")), font_edit::tests::invented()).unwrap();
    font.set_metrics(u16::from(b'A'), Some(6), None, None).unwrap();
    app.font_edit.open = Some(font);
    app.dispatch(Action::Quit);
    assert_eq!(pending_labels(&app), ["Font · test-8"]);
    app.resolve(Answer::Cancel);
    assert!(app.font_edit.open.as_ref().unwrap().unsaved());
    app.dispatch(Action::Quit);
    app.rules.text.push_str(" changed");
    app.resolve(Answer::Discard);
    assert!(!app.should_quit(), "a new draft needs a fresh confirmation");
    assert_eq!(pending_labels(&app).len(), 2);
    app.resolve(Answer::Discard);
    assert!(app.should_quit());
}

/// The edit owner's one answer (`app::edit_owner`): the menu, the key and
/// the prompt agree. An editor with unsaved changes either has a step to
/// undo, or Undo's text names it.
fn assert_edit_agrees(app: &App) {
    use super::commands::MenuCommand;
    assert_eq!(app.can_undo(), app.edit_owner(true).is_some());
    assert_eq!(app.can_redo(), app.edit_owner(false).is_some());
    assert_eq!(MenuCommand::Undo.item(app).action.is_some(), app.can_undo(), "the menu enables Undo on the owner");
    assert_eq!(MenuCommand::Redo.item(app).action.is_some(), app.can_redo());
    if app.is_dirty() {
        let named = app.dirty_names();
        assert!(!named.is_empty(), "dirty means a name to show");
        let text = app.edit_menu_text(true);
        assert!(
            app.can_undo() || named.iter().all(|n| text.contains(n.as_str())),
            "dirty with nothing to undo must say who: {text}"
        );
    } else {
        assert!(app.dirty_names().is_empty());
    }
}

#[test]
fn undo_and_discard_ask_the_same_owner() {
    let t = Temp::new("edit-owner");
    let p = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    assert_edit_agrees(&app);
    assert_eq!(app.edit_menu_text(true), "Nothing to undo");

    let x = flag_x(&app) + 5.0;
    move_flag(&mut app, x);
    assert_edit_agrees(&app);
    assert!(app.is_dirty() && app.can_undo());
    assert_eq!(app.edit_owner(true), Some(EditOwner::Tool(ToolKind::Scenario)));
    assert_eq!(app.dirty_names(), ["example".to_string()]);
    assert_eq!(app.edit_menu_text(true), "Undo Set position");
}

#[test]
fn undo_reaches_the_map_from_a_tool_whose_own_stack_is_empty() {
    let t = Temp::new("edit-owner-front");
    let p = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    let x0 = flag_x(&app);
    move_flag(&mut app, x0 + 5.0);
    // The Hud tool has no stack of its own, and the map is dirty: Undo
    // finds the map's step rather than saying there is nothing.
    app.tool = ToolKind::Hud;
    assert_edit_agrees(&app);
    assert!(app.can_undo());
    assert_eq!(app.edit_owner(true), Some(EditOwner::Tool(ToolKind::Scenario)));
    app.dispatch(Action::Undo);
    assert_eq!(flag_x(&app), x0);
    assert!(!app.is_dirty());
    assert_edit_agrees(&app);
    assert!(app.can_redo());
    assert_eq!(app.edit_owner(false), Some(EditOwner::Tool(ToolKind::Scenario)));
}

#[test]
fn other_dirty_editors_are_named_in_the_prompt_list() {
    let t = Temp::new("edit-owner-others");
    let p = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    let x = flag_x(&app) + 5.0;
    move_flag(&mut app, x);
    assert!(app.other_dirty_names(ToolKind::Scenario).is_empty());
    assert_eq!(app.other_dirty_names(ToolKind::Playlists), ["example".to_string()]);
}

#[test]
fn a_cross_editor_undo_brings_its_owner_forward_and_redo_runs_there() {
    use super::commands::MenuCommand;
    let t = Temp::new("edit-owner-forward");
    let p = t.map("example", &fixture::fixture());
    let mut app = app_with(&t);
    app.dispatch(Action::OpenSource(p));
    let x0 = flag_x(&app);
    move_flag(&mut app, x0 + 5.0);
    app.tool = ToolKind::Hud;
    // The menus name the editor behind the one in front.
    assert_eq!(MenuCommand::Undo.item(&app).title(), "Undo Set position in example");
    app.dispatch(Action::Undo);
    assert_eq!(flag_x(&app), x0);
    assert_eq!(app.tool, ToolKind::Scenario, "the map comes to the front with its step");
    assert_eq!(app.status().map(|s| s.text().to_owned()).as_deref(), Some("Undid in example"));
    assert_eq!(MenuCommand::Redo.item(&app).title(), "Redo Set position");
    app.dispatch(Action::Redo);
    assert!((flag_x(&app) - (x0 + 5.0)).abs() < 1e-6, "Redo works from the owner in front");
}
