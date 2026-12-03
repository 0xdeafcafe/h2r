//! `history.*`: the project history in Git (docs/apps/studio/project-history.md,
//! docs/apps/studio/agent-api/agent-api-workspace.md, "Project history"). The authoring root
//! is a folder of its own, never the data root; the work is
//! `workspace::history` over the `git` command, and the History window
//! (`ui::history`) sends the same calls through `Action::HistoryCommand`.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use studio_proto::{code, method as m};
use workspace::history::{self, Error, Repo};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

pub struct History;

impl Provider for History {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::HISTORY_NEW,
                "Make a project folder at `root` (a package.toml for package `id`, the existing package model) and, with `git`, start its history there: `git init`, a .gitignore that leaves derived maps and packages out and a .gitattributes that puts PNG, WAV and other binary art through Git LFS when the user has set LFS up (Studio runs no LFS host). The history is then open. REFUSED when root exists, is inside another checkout, or holds or lies inside the data root or tag tree",
                r#"{"root":"string (a new folder)","id":"string (package id)","name":"string","git?":"boolean (start the history, default false)"}"#,
                r#"{"root":"string","package":"string","git":"boolean"}"#,
                r#"{"root":"$OUT/mine","id":"mine","name":"Mine","git":true}"#,
            ),
            def(
                m::HISTORY_START,
                "Start a history in the folder `root` (made when missing): git init, the ignore and attribute rules, no commit. REFUSED when it already is a repository, is inside one (Studio never nests repositories: open that one), or holds or lies inside the data root or tag tree. The history is then open",
                r#"{"root":"string"}"#,
                r#"{"root":"string","branch":"string|null"}"#,
                r#"{"root":"$OUT/started"}"#,
            ),
            def(
                m::HISTORY_OPEN,
                "Open the repository `root` is in (its top becomes the history's root). REFUSED when it is no repository, or holds or lies inside the data root or tag tree",
                r#"{"root":"string"}"#,
                r#"{"root":"string","branch":"string|null"}"#,
                r#"{"root":"$OUT/proj"}"#,
            ),
            def(
                m::HISTORY_STATUS,
                "The open history: its root, branch, whether any commit exists and every changed path, each with `staged` (index against HEAD) and `unstaged` (working copy against the index, or untracked) as added, modified, deleted, renamed, untracked or conflicted. `open` is false with none open",
                "{}",
                r#"{"open":"boolean","root?":"string","branch?":"string|null","has_commits?":"boolean","entries?":"[{path,from?,staged?,unstaged?}]"}"#,
                "{}",
            ),
            def(
                m::HISTORY_DIFF,
                "A path's unified text diff: the working copy against the index, or the index against HEAD with `staged`; a new file shows whole. A bitmap or sound (or its LFS pointer) is `binary` with no text. Selects the path in the History window",
                r#"{"path":"string (relative to the root)","staged?":"boolean"}"#,
                r#"{"path":"string","staged":"boolean","binary":"boolean","text":"string","added":"integer","removed":"integer"}"#,
                r#"{"path":"notes.yaml"}"#,
            ),
            def(
                m::HISTORY_STAGE,
                "Stage the paths (every change with none): additions, edits and deletions",
                r#"{"paths?":"[string]"}"#,
                r#"{"staged":"integer (paths staged in all now)"}"#,
                r#"{"paths":["notes.yaml"]}"#,
            ),
            def(
                m::HISTORY_UNSTAGE,
                "Take the paths out of the index (all with none), leaving the files as they are",
                r#"{"paths?":"[string]"}"#,
                r#"{"staged":"integer (paths staged in all now)"}"#,
                r#"{"paths":["notes.yaml"]}"#,
            ),
            def(
                m::HISTORY_COMMIT,
                "Commit what is staged with `message`. REFUSED with an empty message, nothing staged, a conflicted path, or no Git author identity (the message says how to set it)",
                r#"{"message":"string"}"#,
                r#"{"commit":"string (the full id)","short":"string"}"#,
                r#"{"message":"First notes"}"#,
            ),
            def(
                m::HISTORY_RESTORE,
                "Put the paths back as the last commit has them, in the index and the working copy: edits are discarded and a deleted file returns; a staged addition is only unstaged. REFUSED for a new file that is not staged (nothing to restore)",
                r#"{"paths":"[string]"}"#,
                r#"{"restored":"[string]"}"#,
                r#"{"paths":["notes.yaml"]}"#,
            ),
            def(
                m::HISTORY_LOG,
                "The commits that changed `path` (an asset, or its sidecar), newest first, following renames: id, short id, author, ISO date and subject",
                r#"{"path":"string","limit?":"integer (default 50)"}"#,
                r#"{"path":"string","commits":"[{id,short,author,date,subject}]"}"#,
                r#"{"path":"notes.yaml"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        method
            .starts_with("history.")
            .then(|| call(app, method, &P(params)))
    }
}

