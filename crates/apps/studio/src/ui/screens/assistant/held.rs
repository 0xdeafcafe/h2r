//! The card at the end of a conversation whose last answer did not come or
//! was stopped: what stands in the way, what happens by itself, and what can
//! be pressed (docs/apps/studio/assistant.md, "When an answer does not
//! come").

use std::time::Instant;

use dear_imgui_rs::Ui;

use crate::app::{App, dates};
use crate::assistant::broke::{Again, Broke, TRIES};
use crate::assistant::conversation::{Choice, Conversation, Stands};
use crate::assistant::wire::clip;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Column};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::popup_anchor::{self, Rect};
use crate::ui::kit::talk;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::shell::Cx;

use super::said::TITLE_UNDER;

const SIGN_IN: &str = "Opens the program's own sign-in. ick sees no password and no key";
const CONNECTIONS: &str = "Shows who can answer here, and how each of them stands";
const OTHERS: &str = "##assistant-others";
/// The longest a program's own reason is in a card.
const SAID: usize = 120;

/// Whether conversation `id` stands still and needs a word on why.
pub(super) fn any(app: &App, id: &str) -> bool {
    let (Some(c), talk) = (app.assistant.get(id), app.assistant.talk(id)) else { return false };
    if talk.is_some_and(|t| t.working()) {
        return false;
    }
    talk.is_some_and(|t| t.held || t.broke.is_some()) || c.stopped() || c.unanswered()
}

/// What of it is shown, with nothing borrowed of the app.
enum Why {
    Lost { detail: String, trying: bool },
    UsedUp { said: String, sends: bool },
    SignedOut { opened: bool },
    Stopped,
    Failed { answered: bool },
}

fn why(app: &App, id: &str) -> Option<Why> {
    let c = app.assistant.get(id)?;
    let talk = app.assistant.talk(id);
    Some(match talk.and_then(|t| t.broke.as_ref()) {
        Some(Broke::Lost { why, again }) => Why::Lost { detail: lost(again.as_ref(), why, Instant::now()), trying: again.is_some() },
        Some(Broke::UsedUp { said, sends }) => Why::UsedUp { said: said.clone(), sends: sends.is_some() },
        Some(Broke::SignedOut { opened, .. }) => Why::SignedOut { opened: opened.is_some() },
        Some(Broke::Failed) | None if c.stopped() => Why::Stopped,
        Some(Broke::Failed) | None => Why::Failed { answered: !c.unanswered() },
    })
}

/// The words of a program as a sentence, with room for one after it.
fn sentence(said: &str) -> String {
    let said = clip(said.lines().next().unwrap_or_default().trim().trim_end_matches('.'), SAID);
    if said.is_empty() { said } else { format!("{said}. ") }
}

/// What happens to a message whose connection went. Once nothing goes by
/// itself it has the program's reason, `why`.
fn lost(again: Option<&Again>, why: &str, now: Instant) -> String {
    match again {
        Some(again) => format!("Your message is kept. Trying again in {} s, {} of {TRIES}.", again.left(now), again.n),
        None => format!("{}Your message is kept.", sentence(why)),
    }
}

/// "Claude is used up until 14:30", and what the button that has the message
/// go then says.
fn used_up(who: &str, back: Option<u64>, now: u64) -> (String, String) {
    let Some(back) = back else { return (format!("{who} is used up for now"), "Send it later".to_owned()) };
    let when = dates::coming(back, now);
    (format!("{who} is used up until {}", when.strip_prefix("at ").unwrap_or(&when)), format!("Send it {when}"))
}

pub(super) fn card(cx: &mut Cx<'_, '_>, id: &str, width: f32) -> Result<(), String> {
    let ui = cx.ui;
    let Some(why) = why(cx.app, id) else { return Ok(()) };
    let edge = match why {
        Why::Lost { .. } | Why::UsedUp { .. } | Why::Failed { .. } => t::WARN,
        Why::SignedOut { .. } => t::ERROR,
        Why::Stopped => t::ACCENT,
    };
    let mut went = Ok(());
    talk::card(ui, width, edge, |width| {
        went = layout::column_wide(ui, width, |column| {
            column.gap(TITLE_UNDER);
            match why {
                Why::Lost { detail, trying } => no_connection(cx, id, column, &detail, trying),
                Why::UsedUp { said, sends } => return no_plan(cx, id, column, &said, sends),
                Why::SignedOut { opened } => return no_sign_in(cx, id, column, opened),
                Why::Stopped => return stopped(cx, id, column),
                Why::Failed { answered } => failed(cx, id, column, answered),
            }
            Ok(())
        });
    });
    went
}

/// The title of the card, and what is under it.
fn says(ui: &Ui, column: &mut Column<'_>, title: &str, detail: &str) {
    column.put(|width| talk::asks(ui, title, width));
    if !detail.is_empty() {
        column.put(|width| talk::says(ui, detail, t::DIM, width));
    }
}

fn again<'a>() -> Button<'a> {
    Button::new("assistant-again", "Try again", "Sends your message again").tone(Tone::Primary)
}

