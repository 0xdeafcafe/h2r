//! History (docs/apps/studio/design/history.md): one list of everything that
//! was done, whoever did it, in plain sentences with a picture each. The
//! History page draws it, and so does every place that shows a part of it.
//!
//! [`Book`] is the list and [`Detail`] what one entry of it changed.
//! [`Page`] is what the page shows and has picked, which the agent API reads
//! and sets too.

pub mod rows;

use std::collections::HashMap;
use std::sync::Arc;

use super::map_pack::Picture;

/// A picture an entry is shown by.
pub type Art = Arc<Picture>;

/// Who did it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Who {
    #[default]
    You,
    /// The assistant beside the document.
    Assistant,
    /// Another agent, over the API.
    Agent,
    /// The Director of a generated level.
    Director,
    /// Somebody else, by a commit.
    Commit,
}

impl Who {
    pub const ALL: [Who; 5] = [Who::You, Who::Assistant, Who::Agent, Who::Director, Who::Commit];

    pub const fn words(self) -> &'static str {
        match self {
            Who::You => "You",
            Who::Assistant => "The assistant",
            Who::Agent => "Another agent",
            Who::Director => "The Director",
            Who::Commit => "Somebody else",
        }
    }
}

/// What sort of thing was changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Values,
    Level,
    Object,
    Model,
    Texture,
    Sound,
    Script,
    Menu,
    Sky,
    Words,
    Package,
}

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Level, Kind::Object, Kind::Model, Kind::Texture, Kind::Sound, Kind::Script, Kind::Menu, Kind::Sky, Kind::Values, Kind::Words,
        Kind::Package,
    ];

    /// Several of them, as the filter says it.
    pub const fn words(self) -> &'static str {
        match self {
            Kind::Values => "Values",
            Kind::Level => "Levels",
            Kind::Object => "Objects",
            Kind::Model => "Models",
            Kind::Texture => "Textures",
            Kind::Sound => "Sounds",
            Kind::Script => "Scripts",
            Kind::Menu => "Menus and HUD",
            Kind::Sky => "Skies",
            Kind::Words => "Words",
            Kind::Package => "Packages",
        }
    }
}

/// How an entry stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stands {
    /// It is in the package.
    #[default]
    Kept,
    /// It is made, and not saved.
    Unsaved,
    /// An assistant made it in a copy. It is in no package until it is kept.
    Waiting,
    /// A later entry took it back.
    Undone,
    /// A moment with a name: no edit of its own.
    Point {
        /// ick made it, before something big.
        by_itself: bool,
    },
}

/// One thing that was done.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// Its own for good: `change:reach-br/c-0004`.
    pub key: String,
    /// What was done, in a sentence with no full stop.
    pub words: String,
    /// A person gave it those words.
    pub named: bool,
    pub who: Who,
    /// The name of the agent or the author, where there is one.
    pub by: String,
    /// Unix milliseconds.
    pub at: u64,
    /// The package's name.
    pub package: String,
    pub kind: Kind,
    pub edits: usize,
    pub stands: Stands,
    /// What took it back, or what it took back, in words.
    pub about: String,
}

impl Entry {
    /// The one who did it, by name where there is one.
    pub fn who_words(&self) -> &str {
        if self.by.is_empty() { self.who.words() } else { &self.by }
    }

    /// Whether it is a moment with a name.
    pub fn is_point(&self) -> bool {
        matches!(self.stands, Stands::Point { .. })
    }
}

/// Everything that was done, the newest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub entries: Vec<Entry>,
}

impl Book {
    pub fn entry(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }

    /// How many entries stand as `what` says.
    pub fn count(&self, what: impl Fn(Stands) -> bool) -> usize {
        self.entries.iter().filter(|e| what(e.stands)).count()
    }

    /// The names of the packages in it, in the order of the alphabet.
    pub fn packages(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self.entries.iter().map(|e| e.package.as_str()).filter(|p| !p.is_empty()).collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Something that stands in another place, by the box round it in each
/// picture, from 0 to 1: left, top, right, foot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moved {
    pub name: String,
    pub was: [f32; 4],
    pub is: [f32; 4],
}

/// A sound's loudness from its start to its end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wave {
    /// The least and the most of each slice, from -1 to 1.
    pub peaks: Vec<[f32; 2]>,
    pub seconds: f32,
}

/// One row of a text beside itself: where it stood, where it stands, and
/// its words each time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextRow {
    pub was: Option<(usize, String)>,
    pub is: Option<(usize, String)>,
}

/// A thing before and after.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Sides {
    /// There is no picture of it. Its values say what changed.
    #[default]
    None,
    Pictures {
        /// `None` where it was not there.
        before: Option<Art>,
        after: Option<Art>,
        /// Its pixels are what it is, as a texture's are.
        pixels: bool,
        moved: Vec<Moved>,
    },
    Waves { before: Option<Wave>, after: Option<Wave> },
    Text(Vec<TextRow>),
}

