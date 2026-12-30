//! What the list of conversations says of each: the dot, the line under its
//! name, and whether a search finds it (docs/apps/studio/assistant.md,
//! "Conversations").

use super::Talk;
use super::broke::Broke;
use super::conversation::{Conversation, Entry, Went};
use super::says;
use super::wire::{Wants, clip};

/// The longest line under a name, in letters. The row cuts it to its width.
const LINE: usize = 120;
/// How much of a line that was found is before the word that found it.
const BEFORE: usize = 24;

/// The dot before a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sign {
    /// It waits for the person.
    Wants,
    /// It ended, and the person has not looked.
    News,
    Working,
    Quiet,
}

pub(crate) fn sign(talk: Option<&Talk>) -> Sign {
    let Some(talk) = talk else { return Sign::Quiet };
    if talk.needs_owner() {
        Sign::Wants
    } else if talk.working() {
        Sign::Working
    } else if talk.news {
        Sign::News
    } else {
        Sign::Quiet
    }
}

/// `words` as the middle of a sentence. A name or an address stays as it is.
fn lower(words: &str) -> String {
    let mut all = words.chars();
    match (all.next(), all.clone().next()) {
        (Some(first), Some(next)) if next.is_lowercase() || next == ' ' => first.to_lowercase().chain(all).collect(),
        _ => words.to_owned(),
    }
}

fn first_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|l| !l.is_empty())
}

/// What the conversation waits for, does, or did last.
pub(crate) fn line(c: &Conversation, talk: Option<&Talk>) -> String {
    let said = now(c, talk).unwrap_or_else(|| last(c));
    clip(&said, LINE)
}

fn now(c: &Conversation, talk: Option<&Talk>) -> Option<String> {
    let talk = talk?;
    if let Some(open) = talk.asks.first() {
        return Some(match &open.ask.wants {
            Wants::Leave { what, .. } => format!("Wants to {}", lower(what)),
            Wants::Answers(all) => format!("Asks: {}", all.first().map_or("a question", |q| q.text.as_str())),
        });
    }
    let who = c.choice.label();
    match &talk.broke {
        Some(Broke::Lost { again: Some(_), .. }) => return Some("Connection lost. It is tried again".to_owned()),
        Some(Broke::Lost { .. }) => return Some("Connection lost".to_owned()),
        Some(Broke::UsedUp { sends: Some(_), .. }) => return Some(format!("Goes by itself once {who} is back")),
        Some(Broke::UsedUp { .. }) => return Some(format!("{who} is used up")),
        Some(Broke::SignedOut { .. }) => return Some(format!("{who} is signed out")),
        Some(Broke::Failed) | None => {}
    }
    if talk.starting {
        return Some(format!("Starting {who}"));
    }
    if talk.working() {
        let step = c.entries.iter().rev().find_map(|e| match e {
            Entry::Used { tool, with, went: Went::Working, .. } => Some(says::told(tool, with).now),
            _ => None,
        });
        return Some(format!("Working: {}", step.map_or_else(|| "thinking".to_owned(), |s| lower(&s))));
    }
    talk.news.then(|| "Finished. You haven't read it".to_owned())
}

/// What it did or said last.
fn last(c: &Conversation) -> String {
    if c.stopped() {
        return "Stopped".to_owned();
    }
    let found = c.entries.iter().rev().find_map(|e| match e {
        Entry::Used { tool, with, changed: Some(change), .. } if change.reason().is_none() => {
            let end = match (change.undone, change.kept) {
                (true, _) => ", taken back",
                (_, true) => ", kept",
                _ => "",
            };
            Some(format!("{}{end}", says::told(tool, with).done))
        }
        Entry::Said { text, .. } => first_line(text).map(plain),
        Entry::Note { text, bad: true } => Some(text.clone()),
        Entry::You { .. } => Some("Not answered".to_owned()),
        _ => None,
    });
    found.unwrap_or_else(|| "Nothing was said yet".to_owned())
}

/// A line of an answer with its marks left out.
fn plain(line: &str) -> String {
    line.trim_start_matches(['#', '>', '-', '*', ' ']).replace(['*', '`'], "")
}

/// Whether `what` finds the conversation: every word of it in the name, or in
/// one line that was said. That line comes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    Name,
    Line(String),
}

pub(crate) fn finds(c: &Conversation, what: &str) -> Option<Found> {
    let what = what.to_lowercase();
    let words: Vec<&str> = what.split_whitespace().collect();
    let all = |text: &str| {
        let text = text.to_lowercase();
        words.iter().all(|w| text.contains(w))
    };
    if all(&c.name()) {
        return Some(Found::Name);
    }
    let texts = c.entries.iter().rev().filter_map(|e| match e {
        Entry::You { message, .. } => Some(message.text.as_str()),
        Entry::Said { text, .. } => Some(text.as_str()),
        _ => None,
    });
    let line = texts.flat_map(str::lines).find(|l| all(l))?;
    Some(Found::Line(around(&plain(line.trim()), words.first().copied().unwrap_or_default())))
}