fn no_connection(cx: &mut Cx<'_, '_>, id: &str, column: &mut Column<'_>, detail: &str, trying: bool) {
    let ui = cx.ui;
    let who = cx.app.assistant.get(id).map_or("", |c| c.choice.label());
    says(ui, column, &format!("No answer from {who}"), detail);
    let left = if trying {
        vec![
            Button::new("assistant-again", "Try now", "Sends your message again at once").tone(Tone::Primary),
            Button::new("assistant-stops-trying", "Stop trying", "Keeps your message, and sends it when you say so"),
        ]
    } else {
        vec![again()]
    };
    match column.put(|width| talk::actions(ui, width, None, &left, &[])) {
        Some(0) => cx.app.assistant_go_on(id),
        Some(_) => cx.app.assistant_stop_trying(id),
        None => {}
    }
}

fn no_plan(cx: &mut Cx<'_, '_>, id: &str, column: &mut Column<'_>, said: &str, sends: bool) -> Result<(), String> {
    let ui = cx.ui;
    let who = cx.app.assistant.get(id).map_or("", |c| c.choice.label());
    let back = cx.app.assistant_back(id);
    let (title, later) = used_up(who, back, dates::now());
    let other = cx.app.assistant_another(id);
    let detail = match other {
        _ if sends => "Your message goes by itself then, while ick is open.".to_owned(),
        Some(other) => format!("{} is signed in, and gets all that was said here.", other.label()),
        None => "Another one can go on with all that was said here, once it is connected.".to_owned(),
    };
    // The program may say when it is back, where ick does not know.
    let said = if back.is_none() { sentence(said) } else { String::new() };
    says(ui, column, &title, &format!("{said}{detail}"));
    let on = other.map(|other| format!("Go on with {}", other.label()));
    let first = match &on {
        Some(words) => Button::new("assistant-goes-with", words, "Has it answer here from now on, and sends it your message").tone(Tone::Primary),
        None => Button::new("assistant-other", "Connections\u{2026}", CONNECTIONS).tone(Tone::Primary),
    };
    let then = if sends {
        Button::new("assistant-sends-then", "Do not send it", "Keeps your message, and sends it when you say so")
    } else {
        let off = back.is_none().then_some("When it is back is not known: try again in a while");
        Button::new("assistant-sends-then", &later, "Sends your message by itself once the plan is back, while ick is open").off(off)
    };
    // With no time to go by, the person says when.
    let now = Button::new("assistant-again", "Try again", "Asks whether it is back").tone(Tone::Link);
    let right = if back.is_none() { vec![now] } else { Vec::new() };
    match (column.put(|width| talk::actions(ui, width, None, &[first, then], &right)), other) {
        (Some(0), Some(other)) => return cx.app.assistant_go_on_with(id, other),
        (Some(0), None) => cx.app.assistant.connect = true,
        (Some(1), _) => cx.app.assistant_send_when_back(id, !sends),
        (Some(_), _) => cx.app.assistant_go_on(id),
        (None, _) => {}
    }
    Ok(())
}

fn no_sign_in(cx: &mut Cx<'_, '_>, id: &str, column: &mut Column<'_>, opened: bool) -> Result<(), String> {
    let ui = cx.ui;
    let choice = cx.app.assistant.get(id).map(|c| c.choice).unwrap_or_default();
    let who = choice.label();
    // A key that does not work is not mended by a sign-in.
    let keyed = cx.app.assistant.settings().keyed(choice);
    let (title, detail) = match (keyed, opened) {
        (true, _) => (format!("{who} does not take your API key"), "Put another in Connections, then try again."),
        (_, true) => (format!("Waiting for {who}"), "Your message goes by itself once you are signed in."),
        _ => (format!("{who} is signed out"), "Sign in, and your message goes by itself."),
    };
    says(ui, column, &title, detail);
    let first = if keyed {
        again()
    } else {
        let words = if opened { "Sign in again" } else { "Sign in" };
        Button::new("assistant-sign-in", words, SIGN_IN).tone(Tone::Primary)
    };
    let from = ui.cursor_screen_pos();
    let wide = first.natural(ui) + space::WORD;
    let use_another = Button::new("assistant-other", "Use another", "Has another one answer here from now on");
    let another_wide = use_another.natural(ui);
    // ick may not see that it is done.
    let now = Button::new("assistant-again", "Try now", "Sends your message again at once").tone(Tone::Link);
    let right = if opened && !keyed { vec![now] } else { Vec::new() };
    let hit = column.put(|width| talk::actions(ui, width, None, &[first, use_another], &right));
    if hit == Some(1) {
        let min = [from[0] + wide, from[1] + TITLE_UNDER];
        let button = Rect { min, max: [min[0] + another_wide, min[1] + size::BUTTON] };
        popup_anchor::open_popup_from(ui, OTHERS, button);
    }
    others(cx, id, choice)?;
    match hit {
        Some(0) if keyed => cx.app.assistant_go_on(id),
        Some(0) => return cx.app.assistant_sign_in_for(id),
        Some(2) => cx.app.assistant_go_on(id),
        _ => {}
    }
    Ok(())
}

