//! The one unsaved-edits list (`app/pending_edits.rs`): Quit, Restart, a
//! map change and Close scenario hold for string drafts, the environment
//! and a typed water height as for a dirty tool; Save all keeps a row that
//! did not save, and Studio stays open.
use std::path::PathBuf;

use scenario_edit::{BlockKind, Command, Value, fixture};

use super::super::string_drafts::DraftKey;
use super::{PendingEdit, PendingList, leaves_map, strings_failure};
use crate::app::{Action, Answer, App, Doc, ToolKind};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2-editor-pending-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    fn map(&self, name: &str) -> PathBuf {
        let p = self.0.join(format!("{name}.map"));
        std::fs::write(&p, fixture::fixture()).unwrap();
        p
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app_with(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app
}

/// A source of two maps, `alpha` open.
fn two_maps(t: &Temp) -> App {
    t.map("alpha");
    t.map("beta");
    let mut app = app_with(t);
    app.dispatch(Action::OpenSource(t.0.clone()));
    app.dispatch(Action::SelectMap("alpha".into()));
    assert_eq!(app.loaded_map(), Some("alpha"));
    app
}

fn move_flag(app: &mut App, x: f32) {
    app.session
        .apply(Command::set(BlockKind::NetgameFlags, 0, "position", Value::Vec3([x, 3.0, 3.0])))
        .unwrap();
}

fn draft(map: &str, language: &str) -> DraftKey {
    DraftKey { map: map.into(), language: language.into(), id: "0x08000001".into(), package: "scratch".into() }
}

fn rows(app: &App) -> Vec<PendingEdit> {
    app.pending_list().map(|l| l.edits.clone()).unwrap_or_default()
}

#[test]
fn string_drafts_hold_quit_and_restart_until_answered() {
    let t = Temp::new("strings-exit");
    let mut app = app_with(&t);
    app.string_drafts.set(draft("alpha", "en"), "Hi".into());
    app.string_drafts.set(draft("beta", "fr"), "Salut".into());

    app.dispatch(Action::Quit);
    assert!(!app.should_quit());
    let held = rows(&app);
    assert_eq!(held.len(), 2, "one row a map, language and package: {held:?}");
    assert!(held.iter().all(|e| matches!(e, PendingEdit::Strings { count: 1, .. })));
    app.resolve(Answer::Cancel);
    assert!(app.pending().is_none() && !app.should_quit());
    assert_eq!(app.string_drafts.len(), 2, "Cancel keeps the drafts");

    app.dispatch(Action::RestartStudio);
    assert_eq!(app.pending(), Some(&Action::RestartStudio));
    app.resolve(Answer::Discard);
    assert!(app.should_quit());
    assert!(app.string_drafts.is_empty());
}

#[test]
fn a_map_change_asks_about_the_open_maps_strings_only() {
    let t = Temp::new("strings-map");
    let mut app = two_maps(&t);
    app.string_drafts.set(draft("alpha", "en"), "Hi".into());
    app.dispatch(Action::SelectMap("beta".into()));
    assert_eq!(rows(&app), [PendingEdit::Strings {
        map: "alpha".into(),
        language: "en".into(),
        package: "scratch".into(),
        count: 1,
    }]);
    app.resolve(Answer::Cancel);
    assert_eq!(app.loaded_map(), Some("alpha"));
    assert_eq!(app.string_drafts.len(), 1);

    // Another map's drafts are not this switch's: they wait for the exit.
    app.string_drafts.discard(&Default::default());
    app.string_drafts.set(draft("gamma", "en"), "Hey".into());
    app.dispatch(Action::SelectMap("beta".into()));
    assert!(app.pending().is_none());
    assert_eq!(app.loaded_map(), Some("beta"));
    assert_eq!(app.string_drafts.len(), 1);
}

#[test]
fn close_scenario_lists_the_map_and_its_strings_together_and_discard_drops_both() {
    let t = Temp::new("close-both");
    let mut app = two_maps(&t);
    move_flag(&mut app, 9.0);
    app.string_drafts.set(draft("alpha", "en"), "Hi".into());
    app.dispatch(Action::CloseDoc(Doc::Map));
    let held = rows(&app);
    assert_eq!(held[0], PendingEdit::Tool(ToolKind::Scenario));
    assert!(matches!(held[1], PendingEdit::Strings { .. }));
    assert_eq!(app.pending_tool(), None, "one list, not the tool's question first");
    app.resolve(Answer::Discard);
    assert!(app.pending().is_none());
    assert!(!app.is_dirty());
    assert!(app.string_drafts.is_empty());
}

#[test]
fn one_dirty_tool_alone_keeps_its_own_question() {
    let t = Temp::new("one-tool");
    let mut app = two_maps(&t);
    move_flag(&mut app, 9.0);
    app.dispatch(Action::SelectMap("beta".into()));
    assert!(app.pending_list().is_none());
    assert_eq!(app.pending_tool(), Some(ToolKind::Scenario));
}

#[test]
fn a_live_environment_change_holds_quit_and_a_map_change() {
    let t = Temp::new("env");
    let mut app = two_maps(&t);
    let env = &mut app.pairing.environment;
    env.map = Some("alpha".into());
    env.draft.hour = Some(18.5);
    assert!(env.dirty(), "a time of day no file holds");
    app.dispatch(Action::SelectMap("beta".into()));
    assert_eq!(rows(&app), [PendingEdit::Environment { map: "alpha".into() }]);
    app.resolve(Answer::Cancel);
    assert_eq!(app.loaded_map(), Some("alpha"));
    assert!(app.pairing.environment.dirty(), "Cancel keeps the change");

    app.dispatch(Action::Quit);
    assert!(!app.should_quit());
    assert_eq!(rows(&app), [PendingEdit::Environment { map: "alpha".into() }]);
    app.resolve(Answer::Discard);
    assert!(app.should_quit());
    assert!(!app.pairing.environment.dirty(), "Discard reverts it");
}

#[test]
fn a_typed_water_height_holds_quit() {
    let t = Temp::new("water");
    let mut app = app_with(&t);
    app.water.height_draft = Some(("w1".into(), 2.5));
    app.dispatch(Action::Quit);
    assert_eq!(rows(&app), [PendingEdit::WaterHeight { id: "w1".into() }]);
    app.resolve(Answer::Discard);
    assert!(app.should_quit());
    assert!(app.water.height_draft.is_none());
}

#[test]
fn a_failed_save_keeps_its_row_and_studio_open() {
    let t = Temp::new("save-fails");
    let mut app = app_with(&t);
    app.rules.text.push_str(" changed");
    app.dispatch(Action::Quit);
    let before = rows(&app);
    assert!(before.iter().any(|e| matches!(e, PendingEdit::Draft(n) if n == "Rules script")), "{before:?}");
    app.resolve(Answer::Save);
    assert!(!app.should_quit(), "a row that did not save keeps Studio open");
    let list = app.pending_list().expect("the list stays");
    let rules = PendingEdit::Draft("Rules script".into());
    assert!(list.edits.contains(&rules));
    assert!(list.failure(&rules).is_some(), "the row says why");
    // Cancel then leaves the draft as it was.
    app.resolve(Answer::Cancel);
    assert!(app.rules.dirty());
}

#[test]
fn review_cancels_the_exit_and_keeps_the_edit() {
    let t = Temp::new("review");
    let mut app = app_with(&t);
    app.string_drafts.set(draft("alpha", "en"), "Hi".into());
    app.dispatch(Action::Quit);
    let row = rows(&app).remove(0);
    app.review_pending(&row);
    assert!(app.pending().is_none() && !app.should_quit());
    assert_eq!(app.string_drafts.len(), 1);
}

#[test]
fn the_agent_api_is_refused_on_strings_unless_it_discards() {
    let t = Temp::new("perform");
    let mut app = app_with(&t);
    app.string_drafts.set(draft("alpha", "en"), "Hi".into());
    assert!(app.perform(Action::Quit, false).is_err());
    assert!(!app.should_quit());
    assert!(app.perform(Action::Quit, true).is_ok());
    assert!(app.should_quit());
    assert!(app.string_drafts.is_empty());
}

#[test]
fn leaving_the_map_matches_what_drops_its_edits() {
    let t = Temp::new("leaves");
    let mut app = two_maps(&t);
    move_flag(&mut app, 9.0);
    for action in [
        Action::SelectMap("beta".into()),
        Action::SelectMap("alpha".into()),
        Action::CloseDoc(Doc::Map),
        Action::OpenSource(t.0.clone()),
        Action::Undo,
    ] {
        assert_eq!(leaves_map(&app, &action), action.discards(&app).is_some(), "{action:?}");
    }
}

#[test]
fn a_string_group_that_saves_in_part_keeps_its_row_and_names_the_string_that_failed() {
    let t = Temp::new("strings-partial");
    let mut app = app_with(&t);
    app.string_drafts.set(draft("alpha", "en"), "Hi".into());
    // Over the game's 255 UTF-16 units: strings.draft.save keeps it.
    let long = DraftKey { id: "0x08000002".into(), ..draft("alpha", "en") };
    app.string_drafts.set(long.clone(), "x".repeat(256));
    app.dispatch(Action::Quit);
    assert_eq!(rows(&app), [PendingEdit::Strings {
        map: "alpha".into(),
        language: "en".into(),
        package: "scratch".into(),
        count: 2,
    }]);
    app.resolve(Answer::Save);
    assert!(!app.should_quit());
    let list = app.pending_list().expect("the list stays");
    // The same group, one draft fewer, still says why and which string.
    let left = PendingEdit::Strings { map: "alpha".into(), language: "en".into(), package: "scratch".into(), count: 1 };
    assert_eq!(list.edits, [left.clone()]);
    let why = list.failure(&left).expect("the row keeps its reason");
    assert!(why.starts_with("0x08000002: "), "{why}");
    assert_eq!(app.string_drafts.len(), 1);
    assert!(app.string_drafts.get(&long).is_some());
}

#[test]
fn a_row_is_its_group_whatever_it_counts() {
    let group = |map: &str, count| PendingEdit::Strings {
        map: map.into(),
        language: "en".into(),
        package: "scratch".into(),
        count,
    };
    assert!(group("alpha", 3).same_row(&group("alpha", 1)));
    assert!(!group("alpha", 1).same_row(&group("beta", 1)));
    assert!(PendingEdit::Draft("a".into()).same_row(&PendingEdit::Draft("a".into())));
    let list = PendingList { edits: vec![group("alpha", 1)], failed: vec![(group("alpha", 3), "why".into())] };
    assert_eq!(list.failure(&group("alpha", 1)), Some("why"));
    assert_eq!(list.failure(&group("beta", 1)), None);
    // The reply's reason names the first string that failed and counts the rest.
    let one = serde_json::json!({"failed": [{"id": "0x08000002", "error": "too long"}]});
    assert_eq!(strings_failure(&one).as_deref(), Some("0x08000002: too long"));
    let two = serde_json::json!({"failed": [{"id": "0x1", "error": "a"}, {"id": "0x2", "error": "b"}]});
    assert_eq!(strings_failure(&two).as_deref(), Some("0x1: a (and 1 more)"));
    assert_eq!(strings_failure(&serde_json::json!({"failed": []})), None);
}
