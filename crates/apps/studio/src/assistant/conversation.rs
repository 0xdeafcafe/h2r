//! A conversation as it is kept: what was said, by whom, and what it is
//! about. Each is one file under `<data>/studio/assistant`, on this machine
//! only and never in the package it is about
//! (docs/apps/studio/assistant.md, "Conversations").

use std::ops::Range;
use std::path::{Path, PathBuf};

use hostfs as fs;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::wire::{Message, clip};
use crate::app::rush_session::{Harness, is_uuid};

/// The longest text of a tool that is kept.
const TOOL_TEXT: usize = 20_000;
/// The longest account of what was said before that is given to a program
/// that has not heard it.
const TOLD_BEFORE: usize = 40_000;
/// The note of an answer the person stopped.
pub(crate) const STOPPED: &str = "Stopped";
/// What a program is told to go on with an answer that broke off. It is not
/// shown: the person pressed for it.
const GO_ON: &str = "Go on from where you stopped.";

/// How the assistant is reached.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    /// The owner's own Claude Code.
    #[default]
    Claude,
    /// The owner's own Codex.
    Codex,
    /// Rush runs one of them, on the account it picks.
    Rush,
    /// Ollama on this computer, with a model the owner has there (`ollama.rs`).
    Ollama,
}

/// Which program answers, and how it is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "Kept", into = "Kept")]
pub struct Choice {
    pub way: Way,
    /// Which one Rush runs. The other ways have one each, and Ollama, which is
    /// neither, has the first.
    pub runs: Harness,
}

/// [`Choice`] as it is written.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    way: Way,
    codex: bool,
}

impl From<Kept> for Choice {
    fn from(k: Kept) -> Self {
        Self::new(k.way, if k.codex { Harness::Codex } else { Harness::Claude })
    }
}

impl From<Choice> for Kept {
    fn from(c: Choice) -> Self {
        Self { way: c.way, codex: c.runs == Harness::Codex }
    }
}

impl Choice {
    pub const ALL: [Choice; 5] = [
        Choice { way: Way::Claude, runs: Harness::Claude },
        Choice { way: Way::Codex, runs: Harness::Codex },
        Choice { way: Way::Rush, runs: Harness::Claude },
        Choice { way: Way::Rush, runs: Harness::Codex },
        Self::OLLAMA,
    ];

    pub const OLLAMA: Choice = Choice { way: Way::Ollama, runs: Harness::Claude };

    pub fn new(way: Way, runs: Harness) -> Self {
        let runs = match way {
            Way::Claude | Way::Ollama => Harness::Claude,
            Way::Codex => Harness::Codex,
            Way::Rush => runs,
        };
        Self { way, runs }
    }

    pub fn label(self) -> &'static str {
        match (self.way, self.runs) {
            (Way::Rush, Harness::Claude) => "Claude through Rush",
            (Way::Rush, Harness::Codex) => "Codex through Rush",
            (Way::Ollama, _) => "Ollama",
            (_, runs) => runs.label(),
        }
    }

    pub fn id(self) -> &'static str {
        match (self.way, self.runs) {
            (Way::Rush, Harness::Claude) => "rush-claude",
            (Way::Rush, Harness::Codex) => "rush-codex",
            (Way::Ollama, _) => "ollama",
            (_, runs) => runs.id(),
        }
    }

    pub fn of(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }
}

impl Default for Choice {
    fn default() -> Self {
        Self::ALL[0]
    }
}

/// What a conversation is about. Each is a field of its own, so that they
/// can be grouped another way later.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    pub package: Option<String>,
    pub map: Option<String>,
    pub tag: Option<String>,
}

/// How a tool's use went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Went {
    #[default]
    Working,
    Well,
    Badly,
    /// Studio kept the owner's own step from it, or the owner said no.
    Refused,
}

/// A value the assistant changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub path: String,
    pub was: String,
    pub now: String,
    /// Why it was not changed.
    pub refused: Option<String>,
}

/// Two local level renders at the same camera. Stored only with the
/// conversation, never as message attachments or tool results.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub paths: [PathBuf; 2],
    pub camera: Value,
    pub size: [u32; 2],
}