/// `line` from a little before `word` on.
fn around(line: &str, word: &str) -> String {
    let lower: String = line.to_lowercase();
    let Some(at) = lower.find(word).map(|at| lower[..at].chars().count()) else { return clip(line, LINE) };
    if at <= BEFORE {
        return clip(line, LINE);
    }
    let from: String = line.chars().skip(at - BEFORE).collect();
    // From the next whole word.
    let from = from.split_once(' ').map_or(from.as_str(), |(_, rest)| rest);
    format!("…{}", clip(from, LINE))
}

#[cfg(test)]
mod tests {
    use super::super::conversation::Changed;
    use super::super::wire::{Ask, Message, Question};
    use super::super::{Open, To};
    use super::*;
    use serde_json::json;
    use std::time::Instant;

    fn chat() -> Conversation {
        let mut c = Conversation { title: "Cover at red base".into(), ..Conversation::default() };
        c.entries = vec![
            Entry::You { message: Message::text("Put some rocks by the ramp"), turn: None },
            Entry::Said { id: "a".into(), text: "**Three** rocks stand by the ramp.\nThe Warthog still fits between them and the wall, with room for one more on the left".into() },
        ];
        c
    }

    fn asks(wants: Wants) -> Talk {
        Talk { asks: vec![Open { ask: Ask { id: "q".into(), wants }, to: To::Wire }], ..Talk::default() }
    }

    #[test]
    fn a_search_finds_names_and_what_was_said() {
        let c = chat();
        assert_eq!(finds(&c, "red COVER"), Some(Found::Name));
        assert_eq!(finds(&c, ""), Some(Found::Name), "nothing typed finds them all");
        assert_eq!(finds(&c, "three rocks"), Some(Found::Line("Three rocks stand by the ramp.".into())));
        assert_eq!(finds(&c, "some rocks"), Some(Found::Line("Put some rocks by the ramp".into())));
        let Some(Found::Line(far)) = finds(&c, "one more") else { panic!("a word far in a line is found") };
        assert!(far.starts_with('…') && far.contains("one more") && far.chars().count() < 60, "{far}");
        assert_eq!(finds(&c, "banshee"), None);
    }

    #[test]
    fn the_dot_says_who_waits_for_whom() {
        let working = || Talk { since: Some(Instant::now()), ..Talk::default() };
        assert_eq!(sign(None), Sign::Quiet);
        assert_eq!(sign(Some(&working())), Sign::Working);
        assert_eq!(sign(Some(&Talk { news: true, ..Talk::default() })), Sign::News);
        let mut both = asks(Wants::Answers(Vec::new()));
        (both.since, both.news) = (Some(Instant::now()), true);
        assert_eq!(sign(Some(&both)), Sign::Wants, "it works no further before it is answered");
        assert_eq!(sign(Some(&Talk { broke: Some(Broke::Failed), ..Talk::default() })), Sign::Wants);
    }

    #[test]
    fn the_line_says_what_it_waits_for_or_did_last() {
        let mut c = chat();
        assert_eq!(line(&c, None), "Three rocks stand by the ramp.");
        let start = asks(Wants::Leave { what: "Start a game with four bots".into(), detail: String::new(), always: false });
        assert_eq!(line(&c, Some(&start)), "Wants to start a game with four bots");
        let which = asks(Wants::Answers(vec![Question { text: "Which door?".into(), ..Question::default() }]));
        assert_eq!(line(&c, Some(&which)), "Asks: Which door?");
        assert_eq!(line(&c, Some(&Talk { news: true, ..Talk::default() })), "Finished. You haven't read it");
        c.uses("t".into(), "mcp__studio__find".into(), json!({"query": "rocks"}));
        assert_eq!(line(&c, Some(&Talk { since: Some(Instant::now()), ..Talk::default() })), "Working: looking for rocks");
        c.uses("u".into(), "mcp__studio__change".into(), json!({"label": "add 3 rocks"}));
        let Some(Entry::Used { changed, .. }) = c.entries.last_mut() else { unreachable!() };
        *changed = Some(Changed { kept: true, ..Changed::default() });
        assert_eq!(line(&c, None), "Added 3 rocks, kept");
        c.note(super::super::conversation::STOPPED, false);
        assert_eq!(line(&c, None), "Stopped");
    }
}