/// The window's controls: the answer lands in `app.history.result`.
pub(crate) fn history_command(app: &mut App, method: &'static str, params: Value) {
    let answer = call(app, method, &P(&params));
    app.history.result = Some(match &answer {
        Ok(v) => Ok(match method {
            m::HISTORY_COMMIT => format!("committed {}", v["short"].as_str().unwrap_or_default()),
            _ => method.to_owned(),
        }),
        Err(e) => Err(e.message.clone()),
    });
    if let Err(e) = answer {
        app.error(e.message);
    }
}

fn failed(e: Error) -> agent_proto::RpcError {
    err(
        if matches!(e, Error::Refused(_)) {
            code::REFUSED
        } else {
            code::FAILED
        },
        e.to_string(),
    )
}

fn paths(p: &P, key: &str) -> Result<Vec<String>, agent_proto::RpcError> {
    match p.get(key) {
        None => Ok(Vec::new()),
        Some(v) => v
            .as_array()
            .and_then(|a| a.iter().map(|s| s.as_str().map(str::to_owned)).collect())
            .ok_or_else(|| {
                err(
                    code::INVALID_PARAMS,
                    format!("{key}: expected a list of path strings"),
                )
            }),
    }
}

fn repo(app: &App) -> Result<Repo, agent_proto::RpcError> {
    let root = app.history.root.as_deref().ok_or_else(|| {
        err(
            code::REFUSED,
            "no history is open: history.new, history.start or history.open first",
        )
    })?;
    Repo::open(root).map_err(failed)
}

/// Refuses an authoring root that holds or lies inside the game data.
fn apart(app: &App, root: &Path) -> Result<(), agent_proto::RpcError> {
    history::refuse_data_root(root, &app.data_root(), &app.tags_root()).map_err(failed)
}

/// Opens `repo` in the window: the root, a fresh status, nothing selected.
fn opened(app: &mut App, repo: &Repo) -> Result<Value, agent_proto::RpcError> {
    app.history.root = Some(repo.root().to_path_buf());
    app.history.diff = None;
    app.history.log = None;
    app.history.shown = true;
    let status = repo.status().map_err(failed)?;
    let answer = json!({"root": status.root, "branch": status.branch});
    app.history.status = Some(status);
    Ok(answer)
}

