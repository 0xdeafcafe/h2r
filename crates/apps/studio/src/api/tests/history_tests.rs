//! `history.*` (docs/apps/studio/project-history.md, "Agent API"):
//! the repository logic is `workspace::history`'s tests; here the wire
//! carries a bitmap and its sidecar through status, diff, stage, commit,
//! restore and the asset's log, forks and switches branches, refuses a
//! stale view, a data root in the repository and a switch under unsaved
//! Studio drafts.

use std::process::Command;

use super::*;

fn identify(root: &std::path::Path) {
    for (k, v) in [
        ("user.name", "Test Author"),
        ("user.email", "test@example.com"),
    ] {
        assert!(
            Command::new("git")
                .current_dir(root)
                .args(["config", k, v])
                .status()
                .unwrap()
                .success()
        );
    }
}

/// What each `history.*` example needs: a started project with a note.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp, name: &str) {
    let root = t.path("out/proj");
    call(
        api,
        app,
        m::HISTORY_NEW,
        json!({"root": root.display().to_string(), "id": "proj", "name": "Proj", "git": true}),
    );
    identify(&root);
    std::fs::write(root.join("notes.yaml"), "a: 1\n").unwrap();
    let paths = json!({"paths": ["notes.yaml"]});
    if matches!(name, m::HISTORY_COMMIT) {
        call(api, app, m::HISTORY_STAGE, paths);
    } else if matches!(
        name,
        m::HISTORY_RESTORE | m::HISTORY_LOG | m::HISTORY_BRANCH | m::HISTORY_BRANCHES | m::HISTORY_SWITCH
    ) {
        call(api, app, m::HISTORY_STAGE, paths);
        call(api, app, m::HISTORY_COMMIT, json!({"message": "Notes"}));
        if name == m::HISTORY_SWITCH {
            // A clean tree and a branch to switch to.
            call(api, app, m::HISTORY_BRANCH, json!({"name": "side"}));
        } else {
            std::fs::write(root.join("notes.yaml"), "a: 2\n").unwrap();
        }
    }
}

/// A started project with `notes.yaml` committed on its first branch.
fn committed(api: &mut Api, app: &mut App, t: &Temp) -> (std::path::PathBuf, String) {
    let root = t.path("out/proj");
    call(
        api,
        app,
        m::HISTORY_NEW,
        json!({"root": root.display().to_string(), "id": "proj", "name": "Proj", "git": true}),
    );
    identify(&root);
    std::fs::write(root.join("notes.yaml"), "a: 1\n").unwrap();
    call(api, app, m::HISTORY_STAGE, json!({}));
    call(api, app, m::HISTORY_COMMIT, json!({"message": "Start"}));
    let main = call(api, app, m::HISTORY_STATUS, json!({}))["branch"]
        .as_str()
        .unwrap()
        .to_owned();
    (root, main)
}

