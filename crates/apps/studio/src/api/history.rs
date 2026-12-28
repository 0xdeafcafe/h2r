//! `history.*`: the project history in Git (docs/apps/studio/project-history.md,
//! "Agent API"). The authoring root is a folder of its own, never the data
//! root; the work is `workspace::history` over the `git` command, and the
//! package’s Keep in Git controls (`ui::screens::package::repository`) sends the same calls through
//! `Action::HistoryCommand`. Every call works in the repository opened or
//! started here; none pushes, forces or touches another repository.
//! Edits take the `state` the caller read (`expect`) and are refused once
//! it no longer holds; a switch that moves files is refused while Studio
//! holds unsaved drafts (`App::history_drafts`), which are not files yet.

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
                "Make a project folder at `root` (a package.toml for package `id`, the existing package model) and, with `git`, start its history there: `git init`, a .gitignore that leaves derived maps and packages out and a .gitattributes that puts PNG, WAV and other binary art through Git LFS when the user has set LFS up (ick runs no LFS host). The history is then open. REFUSED when root exists, is inside another checkout, or holds or lies inside the data root or tag tree",
                r#"{"root":"string (a new folder)","id":"string (package id)","name":"string","git?":"boolean (start the history, default false)"}"#,
                r#"{"root":"string","package":"string","git":"boolean"}"#,
                r#"{"root":"$OUT/mine","id":"mine","name":"Mine","git":true}"#,
            ),
            def(
                m::HISTORY_START,
                "Start a history in the folder `root` (made when missing): git init, the ignore and attribute rules, no commit. REFUSED when it already is a repository, is inside one (ick never nests repositories: open that one), or holds or lies inside the data root or tag tree. The history is then open",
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
                "The open history: its root, branch, HEAD's commit, whether any commit exists and every changed path, each with `staged` (index against HEAD) and `unstaged` (working copy against the index, or untracked) as added, modified, deleted, renamed, untracked or conflicted. `state` fingerprints all of it (and each changed file's size and time): pass it as `expect` to an edit so a view gone stale is refused. `drafts` are the documents with unsaved ick edits, not files yet, so outside the history until saved. `open` is false with none open",
                "{}",
                r#"{"open":"boolean","root?":"string","branch?":"string|null","head?":"string|null","has_commits?":"boolean","entries?":"[{path,from?,staged?,unstaged?}]","state?":"string","drafts":"[string]"}"#,
                "{}",
            ),
            def(
                m::HISTORY_DIFF,
                "A path's unified text diff: the working copy against the index, or the index against HEAD with `staged`; a new file shows whole. A bitmap or sound (or its LFS pointer) is `binary` with no text. Selects the path in the Versions page",
                r#"{"path":"string (relative to the root)","staged?":"boolean"}"#,
                r#"{"path":"string","staged":"boolean","binary":"boolean","text":"string","added":"integer","removed":"integer"}"#,
                r#"{"path":"notes.yaml"}"#,
            ),
            def(
                m::HISTORY_STAGE,
                "Stage the paths (every change with none): additions, edits and deletions. REFUSED when `expect` is no longer the status's state",
                r#"{"paths?":"[string]","expect?":"string (history.status state)"}"#,
                r#"{"staged":"integer (paths staged in all now)"}"#,
                r#"{"paths":["notes.yaml"]}"#,
            ),
            def(
                m::HISTORY_UNSTAGE,
                "Take the paths out of the index (all with none), leaving the files as they are. REFUSED when `expect` is no longer the status's state",
                r#"{"paths?":"[string]","expect?":"string (history.status state)"}"#,
                r#"{"staged":"integer (paths staged in all now)"}"#,
                r#"{"paths":["notes.yaml"]}"#,
            ),
            def(
                m::HISTORY_COMMIT,
                "Commit what is staged with `message`. Unsaved ick drafts are not in it (`drafts` names them: save them, then commit again). REFUSED with an empty message, nothing staged, a conflicted path, no Git author identity (the message says how to set it), or when `expect` is no longer the status's state",
                r#"{"message":"string","expect?":"string (history.status state)"}"#,
                r#"{"commit":"string (the full id)","short":"string","drafts":"[string]"}"#,
                r#"{"message":"First notes"}"#,
            ),
            def(
                m::HISTORY_RESTORE,
                "Put the paths back as the last commit has them, in the index and the working copy: edits are discarded and a deleted file returns; a staged addition is only unstaged. REFUSED for a new file that is not staged (nothing to restore), or when `expect` is no longer the status's state (the file changed again since it was looked at)",
                r#"{"paths":"[string]","expect?":"string (history.status state)"}"#,
                r#"{"restored":"[string]"}"#,
                r#"{"paths":["notes.yaml"]}"#,
            ),
            def(
                m::HISTORY_LOG,
                "The commits that changed `path` (an asset, or its sidecar), newest first, following renames: id, short id, author, ISO date and subject. With no `path`, the project's last commits from HEAD (default 30), each with the local `branches` at it",
                r#"{"path?":"string","limit?":"integer (default 50, 30 with no path)"}"#,
                r#"{"path":"string|null","commits":"[{id,short,author,date,subject,branches?}]"}"#,
                r#"{"path":"notes.yaml"}"#,
            ),
            def(
                m::HISTORY_BRANCHES,
                "The local branches, the current one first, then newest first: name, commit (`head`, `short`), `current`, and the commit's subject and date. ick lists no remote branches",
                "{}",
                r#"{"branch":"string|null","branches":"[{name,head,short,current,subject,date}]"}"#,
                "{}",
            ),
            def(
                m::HISTORY_BRANCH,
                "Fork the local branch `name` at `from` (a commit id or local branch; HEAD with none) and, with `switch`, switch to it. Forking at HEAD and switching keeps every pending change. REFUSED before the first commit, for a name Git does not accept or one taken, for a `from` naming no commit, when `expect` is no longer the status's state, and with `switch` whenever history.switch would refuse (checked before the branch is made)",
                r#"{"name":"string","from?":"string (commit id or branch)","switch?":"boolean","expect?":"string (history.status state)"}"#,
                r#"{"name":"string","head":"string","short":"string","current":"boolean","subject":"string","date":"string"}"#,
                r#"{"name":"try-dxt5","switch":true}"#,
            ),
            def(
                m::HISTORY_SWITCH,
                "Switch to the local branch `name` without losing anything. A branch at HEAD's commit always switches (pending changes stay). Another is REFUSED with a tracked file changed or staged, a conflict, a merge or rebase under way, commits on a detached HEAD that no branch holds, unsaved ick drafts (save or close them first), when Git would overwrite an untracked file, or when `expect` is no longer the status's state. Never forces, never fetches",
                r#"{"name":"string","expect?":"string (history.status state)"}"#,
                r#"{"branch":"string","moved":"boolean (files changed)"}"#,
                r#"{"name":"side"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        method
            .starts_with("history.")
            .then(|| call(app, method, &P(params)))
    }
}

