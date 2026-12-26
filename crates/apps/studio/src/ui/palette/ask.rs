//! What is typed, as a message to the agent: the command pane's own row
//! for it, where it goes, and the page that says how the send stands
//! (docs/apps/studio/studio-chat.md, "One bar").
use dear_imgui_rs::Ui;
use serde_json::Value;

use super::form::foot;
use crate::api::command::{Route, route};
use crate::app::App;
use crate::app::chat_session::{ChatLink, ChatSend, SendState, short_id};
use crate::ui::kit::button::{Button, Tone as Look};
use crate::ui::kit::feedback;
use crate::ui::kit::find::{self, Found, Kind};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::touch::end_at;
use crate::ui::kit::words::paragraph;

/// The sending page's line on where the reply opens.
const REPLY_LINE: &str = "The reply opens in the Agent panel.";
/// How much of a long message is quoted.
const QUOTE_BYTES: usize = 280;

/// Where the agent's row sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum At {
    /// Return sends.
    First,
    Last,
}

/// The agent's row for `typed` over `rows`: none for nothing typed; first
/// when the pane was opened from the Agent panel (`agent`) or the routing
/// sends the text to the agent ([`route`]), else last.
pub(super) fn place(typed: &str, rows: &[Value], agent: bool) -> Option<At> {
    if typed.trim().is_empty() {
        return None;
    }
    Some(if agent || route(typed, rows) == Route::Ask { At::First } else { At::Last })
}

/// The agent's row for `typed`.
pub(super) fn row(app: &App, typed: &str, at: At) -> Found {
    let mut facts = vec![destination(app.chat_session())];
    facts.extend(note(&app.chat_link));
    facts.push(
        match at {
            At::First => "The results under it run as they always do: pick one to run it instead.",
            At::Last => "Return runs the first result, which has this name: pick this row to send it instead.",
        }
        .to_owned(),
    );
    Found {
        facts,
        off: off(&app.chat_link).map(str::to_owned),
        ..Found::new(Kind::Agent, Icon::Chat, "Ask the agent", format!("\u{201c}{}\u{201d}", clip(typed.trim(), QUOTE_BYTES)))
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

/// Why nothing can be sent now: the session waits on the owner.
pub(super) fn off(link: &ChatLink) -> Option<&'static str> {
    (*link == ChatLink::NeedsYou).then_some("Answer the agent's pending question in Rush view first")
}

/// Where the text goes and where its reply shows.
fn destination(session: Option<&str>) -> String {
    match session {
        Some(id) => format!("Goes to the agent session {} in the Agent panel, where the reply opens.", short_id(id)),
        None => "Starts a new agent session in the Agent panel, where the reply opens.".to_owned(),
    }
}

/// What stands between the text and the agent.
fn note(link: &ChatLink) -> Option<String> {
    Some(match link {
        ChatLink::SignedOut => "Not signed in: the Agent panel asks you to sign in to Claude or Codex in Rush, and the message waits until then.".to_owned(),
        ChatLink::NoRush(_) => "Rush is not installed: the Agent panel says how to get it, and the message waits.".to_owned(),
        ChatLink::Failed(why) => format!("The Agent panel stopped on an error ({}): the message waits for its Try again.", clip(why, 120)),
        // Its row is off, and says why.
        ChatLink::NeedsYou | ChatLink::Unknown | ChatLink::Checking | ChatLink::Ready => return None,
    })
}

/// How a sent message stands, as the sending page says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Busy,
    /// Held until the owner acts (a sign-in, an install).
    Waiting,
    Failed,
}

/// The sending page's line for the message (`sent`, the last sent) and
/// the Chat's `link`.
fn send_line(sent: Option<&ChatSend>, link: &ChatLink) -> (Tone, String) {
    let short = sent.map(|s| short_id(&s.session)).unwrap_or_default();
    match sent.map(|s| &s.state) {
        Some(SendState::Failed(why)) => (
            Tone::Failed,
            format!("Rush did not take it: {}. The message is kept: Try again in the Agent panel sends it.", clip(why.trim(), 200)),
        ),
        Some(SendState::Sending) => (Tone::Busy, format!("Sending to session {short}")),
        _ => match link {
            ChatLink::SignedOut => (Tone::Waiting, "Waiting for a sign-in: sign in to Claude or Codex in the Agent panel and it goes.".to_owned()),
            ChatLink::NoRush(_) => (Tone::Waiting, "Rush is not installed: the Agent panel says how to get it. The message waits.".to_owned()),
            ChatLink::Failed(why) => (Tone::Failed, format!("The Agent panel stopped on an error: {}. The message waits for its Try again.", clip(why.trim(), 200))),
            ChatLink::Ready | ChatLink::NeedsYou => (Tone::Busy, format!("Sending to session {short}")),
            ChatLink::Unknown | ChatLink::Checking => (Tone::Busy, format!("Starting agent session {short}")),
        },
    }
}