/// What a tool of Studio's changed, as a card shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Changed {
    /// The tag, or whatever else it is of.
    pub subject: String,
    pub rows: Vec<Row>,
    pub comparison: Option<Comparison>,
    /// A refused batch is atomic. None of its rows were applied.
    pub refused: Option<String>,
    /// The undo step it made, while that step is there to take back.
    #[serde(skip)]
    pub step: Option<u64>,
    /// The owner said it stays.
    pub kept: bool,
    /// The owner took it back.
    pub undone: bool,
    /// The review it was put up as.
    pub review: Option<u64>,
}

impl Changed {
    pub(crate) fn reason(&self) -> Option<&str> {
        self.refused.as_deref().or_else(|| self.rows.iter().find_map(|r| r.refused.as_deref()))
    }
}

/// A step of the owner's that a tool asked for and was refused.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Yours {
    pub why: String,
    /// What the button says.
    pub words: String,
    pub method: String,
    #[serde(default)]
    pub params: Value,
    #[serde(default)]
    pub done: bool,
}

impl Yours {
    /// A refusal card cannot stand in for the owner's choice of pictures
    /// and press of Make. This applies to reopened conversations as well.
    pub(crate) fn needs_make(&self) -> bool {
        use studio_proto::method as m;
        matches!(self.method.as_str(), m::MAKE_PICTURE_START | m::IMAGE_GENERATE | m::IMAGE_EDIT
            | m::IMAGE_VARIATIONS | m::MAKE_LIKE | "ai.generate" | "asset.new" | "asset.pictures" | "asset.sheet" | "concept.generate")
    }
}

/// One thing of a conversation, in the order it came.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "lowercase")]
pub enum Entry {
    You {
        message: Message,
        /// The program's id for the turn it began.
        #[serde(default)]
        turn: Option<String>,
    },
    Said {
        id: String,
        text: String,
    },
    Used {
        id: String,
        tool: String,
        with: Value,
        #[serde(default)]
        went: Went,
        #[serde(default)]
        text: String,
        #[serde(default)]
        pictures: Vec<PathBuf>,
        #[serde(default)]
        changed: Option<Changed>,
        #[serde(default)]
        yours: Option<Yours>,
        /// When it began and when it was over, in milliseconds since the
        /// epoch. 0 in a conversation from before these were kept.
        #[serde(default)]
        began: u64,
        #[serde(default)]
        ended: u64,
    },
    Note {
        text: String,
        #[serde(default)]
        bad: bool,
    },
}

/// What answers cost, as the program that gave them counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cost {
    /// US dollars at the prices of the API. An estimate, and not a bill: a
    /// plan pays for it already (Claude).
    pub usd: f64,
    /// Codex says tokens alone.
    pub tokens: u64,
}

impl Cost {
    fn and(self, other: Cost) -> Cost {
        Cost { usd: self.usd + other.usd, tokens: self.tokens + other.tokens }
    }

    /// "about US$0.42", "12k tokens". None when nothing was said of it.
    pub fn words(&self) -> Option<String> {
        let usd = match self.usd {
            0.005.. => Some(format!("about US${:.2}", self.usd)),
            usd if usd > 0.0 => Some("less than US$0.01".to_owned()),
            _ => None,
        };
        let tokens = match self.tokens {
            0 => None,
            n @ ..1_000 => Some(format!("{n} tokens")),
            n @ ..1_000_000 => Some(format!("{}k tokens", n / 1_000)),
            n => Some(format!("{:.1}M tokens", n as f64 / 1e6)),
        };
        match (usd, tokens) {
            (Some(usd), Some(tokens)) => Some(format!("{usd}, {tokens}")),
            (usd, tokens) => usd.or(tokens),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
    pub id: String,
    /// The owner's name for it, else its first words ([`Self::name`]).
    pub title: String,
    pub about: About,
    /// Guilty Spark asked it for somebody. The list leaves these out unless
    /// they are asked for.
    pub spark: bool,
    pub choice: Choice,
    pub model: Option<String>,
    /// The folder the program worked in.
    pub folder: Option<PathBuf>,
    /// Its id with the program that answers.
    pub session: Option<String>,
    /// The program holds it: it goes on by its id.
    pub known: bool,
    /// Go on from this turn of it only (an earlier message was changed).
    pub back_to: Option<String>,
    /// What was said is new to the program, and goes with the next message.
    pub tell: bool,
    /// Seconds since the epoch.
    pub made: u64,
    pub used: u64,
    /// What it has cost with the program that holds it, and what it had cost
    /// before that one began.
    pub cost: Cost,
    pub cost_before: Cost,
    pub entries: Vec<Entry>,
}

/// A change that was made ([`Conversation::changes`]).
pub(crate) struct Made<'a> {
    pub used: &'a str,
    /// "Added 3 rocks".
    pub done: String,
    pub change: &'a Changed,
}

/// What is there after a stop: the card's title and the words that take it back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stands {
    pub title: String,
    pub back: String,
}

