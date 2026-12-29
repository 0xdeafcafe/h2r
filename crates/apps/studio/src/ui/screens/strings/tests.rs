//! The Strings page as a person works it, over rows given in the place of
//! a level's (no game data).

use super::*;
use crate::app::string_drafts::DraftKey;
use crate::app::edit_owner::EditOwner;
use crate::app::map_text::Label;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button as Mouse, Step};

// The table is at the foot of Menus and HUD. The labels have the page of
// their own that this screen draws.
const PAGE: &str = "pane-menus-strings>";
const STRING_PANE: &str = "pane-menus-string>";
const UNSAVED_PANE: &str = "pane-menus-unsaved>";
const TOOLS: &str = "pane-menus-strings>";
const LABELS: &str = "screen-strings>";
const LABEL_TOOLS: &str = "tools-strings>";

fn step(h: &mut Headless, app: &mut App, step: Step) {
    let said = format!("{step:?}");
    h.step(app, &step).unwrap_or_else(|e| panic!("{said}: {e}"));
    h.frames(app, 3).unwrap();
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    step(h, app, Step::Click(part.to_owned(), Mouse::Left));
}

/// `test` on the page with a level open and two strings in it: the
/// package has words of its own for the second, which another table has
/// too.
fn page(test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("strings-page");
    let (mut app, _, _) = crate::app::tag_tests::opened_with_registry(&t.0, crate::app::tag_tests::map(), crate::app::shell_tests::registry());
    let row = |id: &str, name: &str, text: &str| json!({"id": id, "tag": "0xe1", "tag_name": "ui\\menu", "name": name, "texts": {"en": text}});
    let mut changed = row("0x02", "farewell", "Bye \u{e100}");
    changed["originals"] = json!({"en": "Goodbye"});
    changed["shared"] = json!([{"tag": "0xe2", "tag_name": "ui\\other"}]);
    let mut greeting = row("0x01", "greeting", "Hello");
    greeting["texts"]["de"] = json!("Hallo");
    let rows = [greeting, changed];
    lines::GIVEN.set(Some(json!({"strings": rows, "total": 2})));
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    app.open_page("strings").unwrap();
    h.frames(&mut app, 4).unwrap();
    test(&mut h, &mut app);
    lines::GIVEN.set(None);
}

fn row_of(id: &str) -> String {
    format!("{PAGE}###string-0xe1-{id}")
}

/// What is typed of the one string there is a draft of.
fn draft(app: &App) -> Option<String> {
    app.string_drafts.matching(&DraftFilter::default()).into_iter().map(|(_, words)| words).next()
}

#[test]
fn what_is_typed_is_kept_as_one_step_and_undo_takes_it_back() {
    page(|h, app| {
        press(h, app, &row_of("0x01"));
        press(h, app, &format!("{STRING_PANE}##string-words-0x01"));
        step(h, app, Step::Type("Hi ".into()));
        let typed = draft(app).expect("it is kept as it is typed");
        assert!(typed.contains("Hi") && typed.contains("Hello"), "{typed}");
        // Another string's words are its own.
        press(h, app, &row_of("0x02"));
        assert_eq!(app.string_drafts.len(), 1);
        assert_eq!(app.edit_owner(true), Some(EditOwner::Strings));
        assert_eq!(app.edit_menu_text(true), "Undo Edit greeting");
        app.dispatch(Action::Undo);
        assert!(app.string_drafts.is_empty());
        app.dispatch(Action::Redo);
        assert_eq!(draft(app), Some(typed));
        app.dispatch(Action::Undo);
        app.dispatch(Action::Undo);
        assert_eq!(app.front_page(), Page::Link(LinkPage::Strings), "no step of the level is taken from here");
    });
}