/// What the sending page asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Then {
    /// Rush has it, or the page was closed: the message still goes.
    Close,
    /// Close, with the Agent panel open.
    Panel,
}

/// The pane after `typed` was sent: how the send goes, where the reply
/// opens, and the way there.
pub(super) fn sending(ui: &Ui, app: &App, typed: &str) -> Option<Then> {
    let sent = app.chat_sent.as_ref().filter(|s| s.text == typed);
    if sent.is_some_and(|s| s.state == SendState::Sent) {
        return Some(Then::Close);
    }
    crate::perf::keep_drawing("command pane sending");
    let (tone, says) = send_line(sent, &app.chat_link);
    let (icon, head, ink) = match tone {
        Tone::Failed => (Icon::Error, "Not sent to the agent", t::ERROR),
        Tone::Waiting => (Icon::Warning, "Waiting to send to the agent", t::WARN),
        Tone::Busy => (Icon::Chat, "Sending to the agent", t::TEXT),
    };
    find::title(ui, icon, head);
    let [x, y] = ui.cursor_screen_pos();
    let wide = ui.content_region_avail()[0];
    if tone == Tone::Busy {
        feedback::progress(ui, wide, None);
    }
    let mut top = y + space::EDGE;
    let quote = format!("\u{201c}{}\u{201d}", clip(typed, QUOTE_BYTES));
    // A failed send's line says where to try again instead.
    let reply = if tone == Tone::Failed { "" } else { REPLY_LINE };
    for (words, ink) in [(quote.as_str(), t::DIM), (says.as_str(), ink), (reply, t::DIM)] {
        if words.is_empty() {
            continue;
        }
        ui.set_cursor_screen_pos([x + space::EDGE, top]);
        paragraph(ui, words, ink, wide - 2.0 * space::EDGE);
        top = ui.item_rect_max()[1] + space::EDGE;
    }
    end_at(ui, [x, top]);
    let panel = Button::new("command-pane-agent", "Open Agent panel", "Shows the session and its replies").tone(Look::Primary);
    let close = Button::new("command-pane-done", "Close", "Closes this. The message still goes").key(Bound::Own("Escape"));
    foot(ui, [panel, close]).map(|n| if n == 0 { Then::Panel } else { Then::Close })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_agents_row_is_first_unless_a_result_has_the_name() {
        let redo = vec![json!({"id": "menu:redo", "kind": "command", "label": "Redo", "detail": "Make the grunts redo the last edit"})];
        assert_eq!(place("make the grunts more aggressive", &[], false), Some(At::First));
        assert_eq!(place("make the grunts redo", &redo, false), Some(At::First), "a description is prose");
        assert_eq!(place("redo", &redo, false), Some(At::Last));
        assert_eq!(place("redo", &redo, true), Some(At::First), "from the Agent panel it comes first");
        assert_eq!(place("   ", &[], true), None);
    }

    #[test]
    fn the_sending_page_says_where_the_message_stands() {
        let id = "0f1e2d3c-4b5a-4697-8877-665544332211";
        let sent = |state| ChatSend { text: "hi".into(), session: id.into(), state };
        let queued = sent(SendState::Queued);
        let (tone, line) = send_line(Some(&queued), &ChatLink::Checking);
        assert_eq!((tone, line.as_str()), (Tone::Busy, "Starting agent session 0f1e2d3c"));
        assert_eq!(send_line(Some(&queued), &ChatLink::SignedOut).0, Tone::Waiting);
        assert_eq!(send_line(Some(&queued), &ChatLink::NoRush("none".into())).0, Tone::Waiting);
        assert_eq!(send_line(Some(&queued), &ChatLink::Failed("boom".into())).0, Tone::Failed);
        let (tone, line) = send_line(Some(&sent(SendState::Sending)), &ChatLink::Ready);
        assert_eq!((tone, line.as_str()), (Tone::Busy, "Sending to session 0f1e2d3c"));
        let (tone, line) = send_line(Some(&sent(SendState::Failed("no such session".into()))), &ChatLink::Ready);
        assert_eq!(tone, Tone::Failed);
        assert!(line.contains("no such session") && line.contains("Try again"), "{line}");
        // The row is off only while the agent waits on the owner.
        assert!(off(&ChatLink::NeedsYou).is_some());
        assert!(off(&ChatLink::SignedOut).is_none());
        assert_eq!(clip("abcdef", 3), "abc\u{2026}");
        assert_eq!(clip("ab", 3), "ab");
        assert!(destination(None).starts_with("Starts a new agent session"));
        assert!(destination(Some(id)).contains("0f1e2d3c"));
    }
}
