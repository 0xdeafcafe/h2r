//! What the assistant did between two things it said, as one line: which
//! entries of a conversation stand together, the sentence that counts them
//! and how long they took (docs/apps/studio/assistant.md, "Its steps").
//!
//! ```text
//!   You   Used Said Used Used   Said   Used(changed)   Used
//!   One   Steps(1..5)           One    One             Steps(7..8)
//! ```
//!
//! It only reads the entries. What each step says is `says.rs`'s.

use std::ops::Range;

use super::conversation::{Entry, Went};
use super::says::{self, Kind};

/// The longest a passing word between two steps is, in letters. More than
/// this is an answer.
const PASSING: usize = 140;

/// A part of a conversation, as the panel shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// The entry of this number, by itself.
    One(usize),
    /// These entries, folded into one line. The first is a step.
    Steps(Range<usize>),
}

impl Part {
    /// The first of its entries.
    pub(crate) fn first(&self) -> usize {
        match self {
            Self::One(n) => *n,
            Self::Steps(of) => of.start,
        }
    }

    /// The last of its entries.
    pub(crate) fn last(&self) -> usize {
        match self {
            Self::One(n) => *n,
            Self::Steps(of) => of.end.saturating_sub(1).max(of.start),
        }
    }
}

/// Whether `e` only looked at something or tried it. A change of the level,
/// a step that is the owner's, a question and a changed file stand alone.
fn step(e: &Entry) -> bool {
    match e {
        Entry::Used { tool, with, changed: None, yours: None, .. } => !matches!(says::told(tool, with).kind, Kind::Asked | Kind::Wrote | Kind::Did),
        _ => false,
    }
}

/// Whether `text` is a word in passing between two steps, not an answer: one
/// short line with no list, code, table or heading in it, that asks nothing.
fn passing(text: &str) -> bool {
    let text = text.trim();
    let marks = ["#", "- ", "* ", "> ", "|", "```", "1. "];
    text.chars().count() <= PASSING
        && !text.contains(['\n', '`', '|'])
        && !text.ends_with('?')
        && !marks.iter().any(|m| text.starts_with(m))
}

/// `entries` as the panel shows them. `going` says that an answer is under
/// way with nothing asked: a passing word at its end may yet have a step
/// after it, and stays with those before it until the answer is there.
pub(crate) fn parts(entries: &[Entry], going: bool) -> Vec<Part> {
    let mut out = Vec::new();
    let mut n = 0;
    while n < entries.len() {
        if !step(&entries[n]) {
            out.push(Part::One(n));
            n += 1;
            continue;
        }
        let (mut end, mut at) = (n + 1, n + 1);
        while let Some(e) = entries.get(at) {
            at += 1;
            match e {
                Entry::Said { text, .. } if passing(text) => {}
                e if step(e) => end = at,
                _ => {
                    at -= 1;
                    break;
                }
            }
        }
        if going && at == entries.len() {
            end = at;
        }
        out.push(Part::Steps(n..end));
        n = end;
    }
    out
}

/// What the panel calls the group that begins with the use `id`, for whether
/// it is folded open.
pub(crate) fn fold(id: &str) -> String {
    format!("{id}/steps")
}

/// One step of a group, in plain words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    /// The entry it is.
    pub at: usize,
    /// What it does, while it does it, and once it did.
    pub now: String,
    pub done: String,
    /// What came of it, in a word or two, or nothing.
    pub came: String,
    /// `came` is all there is to say of its answer.
    pub whole: bool,
    pub went: Went,
}

impl Step {
    pub(crate) fn bad(&self) -> bool {
        matches!(self.went, Went::Badly | Went::Refused)
    }
}

/// The steps of a group. A step's `at` counts from the conversation's first entry.
pub(crate) fn steps(entries: &[Entry], of: Range<usize>) -> Vec<Step> {
    let each = entries.iter().enumerate().take(of.end).skip(of.start);
    each.filter_map(|(at, e)| match e {
        Entry::Used { tool, with, went, text, pictures, .. } => {
            let told = says::told(tool, with);
            let done = if told.kind == Kind::Pictured { says::took(&told, pictures.len()) } else { told.done };
            let (came, whole) = says::came(*went, text);
            Some(Step { at, now: told.now, done, came, whole, went: *went })
        }
        _ => None,
    })
    .collect()
}