/// A value before and after, in the form's own words and units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Value {
    pub id: String,
    pub name: String,
    pub was: String,
    pub is: String,
    /// Both on its scale, from 0 to 1, for a number that has one.
    pub share: Option<[f32; 2]>,
    /// It is as it was before already.
    pub undone: bool,
    /// Why it cannot be put back on its own.
    pub off: Option<String>,
}

/// One of the things an entry changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thing {
    pub id: String,
    pub name: String,
    /// What was done to it: "New", "Moved", "3 values".
    pub note: String,
    pub kind: Kind,
    /// It is not to be kept, or not to be brought back.
    pub left_out: bool,
    pub sides: Sides,
    pub values: Vec<Value>,
}

/// One of the two ways a place that was changed twice can be.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub words: String,
    /// Whose it is, and when.
    pub note: String,
    pub picture: Option<Art>,
}

/// A place that going back would change, and that changed again since.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clash {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub now: Choice,
    pub back: Choice,
    /// The one chosen: true for how it was.
    pub takes_back: Option<bool>,
}

/// What an entry changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub things: Vec<Thing>,
    /// What was asked for, in the words of who asked.
    pub asked: String,
    /// What to choose before it can be undone or brought back.
    pub clashes: Vec<Clash>,
}

/// How a thing before and after is looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// One over the other, with a line to drag across.
    #[default]
    Line,
    Beside,
    Blink,
}

impl Way {
    pub const ALL: [Way; 3] = [Way::Line, Way::Beside, Way::Blink];
}

/// What is shown of the list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub find: String,
    pub what: Option<Kind>,
    pub who: Option<Who>,
    pub package: Option<String>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn takes(&self, entry: &Entry) -> bool {
        if self.what.is_some_and(|k| k != entry.kind)
            || self.who.is_some_and(|w| w != entry.who)
            || self.package.as_ref().is_some_and(|p| *p != entry.package)
        {
            return false;
        }
        let all = format!("{} {} {} {}", entry.words, entry.package, entry.who_words(), entry.kind.words()).to_lowercase();
        self.find.to_lowercase().split_whitespace().all(|word| all.contains(word))
    }
}

/// What the History page shows and has picked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    /// The entry, by its key.
    pub picked: Option<String>,
    /// The thing of it that is shown.
    pub thing: usize,
    pub way: Way,
    /// Where moved things stood is not drawn.
    pub no_ghosts: bool,
    pub filter: Filter,
    /// Everything is shown as it was after this entry.
    pub then: Option<String>,
    /// What clashes with the entry picked is being chosen.
    pub choosing: bool,
    /// Counts up when what is picked is to be brought in sight.
    pub sought: u64,
}

/// What a press on the page or on an entry asks for. `turn` answers those that
/// only change what is shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Pick(String),
    /// Look at everything as it was after an entry, or as it is now.
    Look(Option<String>),
    /// Give an entry words of its own. None takes them back.
    Rename { key: String, words: String },
    /// Save what is not saved.
    Save(String),
    /// Take what waits, but for the things that are left out.
    Keep(String),
    Discard(String),
    /// Say what is to be changed of what waits.
    Say { key: String, words: String },
    /// Take an entry back, whole or one thing of it, as a new entry.
    Undo { key: String, thing: Option<usize> },
    /// Put one value back.
    UndoValue { key: String, thing: usize, value: usize },
    /// Leave one thing out of what is kept, or take it in again.
    LeaveOut { key: String, thing: usize, out: bool },
    /// Do again what was taken back.
    Again(String),
    /// Make everything as it was after an entry, whole or one thing of it.
    BringBack { key: String, thing: Option<usize> },
    /// Choose one way for a clash, or for every one of them.
    Choose { key: String, clash: Option<usize>, takes_back: bool },
    /// Go on with what clashed, as chosen.
    Settle(String),
    /// Name this moment.
    Point(String),
    /// Work on in a copy, to keep or drop.
    Try,
    /// Play one side of a sound from so far along it, or stop.
    Play(Option<(usize, f32)>),
}

/// History, as the page has it.
#[derive(Clone, Debug, Default)]
pub struct Past {
    /// `None` until it is read.
    pub book: Option<Arc<Book>>,
    pub page: Page,
    /// What each entry changed, by its key.
    pub details: HashMap<String, Arc<Detail>>,
    /// The small picture of each entry that has been in sight.
    pub small: HashMap<String, Art>,
    /// The clock the days are told by, in Unix milliseconds. 0 is now.
    pub clock: u64,
    /// The side of a sound that plays, and how far it is.
    pub playing: Option<(usize, f32)>,
    /// What was asked for last that is not done yet.
    pub asked: Option<Ask>,
}