fn state(api: &mut Api, app: &mut App) -> String {
    call(api, app, m::HISTORY_STATUS, json!({}))["state"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_bitmap_and_its_sidecar_go_through_the_history_api() {
    let t = Temp::new("history-api");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(
        call(&mut api, &mut app, m::HISTORY_STATUS, json!({})),
        json!({"open": false})
    );
    assert_eq!(
        code_of(api.call(&mut app, m::HISTORY_STAGE, json!({}))),
        code::REFUSED
    );

    let root = t.path("out/art");
    let made = call(
        &mut api,
        &mut app,
        m::HISTORY_NEW,
        json!({"root": root.display().to_string(), "id": "art", "name": "Art", "git": true}),
    );
    assert_eq!(made["git"], json!(true));
    assert!(
        root.join("package.toml").is_file()
            && root.join(".gitignore").is_file()
            && root.join(".gitattributes").is_file()
    );
    identify(&root);
    // The first status: the manifest and the rules are there to review.
    let first = call(&mut api, &mut app, m::HISTORY_STATUS, json!({}));
    assert_eq!(first["has_commits"], json!(false));
    call(&mut api, &mut app, m::HISTORY_STAGE, json!({}));
    call(
        &mut api,
        &mut app,
        m::HISTORY_COMMIT,
        json!({"message": "Start the project"}),
    );

    let png = [0x89, b'P', b'N', b'G', 0, 0, 1].to_vec();
    std::fs::write(root.join("grip.png"), &png).unwrap();
    std::fs::write(root.join("grip.yaml"), "name: grip\nformat: dxt1\n").unwrap();
    call(&mut api, &mut app, m::HISTORY_STAGE, json!({}));
    call(
        &mut api,
        &mut app,
        m::HISTORY_COMMIT,
        json!({"message": "Grip bitmap"}),
    );

    let mut changed = png.clone();
    changed.push(2);
    std::fs::write(root.join("grip.png"), &changed).unwrap();
    std::fs::write(root.join("grip.yaml"), "name: grip\nformat: dxt5\n").unwrap();
    let status = call(&mut api, &mut app, m::HISTORY_STATUS, json!({}));
    let rows: Vec<(&str, &str)> = status["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["path"].as_str().unwrap(), e["unstaged"].as_str().unwrap()))
        .collect();
    assert_eq!(rows, [("grip.png", "modified"), ("grip.yaml", "modified")]);
    let side = call(
        &mut api,
        &mut app,
        m::HISTORY_DIFF,
        json!({"path": "grip.yaml"}),
    );
    assert!(side["text"].as_str().unwrap().contains("+format: dxt5"));
    let art = call(
        &mut api,
        &mut app,
        m::HISTORY_DIFF,
        json!({"path": "grip.png"}),
    );
    assert_eq!(
        (art["binary"].clone(), art["text"].clone()),
        (json!(true), json!(""))
    );

    call(
        &mut api,
        &mut app,
        m::HISTORY_STAGE,
        json!({"paths": ["grip.png", "grip.yaml"]}),
    );
    let id = call(
        &mut api,
        &mut app,
        m::HISTORY_COMMIT,
        json!({"message": "Repaint, DXT5"}),
    );
    assert_eq!(id["commit"].as_str().unwrap().len(), 40);
    let log = call(
        &mut api,
        &mut app,
        m::HISTORY_LOG,
        json!({"path": "grip.png"}),
    );
    let subjects: Vec<&str> = log["commits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["subject"].as_str().unwrap())
        .collect();
    assert_eq!(subjects, ["Repaint, DXT5", "Grip bitmap"]);

    // Edit again, then restore the sidecar and the bitmap.
    std::fs::write(root.join("grip.yaml"), "oops\n").unwrap();
    std::fs::write(root.join("grip.png"), b"oops").unwrap();
    call(
        &mut api,
        &mut app,
        m::HISTORY_RESTORE,
        json!({"paths": ["grip.png", "grip.yaml"]}),
    );
    assert_eq!(std::fs::read(root.join("grip.png")).unwrap(), changed);
    assert_eq!(
        std::fs::read_to_string(root.join("grip.yaml")).unwrap(),
        "name: grip\nformat: dxt5\n"
    );
    assert_eq!(
        call(&mut api, &mut app, m::HISTORY_STATUS, json!({}))["entries"],
        json!([])
    );
    // Nothing staged: a named refusal.
    assert_eq!(
        code_of(api.call(&mut app, m::HISTORY_COMMIT, json!({"message": "x"}))),
        code::REFUSED
    );
}

#[test]
fn a_history_root_holding_the_data_root_or_inside_a_checkout_is_refused() {
    let t = Temp::new("history-refusals");
    let mut app = app(&t);
    let mut api = Api::new();
    // The data root (`<temp>/data`), the folder that holds it, and one
    // under it.
    for root in [t.path("data"), t.path(""), t.path("data/packages/mine")] {
        let r = api.call(
            &mut app,
            m::HISTORY_START,
            json!({"root": root.display().to_string()}),
        );
        let e = r.as_ref().expect_err("refused").message.clone();
        assert_eq!(code_of(r), code::REFUSED);
        assert!(e.contains("never sits in a repository"), "{e}");
    }
    assert!(!t.path("data/.git").exists() && !t.path(".git").exists());
    // Nested inside a repository made for the project.
    let proj = t.path("out/proj");
    call(
        &mut api,
        &mut app,
        m::HISTORY_START,
        json!({"root": proj.display().to_string()}),
    );
    let r = api.call(
        &mut app,
        m::HISTORY_START,
        json!({"root": proj.join("inner").display().to_string()}),
    );
    assert!(
        r.as_ref()
            .expect_err("refused")
            .message
            .contains("inside the Git checkout")
    );
    assert!(!proj.join("inner/.git").exists());
    // A folder that is not a repository cannot be opened.
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::HISTORY_OPEN,
            json!({"root": t.path("out").display().to_string()})
        )),
        code::REFUSED
    );
}

#[test]
fn branches_fork_and_switch_through_the_history_api() {
    let t = Temp::new("history-branches");
    let mut app = app(&t);
    let mut api = Api::new();
    let (root, main) = committed(&mut api, &mut app, &t);
    let first = call(&mut api, &mut app, m::HISTORY_STATUS, json!({}))["head"]
        .as_str()
        .unwrap()
        .to_owned();

    // Pending work, then a fork here that switches: nothing is lost.
    std::fs::write(root.join("notes.yaml"), "a: 2\n").unwrap();
    let s = state(&mut api, &mut app);
    let b = call(
        &mut api,
        &mut app,
        m::HISTORY_BRANCH,
        json!({"name": "try", "switch": true, "expect": s}),
    );
    assert_eq!((b["name"].clone(), b["current"].clone()), (json!("try"), json!(true)));
    assert_eq!(std::fs::read_to_string(root.join("notes.yaml")).unwrap(), "a: 2\n");
    assert_eq!(app.history.status.as_ref().unwrap().branch.as_deref(), Some("try"));
    assert_eq!(app.history.result, None, "agent calls leave the window's line alone");
    call(&mut api, &mut app, m::HISTORY_STAGE, json!({}));
    call(&mut api, &mut app, m::HISTORY_COMMIT, json!({"message": "Try a: 2"}));

    // The window's lists: branches, current first, and the recent commits.
    let list = call(&mut api, &mut app, m::HISTORY_BRANCHES, json!({}));
    assert_eq!(list["branch"], "try");
    let names: Vec<&str> = list["branches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["try", main.as_str()]);
    let recent = call(&mut api, &mut app, m::HISTORY_LOG, json!({}));
    assert_eq!(recent["path"], Value::Null);
    assert_eq!(recent["commits"][0]["subject"], "Try a: 2");
    assert_eq!(recent["commits"][0]["branches"], json!(["try"]));
    assert_eq!(recent["commits"][1]["branches"], json!([main]));
    assert_eq!(app.history.recent.len(), 2);

    // A fork from the first commit, not switched to.
    let old = call(
        &mut api,
        &mut app,
        m::HISTORY_BRANCH,
        json!({"name": "from-start", "from": first}),
    );
    assert_eq!((old["head"].clone(), old["current"].clone()), (json!(first), json!(false)));

    // Pending edit: a switch that moves files is refused, nothing changes.
    std::fs::write(root.join("notes.yaml"), "a: 3\n").unwrap();
    let r = api.call(&mut app, m::HISTORY_SWITCH, json!({"name": main}));
    let e = r.as_ref().unwrap_err().message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(e.contains("notes.yaml"), "{e}");
    assert_eq!(std::fs::read_to_string(root.join("notes.yaml")).unwrap(), "a: 3\n");
    // Nor does a fork elsewhere that would switch leave a branch behind.
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::HISTORY_BRANCH,
            json!({"name": "elsewhere", "from": first, "switch": true})
        )),
        code::REFUSED
    );
    assert!(!app.history.branches.iter().any(|b| b.name == "elsewhere"));
    call(&mut api, &mut app, m::HISTORY_RESTORE, json!({"paths": ["notes.yaml"]}));

    // Clean: the switch moves the files.
    let s = state(&mut api, &mut app);
    let sw = call(&mut api, &mut app, m::HISTORY_SWITCH, json!({"name": main, "expect": s}));
    assert_eq!(sw, json!({"branch": main, "moved": true}));
    assert_eq!(std::fs::read_to_string(root.join("notes.yaml")).unwrap(), "a: 1\n");
    // Remote-looking, option-looking and unknown names are refused.
    for bad in ["origin/try", "--force", "nope"] {
        assert_eq!(
            code_of(api.call(&mut app, m::HISTORY_SWITCH, json!({"name": bad}))),
            code::REFUSED,
            "{bad}"
        );
    }
}