/// The names are changed from this page's String IDs, so its Undo takes that
/// back before the words that were typed earlier.
#[test]
fn a_name_made_from_the_page_is_undone_from_it() {
    page(|_, app| {
        let of = Of::now(app, Language::English);
        app.string_drafts.set(of.key("0x01"), "Hi".into());
        app.string_add("spare").unwrap();
        assert_eq!(app.edit_owner(true), Some(EditOwner::Names));
        app.dispatch(Action::Undo);
        assert_eq!((app.tags.string_id("spare"), app.string_drafts.len()), (None, 1));
        assert_eq!(app.edit_owner(true), Some(EditOwner::Strings));
        app.dispatch(Action::Redo);
        assert!(app.tags.string_id("spare").is_some());
        app.string_drafts.set(of.key("0x02"), "So long".into());
        app.dispatch(Action::Undo);
        assert!(app.tags.string_id("spare").is_some(), "the word is newer");
        app.dispatch(Action::Undo);
        assert_eq!(app.tags.string_id("spare"), None);
        assert_eq!(app.front_page(), Page::Link(LinkPage::Strings));
    });
}

#[test]
fn what_is_not_saved_is_listed_and_dropping_it_all_is_one_step() {
    page(|h, app| {
        let of = Of::now(app, Language::English);
        app.string_drafts.set(of.key("0x01"), "Hi".into());
        app.string_drafts.set(DraftKey { language: "de".into(), ..of.key("0x02") }, "Tsch\u{fc}ss".into());
        app.string_drafts.show = Some(of.group());
        h.frames(app, 2).unwrap();
        press(h, app, &format!("{UNSAVED_PANE}###unsaved-1-0x01"));
        assert!(h.scene.find(&format!("{STRING_PANE}##string-words-0x01")).is_ok(), "a press goes to it");
        press(h, app, &format!("{TOOLS}##strings-drop-all"));
        assert!(app.string_drafts.is_empty());
        app.dispatch(Action::Undo);
        assert_eq!(app.string_drafts.len(), 2);
        press(h, app, &row_of("0x01"));
        press(h, app, &format!("{TOOLS}##string-back"));
        assert_eq!(app.string_drafts.len(), 1, "the other language's stays");
    });
}

#[test]
fn a_search_that_finds_nothing_says_so_and_gives_them_back() {
    page(|h, app| {
        press(h, app, &format!("{TOOLS}##strings-find"));
        step(h, app, Step::Type("goodbye".into()));
        assert!(h.scene.find(&row_of("0x01")).is_err() && h.scene.find(&row_of("0x02")).is_err(), "the game's words are not shown");
        press(h, app, &format!("{PAGE}###strings-all"));
        assert!(h.scene.find(&row_of("0x01")).is_ok());
    });
}

#[test]
fn inserting_a_button_uses_the_caret_and_one_undo_step() {
    page(|h, app| {
        press(h, app, &row_of("0x01"));
        press(h, app, &format!("{STRING_PANE}##string-words-0x01"));
        step(h, app, Step::Key(dear_imgui_rs::Key::Home, 1));
        step(h, app, Step::Key(dear_imgui_rs::Key::RightArrow, 1));
        press(h, app, &format!("{STRING_PANE}##string-quick-e102"));
        assert_eq!(draft(app).as_deref(), Some("H\u{e102}ello"));
        assert!(h.scene.find(&format!("{STRING_PANE}###string-own")).is_ok());
        press(h, app, &format!("{STRING_PANE}###string-revert"));
        assert!(draft(app).is_none());
        assert!(h.scene.find(&format!("{STRING_PANE}###string-own")).is_err());
        app.dispatch(Action::Undo);
        h.frames(app, 3).unwrap();
        assert_eq!(draft(app).as_deref(), Some("H\u{e102}ello"));
        assert!(h.scene.find(&format!("{STRING_PANE}###string-own")).is_ok());
    });
}