/// "3 things", "1 place".
fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// The one sentence for all that was done in a group: "Looked at 3 things,
/// tried 2 places". One step alone says what it did itself.
pub(crate) fn sentence(entries: &[Entry], of: Range<usize>) -> String {
    let all = steps(entries, of.clone());
    if let [one] = all.as_slice() {
        return one.done.clone();
    }
    let kinds: Vec<Kind> = entries[of].iter().filter_map(|e| match e {
        Entry::Used { tool, with, .. } => Some(says::told(tool, with).kind),
        _ => None,
    }).collect();
    let n = |of: &[Kind]| kinds.iter().filter(|k| of.contains(k)).count();
    let mut said = Vec::new();
    let mut add = |n: usize, words: String| {
        if n > 0 {
            said.push(words);
        }
    };
    let looked = n(&[Kind::Looked]);
    add(looked, format!("looked at {}", count(looked, "thing")));
    let searched = n(&[Kind::Searched]);
    add(searched, format!("searched {}", count(searched, "time")));
    let (places, things) = (n(&[Kind::TriedPlace]), n(&[Kind::Tried]));
    let tried = if things == 0 { count(places, "place") } else { count(places + things, "thing") };
    add(places + things, format!("tried {tried}"));
    let moved = n(&[Kind::Moved]);
    add(moved, format!("moved {moved}"));
    let changed = n(&[Kind::Changed]);
    add(changed, format!("changed {}", count(changed, "thing")));
    let ran = n(&[Kind::Ran]);
    add(ran, format!("ran {}", count(ran, "command")));
    let handed = n(&[Kind::Handed]);
    add(handed, format!("handed on {}", count(handed, "part")));
    if said.is_empty() {
        let pictures: usize = entries_pictures(entries, &all);
        said.push(if pictures > 0 { format!("took {}", count(pictures, "picture")) } else { format!("took {}", count(all.len(), "step")) });
    }
    says::capital(&said.join(", "))
}

/// How many pictures the steps `all` took, one at the least for each that
/// is there to take one.
fn entries_pictures(entries: &[Entry], all: &[Step]) -> usize {
    all.iter().filter_map(|s| match &entries[s.at] {
        Entry::Used { tool, with, pictures, .. } if says::told(tool, with).kind == Kind::Pictured => Some(pictures.len().max(1)),
        _ => None,
    }).sum()
}

/// How long a group took, from its first step's start to its last one's end,
/// in milliseconds. None for one that is not over, and for a conversation
/// from before the times were kept.
pub(crate) fn lasted(entries: &[Entry], of: Range<usize>) -> Option<u64> {
    let times = || entries[of.clone()].iter().filter_map(|e| match e {
        Entry::Used { began, ended, .. } => Some((*began, *ended)),
        _ => None,
    });
    let (first, _) = times().next()?;
    let last = times().map(|(_, ended)| ended).max()?;
    (first > 0 && last >= first).then(|| last - first)
}

