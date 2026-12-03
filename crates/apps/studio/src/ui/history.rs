//! The History window: the authoring repository's status, a text diff of the
//! path selected, stage and unstage, commit, restore and the commits of one
//! asset (docs/apps/studio/project-history.md). Every control is a
//! `history.*` call (`api::history`).

use dear_imgui_rs::{Condition, Ui};
use serde_json::json;
use studio_proto::method as m;
use workspace::history::Change;

use crate::app::{Action, App};
use crate::theme;

#[derive(Default)]
pub(super) struct HistoryUi {
    /// Where **Start history** makes its repository.
    folder: String,
    message: String,
}

fn command(actions: &mut Vec<Action>, method: &'static str, params: serde_json::Value) {
    actions.push(Action::HistoryCommand { method, params });
}

fn word(c: Change) -> &'static str {
    match c {
        Change::Added => "A",
        Change::Modified => "M",
        Change::Deleted => "D",
        Change::Renamed => "R",
        Change::Untracked => "?",
        Change::Conflicted => "U",
        Change::Other => "~",
    }
}

pub(super) fn window(ui: &Ui, app: &App, st: &mut HistoryUi, actions: &mut Vec<Action>) {
    if !app.history.shown {
        return;
    }
    let mut open = true;
    ui.window("History###history")
        .size([520.0, 640.0], Condition::FirstUseEver)
        .opened(&mut open)
        .build(|| body(ui, app, st, actions));
    if !open {
        actions.push(Action::HistoryWindow(false));
    }
}

fn body(ui: &Ui, app: &App, st: &mut HistoryUi, actions: &mut Vec<Action>) {
    let h = &app.history;
    match &h.result {
        Some(Ok(text)) => ui.text_colored(theme::OK, text),
        Some(Err(why)) => ui.text_wrapped(why),
        None => {}
    }
    let (Some(root), Some(status)) = (&h.root, &h.status) else {
        ui.text_wrapped(
            "Keep a project's history in Git: a folder of its own (never the data root). Studio writes the ignore rules for built maps and the LFS attributes for art. No account or remote is needed.",
        );
        ui.input_text("Folder", &mut st.folder)
            .hint("/path/to/project")
            .build();
        let folder = st.folder.trim().to_owned();
        let _disabled = ui.begin_disabled_with_cond(folder.is_empty());
        if ui.button("Start history here") {
            command(actions, m::HISTORY_START, json!({"root": folder}));
        }
        ui.same_line();
        if ui.button("Open existing") {
            command(actions, m::HISTORY_OPEN, json!({"root": folder}));
        }
        return;
    };
    ui.text(format!(
        "{}  ·  {}",
        status.branch.as_deref().unwrap_or("detached HEAD"),
        root.display()
    ));
    if !status.has_commits {
        ui.text_disabled("No commits yet: stage the files and review the first commit.");
    }
    if ui.button("Refresh") {
        command(actions, m::HISTORY_STATUS, json!({}));
    }
    ui.same_line();
    if ui.button("Stage all") {
        command(actions, m::HISTORY_STAGE, json!({}));
    }
    ui.same_line();
    if ui.button("Unstage all") {
        command(actions, m::HISTORY_UNSTAGE, json!({}));
    }
    ui.separator();
    if status.entries.is_empty() {
        ui.text_disabled("Nothing changed since the last commit.");
    }
    for e in &status.entries {
        let staged = e.staged.map_or(" ", word);
        let unstaged = e.unstaged.map_or(" ", word);
        let shown = h.diff.as_ref().is_some_and(|d| d.path == e.path);
        if ui
            .selectable_config(format!("{staged}{unstaged}  {}##hist-{}", e.path, e.path))
            .selected(shown)
            .build()
        {
            command(
                actions,
                m::HISTORY_DIFF,
                json!({"path": e.path, "staged": e.unstaged.is_none()}),
            );
        }
        if let Some(_menu) = ui.begin_popup_context_item() {
            if ui.menu_item("Stage") {
                command(actions, m::HISTORY_STAGE, json!({"paths": [e.path]}));
            }
            if ui.menu_item("Unstage") {
                command(actions, m::HISTORY_UNSTAGE, json!({"paths": [e.path]}));
            }
            if ui.menu_item("History of this asset") {
                command(actions, m::HISTORY_LOG, json!({"path": e.path}));
            }
            if ui.menu_item("Restore (discard changes)") {
                command(actions, m::HISTORY_RESTORE, json!({"paths": [e.path]}));
            }
        }
    }
    ui.separator();
    ui.input_text("Message", &mut st.message)
        .hint("What changed")
        .build();
    let staged = status.entries.iter().any(|e| e.staged.is_some());
    let _disabled = ui.begin_disabled_with_cond(!staged || st.message.trim().is_empty());
    if ui.button("Commit staged") {
        command(
            actions,
            m::HISTORY_COMMIT,
            json!({"message": st.message.trim()}),
        );
        st.message.clear();
    }
    drop(_disabled);
    if let Some(d) = &h.diff {
        ui.separator();
        ui.text(format!(
            "{}  +{} -{}{}",
            d.path,
            d.added,
            d.removed,
            if d.staged { "  (staged)" } else { "" }
        ));
        if d.binary {
            ui.text_disabled(
                "A binary file: no text diff. Restore or history work on it as a whole.",
            );
        }
        for line in d.text.lines() {
            let colour = if line.starts_with('+') && !line.starts_with("+++") {
                theme::OK
            } else if line.starts_with('-') && !line.starts_with("---") {
                theme::ERROR
            } else if line.starts_with("@@") {
                theme::ACCENT
            } else {
                theme::DIM
            };
            ui.text_colored(colour, line);
        }
    }
    if let Some((path, commits)) = &h.log {
        ui.separator();
        ui.text(format!("History of {path}"));
        if commits.is_empty() {
            ui.text_disabled("No commits changed it yet.");
        }
        for c in commits {
            ui.text(format!(
                "{}  {}  {}  {}",
                c.short,
                c.date.get(..10).unwrap_or(&c.date),
                c.author,
                c.subject
            ));
        }
    }
}
