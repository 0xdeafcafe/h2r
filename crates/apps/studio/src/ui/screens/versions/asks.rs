//! The page's two questions: what a new branch is called, and whether a
//! file goes back to how the last commit has it.

use serde_json::json;
use studio_proto::method as m;

use super::past::Pick;
use super::edit;
use crate::ui::kit::button::check;
use crate::ui::kit::tips::Tip;
use crate::ui::shell::Cx;

const BRANCH: &str = "New branch###versions-branching";
const BACK: &str = "Put the file back###versions-putting-back";

/// What a new branch is called.
pub(super) struct Branching {
    from: Option<Pick>,
    name: String,
    switch: bool,
}

impl Branching {
    pub(super) fn new(from: Option<Pick>) -> Self {
        Self { from, name: String::new(), switch: true }
    }

    /// The question, while there is one.
    pub(super) fn ask(slot: &mut Option<Self>, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(open) = slot else { return };
        let from = open.from.as_ref().map(Pick::said);
        let at = from.as_ref().map_or("where the folder is", |(_, said)| said.as_str());
        let mut answer = None;
        crate::ui::kit::dialog::Dialog::new(BRANCH).lead(&format!("Start the new branch from *{at}*.")).show(ui, &mut true, |d| {
            d.body(|| {
                d.input("Name", "versions-branch-name", Tip::new("Name", "What the new line of work is called"), "Name", &mut open.name, None);
                d.form("", |_| check(ui, "versions-branch-switch", &Tip::new("Switch to it", "Moves the folder to the new branch as soon as it is made"), &mut open.switch, false, None));
            });
            answer = d.action("versions-branch", "Make it", false, open.name.trim().is_empty().then_some("Give it a name"));
            answer.is_some()
        });
        if answer == Some(true) {
            let mut params = json!({"name": open.name.trim(), "switch": open.switch});
            if let Some((from, _)) = from {
                params["from"] = json!(from);
            }
            edit(cx, m::HISTORY_BRANCH, params);
        }
        if answer.is_some() {
            *slot = None;
        }
    }
}

/// Whether a file goes back. It loses work, so it is asked, and it holds
/// only for the files as they were when it was.
pub(super) struct PutBack {
    path: String,
    state: String,
}

impl PutBack {
    pub(super) fn new(path: String, state: &str) -> Self {
        Self { path, state: state.to_owned() }
    }

    pub(super) fn ask(slot: &mut Option<Self>, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(open) = slot else { return };
        let stale = cx.app.history.status.as_ref().is_none_or(|s| s.state != open.state);
        let drafts = !cx.app.history_drafts().is_empty();
        let mut answer = None;
        crate::ui::kit::dialog::Dialog::new(BACK).show(ui, &mut true, |d| {
            d.body(|| d.ask(&format!("Restore {} to the last commit?", open.path),
                "Later changes are lost. A file outside the last commit is only taken out of the next one."));
            let off = stale.then_some("The files changed. Cancel and look again").or(drafts.then_some("Save or close unsaved work first"));
            answer = d.action("versions-put-back", "Put it back", true, off);
            answer.is_some()
        });
        if answer == Some(true) {
            edit(cx, m::HISTORY_RESTORE, json!({"paths": [open.path]}));
        }
        if answer.is_some() {
            *slot = None;
        }
    }
}
