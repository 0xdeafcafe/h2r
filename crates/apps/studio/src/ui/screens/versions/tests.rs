//! The Versions page as a person works it, over an invented project: one
//! file committed, then changed, and one that is new.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;
use crate::api::history_command;
use crate::app::graph::tests::Temp;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button as Press, Step};

const NOTES: &str = "screen-versions>##versions-working-notes.yaml";

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Press::Left)).unwrap_or_else(|e| panic!("{part}: {e}"));
    frames(h, app, 3);
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

fn has(h: &Headless, part: &str) -> bool {
    h.scene.find(part).is_ok()
}

fn project(app: &mut App, root: &Path) {
    history_command(app, m::HISTORY_START, json!({"root": root.display().to_string()}));
    for (name, value) in [("user.name", "Test Author"), ("user.email", "test@example.com")] {
        assert!(Command::new("git").current_dir(root).args(["config", name, value]).status().unwrap().success());
    }
    std::fs::write(root.join("notes.yaml"), "a: 1\n").unwrap();
    history_command(app, m::HISTORY_STAGE, json!({}));
    history_command(app, m::HISTORY_COMMIT, json!({"message": "Start"}));
    std::fs::write(root.join("notes.yaml"), "a: 2\n").unwrap();
    std::fs::write(root.join("new.yaml"), "b: 1\n").unwrap();
}

/// `test` on the page, with the project open or not.
fn page(name: &str, open: bool, test: impl FnOnce(&mut Headless, &mut App, PathBuf)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new(name);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let root = t.path("project");
    if open {
        project(&mut app, &root);
    }
    app.open_page("git").unwrap();
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app, root);
}

fn sides(app: &App) -> (usize, usize) {
    let status = app.history.status.as_ref().unwrap();
    (staged(status), unstaged(status))
}

#[test]
fn a_project_starts_in_a_folder() {
    page("versions-start", false, |h, app, root| {
        assert!(!has(h, "win:pane-versions-past"), "nothing to list yet");
        press(h, app, "screen-versions>##versions-folder");
        h.step(app, &Step::Type(root.display().to_string())).unwrap();
        frames(h, app, 2);
        press(h, app, "screen-versions>##versions-start");
        assert_eq!(app.history.root.as_deref().and_then(Path::file_name), root.file_name());
        for part in ["win:pane-versions-past", "win:pane-versions-commit", "win:pane-versions-diff"] {
            assert!(has(h, part), "{part}");
        }
        press(h, app, "tools-versions>##versions-other");
        assert!(app.history.root.is_none() && root.join(".git").is_dir(), "it is put away, not deleted");
        assert!(has(h, "screen-versions>##versions-folder"));
    });
}

#[test]
fn a_file_goes_in_the_next_commit_with_the_keys_and_is_committed() {
    page("versions-commit", true, |h, app, _| {
        assert_eq!(sides(app), (0, 2), "the page read the folder when it came up");
        key(h, app, Key::DownArrow);
        assert_eq!(files::picked(app), Some(("new.yaml".into(), Side::Working)));
        key(h, app, Key::DownArrow);
        assert_eq!(files::picked(app), Some(("notes.yaml".into(), Side::Working)));
        key(h, app, Key::S);
        assert_eq!(files::picked(app), Some(("notes.yaml".into(), Side::Staged)));
        assert_eq!(sides(app), (1, 1));
        key(h, app, Key::C);
        h.step(app, &Step::Type("Two".into())).unwrap();
        frames(h, app, 2);
        press(h, app, "pane-versions-commit>##versions-commit");
        assert_eq!(app.history.recent.first().map(|c| c.subject.as_str()), Some("Two"));
        assert_eq!(sides(app), (0, 1));
    });
}

#[test]
fn a_box_puts_the_two_files_in_the_next_commit_and_takes_them_out() {
    page("versions-box", true, |h, app, _| {
        let box_files = |h: &mut Headless, app: &mut App, side: &str| {
            let first = h.scene.find(&format!("###versions-{side}-new.yaml")).unwrap().1;
            let last = h.scene.find(&format!("###versions-{side}-notes.yaml")).unwrap().1;
            for (at, down) in [(first, false), (first, true), (last, true), (last, false)] {
                h.mouse(at, down);
                frames(h, app, 2);
            }
        };
        box_files(h, app, "working");
        assert_eq!(sides(app), (0, 2), "picking files leaves the index alone");
        key(h, app, Key::S);
        assert_eq!(sides(app), (2, 0));
        box_files(h, app, "staged");
        key(h, app, Key::S);
        assert_eq!(sides(app), (0, 2));
    });
}

#[test]
fn a_file_is_put_back_only_after_the_question() {
    page("versions-back", true, |h, app, root| {
        let text = || std::fs::read_to_string(root.join("notes.yaml")).unwrap();
        press(h, app, NOTES);
        key(h, app, Key::Delete);
        press(h, app, "##versions-put-back-cancel");
        assert_eq!(text(), "a: 2\n");
        key(h, app, Key::Delete);
        press(h, app, "##versions-put-back-ok");
        assert_eq!(text(), "a: 1\n");
        // A new file has nothing to go back to.
        press(h, app, "screen-versions>##versions-working-new.yaml");
        key(h, app, Key::Delete);
        assert!(!has(h, "##versions-put-back-ok") && root.join("new.yaml").is_file());
    });
}

#[test]
fn a_branch_starts_here_and_keeps_what_changed() {
    page("versions-branch", true, |h, app, root| {
        let main = app.history.status.as_ref().unwrap().branch.clone().unwrap();
        press(h, app, "tools-versions>##versions-branch");
        h.step(app, &Step::Type("try".into())).unwrap();
        frames(h, app, 2);
        press(h, app, "##versions-branch-ok");
        assert_eq!(app.history.status.as_ref().unwrap().branch.as_deref(), Some("try"));
        assert_eq!(std::fs::read_to_string(root.join("notes.yaml")).unwrap(), "a: 2\n");
        // Back again: the two are at one commit, so nothing is lost.
        press(h, app, &format!("pane-versions-past>##versions-branch-{main}"));
        press(h, app, "tools-versions>##versions-switch");
        assert_eq!(app.history.status.as_ref().unwrap().branch, Some(main));
    });
}

#[test]
fn an_edit_carries_the_state_that_is_shown() {
    page("versions-stale", true, |h, app, root| {
        // The folder changes after it was read.
        std::fs::write(root.join("notes.yaml"), "a: 3, and more\n").unwrap();
        press(h, app, "tools-versions>##versions-stage-all");
        assert!(matches!(&app.history.result, Some(Err(_))), "{:?}", app.history.result);
        press(h, app, "tools-versions>##versions-read");
        assert_eq!(app.history.result, None);
        press(h, app, "tools-versions>##versions-stage-all");
        assert_eq!(sides(app), (2, 0));
    });
}
