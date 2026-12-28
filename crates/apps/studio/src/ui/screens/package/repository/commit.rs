//! The next commit: where it goes, what it says and the button that makes
//! it.

use dear_imgui_rs::Key;
use serde_json::json;
use studio_proto::method as m;

use super::{COMMIT_KEY, MESSAGE_KEY, edit, staged};
use crate::app::App;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::TextField;
use crate::ui::kit::layout::{self, Pad};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::parts::fact;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Next {
    message: String,
    /// The message takes the keyboard when it is next drawn.
    pub(super) write: bool,
    /// The head a commit was asked for at: when it has moved the message is
    /// the commit's, and a refused one keeps it.
    sent: Option<Option<String>>,
}

impl Next {
    fn off(&self, app: &App) -> Option<&'static str> {
        let none = app.history.status.as_ref().is_none_or(|s| staged(s) == 0);
        none.then_some("Put a file in it first").or(self.message.trim().is_empty().then_some("Say what changed first"))
    }

    /// Commits, when there is something to and it has its message.
    pub(super) fn go(&mut self, cx: &mut Cx<'_, '_>) {
        if self.off(cx.app).is_none() {
            edit(cx, m::HISTORY_COMMIT, json!({"message": self.message.trim()}));
            self.sent = cx.app.history.status.as_ref().map(|s| s.head.clone());
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(status) = cx.app.history.status.clone() else { return };
        if self.sent.take().is_some_and(|was| was != status.head) {
            self.message.clear();
        }
        scroll(ui, "##versions-commit", cx.room, || {
            let last = cx.app.history.recent.first().map_or_else(|| "none yet".to_owned(), |c| c.subject.clone());
            let branch = status.branch.as_deref().unwrap_or("none");
            fact(ui, "versions-folder-at", "Folder", "Where the project is kept", &status.root);
            fact(ui, "versions-on", "Branch", "The branch the commit goes on", branch);
            fact(ui, "versions-last", "After", "The last commit, which this one comes after", &last);
            fact(ui, "versions-in", "Files", "How many files are in it", &staged(&status).to_string());
            let pressed = layout::column(ui, |column| column.inset(Pad::all(space::edge()), |column| {
                column.gap(space::edge());
                let entered = column.put(|width| {
                    let tip = Tip::new("Message", "What changed and why, kept with the commit").key(Bound::Panel(MESSAGE_KEY));
                    if std::mem::take(&mut self.write) {
                        ui.set_keyboard_focus_here();
                    }
                    TextField::new("versions-message", tip, "What changed", width).show(ui, &mut self.message);
                    crate::ui::interact::cancelled_edit(ui);
                    cx.focused && ui.io().want_text_input() && (ui.io().key_super() || ui.io().key_ctrl())
                        && ui.is_key_pressed_with_repeat(Key::Enter, false)
                });
                let button = Button::new("versions-commit", "Commit", "Keeps the files that are in it in the project's history, under the message");
                column.put(|_| button.tone(Tone::Primary).key(Bound::Panel(COMMIT_KEY)).off(self.off(cx.app)).show(ui)) || entered
            }));
            if pressed {
                self.go(cx);
            }
        });
    }
}
