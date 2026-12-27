//! The Versions page's state (docs/apps/studio/project-history.md): the
//! authoring repository, its last status, branches and recent commits, the
//! diff and log shown, and the Studio drafts that are not files yet.
//! Every call goes through `api::history`, which the page and the agent API
//! share.

use std::path::PathBuf;

use ::workspace::history::{Branch, Commit, Diff, Status};

use super::{App, ToolKind};

#[derive(Default)]
pub struct History {
    /// The authoring repository's top, once started or opened.
    pub root: Option<PathBuf>,
    /// The last status read (refreshed after each call). Its `state` is what
    /// the window's edits pass back, so an edit made from a stale view is
    /// refused.
    pub status: Option<Status>,
    /// The local branches, the current one first.
    pub branches: Vec<Branch>,
    /// The project's last commits from `HEAD`, with the branches at each.
    pub recent: Vec<Commit>,
    /// The diff of the path selected: its path and whether staged.
    pub diff: Option<Diff>,
    /// The commits of the asset selected.
    pub log: Option<(String, Vec<Commit>)>,
    /// Whether the Versions page is up.
    pub shown: bool,
    /// What the last command said, or why it was refused.
    pub result: Option<Result<String, String>>,
}

impl History {
    /// Puts the project away. Its folder stays as it is.
    pub fn close(&mut self) {
        *self = Self { shown: self.shown, ..Self::default() };
    }
}

impl App {
    /// The documents with unsaved Studio edits and the HaloScript text
    /// drafts, by title: held in the editor, not files yet, so no status,
    /// stage or commit sees them. A switch that moves files is refused while
    /// any is held.
    pub fn history_drafts(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for tab in self.tabs() {
            if self.doc_dirty(tab.doc) {
                push_unique(&mut out, self.doc_title(tab.doc));
            }
        }
        // A tool's edits with no tab up that shows them (an agent edit).
        if out.is_empty() {
            for tool in ToolKind::ALL {
                if self.tool_dirty(tool) {
                    push_unique(&mut out, tool.title().to_owned());
                }
            }
        }
        for key in self.unsaved_script_drafts() {
            push_unique(&mut out, key.title());
        }
        out
    }
}

fn push_unique(out: &mut Vec<String>, title: String) {
    if !out.contains(&title) {
        out.push(title);
    }
}
