//! The one unsaved-edits list (`app/pending_edits.rs`): Quit, Restart, a
//! map change and Close scenario hold for string drafts, the open map's
//! Firefight and Siege layouts, the environment and a typed water height as
//! for a dirty tool; Save all keeps a row that did not save, and Studio
//! stays open; Review opens the row's own draft or says why it cannot.
use std::path::PathBuf;

use scenario_edit::{BlockKind, Command, Value, fixture};

use super::super::game_setup::MapMode;
use super::super::game_setup::firefight::FirefightEdit;
use super::super::game_setup::game_type::Lens;
use super::super::game_setup::siege::SiegeEdit;
use super::super::level_tab::LevelTab;
use super::super::string_drafts::{DraftGroup, DraftKey};
use super::{Draft, Item, PendingEdit, PendingList, leaves_map, strings_failure};
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, Answer, App, Doc, ToolKind, Unsaved};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-pending-{tag}-{}", std::process::id()));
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
fn restart_discard_applies_only_to_rows_that_cannot_be_checkpointed() {
    let t = Temp::new("strings-checkpoint");
    let mut app = app_with(&t);
    app.enable_restart_drafts();
    let key = draft("alpha", "en");
    app.string_drafts.set(key.clone(), "Draft".into());
    app.rules.set_text("Unsaved script".into());

    app.dispatch(Action::RestartStudio);
    let held = rows(&app);
    assert_eq!(held.len(), 1);
    assert!(matches!(held[0], PendingEdit::Draft(Draft { item: Item::Rules { .. }, .. })));
    app.resolve(Answer::Discard);
    assert!(app.should_quit());
    assert!(!app.rules.dirty());
    assert_eq!(app.string_drafts.get(&key), Some("Draft"));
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

/// The rules script's row of the held list.
fn rules_row(app: &App) -> PendingEdit {
    let held = rows(app);
    held.iter()
        .find(|e| matches!(e, PendingEdit::Draft(Draft { item: Item::Rules { .. }, .. })))
        .cloned()
        .unwrap_or_else(|| panic!("no rules row: {held:?}"))
}

#[test]
fn a_failed_save_keeps_its_row_and_studio_open() {
    let t = Temp::new("save-fails");
    let mut app = app_with(&t);
    app.rules.text.push_str(" changed");
    app.dispatch(Action::Quit);
    let rules = rules_row(&app);
    assert!(rules.saves_here(), "Save all is offered for the script");
    app.resolve(Answer::Save);
    assert!(!app.should_quit(), "a row that did not save keeps ick open");
    let list = app.pending_list().expect("the list stays");
    assert!(list.edits.contains(&rules));
    assert!(list.failure(&rules).is_some(), "the row says why");
    // Cancel then leaves the draft as it was.
    app.resolve(Answer::Cancel);
    assert!(app.rules.dirty());
}

#[test]
fn review_opens_the_script_on_the_game_type_page() {
    let t = Temp::new("review-rules");
    let mut app = app_with(&t);
    app.rules.text.push_str(" changed");
    app.game_setup.game_type.lens = Lens::MapSetup;
    app.dispatch(Action::Quit);
    let rules = rules_row(&app);
    let PendingEdit::Draft(Draft { page, item: Item::Rules { title, .. }, .. }) = &rules else { unreachable!() };
    assert_eq!(page.as_deref(), Some("rules"));
    assert_eq!(*title, app.rules.title);
    app.review_pending(&rules);
    assert!(app.pending().is_none() && !app.should_quit());
    assert_eq!(app.front_page(), Page::Doc(Doc::Rules));
    assert_eq!(app.game_setup.game_type.lens, Lens::Rules, "the file, not the lens left in front");
    assert!(app.rules.dirty());
}

#[test]
fn review_opens_the_strings_page_on_the_rows_group() {
    let t = Temp::new("review");
    let mut app = two_maps(&t);
    let package = app.patch_package(None);
    let key = DraftKey { package: package.clone(), ..draft("alpha", "fr") };
    app.string_drafts.set(key, "Salut".into());
    app.dispatch(Action::Quit);
    let row = rows(&app).remove(0);
    app.review_pending(&row);
    assert!(app.pending().is_none() && !app.should_quit());
    assert_eq!(app.front_page(), Page::Link(LinkPage::Strings));
    let group = DraftGroup { map: "alpha".into(), language: "fr".into(), package };
    assert_eq!(app.string_drafts.show, Some(group), "the page shows that map, language and package");
    assert_eq!(app.string_drafts.len(), 1);
}

#[test]
fn a_review_that_cannot_open_keeps_the_list_and_says_why() {
    let t = Temp::new("review-refused");
    let mut app = app_with(&t);
    // Strings of a map that is not open: the Strings page cannot list them.
    app.string_drafts.set(draft("alpha", "en"), "Hi".into());
    app.dispatch(Action::Quit);
    let row = rows(&app).remove(0);
    app.review_pending(&row);
    assert_eq!(app.pending(), Some(&Action::Quit), "the exit still waits");
    let list = app.pending_list().expect("the dialog stays");
    let why = list.review_failure(&row).expect("the row says why");
    assert!(why.contains("alpha"), "{why}");
    assert!(app.string_drafts.show.is_none());

    // An animation of a map not open, and a shader override of a tag the
    // open map does not hold: each says what to do, and where it is saved.
    let anim = PendingEdit::Draft(Draft {
        label: "Animation · wave".into(),
        page: None,
        item: Item::Animation { doc: 1, map: Some("beta".into()) },
    });
    let key = crate::app::shader_override::Key { tag: map::TagId(0xdead), pass: 2, implementation: 0 };
    let shader = PendingEdit::Draft(Draft {
        label: "Shader override · gone · pass 2".into(),
        page: None,
        item: Item::Shader { key, name: "gone".into() },
    });
    assert!(!anim.saves_here() && !shader.saves_here());
    assert!(anim.saved_by().is_some() && shader.saved_by().is_some());
    for edit in [anim, shader.clone()] {
        app.pending = Some((Action::Quit, Unsaved::List(PendingList { edits: vec![edit.clone()], ..Default::default() })));
        app.review_pending(&edit);
        let list = app.pending_list().expect("the dialog stays");
        assert!(list.review_failure(&edit).is_some(), "{edit:?}");
    }
    let why = app.pending_list().and_then(|l| l.review_failure(&shader)).unwrap().to_owned();
    assert!(why.contains("open its map") && why.contains("pass 2"), "{why}");
}

/// Each shader override draft is a row of its own, named by its tag and
/// pass, and each Pixels draft a row with its tag that the list can save.
#[test]
fn shader_and_pixels_drafts_are_rows_by_their_own_identity() {
    let t = Temp::new("drafts-identity");
    let mut app = app_with(&t);
    for pass in [0, 1] {
        let key = crate::app::shader_override::Key { tag: map::TagId(0xbeef), pass, implementation: 0 };
        app.shader_overrides.set_draft(key, format!("// pass {pass}"));
    }
    app.dispatch(Action::Quit);
    let shaders: Vec<_> = rows(&app)
        .into_iter()
        .filter_map(|e| match e {
            PendingEdit::Draft(Draft { item: Item::Shader { key, name }, label, .. }) => Some((key.pass, name, label)),
            _ => None,
        })
        .collect();
    assert_eq!(shaders.len(), 2, "{shaders:?}");
    assert_eq!(shaders[0].0, 0);
    assert_eq!(shaders[1].2, format!("Shader override · {} · pass 1", shaders[1].1));
    let pixels = PendingEdit::Draft(Draft { label: "Picture · bitm:a".into(), page: None, item: Item::Pixels { tag: "bitm:a".into() } });
    assert!(pixels.saves_here(), "Save writes it as the bench does");
}

/// A Firefight layout (another home team) and a Siege layout (a goal)
/// edited on `alpha`, with the map itself untouched.
fn edit_layouts(app: &mut App) -> (PendingEdit, PendingEdit) {
    app.firefight_edit(FirefightEdit::Home(1)).unwrap();
    app.siege_tool().apply(SiegeEdit::Goal(Some(0))).unwrap();
    assert!(!app.tool_dirty(ToolKind::Scenario), "the layouts alone");
    (
        PendingEdit::MapMode { map: "alpha".into(), mode: MapMode::Firefight },
        PendingEdit::MapMode { map: "alpha".into(), mode: MapMode::Siege },
    )
}

#[test]
fn a_map_change_lists_the_open_maps_firefight_and_siege_layouts() {
    let t = Temp::new("layouts");
    let mut app = two_maps(&t);
    let (firefight, siege) = edit_layouts(&mut app);
    app.dispatch(Action::SelectMap("beta".into()));
    assert_eq!(rows(&app), [firefight.clone(), siege.clone()]);
    assert!(firefight.saves_here() && siege.saves_here());
    assert_eq!(firefight.label(&app), "Firefight layout · alpha");

    // Cancel keeps the map and both layouts.
    app.resolve(Answer::Cancel);
    assert_eq!(app.loaded_map(), Some("alpha"));
    assert!(app.firefight_dirty() && app.game_setup.siege.dirty());

    // Review brings the layout's own editor forward and the map stays.
    app.dispatch(Action::SelectMap("beta".into()));
    app.review_pending(&siege);
    assert!(app.pending().is_none());
    assert_eq!(app.loaded_map(), Some("alpha"));
    assert_eq!(app.level_tab(), Some(LevelTab::Siege));

    // Discard drops both, and beta's tools start afresh.
    app.dispatch(Action::SelectMap("beta".into()));
    app.resolve(Answer::Discard);
    assert_eq!(app.loaded_map(), Some("beta"));
    assert!(app.map_mode_rows(None).is_empty());
    assert_eq!(app.firefight_tool().map.as_deref(), Some("beta"));
    assert_eq!(app.siege_tool().map.as_deref(), Some("beta"));
}

#[test]
fn a_layout_that_does_not_save_keeps_its_map_open() {
    let t = Temp::new("layouts-save");
    let mut app = two_maps(&t);
    let (firefight, siege) = edit_layouts(&mut app);

    // The row's own Save: with no edit target it goes to Unsorted, and with
    // Unsorted unwritable (a file where its folder goes) it does not save,
    // and says why.
    let packages = app.data_root().join("packages");
    std::fs::create_dir_all(&packages).unwrap();
    std::fs::write(packages.join("scratch"), "not a package").unwrap();
    app.dispatch(Action::SelectMap("beta".into()));
    app.save_pending_row(&siege);
    assert_eq!(app.loaded_map(), Some("alpha"), "the original map stays open");
    let list = app.pending_list().expect("the list stays");
    assert_eq!(list.edits, [firefight.clone(), siege.clone()]);
    assert!(list.failure(&siege).is_some());
    assert!(list.failure(&firefight).is_none(), "the other row was not saved");

    // Save all: neither saves, the map stays and both say why.
    app.resolve(Answer::Save);
    assert_eq!(app.loaded_map(), Some("alpha"));
    let list = app.pending_list().expect("the list stays");
    assert!(list.failure(&firefight).is_some() && list.failure(&siege).is_some());
    assert!(app.firefight_dirty() && app.game_setup.siege.dirty());
    app.resolve(Answer::Cancel);

    // Quit asks about them too, keyed by their map.
    app.dispatch(Action::Quit);
    let held = rows(&app);
    assert!(held.contains(&firefight) && held.contains(&siege), "{held:?}");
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
    assert!(PendingEdit::font("a").same_row(&PendingEdit::font("a")));
    let list = PendingList { edits: vec![group("alpha", 1)], failed: vec![(group("alpha", 3), "why".into())], review: None, saved: Vec::new() };
    assert_eq!(list.failure(&group("alpha", 1)), Some("why"));
    assert_eq!(list.failure(&group("beta", 1)), None);
    // The reply's reason names the first string that failed and counts the rest.
    let one = serde_json::json!({"failed": [{"id": "0x08000002", "error": "too long"}]});
    assert_eq!(strings_failure(&one).as_deref(), Some("0x08000002: too long"));
    let two = serde_json::json!({"failed": [{"id": "0x1", "error": "a"}, {"id": "0x2", "error": "b"}]});
    assert_eq!(strings_failure(&two).as_deref(), Some("0x1: a (and 1 more)"));
    assert_eq!(strings_failure(&serde_json::json!({"failed": []})), None);
}

/// Blind review #11: an unsaved playlist with no package chosen, its tab
/// closed and Save all pressed: the file saves to Unsorted (`scratch`)
/// without asking, and the close goes on.
#[test]
fn closing_an_unsaved_playlist_with_no_package_saves_to_unsorted_without_asking() {
    let t = Temp::new("close-playlist");
    let mut app = app_with(&t);
    app.edits_to_target();
    app.dispatch(Action::NewDefaultHopper);
    app.hoppers.edit(|h| h[0].title.push('X'));
    app.dispatch(Action::CloseDoc(Doc::Playlists));
    let row = PendingEdit::Doc(Doc::Playlists);
    assert_eq!(app.pending_list().map(|l| l.edits.clone()), Some(vec![row]));
    app.resolve(Answer::Save);
    assert!(app.edits.picker.is_none(), "nothing asks");
    assert!(app.pending().is_none(), "saved, so the close went on");
    assert!(!app.tool_dirty(ToolKind::Playlists));
    assert!(t.0.join("data/packages/scratch/playlists/multiplayer_hopper.dat").exists());
}

/// Blind review #17: an empty playlist title, the tab closed with Save
/// all: the row says the save's own reason, not a pointer to the log.
#[test]
fn an_empty_playlist_title_gives_its_reason_on_every_save_path() {
    let t = Temp::new("empty-title");
    let mut app = app_with(&t);
    app.edits_to_target();
    crate::app::package_doc::new(&app.data_root(), "here", "Here").unwrap();
    crate::app::package_doc::edit_target(&app.data_root(), Some("here"), false).unwrap();
    app.packages_changed();
    app.dispatch(Action::NewDefaultHopper);
    app.hoppers.edit(|h| h[0].title.clear());
    app.dispatch(Action::CloseDoc(Doc::Playlists));
    app.resolve(Answer::Save);
    let row = PendingEdit::Doc(Doc::Playlists);
    let why = app.pending_list().and_then(|l| l.failure(&row)).expect("not saved").to_owned();
    assert!(why.contains("needs a title"), "{why}");
}

/// Blind review #16: Quit's Save all with a named skull set that saves and
/// a campaign with no mission that cannot: the rows name each, the list
/// keeps a receipt of the file written, and the campaign says why.
#[test]
fn a_partial_save_all_keeps_a_receipt_of_what_it_wrote() {
    use super::super::game_setup::SetupAction;
    use super::super::game_setup::campaign::CampaignEdit;
    use super::super::game_setup::skulls::SkullsEdit;
    let t = Temp::new("partial");
    let mut app = app_with(&t);
    crate::app::package_doc::new(&app.data_root(), "here", "Here").unwrap();
    crate::app::package_doc::edit_target(&app.data_root(), Some("here"), false).unwrap();
    app.packages_changed();
    app.run_game_setup(SetupAction::Skulls(SkullsEdit::Name("My skullsTest".into())));
    app.run_game_setup(SetupAction::Skulls(SkullsEdit::Switch { index: 11, on: true }));
    app.run_game_setup(SetupAction::Campaign(CampaignEdit::Info(serde_json::json!({"name": "My campaignTest"}))));
    app.dispatch(Action::Quit);
    let labels: Vec<String> = app.pending_list().expect("held").edits.iter().map(|e| e.label(&app)).collect();
    assert!(labels.contains(&"Skull set · My skullsTest".to_owned()), "{labels:?}");
    assert!(labels.contains(&"Campaign · My campaignTest".to_owned()), "{labels:?}");
    app.resolve(Answer::Save);
    assert!(!app.should_quit());
    let list = app.pending_list().expect("the campaign stays");
    assert_eq!(list.edits.len(), 1);
    assert!(list.saved.iter().any(|s| s.starts_with("Skull set · My skullsTest: saved") && s.contains("here")), "{:?}", list.saved);
    let why = list.failure(&list.edits[0]).expect("why the campaign did not save");
    assert!(!why.contains("Log says why"), "{why}");
}

/// The question about leaving a level is about that level: closed another
/// way, or with another one opened, nothing is asked any more.
#[test]
fn a_question_about_leaving_a_level_goes_with_the_level() {
    let t = Temp::new("stale-question");
    let mut app = two_maps(&t);
    move_flag(&mut app, 9.0);
    app.dispatch(Action::SelectMap("beta".into()));
    assert!(app.pending().is_some());

    // What leaves the level alone leaves its question alone.
    app.dispatch(Action::Select(None));
    assert!(app.pending().is_some());

    app.perform(Action::CloseDoc(Doc::Map), true).unwrap();
    assert!(app.pending().is_none(), "its level is closed");

    app.dispatch(Action::SelectMap("alpha".into()));
    move_flag(&mut app, 9.0);
    app.dispatch(Action::CloseDoc(Doc::Map));
    assert!(app.pending().is_some());
    app.perform(Action::SelectMap("beta".into()), true).unwrap();
    assert_eq!(app.loaded_map(), Some("beta"));
    assert!(app.pending().is_none(), "another level is open");
}

/// A quit is about more than the level: its question stays.
#[test]
fn a_question_about_quitting_outlives_the_level() {
    let t = Temp::new("quit-question");
    let mut app = two_maps(&t);
    app.string_drafts.set(draft("gamma", "en"), "Hey".into());
    move_flag(&mut app, 9.0);
    app.dispatch(Action::Quit);
    app.perform(Action::SelectMap("beta".into()), true).unwrap();
    assert_eq!(app.pending(), Some(&Action::Quit));
}

/// The question names what it is about in the words of its dialog.
#[test]
fn a_question_says_what_it_asks_and_what_is_not_saved() {
    let t = Temp::new("question-words");
    let mut app = two_maps(&t);
    assert_eq!(app.unsaved_asks(), None);
    move_flag(&mut app, 9.0);
    app.dispatch(Action::SelectMap("beta".into()));
    let asks = app.unsaved_asks().unwrap();
    assert_eq!(asks.question, "alpha has unsaved edits.");
    assert_eq!(asks.detail, "Save them before opening another level?");
    assert_eq!(asks.unsaved, ["alpha"]);

    app.resolve(Answer::Cancel);
    app.string_drafts.set(draft("alpha", "en"), "Hi".into());
    app.dispatch(Action::SelectMap("beta".into()));
    let asks = app.unsaved_asks().unwrap();
    assert_eq!(asks.question, "Save 2 changes before opening another level?");
    assert_eq!(asks.unsaved.len(), 2, "{:?}", asks.unsaved);
}