#[test]
fn changing_language_keeps_the_query_and_each_groups_draft() {
    page(|h, app| {
        press(h, app, &format!("{TOOLS}##strings-find"));
        step(h, app, Step::Type("greet".into()));
        press(h, app, &row_of("0x01"));
        press(h, app, &format!("{STRING_PANE}##string-quick-e100"));
        press(h, app, &format!("{STRING_PANE}###string-lang-de"));
        assert_eq!(app.menus_string_state()["query"], "greet");
        assert_eq!(app.menus_string_state()["language"], "de");
        assert!(h.scene.find(&format!("{STRING_PANE}###string-own")).is_err());
        assert!(h.scene.find(&row_of("0x02")).is_err());
        press(h, app, &format!("{STRING_PANE}##string-quick-e101"));
        let german = Of::now(app, Language::German);
        let english = Of::now(app, Language::English);
        assert_eq!(app.string_drafts.listed, Some(german.group()));
        assert!(matches!(app.save_action(), Ok(Action::SaveStrings)));
        assert_eq!(app.string_drafts.get(&german.key("0x01")), Some("Hallo\u{e101}"));
        assert_eq!(app.string_drafts.get(&english.key("0x01")), Some("Hello\u{e100}"));
        press(h, app, &format!("{STRING_PANE}###string-lang-en"));
        assert_eq!(app.string_drafts.listed, Some(english.group()));
        assert!(h.scene.find(&format!("{STRING_PANE}###string-own")).is_ok());
    });
}

#[test]
fn a_weapon_prompt_opens_the_players_hud_and_keeps_the_draft() {
    page(|h, app| {
        // Supply real HUD records to the fixture level. Its weapon has
        // its own reticle, but the biped is the one who sees the prompt.
        let mut bytes = hud_edit::fixture::build().0;
        let map = map::Map::from_reader(std::io::Cursor::new(&bytes)).unwrap();
        let weapon = map.tags().iter().find(|t| t.group.0 == *b"weap").unwrap().location.unwrap();
        let at = map.file_offset(weapon.address + 0xcc, 4).unwrap() as usize;
        bytes[at..at + 4].copy_from_slice(&1u32.to_le_bytes());
        let mut map = map::Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
        app.tags.load(&mut map).unwrap();
        app.tags.for_rev = Some(app.session.world_rev());
        let level = Of::now(app, Language::English).map.unwrap();
        app.set_loaded_map(&level);
        press(h, app, &format!("{TOOLS}##strings-find"));
        step(h, app, Step::Type("greet".into()));
        press(h, app, &row_of("0x01"));
        press(h, app, &format!("{STRING_PANE}##string-quick-e102"));
        press(h, app, &format!("{STRING_PANE}###string-use-0"));
        let state = app.menus_string_state();
        assert_eq!(state["uses"][0]["screen"], r"hud:invented\hud\player");
        assert_eq!(state["uses"][0]["state"], "Pickup prompt");
        assert_eq!(state["use"], 0);
        assert_eq!(state["query"], "greet");
        assert_eq!(draft(app).as_deref(), Some("Hello\u{e102}"));
        assert!(h.scene.find(&row_of("0x01")).is_ok());
        assert!(h.scene.find(&format!("{STRING_PANE}###string-own")).is_ok());
    });
}

#[test]
fn a_label_that_was_just_placed_waits_for_its_words() {
    page(|h, app| {
        app.sync_map_text();
        app.map_text.draft = Some(Label { id: 0, at: [1.0, 2.0, 3.0], text: String::new() });
        app.map_text.reveal = true;
        h.frames(app, 4).unwrap();
        assert!(app.map_text.front);
        step(h, app, Step::Type("Gate".into()));
        press(h, app, "pane-strings-label>###label-add");
        assert_eq!(app.map_text.labels().iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Gate"]);
        assert_eq!(app.edit_menu_text(true), "Undo Add a label");
        press(h, app, &format!("{LABELS}###label-1"));
        press(h, app, &format!("{LABEL_TOOLS}##label-delete"));
        assert!(app.map_text.labels().is_empty());
        app.dispatch(Action::Undo);
        assert_eq!(app.map_text.labels().len(), 1);
    });
}

#[test]
fn a_page_with_no_level_says_so() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.open_page("strings").unwrap();
    h.frames(&mut app, 4).unwrap();
    assert!(h.scene.find(&format!("{PAGE}###strings-closed")).is_ok());
}

#[test]
fn words_the_windows_font_cannot_show_are_told_from_those_it_can() {
    for shown in ["Battle Rifle", "Fusil à précision", "Hold \u{e102} to swap", ""] {
        assert!(side::letters_show(shown), "{shown}");
    }
    for hidden in ["バトルライフル", "배틀 라이플", "戰鬥步槍"] {
        assert!(!side::letters_show(hidden), "{hidden}");
    }
}
