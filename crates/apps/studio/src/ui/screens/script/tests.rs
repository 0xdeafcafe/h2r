//! The scripts of a level as a person works them, over an invented one: a
//! global `count`, a script `helper` and `main`, which calls it.

use dear_imgui_rs::Key;

use super::*;
use crate::app::map_cards_tests::Temp;
use crate::app::scripts::tests::scripted_source;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

const HELPER: &str = "pane-scripts-scripts>###script-Script(0)";
const MAIN: &str = "pane-scripts-scripts>###script-Script(1)";
const COUNT: &str = "(global short count 4)";

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap_or_else(|e| panic!("{part}: {e}"));
    frames(h, app, 3);
}

/// `test` on the page, with the game's executable beside the level or not.
fn page(name: &str, executable: bool, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new(name);
    let map = scripted_source(&t.0, executable);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    app.open_page("scripts").unwrap();
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

/// The name of the one shown.
fn on(app: &App) -> String {
    shown(app, |_, e, _| e.source.name.clone()).expect("one is shown")
}

/// Puts `text` in place of what is shown, as typing does.
fn typed(app: &App, text: &str) {
    shown(app, |_, _, d| d.replace(text)).expect("one is shown");
}

fn source(app: &App, name: &str) -> String {
    let l = app.scripts_loaded().unwrap();
    l.entry(l.find(name).unwrap()).unwrap().source.source.clone()
}

#[test]
fn the_page_has_its_list_its_text_and_its_panes() {
    page("scripts-page", true, |h, app| {
        for part in [
            "tools-scripts>##script-actions",
            "tools-scripts>##script-check",
            "tools-scripts>##script-revert",
            "tools-scripts>##script-insert",
            "tools-scripts>##script-open-in",
            "tools-scripts>###script-path-crumb-0",
            "tools-scripts>###script-path-crumb-1",
            "tools-scripts>##script-test",
            "screen-scripts>##script-text-true-count",
            "pane-scripts-scripts>##scripts-find",
            HELPER,
            MAIN,
            "win:pane-scripts-running",
            "win:pane-scripts-calls",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(h.scene.find("tools-scripts>###script-save").is_err());
        assert_eq!(on(app), "count", "the first one shows");
        let (band, _) = h.scene.find("pane-scripts-scripts>###scripts-group-start").unwrap();
        let (main, _) = h.scene.find(MAIN).unwrap();
        assert_eq!(band[3] - band[1], size::BAND);
        assert_eq!(main[1], band[3]);
        assert_eq!(main[3] - main[1], size::TREE_ROW);
    });
}

#[test]
fn a_press_in_the_list_shows_a_script_and_back_goes_back() {
    page("scripts-list", true, |h, app| {
        press(h, app, MAIN);
        assert_eq!(on(app), "main");
        assert!(h.scene.find("screen-scripts>##script-text-false-main").is_ok());
        press(h, app, "tools-scripts>##script-actions");
        press(h, app, "##script-back");
        assert_eq!(on(app), "count");
    });
}

#[test]
fn what_a_script_refers_to_and_what_uses_it_are_a_press_away() {
    page("scripts-links", true, |h, app| {
        press(h, app, HELPER);
        press(h, app, "pane-scripts-running>###script-properties");
        assert!(h.scene.find("pane-scripts-about>###script-free-name").is_ok());
        press(h, app, "pane-scripts-about>###script-use-Script(1)");
        assert_eq!(on(app), "main");
        let link = shown(app, |_, e, _| nav::references(&e.links).into_iter().find(|r| r.name == "helper").unwrap().link).unwrap();
        press(h, app, &format!("pane-scripts-about>###script-ref-{link}"));
        assert_eq!(on(app), "helper");
    });
}

#[test]
fn typing_is_kept_here_until_it_is_saved_to_the_level() {
    page("scripts-save", true, |h, app| {
        let was = source(app, "count");
        press(h, app, "screen-scripts>##script-text-true-count");
        h.step(app, &Step::Type("; mine".into())).unwrap();
        frames(h, app, 2);
        assert_eq!(unsaved(app), 1);
        assert_eq!(source(app, "count"), was, "the level does not have it yet");
        press(h, app, "tools-scripts>##script-revert");
        assert_eq!(unsaved(app), 0);
        assert_eq!(shown(app, |_, _, d| d.text.clone()), Some(was));

        typed(app, COUNT);
        frames(h, app, 2);
        press(h, app, "tools-scripts>###script-save");
        assert!(source(app, "count").contains('4'), "{}", source(app, "count"));
        assert_eq!(unsaved(app), 0);
        assert!(app.doc_can(crate::app::Doc::Map).0, "Undo takes it back");
    });
}

#[test]
fn a_change_stays_with_its_script_while_another_is_shown() {
    page("scripts-drafts", true, |h, app| {
        typed(app, COUNT);
        frames(h, app, 2);
        press(h, app, MAIN);
        assert_eq!(unsaved(app), 1);
        press(h, app, "tools-scripts>##script-actions");
        press(h, app, "##script-back");
        assert_eq!(shown(app, |_, _, d| d.text.clone()).as_deref(), Some(COUNT));
        assert_eq!(app.scripts.drafts.borrow().len(), 1, "main was only read");
    });
}

#[test]
fn a_check_says_what_is_wrong_and_a_press_goes_to_it() {
    page("scripts-check", true, |h, app| {
        typed(app, "(global short count nothing)");
        frames(h, app, 2);
        press(h, app, "tools-scripts>##script-check");
        assert!(matches!(shown(app, |_, _, d| said_of(app, d).cloned()).flatten(), Some(Outcome::Failed(_))));
        press(h, app, "pane-scripts-problems>###script-problem-0");
        assert!(shown(app, |_, _, d| d.caret.at).unwrap() > 0, "the cursor is at it");
        assert!(!source(app, "count").contains("nothing"));

        typed(app, COUNT);
        frames(h, app, 2);
        press(h, app, "tools-scripts>##script-check");
        assert!(matches!(shown(app, |_, _, d| said_of(app, d).cloned()).flatten(), Some(Outcome::Done(r)) if !r.applied));
        assert!(!source(app, "count").contains('4'), "a check changes nothing");
    });
}

#[test]
fn the_search_looks_in_the_text_and_says_when_nothing_has_it() {
    page("scripts-find", true, |h, app| {
        press(h, app, "pane-scripts-scripts>##scripts-find");
        h.step(app, &Step::Type("invented_watch".into())).unwrap();
        frames(h, app, 2);
        assert!(h.scene.find("pane-scripts-scripts>###script-line-Script(1)").is_ok(), "the line that has it");
        assert!(h.scene.find(HELPER).is_err());
        h.step(app, &Step::Type("zzz".into())).unwrap();
        frames(h, app, 2);
        press(h, app, "pane-scripts-scripts>###scripts-no-match");
        assert!(h.scene.find(HELPER).is_ok());
    });
}

#[test]
fn the_path_reveals_the_current_definition_after_a_search() {
    page("scripts-path", true, |h, app| {
        press(h, app, MAIN);
        press(h, app, "pane-scripts-scripts>##scripts-find");
        h.step(app, &Step::Type("nothing_matches_this".into())).unwrap();
        frames(h, app, 2);
        assert!(h.scene.find(MAIN).is_err());
        press(h, app, "tools-scripts>###script-path-crumb-0");
        assert!(h.scene.find(MAIN).is_ok());
        assert_eq!(on(app), "main");
    });
}

#[test]
fn new_asks_a_name_and_shows_what_it_made() {
    page("scripts-new", true, |h, app| {
        app.session.set_allow_growth(true);
        press(h, app, "tools-scripts>##script-actions");
        press(h, app, "##script-new");
        press(h, app, "##script-new-name");
        h.step(app, &Step::Type("door_opens".into())).unwrap();
        frames(h, app, 2);
        press(h, app, "###script-new-ok");
        assert_eq!(on(app), "door_opens");
        assert_eq!(shown(app, |_, e, _| e.kind.clone()).as_deref(), Some("startup"));
    });
}

#[test]
fn the_functions_are_found_and_put_in_at_the_cursor() {
    page("scripts-functions", true, |h, app| {
        press(h, app, HELPER);
        press(h, app, "pane-scripts-running>Functions");
        press(h, app, "pane-scripts-builtins>##builtins-find");
        h.step(app, &Step::Type("invented_watch".into())).unwrap();
        frames(h, app, 2);
        press(h, app, "pane-scripts-builtins>###builtin-2");
        let text = shown(app, |_, _, d| d.text.clone()).unwrap();
        assert!(text.contains("invented_watch <trigger_volume>"), "{text}");
        assert_eq!(unsaved(app), 1);
    });
}

#[test]
fn the_functions_are_by_what_they_are_for_and_the_unnamed_are_folded() {
    page("scripts-groups", true, |h, app| {
        press(h, app, "pane-scripts-running>Functions");
        // The invented names say nothing of what they are for.
        for part in ["builtins-other", "builtin-2", "builtins-unnamed"] {
            let part = format!("pane-scripts-builtins>###{part}");
            assert!(h.scene.find(&part).is_ok(), "{part}");
        }
        // By the whole id: those of 20 to 29 start as that of 2 does.
        let row = |h: &Headless, index: u16| {
            let id = format!("###builtin-{index}");
            h.scene.items.iter().any(|i| i.window.contains("pane-scripts-builtins") && i.label.ends_with(&id))
        };
        assert!(row(h, 2) && !row(h, 5), "the unnamed are folded");
        press(h, app, "pane-scripts-builtins>###builtins-unnamed");
        assert!(row(h, 2) && row(h, 5));
        press(h, app, "pane-scripts-builtins>###builtins-other");
        assert!(!row(h, 2) && row(h, 5), "the named are folded, the unnamed are not");
    });
}

#[test]
fn a_function_is_put_in_from_the_search_with_the_keys_alone() {
    page("scripts-functions-keys", true, |h, app| {
        press(h, app, HELPER);
        press(h, app, "pane-scripts-running>Functions");
        press(h, app, "pane-scripts-builtins>##builtins-find");
        h.step(app, &Step::Type("invented_".into())).unwrap();
        frames(h, app, 2);
        // By name: all, select, spawn, watch.
        for key in [Key::DownArrow, Key::DownArrow, Key::DownArrow, Key::UpArrow, Key::Enter] {
            h.step(app, &Step::Key(key, 1)).unwrap();
            frames(h, app, 2);
        }
        let text = shown(app, |_, _, d| d.text.clone()).unwrap();
        assert!(text.contains("invented_select <object_name>"), "{text}");
    });
}

#[test]
fn the_recordings_say_what_they_hold_and_which_one_does_not_read() {
    page("scripts-recordings", true, |h, app| {
        press(h, app, "pane-scripts-calls>Recordings");
        assert!(h.scene.find("pane-scripts-recordings>###recording-event-0").is_ok());
        press(h, app, "pane-scripts-recordings>###recording-1");
        assert!(h.scene.find("pane-scripts-recordings>###recording-event-0").is_err(), "it does not read");
    });
}

#[test]
fn the_game_is_asked_only_while_it_runs() {
    page("scripts-game", true, |h, app| {
        assert!(h.scene.items.iter().all(|i| !i.label.contains("script-hold")));
        press(h, app, "pane-scripts-running>###script-expression");
        press(h, app, "pane-scripts-game>##script-eval");
        h.step(app, &Step::Type("(+ 1 2)".into())).unwrap();
        h.step(app, &Step::Key(dear_imgui_rs::Key::Enter, 1)).unwrap();
        frames(h, app, 2);
        assert_eq!(app.scripts.evaluated, None, "no game is running");
    });
}

#[test]
fn without_the_executable_the_page_says_so_and_looks_again() {
    page("scripts-unread", false, |h, app| {
        assert!(app.scripts_loaded().is_err());
        assert!(h.scene.find("win:pane-scripts-scripts").is_err(), "a list of nothing is not shown");
        std::fs::write(app.data_root().with_file_name("default.xbe"), crate::app::scripts::tests::exe().xbe()).unwrap();
        press(h, app, "screen-scripts>###scripts-unread");
        assert!(app.scripts_loaded().is_ok(), "{:?}", app.scripts_loaded().err());
        assert!(h.scene.find(MAIN).is_ok());
    });
}

#[test]
fn a_level_with_no_scripts_offers_a_first_one() {
    page("scripts-none", true, |h, app| {
        if let Some(Ok(l)) = &mut app.scripts.state {
            l.entries.clear();
        }
        frames(h, app, 2);
        assert!(h.scene.find("win:pane-scripts-scripts").is_err());
        press(h, app, "screen-scripts>###scripts-none");
        assert!(h.scene.find("##script-new-name").is_ok());
    });
}

#[test]
fn a_report_says_what_saving_takes() {
    let r = crate::app::script_edit::Report {
        definitions: vec![("helper".into(), hs::Item::Script(0))],
        nodes: 3,
        freed: 3,
        reused: 2,
        grown: 1,
        new_strings: 0,
        grows: true,
        free_nodes: 0,
        applied: false,
    };
    let words = foot::report(&r);
    assert!(words.starts_with("Nothing is wrong with helper: 3 nodes") && words.contains("1 node added"), "{words}");
    assert!(words.ends_with("has to be on"), "{words}");
}
