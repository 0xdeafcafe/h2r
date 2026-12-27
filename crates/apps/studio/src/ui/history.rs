//! The History page (docs/apps/studio/project-history.md): local branches
//! and the project's recent commits on the left; the changed paths, the
//! selected path's working or staged diff, stage and unstage, commit and a
//! confirmed restore on the right. Unsaved Studio drafts show apart: they
//! are not files yet. Every control is a `history.*` call
//! (`api::history`) that passes the status's `state`, so an edit made from
//! a view gone stale is refused rather than acting on something unseen.

use dear_imgui_rs::{Ui};
use serde_json::{Value, json};
use studio_proto::method as m;
use workspace::history::{Branch, Change, Status};

use super::controls;
use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::ui::kit::tips;

const RESTORE: &str = "Restore from the last commit###history-restore";

/// What the left pane has selected: a fork starts there, a switch goes
/// there.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pick {
    Branch(String),
    Commit(String),
}

#[derive(Default)]
pub(super) struct HistoryUi {
    /// Where **Start history** makes its repository.
    folder: String,
    message: String,
    /// The new branch's name, and whether forking switches to it.
    fork_name: String,
    fork_switch: bool,
    pick: Option<Pick>,
    /// The paths the restore dialog asks about, and whether it is up.
    restore: Vec<String>,
    restore_state: String,
    restore_up: bool,
}

fn command(actions: &mut Vec<Action>, method: &'static str, params: Value) {
    actions.push(Action::HistoryCommand { method, params });
}