#[test]
fn a_stale_view_is_refused_for_every_edit() {
    let t = Temp::new("history-stale");
    let mut app = app(&t);
    let mut api = Api::new();
    let (root, _main) = committed(&mut api, &mut app, &t);
    std::fs::write(root.join("notes.yaml"), "a: 2\n").unwrap();
    let seen = state(&mut api, &mut app);
    // Edited again after the diff was looked at.
    std::fs::write(root.join("notes.yaml"), "a: 2, and more since\n").unwrap();
    for (method, params) in [
        (m::HISTORY_STAGE, json!({"expect": seen})),
        (m::HISTORY_UNSTAGE, json!({"expect": seen})),
        (m::HISTORY_RESTORE, json!({"paths": ["notes.yaml"], "expect": seen})),
        (m::HISTORY_COMMIT, json!({"message": "x", "expect": seen})),
        (m::HISTORY_BRANCH, json!({"name": "late", "expect": seen})),
        (m::HISTORY_SWITCH, json!({"name": "late", "expect": seen})),
    ] {
        let r = api.call(&mut app, method, params);
        let e = r.as_ref().expect_err(method).message.clone();
        assert_eq!(code_of(r), code::REFUSED, "{method}");
        assert!(e.contains("changed since it was read"), "{method}: {e}");
    }
    // The newer edit is still there: the stale restore discarded nothing.
    assert_eq!(
        std::fs::read_to_string(root.join("notes.yaml")).unwrap(),
        "a: 2, and more since\n"
    );
    let now = state(&mut api, &mut app);
    call(&mut api, &mut app, m::HISTORY_STAGE, json!({"expect": now}));
}

