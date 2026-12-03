//! `history.*` (docs/apps/studio/agent-api/agent-api-workspace.md, "Project history"):
//! the repository logic is `workspace::history`'s tests; here the wire
//! carries a bitmap and its sidecar through status, diff, stage, commit,
//! restore and the asset's log, and refuses a data root in the repository.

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
    } else if matches!(name, m::HISTORY_RESTORE | m::HISTORY_LOG) {
        call(api, app, m::HISTORY_STAGE, paths);
        call(api, app, m::HISTORY_COMMIT, json!({"message": "Notes"}));
        std::fs::write(root.join("notes.yaml"), "a: 2\n").unwrap();
    }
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