/// The page's controls: the answer lands in `app.history.result`. One that
/// only shows something says nothing, and leaves what an edit said; reading
/// the folder again takes that away.
pub(crate) fn history_command(app: &mut App, method: &'static str, params: Value) {
    let answer = call(app, method, &P(&params));
    match &answer {
        Ok(_) if matches!(method, m::HISTORY_DIFF | m::HISTORY_LOG | m::HISTORY_BRANCHES) => {}
        Ok(_) if method == m::HISTORY_STATUS => app.history.result = None,
        Ok(v) => app.history.result = Some(Ok(said(method, v))),
        Err(e) => app.history.result = Some(Err(e.message.clone())),
    }
    if let Err(e) = answer {
        app.error(e.message);
    }
}

/// What the page says after a control worked.
fn said(method: &str, v: &Value) -> String {
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    match method {
        m::HISTORY_COMMIT => {
            let drafts = v["drafts"].as_array().map_or(0, Vec::len);
            if drafts == 0 {
                format!("Committed {}", s("short"))
            } else {
                format!(
                    "Committed {}. {drafts} unsaved ick draft{} not in it: save, then commit again",
                    s("short"),
                    if drafts == 1 { " is" } else { "s are" }
                )
            }
        }
        m::HISTORY_BRANCH if v["current"] == json!(true) => {
            format!("Forked {} at {} and switched to it", s("name"), s("short"))
        }
        m::HISTORY_BRANCH => format!("Forked {} at {}", s("name"), s("short")),
        m::HISTORY_SWITCH => format!("On {}", s("branch")),
        m::HISTORY_STAGE | m::HISTORY_UNSTAGE => format!("{} staged", v["staged"]),
        m::HISTORY_RESTORE => format!(
            "Restored {}",
            v["restored"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
                .unwrap_or_default()
        ),
        m::HISTORY_START | m::HISTORY_OPEN => format!("Opened {}", s("root")),
        _ => method.to_owned(),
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
    let data = app.data_root();
    if let Some(id) = app.package_document.id()
        && id != crate::app::patch_store::SCRATCH
        && let Some(read) = app.package_as_read(id)
        && read["editable"] == true
        && read["from_disc"] != true
        && let Some(dir) = read["dir"].as_str()
        && let Ok(dir) = hostfs::canonicalize(dir)
        && let Ok(packages) = hostfs::canonicalize(data.join("packages"))
        && dir.parent() == Some(packages.as_path())
        && hostfs::canonicalize(root).is_ok_and(|at| at == dir)
    {
        return Ok(());
    }
    history::refuse_data_root(root, &data, &app.tags_root()).map_err(failed)
}

/// Opens `repo` in the window: the root, a fresh status, nothing selected.
fn opened(app: &mut App, repo: &Repo) -> Result<Value, agent_proto::RpcError> {
    app.history.root = Some(repo.root().to_path_buf());
    app.history.diff = None;
    app.history.log = None;
    refresh(app, repo)?;
    let status = app.history.status.as_ref().expect("status just read");
    Ok(json!({"root": status.root, "branch": status.branch}))
}

/// Refuses an edit made from a view that no longer holds: `expect` is the
/// `state` of the status the caller read.
fn guard(repo: &Repo, p: &P) -> Result<(), agent_proto::RpcError> {
    match p.opt_str("expect")? {
        Some(state) => repo.expect(state).map(drop).map_err(failed),
        None => Ok(()),
    }
}

/// Refuses a switch that moves files while Studio holds unsaved drafts:
/// the files under them would change and the drafts would save over them.
fn drafts_block(app: &App) -> Result<(), agent_proto::RpcError> {
    let drafts = app.history_drafts();
    if drafts.is_empty() {
        return Ok(());
    }
    Err(err(
        code::REFUSED,
        format!(
            "ick has unsaved drafts ({}): they are not files yet, and a switch would change the files under them. Save or close them first, or fork a branch here (that keeps everything)",
            drafts.join(", ")
        ),
    ))
}

/// The status, branches and recent commits read again after a change, for
/// the window.
fn refresh(app: &mut App, repo: &Repo) -> Result<usize, agent_proto::RpcError> {
    let status = repo.status().map_err(failed)?;
    let staged = status.entries.iter().filter(|e| e.staged.is_some()).count();
    app.history.status = Some(status);
    app.history.branches = repo.branches().map_err(failed)?;
    app.history.recent = repo.recent(None).map_err(failed)?;
    // A diff shown may be stale now.
    if let Some(d) = &app.history.diff
        && let Ok(fresh) = repo.diff(&d.path.clone(), d.staged)
    {
        app.history.diff = Some(fresh);
    }
    Ok(staged)
}

/// A read or a file change in the open package can change its document.
fn refresh_package(app: &mut App, repo: &Repo) {
    let dir = app.package_document.read.as_ref().and_then(|read| read["dir"].as_str());
    if dir.and_then(|dir| hostfs::canonicalize(dir).ok()).is_some_and(|dir| dir == repo.root()) {
        app.packages_changed();
        app.refresh_package_document();
    }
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
            refresh_package(app, &repo);
            let s = app.history.status.as_ref().expect("status just read");
            Ok(json!({
                "open": true, "root": s.root, "branch": s.branch, "head": s.head,
                "has_commits": s.has_commits, "entries": s.entries, "state": s.state,
                "drafts": app.history_drafts(),
            }))
        }
        m::HISTORY_DIFF => {
            let r = repo(app)?;
            let d = r.diff(p.str("path")?, p.bool("staged")?).map_err(failed)?;
            let v = serde_json::to_value(&d).expect("a diff is JSON");
            app.history.diff = Some(d);
            Ok(v)
        }
        m::HISTORY_STAGE | m::HISTORY_UNSTAGE => {
            let r = repo(app)?;
            let list = paths(p, "paths")?;
            guard(&r, p)?;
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
            let message = p.str("message")?;
            guard(&r, p)?;
            let id = r.commit(message).map_err(failed)?;
            refresh(app, &r)?;
            refresh_package(app, &r);
            Ok(json!({
                "commit": id, "short": id.chars().take(8).collect::<String>(),
                "drafts": app.history_drafts(),
            }))
        }
        m::HISTORY_RESTORE => {
            let r = repo(app)?;
            let list = paths(p, "paths")?;
            guard(&r, p)?;
            if !app.history_drafts().is_empty() {
                return Err(err(code::REFUSED, "Save or close unsaved ick drafts before restoring files"));
            }
            r.restore(&list).map_err(failed)?;
            refresh(app, &r)?;
            refresh_package(app, &r);
            Ok(json!({"restored": list}))
        }
        m::HISTORY_LOG => {
            let r = repo(app)?;
            let limit = p.opt_usize("limit")?;
            let Some(path) = p.opt_str("path")? else {
                let commits = r.recent(limit).map_err(failed)?;
                let v = json!({"path": null, "commits": commits});
                app.history.recent = commits;
                return Ok(v);
            };
            let commits = r.history(path, limit).map_err(failed)?;
            let v = json!({"path": path, "commits": commits});
            app.history.log = Some((path.to_owned(), commits));
            Ok(v)
        }
        m::HISTORY_BRANCHES => {
            let r = repo(app)?;
            refresh(app, &r)?;
            let branch = app.history.status.as_ref().and_then(|s| s.branch.clone());
            Ok(json!({"branch": branch, "branches": app.history.branches}))
        }
        m::HISTORY_BRANCH => {
            let r = repo(app)?;
            let name = p.str("name")?;
            let from = p.opt_str("from")?;
            let switch = p.bool("switch")?;
            guard(&r, p)?;
            if switch {
                let head = r.resolve("HEAD");
                let at = from.map_or(head.clone(), |f| r.resolve(f));
                if at.is_some() && at != head {
                    drafts_block(app)?;
                }
            }
            let made = r.fork(name, from, switch);
            // A refused switch may still have made the branch: show it.
            refresh(app, &r)?;
            let b = made.map_err(failed)?;
            if switch {
                refresh_package(app, &r);
            }
            Ok(serde_json::to_value(&b).expect("a branch is JSON"))
        }
        m::HISTORY_SWITCH => {
            let r = repo(app)?;
            let name = p.str("name")?;
            guard(&r, p)?;
            let moved = r.switch_moves(name).map_err(failed)?;
            if moved {
                drafts_block(app)?;
            }
            let done = r.switch(name);
            refresh(app, &r)?;
            done.map_err(failed)?;
            // Files changed: the diff and log shown were of the old branch.
            if moved {
                app.history.diff = None;
                app.history.log = None;
                refresh_package(app, &r);
            }
            Ok(json!({"branch": name.trim(), "moved": moved}))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}