/// The others that can answer now, and where the rest get ready.
fn others(cx: &mut Cx<'_, '_>, id: &str, now: Choice) -> Result<(), String> {
    let ui = cx.ui;
    let Some(_menu) = menu::popup(ui, OTHERS) else { return Ok(()) };
    for other in Choice::ALL.into_iter().filter(|c| *c != now) {
        let standing = cx.app.assistant_standing(other);
        if !standing.ready() {
            continue;
        }
        let key = format!("assistant-other-{}", other.id());
        if MenuRow::new(&key, other.label()).note(standing.words()).does("Gets all that was said here, and your message").show(ui) {
            return cx.app.assistant_go_on_with(id, other);
        }
    }
    if MenuRow::new("assistant-other-connect", "Connections\u{2026}").icon(Icon::Link).does(CONNECTIONS).show(ui) {
        cx.app.assistant.connect = true;
    }
    Ok(())
}

fn stopped(cx: &mut Cx<'_, '_>, id: &str, column: &mut Column<'_>) -> Result<(), String> {
    let ui = cx.ui;
    let at = cx.app.assistant.get(id).and_then(Conversation::last_message);
    let changes = |c: &Conversation| at.map(|at| c.changes(at).into_iter().filter(|m| !m.change.undone).map(|m| m.done).collect::<Vec<_>>());
    let stands = Stands::of(&cx.app.assistant.get(id).and_then(changes).unwrap_or_default());
    let keeps = match at {
        Some(at) => cx.app.assistant_keeps(id, at),
        None => Some("Nothing was asked"),
    };
    let waits = cx.app.assistant.talk(id).is_some_and(|t| !t.queue.is_empty());
    says(ui, column, &stands.title, "");
    let does = if waits { "Sends what waits over the box" } else { "Has it finish what it was at" };
    let left = [
        Button::new("assistant-goes-on", "Go on", does).tone(Tone::Primary),
        Button::new("assistant-puts-back", &stands.back, "Puts back what it changed before you stopped it").off(keeps),
    ];
    match (column.put(|width| talk::actions(ui, width, None, &left, &[])), at) {
        (Some(0), _) => cx.app.assistant_go_on(id),
        (Some(_), Some(at)) => return cx.app.assistant_take_back(id, at),
        _ => {}
    }
    Ok(())
}

/// The reason is said over the card, in the program's words.
fn failed(cx: &mut Cx<'_, '_>, id: &str, column: &mut Column<'_>, answered: bool) {
    let ui = cx.ui;
    says(ui, column, if answered { "The answer broke off" } else { "Your last message was not answered" }, "");
    let first = if answered { Button::new("assistant-again", "Go on", "Has it finish what it was at").tone(Tone::Primary) } else { again() };
    let other = Button::new("assistant-other", "Connections\u{2026}", CONNECTIONS).tone(Tone::Link);
    match column.put(|width| talk::actions(ui, width, None, &[first], &[other])) {
        Some(0) => cx.app.assistant_go_on(id),
        Some(_) => cx.app.assistant.connect = true,
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::conversation::{Entry, STOPPED};
    use crate::assistant::wire::Message;

    #[test]
    fn a_lost_connection_says_when_it_is_tried_again_and_how_often() {
        let now = Instant::now();
        assert_eq!(lost(Some(&Again::posed(2, 8)), "fetch failed", now), "Your message is kept. Trying again in 8 s, 2 of 5.");
        assert_eq!(lost(None, "Connection error.\nat line 4", now), "Connection error. Your message is kept.");
        assert_eq!(lost(None, "", now), "Your message is kept.");
    }

    #[test]
    fn a_plan_that_is_used_up_says_until_when() {
        let now = 1_800_000_000;
        let (title, later) = used_up("Claude", Some(now + 60), now);
        assert!(title.starts_with("Claude is used up until ") && !title.contains(" at "), "{title}");
        assert!(later.starts_with("Send it "), "{later}");
        assert_eq!(used_up("Claude", None, now).0, "Claude is used up for now");
    }

    #[test]
    fn a_conversation_says_why_it_stands_still() {
        let mut app = App::new();
        let mut chat = Conversation { id: "c".into(), ..Conversation::default() };
        chat.entries.push(Entry::You { message: Message::text("Add rocks"), turn: None });
        app.assistant.show_tour_conversation(chat, None);
        assert!(any(&app, "c") && matches!(why(&app, "c"), Some(Why::Failed { answered: false })));
        let entries = &mut app.assistant.list[0].entries;
        entries.push(Entry::Said { id: "s".into(), text: "One rock stands.".into() });
        assert!(!any(&app, "c"), "an answer that came needs nothing");
        app.assistant.list[0].note(STOPPED, false);
        assert!(any(&app, "c") && matches!(why(&app, "c"), Some(Why::Stopped)));
        app.assistant.tour_talk("c").broke = Some(Broke::Lost { why: String::new(), again: Some(Again::posed(1, 4)) });
        assert!(matches!(why(&app, "c"), Some(Why::Lost { trying: true, .. })));
        app.assistant.tour_talk("c").since = Some(Instant::now());
        assert!(!any(&app, "c"), "it works on it");
    }
}
