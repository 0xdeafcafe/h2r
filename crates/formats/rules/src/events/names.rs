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
const SUFFIXES: [&str; 7] = [DONE, WAIT, WHO, UP, CLOCK, SET, LOCKED];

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

    /// A word for `text`: its letters and digits, and a number when that
    /// word is taken.
    pub fn take(&mut self, text: &str, otherwise: &str) -> String {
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
        self.taken.extend(SUFFIXES.iter().map(|s| format!("{word}{s}")));
        self.taken.insert(word.clone());
        word
    }

    fn free(&self, word: &str) -> bool {
        !self.taken.contains(word)
            && !SUFFIXES.iter().any(|s| word.ends_with(s) || self.taken.contains(&format!("{word}{s}")))
    }
}
