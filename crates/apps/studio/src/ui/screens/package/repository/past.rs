//! The branches and the last commits, and the commits of one file.

use dear_imgui_rs::Ui;
use serde_json::json;
use studio_proto::method as m;
use workspace::history::{Branch, Change, Commit, Status};

use super::edit;
use crate::app::App;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::parts::{opens, words_in};
use crate::ui::shell::Cx;

/// What is picked: a branch made starts there, a switch goes there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Pick {
    Branch(String),
    Commit(String),
}

impl Pick {
    /// What the call takes, and how it is said.
    pub(super) fn said(&self) -> (String, String) {
        match self {
            Pick::Commit(id) => (id.clone(), id.chars().take(8).collect()),
            Pick::Branch(name) => (name.clone(), name.clone()),
        }
    }
}

pub(super) struct Past {
    pick: Option<Pick>,
    branches: bool,
    commits: bool,
}

impl Default for Past {
    fn default() -> Self {
        Self { pick: None, branches: true, commits: true }
    }
}

/// The files a switch to another commit would carry or clash with.
fn pending(status: &Status) -> usize {
    status.entries.iter().filter(|e| e.staged.is_some() || e.unstaged.is_some_and(|c| c != Change::Untracked)).count()
}

/// Why nothing may switch to `to`, or `None` when it may. The API checks
/// again; this only says it before the press.
pub(super) fn switch_block(status: &Status, to: &Branch, drafts: &[String]) -> Option<String> {
    if to.current {
        return Some(format!("Already on {}", to.name));
    }
    if status.head.as_deref() == Some(to.head.as_str()) {
        // Same commit: no file moves, pending work stays.
        return None;
    }
    if status.entries.iter().any(|e| e.staged == Some(Change::Conflicted)) {
        return Some("A file is in conflict: settle it first".to_owned());
    }
    let n = pending(status);
    if n > 0 {
        let (s, them) = if n == 1 { ("", "it") } else { ("s", "them") };
        return Some(format!("{n} changed file{s} would be carried or clash: commit {them}, put {them} back, or make a branch here to keep {them}"));
    }
    (!drafts.is_empty()).then(|| format!("Not saved in ick: {}. Save or close them first", drafts.join(", ")))
}

fn day(date: &str) -> &str {
    date.get(..10).unwrap_or(date)
}

fn commit_does(c: &Commit) -> String {
    let at = if c.branches.is_empty() { String::new() } else { format!("\nHere: {}", c.branches.join(", ")) };
    format!("{}, {}{at}", c.author, day(&c.date))
}

impl Past {
    /// Where a new branch starts: what is picked, else where the folder is.
    pub(super) fn start(&self, app: &App) -> Option<Pick> {
        let here = |pick: &Pick| match pick {
            Pick::Branch(name) => app.history.branches.iter().any(|b| b.name == *name),
            Pick::Commit(id) => app.history.recent.iter().any(|c| c.id == *id),
        };
        self.pick.clone().filter(here)
    }

    /// Picks what is `by` rows on, the commits after the branches.
    pub(super) fn step(&mut self, app: &App, by: isize) {
        let branches = app.history.branches.iter().filter(|_| self.branches).map(|b| Pick::Branch(b.name.clone()));
        let commits = app.history.recent.iter().filter(|_| self.commits).map(|c| Pick::Commit(c.id.clone()));
        let all: Vec<Pick> = branches.chain(commits).collect();
        let now = self.pick.as_ref().and_then(|p| all.iter().position(|a| a == p));
        let to = now.map_or(0, |at| at.saturating_add_signed(by).min(all.len().saturating_sub(1)));
        self.pick = all.get(to).cloned();
    }