/// The status read again after a change, for the window.
fn refresh(app: &mut App, repo: &Repo) -> Result<usize, agent_proto::RpcError> {
    let status = repo.status().map_err(failed)?;
    let staged = status.entries.iter().filter(|e| e.staged.is_some()).count();
    app.history.status = Some(status);
    // A diff shown may be stale now.
    if let Some(d) = &app.history.diff
        && let Ok(fresh) = repo.diff(&d.path.clone(), d.staged)
    {
        app.history.diff = Some(fresh);
    }
    Ok(staged)
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::HISTORY_NEW => {
            let root = PathBuf::from(p.str("root")?);
            let (id, name) = (p.str("id")?, p.str("name")?);
            if !content::package::valid_slug(id) {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("{id:?} is not a package id: lowercase letters, digits and '-'"),
                ));
            }
            if root.exists() {
                return Err(err(
                    code::REFUSED,
                    format!("{} exists: choose a new folder", root.display()),
                ));
            }
            apart(app, &root)?;
            let git = p.bool("git")?;
            if git {
                // Refuse a nested root before anything is written.
                if let Some(parent) = workspace::project::git_checkout(&root) {
                    return Err(err(
                        code::REFUSED,
                        format!(
                            "{} is inside the Git checkout {}: open that one, or choose another folder",
                            root.display(),
                            parent.display()
                        ),
                    ));
                }
            }
            std::fs::create_dir_all(&root)
                .map_err(|e| err(code::FAILED, format!("{}: {e}", root.display())))?;
            let manifest = format!(
                "[package]\nformat = {}\nid = {id:?}\nname = {name:?}\n",
                content::package::PACKAGE_FORMAT
            );
            std::fs::write(root.join(content::package::MANIFEST_FILE), manifest)
                .map_err(|e| err(code::FAILED, format!("{}: {e}", root.display())))?;
            if git {
                let repo = history::init(&root).map_err(failed)?;
                opened(app, &repo)?;
            }
            Ok(json!({"root": root.display().to_string(), "package": id, "git": git}))
        }
        m::HISTORY_START => {
            let root = PathBuf::from(p.str("root")?);
            apart(app, &root)?;
            let repo = history::init(&root).map_err(failed)?;
            opened(app, &repo)
        }
        m::HISTORY_OPEN => {
            let dir = PathBuf::from(p.str("root")?);
            apart(app, &dir)?;
            let repo = Repo::open(&dir).map_err(failed)?;
            apart(app, repo.root())?;
            opened(app, &repo)
        }
        m::HISTORY_STATUS => {
            let Some(root) = app.history.root.clone() else {
                return Ok(json!({"open": false}));
            };
            let repo = Repo::open(&root).map_err(failed)?;
            refresh(app, &repo)?;
            let s = app.history.status.as_ref().expect("status just read");
            Ok(json!({
                "open": true, "root": s.root, "branch": s.branch,
                "has_commits": s.has_commits, "entries": s.entries,
            }))
        }
        m::HISTORY_DIFF => {
            let r = repo(app)?;
            let d = r.diff(p.str("path")?, p.bool("staged")?).map_err(failed)?;
            let v = serde_json::to_value(&d).expect("a diff is JSON");
            app.history.diff = Some(d);
            app.history.shown = true;
            Ok(v)
        }
        m::HISTORY_STAGE | m::HISTORY_UNSTAGE => {
            let r = repo(app)?;
            let list = paths(p, "paths")?;
            if method == m::HISTORY_STAGE {
                r.stage(&list)
            } else {
                r.unstage(&list)
            }
            .map_err(failed)?;
            Ok(json!({"staged": refresh(app, &r)?}))
        }
        m::HISTORY_COMMIT => {
            let r = repo(app)?;
            let id = r.commit(p.str("message")?).map_err(failed)?;
            refresh(app, &r)?;
            Ok(json!({"commit": id, "short": id.chars().take(8).collect::<String>()}))
        }
        m::HISTORY_RESTORE => {
            let r = repo(app)?;
            let list = paths(p, "paths")?;
            r.restore(&list).map_err(failed)?;
            refresh(app, &r)?;
            Ok(json!({"restored": list}))
        }
        m::HISTORY_LOG => {
            let r = repo(app)?;
            let path = p.str("path")?;
            let commits = r.history(path, p.opt_usize("limit")?).map_err(failed)?;
            let v = json!({"path": path, "commits": commits});
            app.history.log = Some((path.to_owned(), commits));
            app.history.shown = true;
            Ok(v)
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}
