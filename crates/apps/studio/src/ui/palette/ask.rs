//! What is typed, as a message to the assistant: the command pane's own row
//! for it and where it goes (docs/apps/studio/assistant.md, "The command
//! pane").
use crate::app::App;
use crate::ui::kit::find::{Found, Kind};
use crate::ui::kit::icon::Icon;

pub(super) fn row() -> Found {
    Found::new(Kind::Agent, Icon::Chat, "Ask the assistant", "")
}

/// Sends `typed`. When nobody answers there, the panel says why and has the
/// words in its box.
pub(super) fn send(app: &mut App, typed: &str) {
    if app.ask_assistant(typed).is_err() {
        let box_ = &mut app.assistant.draft.text;
        if !box_.trim().is_empty() {
            box_.push('\n');
        }
        box_.push_str(typed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_nobody_takes_wait_in_the_assistants_box() {
        let mut app = App::new();
        send(&mut app, "make it night");
        assert!(app.frame.assistant.front);
        assert_eq!(app.assistant.draft.text, "make it night");
        send(&mut app, "and foggy");
        assert_eq!(app.assistant.draft.text, "make it night\nand foggy");
    }
}
