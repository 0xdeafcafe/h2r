//! The project history panel's state (docs/apps/studio/project-history.md): the
//! authoring repository, its last status and the diff and log shown.
//! Every call goes through `api::history`, which the panel and the agent API
//! share.

use std::path::PathBuf;

use ::workspace::history::{Commit, Diff, Status};

#[derive(Default)]
pub struct History {
    /// The authoring repository's top, once started or opened.
    pub root: Option<PathBuf>,
    /// The last status read (refreshed after each call).
    pub status: Option<Status>,
    /// The diff of the path selected: its path and whether staged.
    pub diff: Option<Diff>,
    /// The commits of the asset selected.
    pub log: Option<(String, Vec<Commit>)>,
    /// Whether the History window is up.
    pub shown: bool,
    /// What the last command said, or why it was refused.
    pub result: Option<Result<String, String>>,
}
