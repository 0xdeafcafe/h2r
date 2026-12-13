//! Ask AI for the script editor: the request goes to the Chat, Studio's one
//! conversation, a Rush session on the user's own account
//! (docs/apps/studio/studio-chat.md). Studio keeps no text model of its own.
//! The message names the definition, carries the editor's text and the
//! request, and tells the session to make the edit through the agent API's
//! `script.*` methods, so it lands in the open map as one undo step.
use dear_imgui_rs::Ui;

use crate::App;
use crate::app::chat_session::script_edit_message;
use crate::app::scripts::Entry;
use crate::app::scripts::nav::Draft;
use crate::app::{Action, ScriptAction};
use crate::theme;

const MAX_SOURCE_BYTES: usize = 128 * 1024;
const MAX_INSTRUCTION_BYTES: usize = 4096;
const ASK: &str = "Ask AI to edit script###script-ai-request";

#[derive(Default)]
pub(super) struct DraftAi {
    request: String,
    status: Option<Result<String, String>>,
}

impl DraftAi {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn draw(&mut self, ui: &Ui, app: &App, entry: &Entry, edit: &Draft, actions: &mut Vec<Action>) {
        if crate::theme::ButtonKind::Secondary.draw(ui, "Ask AI…##script-ai") {
            ui.open_popup(ASK);
        }
        if ui.is_item_hovered() {
            ui.tooltip_text("Ask the Chat to edit this definition. It runs on your Rush account");
        }
        if let Some(_popup) = ui.begin_popup(ASK) {
            ui.text("Sent to the Chat, on your Rush account");
            ui.set_next_item_width(390.0f32.min(ui.main_viewport().work_size()[0] * 0.8));
            ui.input_text("##script-ai-change", &mut self.request)
                .hint("Describe the change to this definition")
                .build();
            let _off = ui.begin_disabled_with_cond(self.request.trim().is_empty());
            if crate::theme::ButtonKind::Primary.draw(ui, "Send to Chat") {
                match message(app, entry, edit, &self.request) {
                    Ok(message) => {
                        actions.push(Action::Script(ScriptAction::AskChat { message }));
                        self.status = Some(Ok("Sent to the Chat. It edits through Studio's script methods.".into()));
                        self.request.clear();
                        ui.close_current_popup();
                    }
                    Err(error) => self.status = Some(Err(error)),
                }
            }
            if let Some(Err(error)) = &self.status {
                crate::ui::message::line(ui, "script_ai-1", &error, theme::ERROR);
            }
        }
        match &self.status {
            Some(Ok(text)) => ui.text_wrapped(text),
            Some(Err(text)) if !ui.is_popup_open(ASK) => crate::ui::message::line(ui, "script_ai-2", &text, theme::ERROR),
            _ => {}
        }
    }
}

/// The message Ask AI sends: the editor's text for `entry`, the request.
fn message(app: &App, entry: &Entry, edit: &Draft, request: &str) -> Result<String, String> {
    let request = request.trim();
    if request.len() > MAX_INSTRUCTION_BYTES || edit.text.len() > MAX_SOURCE_BYTES {
        return Err("The request or definition is too long to send".into());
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
        // Every text call goes through the Chat: the ai layer has no chat
        // provider, no model switch and no text key setting.
        assert!(crate::ai::Hub::new().providers().is_empty());
        let src = include_str!("../ai.rs");
        assert!(!src.contains("pub mod chat;"));
        let hub = include_str!("../ai/jobs.rs");
        assert!(!hub.contains("ChatProvider") && !hub.contains("OpenAiChat"));
    }

    #[test]
    fn ask_ai_goes_to_the_chat_session_not_a_provider() {
        let mut app = App::new();
        assert!(app.next_chat_message().is_none());
        app.ask_chat("hello".into());
        assert_eq!(app.command_panel.as_deref(), Some("chat"));
        assert_eq!(app.next_chat_message().as_deref(), Some("hello"));
        assert!(app.next_chat_message().is_none());
    }
}