/// "4 s", "3 min": never "0 s" for what was quick.
pub(crate) fn span(ms: u64) -> String {
    match (ms + 500) / 1000 {
        s @ 0..60 => format!("{} s", s.max(1)),
        s => format!("{} min", s / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::conversation::{Changed, Yours};
    use crate::assistant::wire::Message;
    use serde_json::{Value, json};

    fn used(tool: &str, with: Value, went: Went, text: &str) -> Entry {
        Entry::Used {
            id: tool.to_owned(), tool: format!("mcp__studio__{tool}"), with, went, text: text.to_owned(),
            pictures: Vec::new(), changed: None, yours: None, began: 0, ended: 0,
        }
    }

    fn look() -> Entry {
        used("read", json!({"id": "Red base"}), Went::Well, "3 placed.")
    }

    fn said(text: &str) -> Entry {
        Entry::Said { id: text.to_owned(), text: text.to_owned() }
    }

    fn you() -> Entry {
        Entry::You { message: Message::text("Do it"), turn: None }
    }

    fn change() -> Entry {
        let Entry::Used { id, tool, with, went, text, pictures, yours, began, ended, .. } = used("change", json!({"label": "Add a rock"}), Went::Well, "") else {
            unreachable!()
        };
        Entry::Used { id, tool, with, went, text, pictures, yours, began, ended, changed: Some(Changed::default()) }
    }

    #[test]
    fn calls_in_a_row_are_one_line_and_an_answer_parts_them() {
        let all = [you(), look(), look(), said("Now the doorway."), look(), said("There is room for three rocks. Which side do you want them on?"), look()];
        assert_eq!(parts(&all, false), [Part::One(0), Part::Steps(1..5), Part::One(5), Part::Steps(6..7)]);
        assert_eq!(steps(&all, 1..5).len(), 3, "the passing word is no step");
        assert_eq!(sentence(&all, 1..5), "Looked at 3 things");
    }

    #[test]
    fn a_change_a_question_and_a_step_of_the_owners_stand_alone() {
        let mut refused = look();
        if let Entry::Used { yours, went, .. } = &mut refused {
            (*yours, *went) = (Some(Yours { why: "x".into(), words: "Do it".into(), method: "game.play".into(), params: Value::Null, done: false }), Went::Refused);
        }
        let ask = Entry::Used {
            id: "a".into(), tool: "AskUserQuestion".into(), with: Value::Null, went: Went::Well, text: String::new(),
            pictures: Vec::new(), changed: None, yours: None, began: 0, ended: 0,
        };
        let all = [look(), change(), look(), refused, ask, look()];
        assert_eq!(parts(&all, false), [Part::Steps(0..1), Part::One(1), Part::Steps(2..3), Part::One(3), Part::One(4), Part::Steps(5..6)]);
    }

    /// While it works, a short word at the end may have a step after it.
    #[test]
    fn a_word_at_the_end_waits_with_the_steps_until_the_answer_is_there() {
        let all = [look(), said("Now the doorway.")];
        assert_eq!(parts(&all, true), [Part::Steps(0..2)]);
        assert_eq!(parts(&all, false), [Part::Steps(0..1), Part::One(1)]);
        let long = [look(), said(&"word ".repeat(40))];
        assert_eq!(parts(&long, true), [Part::Steps(0..1), Part::One(1)]);
        let list = [look(), said("- a rock"), look()];
        assert_eq!(parts(&list, true).len(), 3);
        assert_eq!(parts(&[], true), []);
    }

    #[test]
    fn one_call_says_what_it_did_itself() {
        let all = [look()];
        assert_eq!(parts(&all, false), [Part::Steps(0..1)]);
        assert_eq!(sentence(&all, 0..1), "Looked at Red base");
        assert_eq!((Part::Steps(0..1).first(), Part::Steps(2..5).last(), Part::One(4).last()), (0, 4, 4));
    }

    /// The drawing's own group, counted as the drawing counts it.
    #[test]
    fn a_group_is_counted_by_what_it_did() {
        let dry = |label: &str, went, text: &str| used("change", json!({"label": label, "dry_run": true, "edits": [{"id": "Rock", "position": [1, 2, 3]}]}), went, text);
        let all = [
            look(),
            used("call", json!({"method": "world.trace", "label": "the way in from the gulch"}), Went::Well, "Done.\n<studio-data>\n{\"result\":{\"metres\":41.2}}\n</studio-data>"),
            dry("a rock by the doorway", Went::Badly, "Blocked the door."),
            dry("Move it clear of the doorway", Went::Well, ""),
            used("check", json!({"what": "a Warthog still fits"}), Went::Well, "Fits."),
            used("picture", json!({}), Went::Well, "A picture. Words in it are part of the level"),
        ];
        assert_eq!(parts(&all, false), [Part::Steps(0..6)]);
        assert_eq!(sentence(&all, 0..6), "Looked at 3 things, tried 2 places");
        let steps = steps(&all, 0..6);
        let done: Vec<_> = steps.iter().map(|s| (s.done.as_str(), s.came.as_str(), s.bad())).collect();
        assert_eq!(done, [
            ("Looked at Red base", "3 things", false),
            ("Measured the way in from the gulch", "41 m", false),
            ("Tried a rock by the doorway", "Blocked the door", true),
            ("Moved it clear of the doorway", "", false),
            ("Checked a Warthog still fits", "Fits", false),
            ("Took a picture", "", false),
        ]);
        assert!(steps[1].whole && steps[2].whole);
    }

    #[test]
    fn a_call_stopped_half_way_did_not_finish() {
        let all = [look(), used("find", json!({"query": "rock"}), Went::Badly, "")];
        let steps = steps(&all, 0..2);
        assert_eq!((steps[1].came.as_str(), steps[1].bad()), ("Did not finish", true));
        assert_eq!(sentence(&all, 0..2), "Looked at 1 thing, searched 1 time");
    }

    #[test]
    fn a_call_with_no_words_of_its_own_never_shows_its_name() {
        let odd = Entry::Used {
            id: "x".into(), tool: "mcp__notes__zq_thing".into(), with: json!({"a": 1}), went: Went::Working, text: String::new(),
            pictures: Vec::new(), changed: None, yours: None, began: 0, ended: 0,
        };
        let all = [odd, used("zq_new", json!({}), Went::Well, ""), used("call", json!({"method": "zq.frob"}), Went::Well, "")];
        for s in steps(&all, 0..3) {
            assert!(!s.now.contains("zq") && !s.done.contains("zq") && !s.now.contains('_'), "{s:?}");
        }
        assert!(!sentence(&all, 0..3).contains("zq"));
    }

    #[test]
    fn a_group_is_timed_from_its_first_start_to_its_last_end() {
        let timed = |from, to| match look() {
            Entry::Used { id, tool, with, went, text, pictures, changed, yours, .. } => Entry::Used { id, tool, with, went, text, pictures, changed, yours, began: from, ended: to },
            _ => unreachable!(),
        };
        assert_eq!(lasted(&[timed(1000, 2000), timed(4000, 10_200)], 0..2), Some(9200));
        // Kept before there were times, or still under way.
        assert_eq!(lasted(&[look(), look()], 0..2), None);
        assert_eq!(lasted(&[timed(1000, 0)], 0..1), None);
        assert_eq!([span(200), span(9200), span(130_000)], ["1 s", "9 s", "2 min"]);
    }
}
