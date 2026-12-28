//! The page's two questions: what a new branch is called, and whether a
//! file goes back to how the last commit has it.

use dear_imgui_rs::{Key, StyleVar, Ui};
use serde_json::json;
use studio_proto::method as m;

use super::past::Pick;
use super::{below, edit};
use crate::ui::interact;
use crate::ui::kit::button::check;
use crate::ui::kit::dialog as kit_dialog;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::menu;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

const BRANCH: &str = "New branch###versions-branching";
const BACK: &str = "Put the file back###versions-putting-back";

/// A question's dialog. `Some(true)` to go ahead, `Some(false)` when it was
/// left or put away.
fn dialog(ui: &Ui, title: &str, first: bool, body: impl FnOnce(f32) -> Option<bool>) -> Option<bool> {
    if first {
        ui.open_popup(title);
    }
    let Some(_dialog) = kit_dialog::auto_dialog(ui, title, None) else { return Some(false) };
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    let answer = body(kit_dialog::dialog_width(ui, size::FORM_W)).or_else(|| {
        if ui.is_key_pressed_with_repeat(Key::Escape, false) {
            interact::consume_escape();
            Some(false)
        } else {
            None
        }
    });
    if answer.is_some() {
        ui.close_current_popup();
    }
    answer
}

/// What a new branch is called.
pub(super) struct Branching {
    from: Option<Pick>,
    name: String,
    switch: bool,
    asked: bool,
}

impl Branching {
    pub(super) fn new(from: Option<Pick>) -> Self {
        Self { from, name: String::new(), switch: true, asked: true }
    }

    /// The question, while there is one.
    pub(super) fn ask(slot: &mut Option<Self>, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(open) = slot else { return };
        let first = std::mem::take(&mut open.asked);
        let from = open.from.as_ref().map(Pick::said);
        let answer = dialog(ui, BRANCH, first, |w| {
            let at = from.as_ref().map_or("where the folder is", |(_, said)| said.as_str());
            feedback::explain(ui, Level::Info, &format!("It starts from {at}."), w);
            below(ui);
            if first {
                ui.set_keyboard_focus_here();
            }
            TextField::new("versions-branch-name", Tip::new("Name", "What the new line of work is called"), "Name", w).show(ui, &mut open.name);
            interact::cancelled_edit(ui);
            below(ui);
            check(ui, "versions-branch-switch", &Tip::new("Switch to it", "Moves the folder to the new branch as soon as it is made"), &mut open.switch, false, None);
            below(ui);
            menu::dialog_foot(ui, "versions-branch", "Make it", false, open.name.trim().is_empty().then_some("Give it a name"))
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
    asked: bool,
}

impl PutBack {
    pub(super) fn new(path: String, state: &str) -> Self {
        Self { path, state: state.to_owned(), asked: true }
    }

    pub(super) fn ask(slot: &mut Option<Self>, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(open) = slot else { return };
        let first = std::mem::take(&mut open.asked);
        let stale = cx.app.history.status.as_ref().is_none_or(|s| s.state != open.state);
        let drafts = !cx.app.history_drafts().is_empty();
        let answer = dialog(ui, BACK, first, |w| {
            let words = format!("{} goes back to how the last commit has it. What changed in it since is lost, and ick can't undo that. A file the last commit does not have is only taken out of the next one.", open.path);
            feedback::explain(ui, Level::Warning, &words, w);
            below(ui);
            let off = stale.then_some("The files changed since: cancel and look again").or(drafts.then_some("Save or close what is not saved in ick first"));
            menu::dialog_foot(ui, "versions-put-back", "Put it back", true, off)
        });
        if answer == Some(true) {
            edit(cx, m::HISTORY_RESTORE, json!({"paths": [open.path]}));
        }
        if answer.is_some() {
            *slot = None;
        }
    }
}