impl Stands {
    /// `done` is what stands, a change each ("Added 1 rock").
    pub(crate) fn of(done: &[String]) -> Self {
        let say = |what: String, back: &str| Self { title: format!("Stopped. {what}"), back: back.to_owned() };
        match done {
            [] => say("Nothing was changed".to_owned(), "Take it back"),
            [one] => match placed(one) {
                Some((1, thing)) => say(format!("One {thing} is in the level"), &format!("Take the {thing} back")),
                Some((n, things)) => say(format!("{n} {things} are in the level"), "Take them back"),
                None => say("One change stands".to_owned(), "Take it back"),
            },
            all => say(format!("{} changes stand", all.len()), "Take them back"),
        }
    }
}

/// "Added 3 rocks" is three rocks. None for any other change.
fn placed(done: &str) -> Option<(usize, &str)> {
    let rest = ["Added ", "Placed "].iter().find_map(|verb| done.strip_prefix(verb))?;
    let (count, thing) = rest.split_once(' ')?;
    let n = match count {
        "a" | "an" | "one" => 1,
        "two" => 2,
        "three" => 3,
        n => n.parse().ok().filter(|n| *n > 0)?,
    };
    // "3 rocks by the base" is more than a card's title holds.
    (!thing.contains(' ')).then_some((n, thing))
}

impl Conversation {
    pub fn name(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        let first = self.entries.iter().find_map(|e| match e {
            Entry::You { message, .. } => message.text.lines().find(|l| !l.trim().is_empty()),
            _ => None,
        });
        first.map_or_else(|| "New conversation".to_owned(), |l| clip(l.trim(), 60))
    }

    /// One of Guilty Spark's from before his manner was kept apart from the
    /// person's words has them parted.
    fn part_brief(&mut self) {
        use spark_guide::lines::{BRIEF, QUESTION};
        for e in &mut self.entries {
            let Entry::You { message, .. } = e else { continue };
            if message.text.starts_with(BRIEF)
                && let Some((brief, question)) = message.text.split_once(QUESTION)
            {
                (message.behind, message.text) = (format!("{brief}{QUESTION}"), question.to_owned());
                self.spark = true;
            }
        }
    }

    pub fn said_nothing(&self) -> bool {
        !self.entries.iter().any(|e| matches!(e, Entry::You { .. }))
    }

    /// More of text `id`, which begins it when there is none.
    pub fn more(&mut self, id: String, more: &str) {
        match self.text_mut(&id) {
            Some(text) => text.push_str(more),
            None => self.entries.push(Entry::Said { id, text: more.to_owned() }),
        }
    }

    /// The whole of text `id`.
    pub fn said(&mut self, id: String, whole: String) {
        match self.text_mut(&id) {
            Some(text) => *text = whole,
            None if whole.trim().is_empty() => {}
            None => self.entries.push(Entry::Said { id, text: whole }),
        }
    }

    fn text_mut(&mut self, of: &str) -> Option<&mut String> {
        self.entries.iter_mut().rev().find_map(|e| match e {
            Entry::Said { id, text } if id == of => Some(text),
            _ => None,
        })
    }

    pub fn uses(&mut self, id: String, tool: String, with: Value) {
        let new = Entry::Used {
            id,
            tool,
            with,
            went: Went::Working,
            text: String::new(),
            pictures: Vec::new(),
            changed: None,
            yours: None,
            began: crate::app::dates::now_ms(),
            ended: 0,
        };
        self.entries.push(new);
    }