    /// The branch that is picked.
    pub(super) fn branch<'a>(&self, app: &'a App) -> Option<&'a Branch> {
        let Some(Pick::Branch(name)) = &self.pick else { return None };
        app.history.branches.iter().find(|b| b.name == *name)
    }

    /// The pane. Where a branch is to be made from, if one was asked for.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> Option<Pick> {
        let ui = cx.ui;
        let (branches, recent) = (cx.app.history.branches.clone(), cx.app.history.recent.clone());
        let status = cx.app.history.status.clone()?;
        let drafts = cx.app.history_drafts();
        let mut make = None;
        scroll(ui, "##versions-past", cx.room, || {
            if opens(ui, "versions-branches", "Branches", &branches.len().to_string(), &mut self.branches) {
                for b in &branches {
                    let id = format!("versions-branch-{}", b.name);
                    let does = format!("{}\n{}, {}\nPressed twice, the folder switches to it", b.subject, b.short, day(&b.date));
                    let row = Row::new(&id, &b.name).list().icon(Icon::Split).note(if b.current { "here" } else { "" }).does(&does);
                    let pick = Pick::Branch(b.name.clone());
                    let hit = row.selected(self.pick.as_ref() == Some(&pick), cx.focused).show(ui);
                    if hit.clicked || hit.at.asks_menu(ui) {
                        self.pick = Some(pick.clone());
                    }
                    let why = switch_block(&status, b, &drafts);
                    if hit.opened && why.is_none() {
                        edit(cx, m::HISTORY_SWITCH, json!({"name": b.name}));
                    }
                    if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                        let switch = MenuRow::new("versions-switch-to", "Switch to it").icon(Icon::Forward).does("Makes the folder's files those of this branch");
                        if switch.off(why.as_deref()).show(ui) {
                            edit(cx, m::HISTORY_SWITCH, json!({"name": b.name}));
                        }
                        make = branch_row(ui).then_some(pick).or(make.take());
                    }
                }
            }
            if opens(ui, "versions-commits", "Commits", &recent.len().to_string(), &mut self.commits) {
                if recent.is_empty() {
                    words_in(ui, "None yet: put files in the next commit and make the first one");
                }
                for c in &recent {
                    let id = format!("versions-commit-{}", c.id);
                    let does = commit_does(c);
                    let row = Row::new(&id, &c.subject).list().icon(Icon::Save).note(&c.short).does(&does);
                    let pick = Pick::Commit(c.id.clone());
                    let hit = row.selected(self.pick.as_ref() == Some(&pick), cx.focused).show(ui);
                    if hit.clicked || hit.at.asks_menu(ui) {
                        self.pick = Some(pick.clone());
                    }
                    if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                        make = branch_row(ui).then_some(pick).or(make.take());
                    }
                }
            }
        });
        make
    }
}

fn branch_row(ui: &Ui) -> bool {
    MenuRow::new("versions-branch-from", "New branch from it\u{2026}").icon(Icon::Split).does("Starts another line of work there").show(ui)
}

/// The commits that changed the file asked for.
pub(super) fn log(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some((path, commits)) = &cx.app.history.log else { return };
    if commits.is_empty() {
        feedback::empty(ui, "versions-no-log", Icon::List, "No commit has changed it yet", path, None, cx.room);
        return;
    }
    scroll(ui, "##versions-log", cx.room, || {
        words_in(ui, path);
        for c in commits {
            let (id, note) = (format!("versions-log-{}", c.id), format!("{}  {}", c.short, day(&c.date)));
            Row::new(&id, &c.subject).list().icon(Icon::Save).note(&note).does(&commit_does(c)).says(ui);
        }
    });
}

#[cfg(test)]
mod tests {
    use workspace::history::Entry;

    use super::*;

    fn status(entries: Vec<Entry>) -> Status {
        Status { root: "/p".into(), branch: Some("main".into()), has_commits: true, head: Some("a".repeat(40)), entries, state: "0".repeat(16) }
    }

    fn branch(name: &str, head: char, current: bool) -> Branch {
        let head = head.to_string().repeat(40);
        Branch { name: name.into(), short: head[..8].into(), head, current, subject: "s".into(), date: "2026-12-12T00:00:00Z".into() }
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

        let edited = status(vec![entry("a.yaml", None, Some(Change::Modified)), entry("b.yaml", Some(Change::Added), None)]);
        let why = switch_block(&edited, &other, &[]).unwrap();
        assert!(why.starts_with("2 changed files"), "{why}");
        // A branch at the same commit carries the work: always offered.
        assert_eq!(switch_block(&edited, &branch("here", 'a', false), &[]), None);

        let drafts = ["Scenario".to_owned()];
        assert!(switch_block(&clean, &other, &drafts).unwrap().contains("Scenario"));
        assert_eq!(switch_block(&clean, &branch("here", 'a', false), &drafts), None);

        let conflicted = status(vec![entry("c.yaml", Some(Change::Conflicted), None)]);
        assert!(switch_block(&conflicted, &other, &[]).unwrap().contains("in conflict"));
    }

    #[test]
    fn a_branch_starts_at_what_is_picked() {
        let id = "c".repeat(40);
        assert_eq!(Pick::Commit(id.clone()).said(), (id, "cccccccc".to_owned()));
        assert_eq!(Pick::Branch("side".into()).said(), ("side".into(), "side".into()));
    }
}
