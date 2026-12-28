//! A condition in words, with the parts of it that can be picked.

use std::ops::Range;

use hs::ide::syntax::{List, Node};

/// What goes in a place of a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlotKind {
    Squad,
    Volume,
    Script,
    Number,
    /// A length of time, in ticks.
    Ticks,
    Global,
    /// A name whose kind the level knows.
    Name,
    /// A call of its own, changed in the text.
    Code,
}

impl SlotKind {
    /// What an empty place of this kind is in the text. It never compiles,
    /// so a script with a gap in it cannot go into the level.
    pub fn hole(self) -> &'static str {
        match self {
            Self::Squad => "<squad>",
            Self::Volume => "<volume>",
            Self::Script => "<script>",
            Self::Number => "<number>",
            Self::Ticks => "<ticks>",
            Self::Global => "<global>",
            Self::Name | Self::Code => "<name>",
        }
    }

    /// The kind in the level's name index, for a place that takes one.
    pub fn names(self) -> Option<&'static str> {
        match self {
            Self::Squad => Some("squad"),
            Self::Volume => Some("trigger_volume"),
            Self::Script => Some("script"),
            Self::Global => Some("global"),
            _ => None,
        }
    }

    /// What an empty one asks for.
    pub fn asks(self) -> &'static str {
        match self {
            Self::Squad => "Drop a squad here",
            Self::Volume => "Drop a volume here",
            Self::Script => "Pick a script",
            Self::Number => "How many",
            Self::Ticks => "How long",
            Self::Global => "Pick a global",
            Self::Name | Self::Code => "Pick a name",
        }
    }
}

/// A place of a step that can be picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Its bytes in the script's text.
    pub range: Range<usize>,
    pub text: String,
    pub kind: SlotKind,
}

impl Slot {
    /// Nothing has been picked for it yet.
    pub fn empty(&self) -> bool {
        is_hole(&self.text)
    }
}

pub(crate) fn is_hole(text: &str) -> bool {
    text.len() > 2 && text.starts_with('<') && text.ends_with('>')
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Words(String),
    Slot(Slot),
    /// The rest goes on a line of its own.
    Break,
}

pub(crate) struct Reader<'a> {
    pub text: &'a str,
    pub pieces: Vec<Piece>,
}

impl<'a> Reader<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, pieces: Vec::new() }
    }

    pub fn words(&mut self, words: &str) {
        if let Some(Piece::Words(before)) = self.pieces.last_mut() {
            before.push(' ');
            before.push_str(words);
        } else {
            self.pieces.push(Piece::Words(words.to_owned()));
        }
    }

    pub fn slot(&mut self, node: &Node, kind: SlotKind) {
        let (start, end) = node.span();
        let kind = if matches!(node, Node::List(_)) { SlotKind::Code } else { kind };
        self.pieces.push(Piece::Slot(Slot { range: start..end, text: one_line(&self.text[start..end]), kind }));
    }

    /// The condition of a wait or an if.
    pub fn condition(&mut self, node: &Node) {
        let Some(list) = node.list() else {
            if node.atom(self.text).is_some_and(|a| matches!(a, "true" | "false")) {
                self.words(node.atom(self.text).unwrap_or_default());
            } else {
                self.slot(node, SlotKind::Global);
                self.words("is true");
            }
            return;
        };
        match (head(self.text, list), args(list)) {
            (Some("or"), [first, rest @ ..]) => {
                self.condition(first);
                let mut before = first;
                for next in rest {
                    if let (Some(_), Some(volume)) = (enters(self.text, before), enters(self.text, next)) {
                        self.words("or");
                        self.slot(volume, SlotKind::Volume);
                    } else {
                        self.pieces.push(Piece::Break);
                        self.words("or");
                        self.condition(next);
                    }
                    before = next;
                }
            }
            (Some("and"), [first, rest @ ..]) => {
                self.condition(first);
                for next in rest {
                    self.pieces.push(Piece::Break);
                    self.words("and");
                    self.condition(next);
                }
            }
            (Some("not"), [Node::Atom { .. }]) => {
                self.slot(&args(list)[0], SlotKind::Global);
                self.words("is false");
            }
            (Some("not"), [inner]) => {
                self.words("not:");
                self.condition(inner);
            }
            (Some("volume_test_objects" | "volume_test_object"), [volume, who]) => {
                if is_players(self.text, who) {
                    self.words("a player enters");
                    self.slot(volume, SlotKind::Volume);
                } else {
                    self.slot(who, SlotKind::Name);
                    self.words("is in");
                    self.slot(volume, SlotKind::Volume);
                }
            }
            (Some(by @ ("<=" | "<" | ">" | ">=" | "=" | "!=")), [left, right]) => self.compared(by, left, right),
            _ => self.slot(node, SlotKind::Code),
        }
    }

    fn compared(&mut self, by: &str, left: &Node, right: &Node) {
        let counted = left.list().and_then(|l| match (head(self.text, l), args(l)) {
            (Some("ai_living_count"), [who]) => Some(("are alive in", who)),
            (Some("ai_spawn_count"), [who]) => Some(("have been placed of", who)),
            _ => None,
        });
        let Some((does, who)) = counted else {
            self.slot(left, SlotKind::Name);
            self.words(match by {
                "<=" => "is at most",
                "<" => "is under",
                ">" => "is over",
                ">=" => "is at least",
                "=" => "is",
                _ => "is not",
            });
            self.slot(right, SlotKind::Number);
            return;
        };
        let zero = right.atom(self.text) == Some("0");
        let (before, after) = match by {
            "<=" | "=" if zero => ("", ""),
            "<=" => ("", "or fewer"),
            "<" => ("fewer than", ""),
            ">" => ("more than", ""),
            ">=" => ("", "or more"),
            "!=" => ("other than", ""),
            _ => ("", ""),
        };
        if !before.is_empty() {
            self.words(before);
        }
        self.slot(right, SlotKind::Number);
        self.words(format!("{after} {does}").trim_start());
        self.slot(who, SlotKind::Squad);
    }
}

pub(crate) fn head<'a>(text: &'a str, list: &List) -> Option<&'a str> {
    list.items.first()?.atom(text)
}

pub(crate) fn args(list: &List) -> &[Node] {
    list.items.get(1..).unwrap_or_default()
}

/// The volume of `(volume_test_objects V (players))`.
fn enters<'a>(text: &str, node: &'a Node) -> Option<&'a Node> {
    let list = node.list()?;
    match (head(text, list)?, args(list)) {
        ("volume_test_objects" | "volume_test_object", [volume, who]) if is_players(text, who) => Some(volume),
        _ => None,
    }
}

pub(crate) fn is_players(text: &str, node: &Node) -> bool {
    node.list().is_some_and(|l| matches!(head(text, l), Some("players" | "player0" | "player1" | "list_get")))
}

/// `text` with every run of white space as one space.
pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