    pub fn did(&mut self, of: &str, ok: bool, said: &str, came: Vec<PathBuf>) {
        for e in self.entries.iter_mut().rev() {
            let Entry::Used { id, went, text, pictures, ended, .. } = e else { continue };
            if id == of {
                if *went == Went::Working {
                    *went = if ok { Went::Well } else { Went::Badly };
                }
                *ended = crate::app::dates::now_ms();
                *text = clip(said, TOOL_TEXT);
                // Studio's own tool said already where its picture is.
                if pictures.is_empty() {
                    *pictures = came;
                }
                return;
            }
        }
    }

    pub fn note(&mut self, text: impl Into<String>, bad: bool) {
        let new = Entry::Note { text: text.into(), bad };
        // A wait says the same again and again.
        if self.entries.last() != Some(&new) {
            self.entries.push(new);
        }
    }

    /// The turn is over: what still worked in it does not any more.
    pub fn settle(&mut self) {
        for e in &mut self.entries {
            if let Entry::Used { went, ended, .. } = e
                && *went == Went::Working
            {
                (*went, *ended) = (Went::Badly, crate::app::dates::now_ms());
            }
        }
    }

    /// The turn of the last thing the owner said.
    pub fn turn_is(&mut self, new: String) {
        let last = self.entries.iter_mut().rev().find_map(|e| match e {
            Entry::You { turn, .. } => Some(turn),
            _ => None,
        });
        if let Some(turn) = last {
            *turn = Some(new);
        }
    }

    /// Takes the conversation back to before message `at`, which it gives
    /// back to be changed. A program that can go back to an earlier turn
    /// does; for another it begins again, and is told what was said.
    pub fn back_before(&mut self, at: usize) -> Option<Message> {
        let Some(Entry::You { message, .. }) = self.entries.get(at) else { return None };
        let message = message.clone();
        self.entries.truncate(at);
        let before = self.entries.iter().rev().find_map(|e| match e {
            Entry::You { turn, .. } => Some(turn.clone()),
            _ => None,
        });
        match before {
            // Only Codex has an id for each turn.
            Some(Some(turn)) if self.choice.runs == Harness::Codex => self.back_to = Some(turn),
            _ => self.begin_again(),
        }
        Some(message)
    }

    /// Takes the owner's last message out again, when nothing answered it.
    pub fn unsent(&mut self) -> Option<Message> {
        let at = self.entries.iter().rposition(|e| !matches!(e, Entry::Note { .. }))?;
        let Entry::You { message, .. } = &self.entries[at] else { return None };
        let message = message.clone();
        self.entries.truncate(at);
        Some(message)
    }

    /// Whether the last answer was stopped, and nothing was said since.
    pub(crate) fn stopped(&self) -> bool {
        matches!(self.entries.last(), Some(Entry::Note { text, bad: false }) if text == STOPPED)
    }

    /// Whether nothing answered the last message.
    pub(crate) fn unanswered(&self) -> bool {
        matches!(self.entries.iter().rfind(|e| !matches!(e, Entry::Note { .. })), Some(Entry::You { .. }))
    }

    /// What has the last answer come after all. A message nothing answered is
    /// taken out and sent again as it was; an answer that broke off half way is
    /// gone on with, by words the conversation does not show. None when
    /// nothing was asked.
    pub(crate) fn resumption(&mut self) -> Option<Message> {
        if self.said_nothing() {
            return None;
        }
        if let Some(message) = self.unsent() {
            // The program may hold nothing of it: it starts afresh.
            if !self.entries.iter().any(|e| matches!(e, Entry::Said { .. })) {
                self.begin_again();
            }
            return Some(message);
        }
        if self.stopped() {
            self.entries.pop();
        }
        Some(Message { goes_on: true, ..Message::text(GO_ON) })
    }

    /// Where the last message is.
    pub(crate) fn last_message(&self) -> Option<usize> {
        self.entries.iter().rposition(|e| matches!(e, Entry::You { .. }))
    }

    /// The entries of the turn that message `at` began, with it.
    pub(crate) fn turn(&self, at: usize) -> Range<usize> {
        let next = self.entries.iter().skip(at + 1).position(|e| matches!(e, Entry::You { .. }));
        at..next.map_or(self.entries.len(), |n| at + 1 + n)
    }

