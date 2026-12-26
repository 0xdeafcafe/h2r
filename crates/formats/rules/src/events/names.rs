//! The names of the events block: which word of the source stands for which
//! thing of the level, which objective and which event.

use std::collections::BTreeSet;

use super::Kind;
use crate::ide::scan::words;
use crate::lang::parse::KEYWORDS;

/// What the block adds to a name for the state it keeps.
pub(super) const DONE: &str = "_done";
pub(super) const WAIT: &str = "_wait";
pub(super) const WHO: &str = "_who";
pub(super) const UP: &str = "_up";
pub(super) const CLOCK: &str = "_clock";
pub(super) const SET: &str = "_set";
pub(super) const LOCKED: &str = "_locked";
pub(super) const START: &str = "_start";
/// The timer of an event's first [`super::Action::Wait`] is `_then1`.
pub(super) const THEN: &str = "_then";
const SUFFIXES: [&str; 8] = [DONE, WAIT, WHO, UP, CLOCK, SET, LOCKED, START];

/// Words the language reads by their place, its built-in functions and the
/// names the block's own handlers use.
const READ_BY_PLACE: &[&str] = &[
    "about", "all", "at", "bool", "clamp", "count", "distance", "exactly", "first", "fixed", "hud", "int", "len",
    "length", "max", "min", "music", "now", "numbered", "o", "object", "objectives", "objects", "one", "p", "path",
    "per", "pick", "player", "players", "points", "preset", "quick", "random", "s", "seconds", "section", "settings",
    "sound", "spawns", "squad", "t", "tag", "team", "teams", "ticks", "time", "timer", "type", "use", "uses",
    "variant", "vec", "waypoint", "weapon", "whole_seconds", "zone", "zones",
];

/// A thing of the level the events name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Named {
    pub name: String,
    pub word: String,
    pub kind: Kind,
    /// The map label the source finds it by; empty for a squad.
    pub label: String,
}

/// What a block's words stand for.
#[derive(Clone, Debug, Default)]
pub(super) struct Names {
    pub things: Vec<Named>,
    /// The objectives an event waits for: the text and the word.
    pub objectives: Vec<(String, String)>,
    /// The events' names, in the list's order, and their words.
    pub events: Vec<(String, String)>,
    /// The words of the doors some event locks.
    pub locked: BTreeSet<String>,
    /// The timers of the events another one starts, as the block declares
    /// them.
    pub started: BTreeSet<String>,
    /// The events some condition asks about, by name.
    pub asked: BTreeSet<String>,
}

impl Names {
    pub fn thing(&self, name: &str) -> Option<&Named> {
        self.things.iter().find(|t| t.name == name)
    }

    pub fn thing_at(&self, word: &str) -> Option<&Named> {
        self.things.iter().find(|t| t.word == word)
    }

    pub fn objective(&self, text: &str) -> Option<&str> {
        self.objectives.iter().find(|(t, _)| t == text).map(|(_, w)| w.as_str())
    }

    pub fn objective_at(&self, word: &str) -> Option<&str> {
        self.objectives.iter().find(|(_, w)| w == word).map(|(t, _)| t.as_str())
    }

    pub fn event(&self, name: &str) -> Option<&str> {
        self.events.iter().find(|(n, _)| n == name).map(|(_, w)| w.as_str())
    }

    pub fn event_at(&self, word: &str) -> Option<&str> {
        self.events.iter().find(|(_, w)| w == word).map(|(n, _)| n.as_str())
    }
}

/// What a name is called when none of its letters make a word.
pub(super) fn otherwise(kind: Kind) -> &'static str {
    if matches!(kind, Kind::Squad(_)) { "squad" } else { "thing" }
}

/// The words of `lines` that may stand for a thing of the level: a door's
/// lock is the door's, and a name the lines bind themselves is theirs.
pub(super) fn used(lines: &str) -> BTreeSet<&str> {
    let all = words(lines);
    let bound = |i: usize| i > 0 && all[i - 1] == "let" || i > 1 && all[i - 2] == "each";
    let own: BTreeSet<&str> = (0..all.len()).filter(|&i| bound(i)).map(|i| all[i]).collect();
    all.into_iter().filter(|w| !own.contains(w)).map(|w| w.strip_suffix(LOCKED).unwrap_or(w)).collect()
}

/// Hands out words no other name of the script has.
pub(super) struct Words {
    taken: BTreeSet<String>,
}

impl Words {
    /// Every word of `base` is taken, whatever it names there.
    pub fn new(base: &str) -> Words {
        let mut taken: BTreeSet<String> = words(base).into_iter().map(str::to_string).collect();
        taken.extend(KEYWORDS.iter().chain(READ_BY_PLACE).map(|w| w.to_string()));
        taken.extend(crate::caps::ENTRIES.iter().map(|e| e.name.to_string()));
        Words { taken }
    }

    /// [`Words::word`], which nothing else gets after it.
    pub fn take(&mut self, text: &str, otherwise: &str) -> String {
        let word = self.word(text, otherwise);
        self.taken.extend(SUFFIXES.iter().map(|s| format!("{word}{s}")));
        self.taken.insert(word.clone());
        word
    }

    /// A word for `text`: its letters and digits, and a number when that
    /// word is taken.
    pub fn word(&self, text: &str, otherwise: &str) -> String {
        let mut base = String::new();
        for c in text.chars() {
            if c.is_ascii_alphanumeric() {
                base.push(c.to_ascii_lowercase());
            } else if !base.is_empty() && !base.ends_with('_') {
                base.push('_');
            }
            if base.len() >= 24 {
                break;
            }
        }
        let trimmed = base.trim_end_matches('_');
        let base = match trimmed.chars().next() {
            None => otherwise.to_string(),
            Some(c) if c.is_ascii_digit() => format!("{otherwise}_{trimmed}"),
            Some(_) => trimmed.to_string(),
        };
        let mut word = base.clone();
        let mut n = 2;
        while !self.free(&word) {
            word = format!("{base}_{n}");
            n += 1;
        }
        word
    }

    fn free(&self, word: &str) -> bool {
        let then = |w: &str| w.trim_end_matches(|c: char| c.is_ascii_digit()).ends_with(THEN);
        !self.taken.contains(word)
            && !then(word)
            && !self.taken.iter().any(|t| then(t) && t.starts_with(&format!("{word}{THEN}")))
            && !SUFFIXES.iter().any(|s| word.ends_with(s) || self.taken.contains(&format!("{word}{s}")))
    }
}