#[test]
fn unsaved_studio_drafts_are_named_and_block_a_switch_that_moves_files() {
    let t = Temp::new("history-drafts");
    let mut app = app(&t);
    let mut api = Api::new();
    let (root, main) = committed(&mut api, &mut app, &t);
    call(&mut api, &mut app, m::HISTORY_BRANCH, json!({"name": "side", "switch": true}));
    std::fs::write(root.join("side.yaml"), "side: 1\n").unwrap();
    call(&mut api, &mut app, m::HISTORY_STAGE, json!({}));
    call(&mut api, &mut app, m::HISTORY_COMMIT, json!({"message": "Side"}));

    // A tag edit held in Studio: a draft, not a file of the project.
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": "itmc", "path": "+0x8", "value": 7}));
    assert!(app.is_dirty());
    let status = call(&mut api, &mut app, m::HISTORY_STATUS, json!({}));
    assert_eq!(status["entries"], json!([]), "a draft is outside source control");
    assert!(!status["drafts"].as_array().unwrap().is_empty(), "{status}");

    // A commit says the drafts are not in it.
    std::fs::write(root.join("side.yaml"), "side: 2\n").unwrap();
    call(&mut api, &mut app, m::HISTORY_STAGE, json!({}));
    let c = call(&mut api, &mut app, m::HISTORY_COMMIT, json!({"message": "Side 2"}));
    assert!(!c["drafts"].as_array().unwrap().is_empty(), "{c}");

    let restore = api.call(&mut app, m::HISTORY_RESTORE, json!({"paths": ["side.yaml"]}));
    assert_eq!(code_of(restore), code::REFUSED);

    // A switch that moves files is refused; a fork here is not.
    let r = api.call(&mut app, m::HISTORY_SWITCH, json!({"name": main}));
    let e = r.as_ref().unwrap_err().message.clone();
    assert_eq!(code_of(r), code::REFUSED);
    assert!(e.contains("unsaved drafts"), "{e}");
    assert!(root.join("side.yaml").is_file());
    call(&mut api, &mut app, m::HISTORY_BRANCH, json!({"name": "keep", "switch": true}));

    // Undone, nothing is held: the switch goes.
    call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": "tags"}));
    assert!(app.history_drafts().is_empty());
    call(&mut api, &mut app, m::HISTORY_SWITCH, json!({"name": main}));
    assert!(!root.join("side.yaml").exists());
}

#[test]
fn the_window_says_what_each_control_did() {
    let t = Temp::new("history-window");
    let mut app = app(&t);
    let mut api = Api::new();
    let (root, _main) = committed(&mut api, &mut app, &t);
    crate::api::history_command(&mut app, m::HISTORY_BRANCH, json!({"name": "look", "switch": true}));
    let said = app.history.result.clone().unwrap().unwrap();
    assert!(said.starts_with("Forked look at ") && said.ends_with("switched to it"), "{said}");
    std::fs::write(root.join("notes.yaml"), "a: 9\n").unwrap();
    // A stale state from the window: refused, said, and nothing staged.
    crate::api::history_command(&mut app, m::HISTORY_STAGE, json!({"expect": "0000000000000000"}));
    let why = app.history.result.clone().unwrap().unwrap_err();
    assert!(why.contains("refresh"), "{why}");
    let status = call(&mut api, &mut app, m::HISTORY_STATUS, json!({}));
    assert_eq!(status["entries"][0]["path"], "notes.yaml");
    assert_eq!(status["entries"][0].get("staged"), None);
    // With the state just read, the same control goes.
    let fresh = status["state"].clone();
    crate::api::history_command(&mut app, m::HISTORY_STAGE, json!({"expect": fresh}));
    assert_eq!(app.history.result, Some(Ok("1 staged".to_owned())));
}