    /// The changes that turn made, each with its use and in plain words. One
    /// that was refused or put up for review made none.
    pub(crate) fn changes(&self, at: usize) -> Vec<Made<'_>> {
        let turn = self.entries.get(self.turn(at)).unwrap_or_default();
        let made = turn.iter().filter_map(|e| match e {
            Entry::Used { id, tool, with, changed: Some(change), .. } if change.reason().is_none() && change.review.is_none() => {
                Some(Made { used: id, done: super::says::told(tool, with).done, change })
            }
            _ => None,
        });
        made.collect()
    }

    /// The next message goes to a new conversation of the program's.
    pub fn begin_again(&mut self) {
        (self.session, self.known, self.back_to) = (None, false, None);
        self.tell = !self.said_nothing();
        self.cost_before = self.cost_before.and(std::mem::take(&mut self.cost));
    }

    /// The program says that the conversation has cost `all` with it.
    pub fn costs(&mut self, all: Cost) {
        // It counts from nothing again: what it said before is on top.
        if all.usd < self.cost.usd || all.tokens < self.cost.tokens {
            self.cost_before = self.cost_before.and(self.cost);
        }
        self.cost = all;
    }

    /// What all of it has cost.
    pub fn whole_cost(&self) -> Cost {
        self.cost_before.and(self.cost)
    }

    /// What was said, for a program that has not heard it.
    pub fn told(&self) -> String {
        let mut parts: Vec<String> = self
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::You { message, .. } => Some(format!("Owner: {}", message.text.trim())),
                Entry::Said { text, .. } => Some(format!("Assistant: {}", text.trim())),
                Entry::Used { tool, went: Went::Well, with, .. } => Some(format!("({})", super::says::line(tool, with))),
                _ => None,
            })
            .collect();
        // The latest matter most.
        let mut room = TOLD_BEFORE;
        let from = parts.iter().rposition(|p| {
            let over = p.len() > room;
            room = room.saturating_sub(p.len());
            over
        });
        if let Some(from) = from {
            parts.drain(..=from);
        }
        parts.join("\n\n")
    }
}

/// The files of the conversations.
#[derive(Clone, Debug)]
pub struct Store(pub PathBuf);

impl Store {
    fn file(&self, id: &str) -> PathBuf {
        self.0.join(format!("{id}.json"))
    }

    /// Where the pictures of conversation `id` are.
    pub fn pictures(&self, id: &str) -> PathBuf {
        self.0.join(id)
    }

    /// Every one that reads, the latest used first.
    pub fn all(&self) -> Vec<Conversation> {
        let mut all: Vec<Conversation> = std::fs::read_dir(&self.0)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| one(&e.path()))
            .collect();
        all.sort_by_key(|c| std::cmp::Reverse(c.used));
        all
    }

    pub fn save(&self, c: &Conversation) -> Result<(), String> {
        let file = self.file(&c.id);
        let write = || -> std::io::Result<()> {
            fs::create_dir_all(&self.0)?;
            content::store::write_atomic(&file, &serde_json::to_vec(c)?)
        };
        write().map_err(|e| format!("The conversation is not kept: {}: {e}", file.display()))
    }

    pub fn forget(&self, id: &str) -> Result<(), String> {
        if !is_uuid(id) {
            return Err(format!("no conversation {id}"));
        }
        let _ = std::fs::remove_dir_all(self.pictures(id));
        std::fs::remove_file(self.file(id)).or_else(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Ok(()),
            _ => Err(e.to_string()),
        })
    }
}

