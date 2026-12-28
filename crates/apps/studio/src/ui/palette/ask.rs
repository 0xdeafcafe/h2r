//! What is typed, as a message to the assistant: the command pane's own row
//! for it and where it goes (docs/apps/studio/assistant.md, "The command
//! pane").
use serde_json::Value;

use crate::api::command::{Route, route};
use crate::app::App;
use crate::ui::kit::find::{Found, Kind};
use crate::ui::kit::icon::Icon;

/// How much of a long message is quoted.
const QUOTE_BYTES: usize = 280;

/// Where the assistant's row sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum At {
    /// Return sends.
    First,
    Last,
}

/// The assistant's row for `typed` over `rows`: none for nothing typed;
/// first when the routing sends the text to it ([`route`]), else last.
pub(super) fn place(typed: &str, rows: &[Value]) -> Option<At> {
    if typed.trim().is_empty() {
        return None;
    }
    Some(if route(typed, rows) == Route::Ask { At::First } else { At::Last })
}

/// The assistant's row for `typed`.
pub(super) fn row(app: &App, typed: &str, at: At) -> Found {
    let next = match at {
        At::First => "The results under it run as they always do: pick one to run it instead.",
        At::Last => "Return runs the first result, which has this name: pick this row to send it instead.",
    };
    Found {
        facts: vec![destination(app), next.to_owned()],
        ..Found::new(Kind::Agent, Icon::Chat, "Ask the assistant", format!("\u{201c}{}\u{201d}", clip(typed.trim(), QUOTE_BYTES)))
    }
}

/// `text` cut to at most `max` bytes at a character boundary, `…` after.
fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\u{2026}", text[..end].trim_end())
}

/// The conversation the text goes to.
fn destination(app: &App) -> String {
    let shown = app.assistant.shown.as_deref().and_then(|id| app.assistant.get(id));
    match shown {
        Some(c) if !c.said_nothing() => {
            let waits = if app.assistant.working(&c.id) { ", after the answer under way" } else { "" };
            format!("Goes to the conversation \u{201c}{}\u{201d}{waits}.", c.name())
        }
        _ => "Begins a new conversation in the Assistant.".to_owned(),
    }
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
    use serde_json::json;

    #[test]
    fn the_assistants_row_is_first_unless_a_result_has_the_name() {
        let redo = vec![json!({"id": "menu:redo", "kind": "command", "label": "Redo", "detail": "Make the grunts redo the last edit"})];
        assert_eq!(place("make the grunts more aggressive", &[]), Some(At::First));
        assert_eq!(place("make the grunts redo", &redo), Some(At::First), "a description is prose");
        assert_eq!(place("redo", &redo), Some(At::Last));
        assert_eq!(place("   ", &[]), None);
    }

    #[test]
    fn words_nobody_takes_wait_in_the_assistants_box() {
        let mut app = App::new();
        assert!(destination(&app).starts_with("Begins a new conversation"));
        send(&mut app, "make it night");
        assert!(app.frame.assistant.front);
        assert_eq!(app.assistant.draft.text, "make it night");
        send(&mut app, "and foggy");
        assert_eq!(app.assistant.draft.text, "make it night\nand foggy");
        assert_eq!((clip("abcdef", 3), clip("ab", 3)), ("abc\u{2026}".to_owned(), "ab".to_owned()));
    }
}