/// A call that edits: it carries the state the window shows.
fn edit(actions: &mut Vec<Action>, status: &Status, method: &'static str, mut params: Value) {
    params["expect"] = json!(status.state);
    command(actions, method, params);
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

/// The tracked paths a switch to another commit would carry or clash with.
fn pending(status: &Status) -> usize {
    status
        .entries
        .iter()
        .filter(|e| e.staged.is_some() || e.unstaged.is_some_and(|c| c != Change::Untracked))
        .count()
}

/// Why **Switch** is off for `to`, or `None` when it may go. The API
/// checks again; this only says it before the click.
fn switch_block(status: &Status, to: &Branch, drafts: &[String]) -> Option<String> {
    if to.current {
        return Some(format!("Already on {}", to.name));
    }
    if status.head.as_deref() == Some(to.head.as_str()) {
        // Same commit: no file moves, pending work stays.
        return None;
    }
    if status
        .entries
        .iter()
        .any(|e| e.staged == Some(Change::Conflicted))
    {
        return Some("A path is conflicted: resolve it first".to_owned());
    }
    let n = pending(status);
    if n > 0 {
        return Some(format!(
            "{n} changed file{} would be carried or clash: commit or restore {}, or fork a branch here to keep {}",
            if n == 1 { "" } else { "s" },
            if n == 1 { "it" } else { "them" },
            if n == 1 { "it" } else { "them" },
        ));
    }
    if !drafts.is_empty() {
        return Some(format!(
            "Unsaved ick drafts ({}): save or close them first",
            drafts.join(", ")
        ));
    }
    None
}

/// Where a fork starts: the commit picked, the branch picked, or HEAD.
fn fork_from(pick: Option<&Pick>) -> (Option<String>, String) {
    match pick {
        Some(Pick::Commit(id)) => (Some(id.clone()), id.chars().take(8).collect()),
        Some(Pick::Branch(name)) => (Some(name.clone()), name.clone()),
        None => (None, "HEAD".to_owned()),
    }
}

/// The History page's body (`LinkPage::History`, docs/apps/studio/frame.md,
/// "Tool pages").
pub(super) fn page(ui: &Ui, app: &App, st: &mut HistoryUi, actions: &mut Vec<Action>) {
    body(ui, app, st, actions);
}

fn body(ui: &Ui, app: &App, st: &mut HistoryUi, actions: &mut Vec<Action>) {
    let h = &app.history;
    match &h.result {
        Some(Ok(text)) => ui.text_colored(theme::OK, text),
        Some(Err(why)) => ui.text_colored(theme::ERROR, why),
        None => {}
    }
    let (Some(root), Some(status)) = (&h.root, &h.status) else {
        start(ui, st, actions);
        return;
    };
    ui.text(format!(
        "{}  {}  ·  {}",
        status.branch.as_deref().unwrap_or("detached HEAD"),
        status
            .head
            .as_deref()
            .map_or("no commits", |id| id.get(..8).unwrap_or(id)),
        root.display()
    ));
    let drafts = app.history_drafts();
    if !drafts.is_empty() {
        ui.text_colored(
            theme::WARN,
            format!(
                "Unsaved in ick, not files yet: {}. Save them to see them here.",
                drafts.join(", ")
            ),
        );
    }
    if tips::told(ui, controls::ghost(ui, "Refresh", "history-refresh"), "Reads the project's branches, commits and changed files again") {
        command(actions, m::HISTORY_STATUS, json!({}));
    }
    ui.separator();
    let avail = ui.content_region_avail();
    let left = (avail[0] * 0.38).clamp(220.0, 360.0);
    crate::theme::inset_pane(ui, "history-refs", [left, 0.0], || refs(ui, app, status, &drafts, st, actions));
    ui.same_line();
    crate::theme::inset_pane(ui, "history-changes", [0.0, 0.0], || changes(ui, app, status, st, actions));
    restore_dialog(ui, status, &drafts, st, actions);
}

fn start(ui: &Ui, st: &mut HistoryUi, actions: &mut Vec<Action>) {
    ui.text_wrapped(
        "Keep a project's history in Git: a folder of its own (never the data root). ick writes the ignore rules for built maps and the LFS attributes for art. No account or remote is needed.",
    );
    tips::told(ui, ui.input_text("Folder", &mut st.folder).hint("/path/to/project").build(), "Folder: where the project is kept, as a full path on this Mac");
    let folder = st.folder.trim().to_owned();
    let _disabled = theme::off_if(ui, folder.is_empty(), "Enter a folder first");
    if tips::told(ui, crate::theme::ButtonKind::Secondary.draw(ui, "Start history here"), "Makes a new Git history in this folder") {
        command(actions, m::HISTORY_START, json!({"root": folder}));
    }
    ui.same_line();
    if tips::told(ui, crate::theme::ButtonKind::Secondary.draw(ui, "Open existing"), "Uses the Git history this folder has already") {
        command(actions, m::HISTORY_OPEN, json!({"root": folder}));
    }
}

/// The left pane: branches, recent commits, fork and switch.
fn refs(
    ui: &Ui, app: &App, status: &Status, drafts: &[String], st: &mut HistoryUi,
    actions: &mut Vec<Action>,
) {
    let h = &app.history;
    ui.text_disabled("Branches");
    for b in &h.branches {
        let picked = st.pick.as_ref() == Some(&Pick::Branch(b.name.clone()));
        let mark = if b.current { "*" } else { " " };
        if controls::list_row(ui, &format!("{mark} {}  {}##hb-{}", b.name, b.short, b.name), picked) {
            st.pick = Some(Pick::Branch(b.name.clone()));
        }
        tips::says(ui, format!("{}  {}", b.subject, b.date.get(..10).unwrap_or(&b.date)));
    }
    ui.separator();
    ui.text_disabled("Recent commits");
    if h.recent.is_empty() {
        ui.text_disabled("None yet: stage the files and make the first commit.");
    }
    for c in &h.recent {
        let picked = st.pick.as_ref() == Some(&Pick::Commit(c.id.clone()));
        let refs = if c.branches.is_empty() {
            String::new()
        } else {
            format!("  [{}]", c.branches.join(", "))
        };
        if controls::list_row(ui, &format!("{}  {}{refs}##hc-{}", c.short, c.subject, c.id), picked) {
            st.pick = Some(Pick::Commit(c.id.clone()));
        }
        tips::says(ui, format!("{}  {}  {}", c.id, c.author, c.date));
    }
    ui.separator();

    // Fork: from the pick, or HEAD.
    let (from, from_label) = fork_from(st.pick.as_ref());
    ui.set_next_item_width(-1.0);
    tips::told(ui, ui.input_text("##history-fork-name", &mut st.fork_name).hint(format!("New branch from {from_label}")).build(), "Branch name: what the new line of work is called");
    tips::told(ui, theme::checkbox(ui, "Switch to it", &mut st.fork_switch), "Moves to the new branch as soon as it is made");
    let name = st.fork_name.trim().to_owned();
    {
        let _off = theme::off(ui, if name.is_empty() { Some("Name the new branch first") } else if status.head.is_none() { Some("Commit once before forking a branch") } else { None });
        if tips::told(ui, controls::action(ui, "Fork", "history-fork"), "Makes a branch with the name above, from the commit shown") {
            let mut p = json!({"name": name, "switch": st.fork_switch});
            if let Some(from) = &from {
                p["from"] = json!(from);
            }
            edit(actions, status, m::HISTORY_BRANCH, p);
            st.fork_name.clear();
        }
    }
    if status.head.is_none() {
        ui.text_disabled("Commit once before forking a branch.");
    }

    // Switch: to the branch picked, when it is safe.
    if let Some(Pick::Branch(name)) = &st.pick
        && let Some(to) = h.branches.iter().find(|b| &b.name == name)
    {
        let why = switch_block(status, to, drafts);
        ui.same_line();
        {
            let _off = theme::off(ui, why.as_deref());
            if tips::told(ui, controls::action(ui, &format!("Switch to {}", to.name), "history-switch"), "Changes the project's files to that branch's") {
                edit(actions, status, m::HISTORY_SWITCH, json!({"name": to.name}));
            }
        }
        if let Some(why) = why {
            ui.text_wrapped(why);
        }
    }
}

/// The right pane: changed paths, the diff, commit.
fn changes(ui: &Ui, app: &App, status: &Status, st: &mut HistoryUi, actions: &mut Vec<Action>) {
    let h = &app.history;
    let staged = status.entries.iter().filter(|e| e.staged.is_some()).count();
    let unstaged = status.entries.iter().filter(|e| e.unstaged.is_some()).count();
    ui.text_disabled(format!("Changes  ·  {staged} staged, {unstaged} not"));
    ui.same_line();
    {
        let _off = theme::off_if(ui, unstaged == 0, "Nothing unstaged");
        if tips::told(ui, controls::ghost(ui, "Stage all", "history-stage-all"), "Puts every changed file in the next commit") {
            edit(actions, status, m::HISTORY_STAGE, json!({}));
        }
    }
    ui.same_line();
    {
        let _off = theme::off_if(ui, staged == 0, "Nothing staged");
        if tips::told(ui, controls::ghost(ui, "Unstage all", "history-unstage-all"), "Takes every file back out of the next commit. The changes stay") {
            edit(actions, status, m::HISTORY_UNSTAGE, json!({}));
        }
    }
    if status.entries.is_empty() {
        ui.text_disabled("No file changed since the last commit.");
    }
    for e in &status.entries {
        let _id = ui.push_id(e.path.as_str());
        // Two marks: staged, then working. Each opens its own diff.
        let shown = |is_staged: bool| {
            h.diff
                .as_ref()
                .is_some_and(|d| d.path == e.path && d.staged == is_staged)
        };
        let s = e.staged.map_or("·", word);
        let w = e.unstaged.map_or("·", word);
        if crate::theme::ButtonKind::Ghost.draw(ui, format!("{s}##staged")) && e.staged.is_some() {
            command(actions, m::HISTORY_DIFF, json!({"path": e.path, "staged": true}));
        }
        tips::says(ui, "Staged: the index against the last commit");
        ui.same_line();
        if crate::theme::ButtonKind::Ghost.draw(ui, format!("{w}##working")) && e.unstaged.is_some() {
            command(actions, m::HISTORY_DIFF, json!({"path": e.path, "staged": false}));
        }
        tips::says(ui, "Working: the file against what is staged");
        ui.same_line();
        let label = match &e.from {
            Some(from) => format!("{from} -> {}", e.path),
            None => e.path.clone(),
        };
        if controls::list_row(ui, &format!("{label}##path"), shown(true) || shown(false)) {
            command(
                actions,
                m::HISTORY_DIFF,
                json!({"path": e.path, "staged": e.unstaged.is_none()}),
            );
        }
        if let Some(_menu) = controls::context_menu(ui, &format!("history-path-{}", e.path)) {
            if e.unstaged.is_some() && theme::MenuEntry::new("Stage").icon(icon::PLUS).show(ui) {
                edit(actions, status, m::HISTORY_STAGE, json!({"paths": [e.path]}));
            }
            if e.staged.is_some() && theme::MenuEntry::new("Unstage").icon(icon::UNDO).show(ui) {
                edit(actions, status, m::HISTORY_UNSTAGE, json!({"paths": [e.path]}));
            }
            if theme::MenuEntry::new("History of this asset").icon(icon::LOG).show(ui) {
                command(actions, m::HISTORY_LOG, json!({"path": e.path}));
            }
            let restorable = !(e.unstaged == Some(Change::Untracked) && e.staged.is_none());
            if restorable && theme::MenuEntry::new("Restore from the last commit...").icon(icon::UNDO).danger().show(ui) {
                st.restore_state = status.state.clone();
                st.restore = vec![e.path.clone()];
                st.restore_up = true;
            }
        }
    }
    ui.separator();
    ui.set_next_item_width(-1.0);
    tips::told(ui, ui.input_text("##history-message", &mut st.message).hint("What changed").build(), "Message: what changed and why, kept with the commit");
    {
        let _off = theme::off(ui, if staged == 0 { Some("Stage a change first") } else if st.message.trim().is_empty() { Some("Write what changed first") } else { None });
        let label = format!("Commit {staged} staged");
        if tips::told(ui, controls::action(ui, &label, "history-commit"), "Keeps the staged changes in the history, under the message above") {
            edit(
                actions,
                status,
                m::HISTORY_COMMIT,
                json!({"message": st.message.trim()}),
            );
            st.message.clear();
        }
    }
    if let Some(d) = &h.diff {
        ui.separator();
        ui.text(format!(
            "{}  +{} -{}  {}",
            d.path,
            d.added,
            d.removed,
            if d.staged { "staged" } else { "working" }
        ));
        if d.binary {
            ui.text_disabled(
                "A binary file: no text diff. Restore or history work on it as a whole.",
            );
        } else if d.text.is_empty() {
            ui.text_disabled("No difference on this side.");
        }
        crate::theme::fixed_pane(ui, "history-diff", [0.0, 0.0], || {
            for line in d.text.lines() {
                diff_line(ui, line, false);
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
        });
    } else if let Some((path, commits)) = &h.log {
        ui.separator();
        ui.text(format!("History of {path}"));
        for c in commits {
            ui.text(format!("{}  {}  {}", c.short, c.date.get(..10).unwrap_or(&c.date), c.subject));
        }
    }
}

/// Paint a line of a text diff, with wrapping for narrow detail panes.
fn diff_line(ui: &Ui, line: &str, wrap: bool) {
    let colour = if line.starts_with('+') && !line.starts_with("+++") {
        theme::OK
    } else if line.starts_with('-') && !line.starts_with("---") {
        theme::ERROR
    } else if line.starts_with("@@") {
        theme::ACCENT
    } else {
        theme::DIM
    };
    let _colour = ui.push_style_color(dear_imgui_rs::StyleColor::Text, colour);
    if wrap {
        ui.text_wrapped(line);
    } else {
        ui.text(line);
    }
}

/// Restore discards work: it asks first, and the call carries the state
/// the user saw, so an edit made since is refused, not discarded.
fn restore_dialog(ui: &Ui, status: &Status, drafts: &[String], st: &mut HistoryUi, actions: &mut Vec<Action>) {
    let HistoryUi { restore, restore_state, restore_up, .. } = st;
    controls::dialog(ui, RESTORE, restore_up, [360.0, 0.0], [560.0, 400.0], || {
        ui.text_wrapped(format!(
            "Put {} back as the last commit has it? The working and staged changes are discarded; ick cannot undo this. A file added since the last commit is only unstaged.",
            restore.join(", ")
        ));
        let stale = *restore_state != status.state;
        if stale {
            ui.text_wrapped("The files changed. Cancel and review the changes again.");
        } else if !drafts.is_empty() {
            ui.text_wrapped("Save or close unsaved ick drafts first.");
        }
        let mut close = false;
        if tips::told(ui, controls::ghost(ui, "Cancel", "history-restore-cancel"), "Leaves the files as they are") {
            close = true;
        }
        ui.same_line();
        let _off = theme::off(ui, if stale { Some("The files changed: cancel and review the changes again") } else if !drafts.is_empty() { Some("Save or close unsaved drafts first") } else { None });
        if tips::told(ui, controls::action(ui, "Restore", "history-restore-ok"), "Puts these files back as they were in the last commit. The changes to them are lost") {
            edit(actions, status, m::HISTORY_RESTORE, json!({"paths": restore.clone()}));
            close = true;
        }
        close
    });
}

#[cfg(test)]
mod tests {
    use workspace::history::Entry;

    use super::*;

    fn status(entries: Vec<Entry>) -> Status {
        Status {
            root: "/p".into(),
            branch: Some("main".into()),
            has_commits: true,
            head: Some("a".repeat(40)),
            entries,
            state: "0".repeat(16),
        }
    }

    fn branch(name: &str, head: char, current: bool) -> Branch {
        let head = head.to_string().repeat(40);
        Branch {
            name: name.into(),
            short: head[..8].into(),
            head,
            current,
            subject: "s".into(),
            date: "2026-12-12T00:00:00Z".into(),
        }
    }

    fn entry(path: &str, staged: Option<Change>, unstaged: Option<Change>) -> Entry {
        Entry { path: path.into(), from: None, staged, unstaged }
    }

    #[test]
    fn switch_is_offered_only_when_nothing_would_be_lost() {
        let clean = status(vec![]);
        let other = branch("side", 'b', false);
        assert_eq!(switch_block(&clean, &other, &[]), None);
        assert!(switch_block(&clean, &branch("main", 'a', true), &[]).unwrap().contains("Already"));

        // An untracked file is not pending work Git would drop.
        let untracked = status(vec![entry("new.yaml", None, Some(Change::Untracked))]);
        assert_eq!(switch_block(&untracked, &other, &[]), None);

        let edited = status(vec![
            entry("a.yaml", None, Some(Change::Modified)),
            entry("b.yaml", Some(Change::Added), None),
        ]);
        let why = switch_block(&edited, &other, &[]).unwrap();
        assert!(why.starts_with("2 changed files"), "{why}");
        // A branch at the same commit carries the work: always offered.
        assert_eq!(switch_block(&edited, &branch("here", 'a', false), &[]), None);

        let drafts = ["Scenario".to_owned()];
        assert!(switch_block(&clean, &other, &drafts).unwrap().contains("Scenario"));
        assert_eq!(switch_block(&clean, &branch("here", 'a', false), &drafts), None);

        let conflicted = status(vec![entry("c.yaml", Some(Change::Conflicted), None)]);
        assert!(switch_block(&conflicted, &other, &[]).unwrap().contains("conflicted"));
    }

    #[test]
    fn a_fork_starts_at_the_pick_or_head() {
        assert_eq!(fork_from(None), (None, "HEAD".to_owned()));
        let id = "c".repeat(40);
        assert_eq!(
            fork_from(Some(&Pick::Commit(id.clone()))),
            (Some(id), "cccccccc".to_owned())
        );
        assert_eq!(
            fork_from(Some(&Pick::Branch("side".into()))),
            (Some("side".into()), "side".into())
        );
    }

    #[test]
    fn every_edit_carries_the_state_shown() {
        let s = status(vec![]);
        let mut actions = Vec::new();
        edit(&mut actions, &s, m::HISTORY_STAGE, json!({"paths": ["a"]}));
        match &actions[0] {
            Action::HistoryCommand { method, params } => {
                assert_eq!(*method, m::HISTORY_STAGE);
                assert_eq!(params["expect"], json!(s.state));
                assert_eq!(params["paths"], json!(["a"]));
            }
            _ => panic!("not a history command"),
        }
    }
}