/// A conversation's file. What worked when Studio ended is over.
fn one(file: &Path) -> Option<Conversation> {
    let mut c: Conversation = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    // Its id names its files, so it has to be one.
    (is_uuid(&c.id) && file.file_stem().is_some_and(|s| s == c.id.as_str())).then(|| {
        c.settle();
        c.part_brief();
        c
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "0f1e2d3c-4b5a-4697-8877-665544332211";

    fn you(text: &str, turn: Option<&str>) -> Entry {
        Entry::You { message: Message::text(text), turn: turn.map(str::to_owned) }
    }

    #[test]
    fn it_reads_back_as_it_was_kept_and_what_worked_is_over() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store(dir.path().join("assistant"));
        let mut c = Conversation { id: ID.into(), used: 5, choice: Choice::ALL[3], ..Conversation::default() };
        c.about = About { package: Some("street-pass".into()), map: Some("ascension".into()), tag: None };
        c.entries.push(you("make it night\nplease", None));
        c.uses("t1".into(), "mcp__studio__find".into(), json!({"text": "sky"}));
        store.save(&c).unwrap();
        std::fs::write(store.0.join("odd.json"), serde_json::to_vec(&c).unwrap()).unwrap();
        std::fs::write(store.0.join("bad.json"), "not json").unwrap();
        let all = store.all();
        assert_eq!(all.len(), 1, "a file whose name is not its id is not one");
        assert_eq!((all[0].name().as_str(), all[0].choice), ("make it night", Choice::ALL[3]));
        assert!(matches!(&all[0].entries[1], Entry::Used { went: Went::Badly, .. }));
        store.forget(ID).unwrap();
        assert!(store.all().is_empty());
        assert!(store.forget("../else").is_err());
    }

    #[test]
    fn a_brief_kept_with_the_question_is_parted_from_it() {
        use spark_guide::lines;
        // As it was kept when his manner went with every question.
        let brief = format!("{}\n\nstrip/ground{}", lines::MANNER, lines::QUESTION);
        let mut c = Conversation { entries: vec![you(&format!("{brief}Where is the ground?"), None)], ..Conversation::default() };
        assert!(c.name().starts_with(lines::BRIEF));
        c.part_brief();
        assert_eq!((c.name().as_str(), c.spark), ("Where is the ground?", true));
        let Entry::You { message, .. } = &c.entries[0] else { unreachable!() };
        assert_eq!(message.words(), format!("{brief}Where is the ground?"), "the assistant is told the same");
        let mut plain = Conversation { entries: vec![you("You answer me", None)], ..Conversation::default() };
        plain.part_brief();
        assert!(!plain.spark);
    }

    #[test]
    fn a_text_grows_in_its_place() {
        let mut c = Conversation::default();
        c.more("a".into(), "Hel");
        c.uses("t".into(), "Bash".into(), json!({}));
        c.more("a".into(), "lo");
        c.said("a".into(), "Hello.".into());
        c.did("t", true, "done", Vec::new());
        assert_eq!(c.entries.len(), 2);
        assert_eq!(c.entries[0], Entry::Said { id: "a".into(), text: "Hello.".into() });
        assert!(matches!(&c.entries[1], Entry::Used { went: Went::Well, text, .. } if text == "done"));
    }

    #[test]
    fn going_back_uses_the_programs_turn_or_tells_it_again() {
        let mut c = Conversation { id: ID.into(), session: Some("s".into()), known: true, choice: Choice::ALL[1], ..Conversation::default() };
        c.entries = vec![you("one", Some("t1")), Entry::Said { id: "a".into(), text: "1".into() }, you("two", Some("t2"))];
        let mut claude = Conversation { choice: Choice::ALL[0], ..c.clone() };
        assert_eq!(c.back_before(2).unwrap().text, "two");
        assert_eq!((c.known, c.back_to.as_deref(), c.tell), (true, Some("t1"), false));

        assert_eq!(claude.back_before(2).unwrap().text, "two");
        assert_eq!((claude.known, claude.session.clone(), claude.tell), (false, None, true));
        assert_eq!(claude.told(), "Owner: one\n\nAssistant: 1");
        assert_eq!(claude.back_before(0).unwrap().text, "one");
        assert!(!claude.tell && claude.told().is_empty(), "nothing was said before the first");
    }

    #[test]
    fn a_conversation_costs_what_each_program_it_had_said() {
        let of = |usd, tokens| Cost { usd, tokens };
        let mut c = Conversation { id: ID.into(), choice: Choice::ALL[0], ..Conversation::default() };
        assert_eq!(c.whole_cost().words(), None);
        c.costs(of(0.25, 0));
        c.costs(of(0.5, 0));
        assert_eq!(c.whole_cost().words().unwrap(), "about US$0.50", "each says all of it so far");
        // A process that counts from nothing again.
        c.costs(of(0.25, 0));
        assert_eq!(c.whole_cost(), of(0.75, 0));
        c.begin_again();
        c.costs(of(0.0, 12_345));
        assert_eq!(c.whole_cost().words().unwrap(), "about US$0.75, 12k tokens");
        assert_eq!(of(0.001, 0).words().unwrap(), "less than US$0.01");
        assert_eq!(of(0.0, 2_500_000).words().unwrap(), "2.5M tokens");

        let dir = tempfile::tempdir().unwrap();
        let store = Store(dir.path().join("assistant"));
        store.save(&c).unwrap();
        assert_eq!(store.all()[0].whole_cost(), c.whole_cost());
    }

    fn did(id: &str, label: &str, change: Changed) -> Entry {
        Entry::Used {
            id: id.into(),
            tool: "mcp__studio__change".into(),
            with: json!({"label": label}),
            went: Went::Well,
            text: String::new(),
            pictures: Vec::new(),
            changed: Some(change),
            yours: None,
            began: 0,
            ended: 0,
        }
    }

    #[test]
    fn a_message_that_was_not_answered_goes_again_as_it_was() {
        let mut c = Conversation { id: ID.into(), known: true, session: Some("s".into()), ..Conversation::default() };
        assert!(c.resumption().is_none(), "nothing was asked");
        c.entries = vec![you("one", None)];
        c.note("Claude did not answer. Trying again, 2 of 10", false);
        assert!(c.unanswered());
        let again = c.resumption().unwrap();
        assert_eq!((again.text.as_str(), again.goes_on), ("one", false));
        assert!(c.entries.is_empty() && !c.known && !c.tell, "it is sent as if for the first time");
    }

    #[test]
    fn an_answer_that_broke_off_is_gone_on_with() {
        let mut c = Conversation { id: ID.into(), known: true, ..Conversation::default() };
        c.entries = vec![you("one", None), Entry::Said { id: "a".into(), text: "Half".into() }];
        c.note(STOPPED, false);
        assert!(c.stopped() && !c.unanswered());
        let on = c.resumption().unwrap();
        assert!(on.goes_on && on.words() == GO_ON);
        assert!(c.known && !c.stopped());
        assert_eq!(c.entries.len(), 2, "what it said stays");
    }

    #[test]
    fn what_stands_after_a_stop_is_said_of_that_answer_alone() {
        let made = Changed { step: Some(4), ..Changed::default() };
        let refused = Changed { refused: Some("no".into()), ..Changed::default() };
        let mut c = Conversation::default();
        c.entries = vec![you("one", None), did("t1", "add 3 rocks", made.clone()), you("two", None), did("t2", "add 1 rock", made.clone()), did("t3", "move the flag", refused)];
        assert_eq!((c.turn(0), c.turn(2), c.last_message()), (0..2, 2..5, Some(2)));
        let made_in = |c: &Conversation, at| c.changes(at).iter().map(|m| m.used.to_owned()).collect::<Vec<_>>();
        assert_eq!((made_in(&c, 0), made_in(&c, 2)), (vec!["t1".to_owned()], vec!["t2".to_owned()]));
        let title = |done: &[&str]| Stands::of(&done.iter().map(|d| (*d).to_owned()).collect::<Vec<_>>());
        assert_eq!(title(&["Added 1 rock"]), Stands { title: "Stopped. One rock is in the level".into(), back: "Take the rock back".into() });
        assert_eq!(title(&["Added 3 rocks"]).title, "Stopped. 3 rocks are in the level");
        assert_eq!(title(&["Moved the flag"]), Stands { title: "Stopped. One change stands".into(), back: "Take it back".into() });
        assert_eq!(title(&["Moved the flag", "Added 1 rock"]), Stands { title: "Stopped. 2 changes stand".into(), back: "Take them back".into() });
        assert_eq!(title(&[]).title, "Stopped. Nothing was changed");
    }

    #[test]
    fn what_is_told_again_leaves_out_the_oldest() {
        let mut c = Conversation::default();
        c.entries = vec![you(&"x".repeat(TOLD_BEFORE), None), you("late", None)];
        assert_eq!(c.told(), "Owner: late");
    }

    #[test]
    fn a_way_runs_its_own_program() {
        assert_eq!(Choice::new(Way::Codex, Harness::Claude).runs, Harness::Codex);
        for c in Choice::ALL {
            assert_eq!(Choice::of(c.id()), Some(c));
            assert_eq!(serde_json::from_value::<Choice>(serde_json::to_value(c).unwrap()).unwrap(), c);
        }
    }
}