impl Past {
    pub fn now_ms(&self) -> u64 {
        if self.clock > 0 { self.clock } else { super::dates::now_ms() }
    }

    /// Entry `key` picked, with its first thing shown.
    pub fn pick(&mut self, key: Option<String>) {
        if self.page.picked != key {
            self.page.thing = 0;
            self.page.choosing = false;
        }
        self.page.picked = key;
        self.page.sought += 1;
    }

    /// The entry picked, and what it changed.
    pub fn front(&self) -> Option<(&Entry, Option<&Arc<Detail>>)> {
        let key = self.page.picked.as_deref()?;
        Some((self.book.as_ref()?.entry(key)?, self.details.get(key)))
    }

    /// Look at everything as it was after entry `key`, or as it is.
    pub fn look(&mut self, key: Option<String>) {
        self.page.then = key.clone();
        if key.is_some() {
            self.pick(key);
        }
    }
}

impl Past {
    /// Answers what only changes what is shown. The ask back, where it
    /// changes more.
    pub fn turn(&mut self, ask: Ask) -> Option<Ask> {
        match ask {
            Ask::Pick(key) => self.pick(Some(key)),
            Ask::Look(key) => self.look(key),
            Ask::Choose { key, clash, takes_back } => {
                let clashes = self.details.get_mut(&key).map(|d| Arc::make_mut(d).clashes.as_mut_slice()).unwrap_or_default();
                for (n, one) in clashes.iter_mut().enumerate() {
                    if clash.is_none_or(|c| c == n) {
                        one.takes_back = Some(takes_back);
                    }
                }
            }
            Ask::LeaveOut { key, thing, out } => {
                if let Some(thing) = self.details.get_mut(&key).and_then(|d| Arc::make_mut(d).things.get_mut(thing)) {
                    thing.left_out = out;
                }
            }
            // What clashes is chosen first.
            Ask::Undo { ref key, .. } | Ask::BringBack { ref key, .. } if !self.page.choosing && self.clashes(key) => {
                let key = key.clone();
                self.pick(Some(key));
                self.page.choosing = true;
            }
            ask => return Some(ask),
        }
        None
    }

    fn clashes(&self, key: &str) -> bool {
        self.details.get(key).is_some_and(|d| !d.clashes.is_empty())
    }
}

impl super::App {
    /// Do what the History page, or an entry shown elsewhere, asks for.
    pub fn run_past(&mut self, ask: Ask) {
        if let Some(ask) = self.past.turn(ask) {
            self.past.asked = Some(ask);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(words: &str, who: Who, kind: Kind) -> Entry {
        Entry { key: words.into(), words: words.into(), who, kind, package: "Reach BR".into(), ..Entry::default() }
    }

    #[test]
    fn a_filter_takes_every_word_of_the_search_anywhere_in_the_entry() {
        let hill = entry("Hill by the ruin raised", Who::Assistant, Kind::Level);
        let find = |find: &str| Filter { find: find.into(), ..Filter::default() }.takes(&hill);
        assert!(find("") && find("ruin hill") && find("REACH assistant") && find("levels"));
        assert!(!find("ruin rifle"));
        assert!(!Filter { who: Some(Who::You), ..Filter::default() }.takes(&hill));
        assert!(Filter { what: Some(Kind::Level), package: Some("Reach BR".into()), ..Filter::default() }.takes(&hill));
    }

    #[test]
    fn what_clashes_is_chosen_before_it_is_brought_back() {
        let mut past = Past::default();
        let clash = |id: &str| Clash { id: id.into(), ..Clash::default() };
        past.details.insert("a".into(), Detail { clashes: vec![clash("x"), clash("y")], ..Detail::default() }.into());
        let back = Ask::BringBack { key: "a".into(), thing: None };
        assert_eq!(past.turn(back.clone()), None);
        assert!(past.page.choosing && past.page.picked.as_deref() == Some("a"));
        past.turn(Ask::Choose { key: "a".into(), clash: None, takes_back: true });
        past.turn(Ask::Choose { key: "a".into(), clash: Some(1), takes_back: false });
        let chosen: Vec<_> = past.details["a"].clashes.iter().map(|c| c.takes_back).collect();
        assert_eq!(chosen, [Some(true), Some(false)]);
        let other = Ask::BringBack { key: "b".into(), thing: None };
        assert_eq!(past.turn(other.clone()), Some(other), "nothing clashes with it");
    }

    #[test]
    fn another_entry_starts_at_its_first_thing_and_the_same_one_does_not() {
        let mut past = Past::default();
        past.pick(Some("a".into()));
        past.page.thing = 2;
        past.pick(Some("a".into()));
        assert_eq!(past.page.thing, 2);
        past.pick(Some("b".into()));
        assert_eq!((past.page.thing, past.page.choosing), (0, false));
    }
}
