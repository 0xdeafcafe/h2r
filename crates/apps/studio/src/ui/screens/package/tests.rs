//! The Package screen as a person works it: what stands in it, and what a
//! press and a typed word do.

use super::*;
use crate::app::changes_rows::RowKey;
use crate::app::package_share::tests::{EDIT_ITEM, package};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str, button: Button) {
    h.step(app, &Step::Click(part.to_owned(), button)).unwrap();
    frames(h, app, 3);
}

/// `test` on what the package `mine` is made of, which is one tag's file.
fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let data = dir.0.join("data");
    package(&data, "", EDIT_ITEM);
    let mut app = App::new();
    app.set_data_root(data);
    app.dispatch(Action::OpenAsset { asset: "package:mine".into(), map: None });
    frames(&mut h, &mut app, 4);
    app.changes_page.view = View::Files;
    frames(&mut h, &mut app, 2);
    test(&mut h, &mut app);
}

/// `test` on what Unsorted changes: a tag twice, and a script. Saves go to
/// `br`.
fn changed(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let t = crate::app::graph::tests::Temp::new(name);
    let mut app = crate::headless::package_shots::changes_app(&t);
    app.dispatch(Action::OpenAsset { asset: format!("package:{SCRATCH}"), map: None });
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

/// The card of the thing whose first change is `row`.
fn card(app: &App, row: &str) -> String {
    let at = app.past.holds.things().iter().position(|h| h.keys[0] == RowKey::parse(row));
    format!("changes-cards>###changes-card-{}", at.unwrap_or_else(|| panic!("nothing is changed by {row}")))
}

#[test]
fn it_opens_on_what_it_changes_and_a_card_shows_before_and_after() {
    changed("package-changes", |h, app| {
        let tag = card(app, "p-0001");
        let script = card(app, "item:rules/slayer_pro.rules");
        for part in [
            "win:pane-package-packages",
            "win:pane-package-compare",
            "##changes-view-2",
            "##changes-past",
            "pane-package-about>##package-name",
            &tag,
            &script,
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        press(h, app, &tag, Button::Left);
        let picked: Vec<String> = app.changes_page.picked().iter().map(RowKey::word).collect();
        assert_eq!(picked, ["p-0001", "p-0002"], "a thing is all that changes it");
        assert!(h.scene.find("###history-value-0").is_ok(), "its values stand under it");
        assert!(h.scene.find("pane-package-about>##package-name").is_err(), "the pane is of what is picked");
        press(h, app, &script, Button::Left);
        assert_eq!(app.changes_page.picked().len(), 1);
        assert!(h.scene.find("win:history-text").is_ok(), "its lines, though the game has none");
        key(h, app, Key::Escape);
        assert!(app.changes_page.picked().is_empty());
        assert!(h.scene.find("pane-package-about>##package-name").is_ok(), "it is of the package again");
    });
}

#[test]
fn the_kind_filter_applies_to_the_pictures_and_the_table() {
    changed("package-filter", |h, app| {
        let script = card(app, "item:rules/slayer_pro.rules");
        let tag = card(app, "p-0001");
        press(h, app, &script, Button::Left);
        press(h, app, "##changes-kind-1", Button::Left);
        assert!(h.scene.find(&script).is_ok());
        assert!(h.scene.find(&tag).is_err());
        key(h, app, Key::L);
        assert!(app.changes_page.list);
        assert_eq!(app.changes_page.lead(), Some(&RowKey::parse("item:rules/slayer_pro.rules")));
        assert!(h.scene.find("changes-table>##changes-row-item:rules/slayer_pro.rules").is_ok());
        assert!(h.scene.find("changes-table>##changes-row-p-0001-0").is_err());
        press(h, app, "##changes-kind-0", Button::Left);
        assert!(h.scene.find("changes-table>##changes-row-p-0001-0").is_ok());
    });
}

#[test]
fn one_value_goes_back_to_the_games_own_and_its_change_with_it() {
    changed("package-value-back", |h, app| {
        let tag = card(app, "p-0001");
        press(h, app, &tag, Button::Left);
        press(h, app, "###history-value-0", Button::Left);
        let left = app.patches_read(SCRATCH).unwrap();
        assert_eq!(left.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["p-0002"]);
        assert_eq!(app.changes_page.picked().len(), 1, "what is left of it is still the one in front");
    });
}

#[test]
fn the_keys_go_from_card_to_card_and_turn_off_move_and_change_the_view() {
    changed("package-card-keys", |h, app| {
        let script = card(app, "item:rules/slayer_pro.rules");
        press(h, app, &script, Button::Left);
        let first = app.changes_front().expect("the card pressed");
        key(h, app, Key::DownArrow);
        assert_ne!(app.changes_front(), Some(first), "the next group's");
        key(h, app, Key::UpArrow);
        assert_eq!(app.changes_front(), Some(first));
        let tag = card(app, "p-0001");
        press(h, app, &tag, Button::Left);
        key(h, app, Key::O);
        assert!(app.patches_read(SCRATCH).unwrap().iter().all(|p| !p.on), "all of it is off");
        key(h, app, Key::O);
        key(h, app, Key::M);
        press(h, app, "##changes-move-to-lockout-night", Button::Left);
        press(h, app, "##changes-move-ok", Button::Left);
        assert_eq!(app.patches_read("lockout-night").unwrap().len(), 2);
        key(h, app, Key::Key4);
        assert_eq!(app.changes_page.view, View::Files);
        assert!(h.scene.find("screen-package>###package-item-0").is_ok(), "each item, by its kind");
        key(h, app, Key::Key1);
        assert_eq!(app.changes_page.view, View::Changes);
        press(h, app, "##changes-list", Button::Left);
        assert!(h.scene.find("changes-table>##changes-row-item:rules/slayer_pro.rules").is_ok(), "rows in place of cards");
    });
}

#[test]
fn another_package_and_its_history_are_a_press_away() {
    changed("package-to-another", |h, app| {
        press(h, app, "changes-packs>##changes-pack-br", Button::Left);
        assert_eq!((app.package_document.id(), app.changes_package().as_str()), (Some("br"), "br"));
        press(h, app, "##changes-past", Button::Left);
        assert_eq!(app.front_page(), Page::Link(crate::app::shell::LinkPage::History));
        assert_eq!(app.past.page.filter.package.as_deref(), Some("Reach BR"));
    });
}

#[test]
fn a_package_starts_its_own_repository_from_about() {
    page("package-repository", |h, app| {
        let root = app.data_root().join(::workspace::PACKAGES_DIR).join("mine");
        press(h, app, "##package-keep-in-git", Button::Left);
        assert!(h.scene.find("win:###package-repository").is_ok());
        press(h, app, "##versions-start", Button::Left);
        assert_eq!(app.history.root, Some(root.canonicalize().unwrap()));
        assert!(root.join(".git").is_dir());
        assert_eq!(app.front_page(), Page::Doc(Doc::Package));
        assert!(h.scene.find("##versions-stage-all").is_ok());
    });
}

#[test]
fn a_box_puts_the_two_package_files_in_the_next_commit_and_takes_them_out() {
    use crate::api::history_command;
    use std::process::Command;

    page("package-repository-box", |h, app| {
        let root = app.data_root().join(::workspace::PACKAGES_DIR).join("mine");
        press(h, app, "##package-keep-in-git", Button::Left);
        press(h, app, "##versions-start", Button::Left);
        for (name, value) in [("user.name", "Test Author"), ("user.email", "test@example.com")] {
            assert!(Command::new("git").current_dir(&root).args(["config", name, value]).status().unwrap().success());
        }
        history_command(app, studio_proto::method::HISTORY_STAGE, json!({}));
        history_command(app, studio_proto::method::HISTORY_COMMIT, json!({"message": "Start"}));
        std::fs::write(root.join("new.yaml"), "a: 1\n").unwrap();
        std::fs::write(root.join("notes.yaml"), "b: 2\n").unwrap();
        history_command(app, studio_proto::method::HISTORY_STATUS, json!({}));
        frames(h, app, 3);

        let sides = |app: &App| {
            let status = app.history.status.as_ref().unwrap();
            let staged = status.entries.iter().filter(|e| e.staged.is_some()).count();
            let working = status.entries.iter().filter(|e| e.unstaged.is_some()).count();
            (staged, working)
        };
        let box_files = |h: &mut Headless, app: &mut App, side: &str| {
            let first = h.scene.find(&format!("###versions-{side}-new.yaml")).unwrap().1;
            let last = h.scene.find(&format!("###versions-{side}-notes.yaml")).unwrap().1;
            for (at, down) in [(first, false), (first, true), (last, true), (last, false)] {
                h.mouse(at, down);
                frames(h, app, 2);
            }
        };
        assert_eq!(sides(app), (0, 2));
        box_files(h, app, "working");
        key(h, app, Key::Escape);
        assert!(h.scene.find("win:###package-repository").is_ok(), "Escape clears the box selection first");
        assert_eq!(sides(app), (0, 2));
        box_files(h, app, "working");
        key(h, app, Key::S);
        assert_eq!(sides(app), (2, 0));
        box_files(h, app, "staged");
        key(h, app, Key::S);
        assert_eq!(sides(app), (0, 2));
    });
}

#[test]
fn the_page_has_its_tools_its_cards_and_its_panes() {
    page("package-parts", |h, app| {
        for part in [
            "win:screen-package",
            "win:pane-package-about",
            "tools-package>##changes-view-3",
            "tools-package>##package-send",
            "screen-package>###package-item-0",
            "pane-package-about>##package-name",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(has_keys(app));
        press(h, app, "tools-package>##changes-view-3", Button::Left);
        assert_eq!(app.changes_page.view, View::Sharing);
        assert!(h.scene.find("win:pane-package-share-items").is_ok());
        assert!(h.scene.find("pane-package-sharing>###package-share").is_ok(), "Share shows what goes, and sends nothing");
        assert!(!app.live_account.busy());
    });
}

#[test]
fn the_listing_edits_the_title_without_sharing_or_renaming_the_package_id() {
    page("package-listing-title", |h, app| {
        press(h, app, "##changes-view-3", Button::Left);
        assert!(h.scene.find("##share-file-0").is_ok());
        h.step(app, &Step::Click("##package-name".into(), Button::Double)).unwrap();
        h.step(app, &Step::Type("Harbour".into())).unwrap();
        key(h, app, Key::Enter);
        assert_eq!(app.package_document.name(), Some("Harbour"));
        assert_eq!(app.package_document.id(), Some("mine"));
        assert!(!app.live_account.busy());
        assert!(h.scene.find("##package-listing-picture-menu").is_ok());
        press(h, app, "##changes-view-2", Button::Left);
        assert_eq!(app.changes_page.view, View::Files);
        assert!(h.scene.find("###package-item-0").is_ok());
        assert!(h.scene.find("##share-file-0").is_err());
    });
}

#[test]
fn newer_words_have_a_button_that_sends_them_and_is_gone_after() {
    const UPDATE: &str = "pane-package-sharing>###package-update";
    const SHARE: &str = "pane-package-sharing>###package-share";
    /// Frames until the pane has `part`: Live answers on a thread.
    fn wait(h: &mut Headless, app: &mut App, part: &str) {
        for _ in 0..2000 {
            frames(h, app, 1);
            if h.scene.find(part).is_ok() && !app.live_account.busy() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("no {part}");
    }
    page("package-words", |h, app| {
        app.live_account = crate::app::live_account::tests::admin();
        app.share_now("mine").unwrap();
        press(h, app, "tools-package>##changes-view-3", Button::Left);
        wait(h, app, SHARE);
        assert!(h.scene.find(UPDATE).is_err(), "nothing is newer");

        app.dispatch(Action::PackageCommand {
            method: m::PACKAGE_SET,
            params: json!({"id": "mine", "path": "description", "value": "Better"}),
        });
        wait(h, app, UPDATE);
        assert!(h.scene.find(SHARE).is_err(), "one button does one thing");
        press(h, app, UPDATE, Button::Left);
        wait(h, app, SHARE);
        assert!(h.scene.find(UPDATE).is_err(), "Live has them");
        let (_, how) = app.live_account.shared.clone().expect("told");
        assert_eq!(how.unwrap().words, [crate::app::package_share::Part::Description]);
    });
}

#[test]
fn a_new_name_typed_in_its_field_is_the_packages() {
    page("package-name", |h, app| {
        h.step(app, &Step::Click("pane-package-about>##package-name".into(), Button::Double)).unwrap();
        h.step(app, &Step::Type("Harbour".into())).unwrap();
        frames(h, app, 2);
        assert_eq!(app.package_document.name(), Some("Mine"), "not while it is being typed");
        h.step(app, &Step::Key(Key::Enter, 1)).unwrap();
        frames(h, app, 3);
        assert_eq!(app.package_document.name(), Some("Harbour"));
        assert_eq!(app.package_document.receipt.as_deref(), Some("Renamed Mine to Harbour. Package ID stays mine."));
    });
}

#[test]
fn f2_on_a_package_tab_keeps_its_name_only_on_return() {
    page("package-tab-name", |h, app| {
        let tab = "##document-tabs>###document-Package";
        press(h, app, tab, Button::Left);
        key(h, app, Key::F2);
        h.step(app, &Step::Type("Discard".into())).unwrap();
        key(h, app, Key::Escape);
        assert_eq!(app.package_document.name(), Some("Mine"));

        press(h, app, tab, Button::Left);
        key(h, app, Key::F2);
        h.step(app, &Step::Type("Harbour".into())).unwrap();
        assert_eq!(app.package_document.name(), Some("Mine"));
        key(h, app, Key::Enter);
        assert_eq!(app.package_document.name(), Some("Harbour"));
        assert_eq!(app.package_document.id(), Some("mine"));
    });
}

#[test]
fn an_item_is_taken_out_from_its_menu() {
    page("package-out", |h, app| {
        press(h, app, "screen-package>###package-item-0", Button::Right);
        press(h, app, "###menu-package-item-out", Button::Left);
        let left = app.package_document.read.as_ref().unwrap()["items"].as_array().unwrap().len();
        assert_eq!(left, 0, "{:?}", app.package_document.result);
        assert!(app.data_root().join("packages/mine/edits/kit.yaml").is_file(), "its file stays");
    });
}

/// Beside a document that is not the package's own page: a press on an item
/// or on the package opens it, and a search leaves what has its words.
#[test]
fn the_package_saves_go_to_stands_beside_a_document() {
    page("package-beside", |h, app| {
        app.dispatch(Action::PackageCommand { method: m::PACKAGE_TARGET, params: json!({"id": "mine"}) });
        frames(h, app, 2);
        h.studio.shell.pick("package");
        frames(h, app, 3);
        let second = |name: &str| name.contains("pane-package-package") && !name.contains("pane-package-packages");
        assert!(!h.scene.windows.iter().any(|w| second(&w.name)), "on its own page the tab is the list of packages");
        let tabs: Vec<_> = h.scene.items.iter().filter(|i| i.label.starts_with("Package")).map(|i| i.label.clone()).collect();
        assert_eq!(tabs.iter().filter(|l| l.contains("package-left")).count(), 1, "one tab at the left: {tabs:?}");

        app.open_page("strings").unwrap();
        frames(h, app, 3);
        h.studio.shell.pick("package");
        frames(h, app, 3);
        assert!(h.scene.find("###package-beside").is_ok(), "the package by its name");
        assert!(h.scene.find("###package-beside-item-0").is_ok());
        press(h, app, "###package-beside-Tags", Button::Left);
        assert!(h.scene.find("###package-beside-item-0").is_err(), "its group is folded");
        press(h, app, "###package-beside-Tags", Button::Left);
        assert!(h.scene.find("###package-beside-item-0").is_ok());
        press(h, app, "###package-beside", Button::Left);
        assert_eq!(app.front_page(), Page::Doc(Doc::Package));
    });
}

#[test]
fn what_an_ai_noted_is_read_put_right_and_taken_away() {
    use crate::app::assistant_notes::{By, NoteEdit};
    page("package-ai-notes", |h, app| {
        app.assistants.change_notes("mine", By::Assistant, &[NoteEdit::Add("The red base is called Alpha".into())]).unwrap();
        frames(h, app, 2);
        // The text on this tab includes the number of notes, which changes below.
        let tab = h.scene.items.iter()
            .find(|i| i.label.starts_with("AI notes"))
            .and_then(|i| i.label.find("###").map(|at| i.label[at..].to_owned()))
            .expect("the pane has a tab");
        press(h, app, &tab, Button::Left);
        h.screenshot(app, 3, &std::env::temp_dir().join("studio-package-shots").join("package-ai-notes.png")).unwrap();
        // A new one is typed, and kept once the field is left.
        press(h, app, "pane-package-ai-notes>##package-note-new", Button::Left);
        h.step(app, &Step::Type("Night, never day".into())).unwrap();
        frames(h, app, 2);
        assert_eq!(app.assistants.notes("mine").len(), 1, "not while it is being typed");
        press(h, app, &tab, Button::Left);
        let notes = app.assistants.notes("mine");
        assert_eq!((notes.len(), notes[1].by, notes[1].text.as_str()), (2, By::Owner, "Night, never day"));
        // One the owner changes is theirs.
        press(h, app, "pane-package-ai-notes>##package-note-1", Button::Left);
        h.step(app, &Step::Type("!".into())).unwrap();
        press(h, app, &tab, Button::Left);
        assert_eq!(app.assistants.notes("mine")[0].by, By::Owner);
        press(h, app, "pane-package-ai-notes>##package-note-1-out", Button::Left);
        assert_eq!(app.assistants.notes("mine").len(), 1);
        press(h, app, "pane-package-ai-notes>##package-note-undo", Button::Left);
        assert_eq!(app.assistants.notes("mine").len(), 2);
        assert!(h.scene.find("pane-package-ai-notes>##package-note-1").is_ok());
        let files = app.data_root().join("packages/mine");
        let kept = walk(&files).into_iter().filter(|file| std::fs::read_to_string(file).is_ok_and(|text| text.contains("never day")));
        assert_eq!(kept.count(), 0, "no package holds a note");
    });
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let there = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path());
    there.flat_map(|path| if path.is_dir() { walk(&path) } else { vec![path] }).collect()
}
