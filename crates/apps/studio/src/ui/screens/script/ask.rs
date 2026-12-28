//! Ask AI: what to change, sent to the assistant, a
//! Rush session on the user's own account
//! (docs/apps/studio/assistant.md). Studio keeps no text model of its
//! own. The message names the script, carries its text and the request,
//! and tells the session to make the change through the agent API's
//! `script.*` methods, so it lands in the open level as one step to undo.

use dear_imgui_rs::Ui;

use super::shown;
use crate::assistant::requests::script_edit_message;
use crate::app::scripts::Entry;
use crate::app::scripts::nav::Draft;
use crate::app::{Action, App, ScriptAction};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::area;
use crate::ui::kit::layout;
use crate::ui::kit::menu;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};

const MAX_SOURCE_BYTES: usize = 128 * 1024;
const MAX_INSTRUCTION_BYTES: usize = 4096;
const ASK: &str = "##script-ai-request";
/// The box for the request.

#[derive(Default)]
pub(super) struct Ask {
    request: String,
    error: Option<String>,
}

impl Ask {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// The box under the tool just drawn; `pressed` opens it.
    pub(super) fn show(&mut self, ui: &Ui, app: &App, actions: &mut Vec<Action>, pressed: bool) {
        if pressed {
            self.error = None;
            menu::open_below(ui, ASK, false);
        }
        let Some(_box) = menu::popup(ui, ASK) else { return };
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("What to change", "The assistant makes the change in the open level, as one step to undo");
        layout::column_wide(ui, size::FORM_W, |col| {
            if col.put(|w| area(ui, "script-ai-change", tip, &mut self.request, [w, 3.0 * size::BAND])) {
                self.error = None;
            }
            col.gap(space::WORD);
            let off = self.request.trim().is_empty().then_some("Say what to change first");
            let send = Button::new("script-ai-send", "Send", "Sends this script and what to change to the assistant, on your own Claude or Codex account").tone(Tone::Primary);
            if col.put(|_| send.off(off).show(ui)) {
                match shown(app, |_, e, d| message(app, e, d, &self.request)) {
                    Some(Ok(message)) => {
                        actions.push(Action::Script(ScriptAction::AskAssistant { message }));
                        self.clear();
                        ui.close_current_popup();
                    }
                    Some(Err(why)) => self.error = Some(why),
                    None => ui.close_current_popup(),
                }
            }
            if let Some(why) = &self.error {
                col.gap(space::ICON);
                col.put(|w| feedback::message(ui, Level::Error, why, w));
            }
        });
    }
}

/// What is sent: the text as it is here, and the request.
fn message(app: &App, entry: &Entry, edit: &Draft, request: &str) -> Result<String, String> {
    let request = request.trim();
    if request.len() > MAX_INSTRUCTION_BYTES || edit.text.len() > MAX_SOURCE_BYTES {
        return Err("The request or the script is too long to send".into());
    }
    let kind = match entry.source.item {
        hs::Item::Script(_) => "script",
        hs::Item::Global(_) => "global",
    };
    Ok(script_edit_message(app.loaded_map(), kind, &entry.source.name, &edit.text, request))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_text_model_provider_is_left() {
        // Every text call goes through the assistant: the ai layer has no chat
        // provider, no model switch and no text key setting.
        assert!(crate::ai::Hub::new().providers().is_empty());
        let src = include_str!("../../../ai.rs");
        assert!(!src.contains("pub mod chat;"));
        let hub = include_str!("../../../ai/jobs.rs");
        assert!(!hub.contains("ChatProvider") && !hub.contains("OpenAiChat"));
    }

    #[test]
    fn ask_ai_goes_to_the_assistant_and_brings_it_out() {
        let mut app = App::new();
        assert!(app.ask_assistant("hello").unwrap_err().contains("no claude"), "nobody answers in a bare window");
        let asked = crate::assistant::tests::Fakes::install(&mut app);
        app.dispatch(Action::Script(ScriptAction::AskAssistant { message: "hello".into() }));
        assert!(app.frame.assistant.front);
        assert!(asked.sent()[0].starts_with("hello"));
    }
}
