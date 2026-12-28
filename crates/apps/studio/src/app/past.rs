//! History (docs/apps/studio/design/history.md): one list of everything that
//! was done, whoever did it, in plain sentences with a picture each. The
//! History page draws it, and so does every place that shows a part of it.
//!
//! [`Book`] is the list and [`Detail`] what one entry of it changed.
//! [`Page`] is what the page shows and has picked, which the agent API reads
//! and sets too.
//!
//! | Module | |
//! |---|---|
//! | `kept` | a journal as it was read last, and the entries it is |
//! | `pages` | the journals read on a thread, the newest changes first |
//! | `read` | the book read from the packages' journals, what waits, what is not saved, the save points and the commits |
//! | `says` | what was done, in a sentence |
//! | `detail` | what an entry changed, before and after |
//! | `holds` | what a whole package changes of the game, by thing |
//! | `level` | what changed in a level's document |
//! | `shots` | which pictures are drawn of what an entry changed, and where they go |
//! | `shoot` | draws them, in a Studio with no window, and keeps them on disk |
//! | `act` | what a press does ([`Ask`]) |
//! | `points` | the save points |
//! | `maps` | the maps that were replaced, and those that came back |
//! | `waits` | what an assistant made, and its verdict |
//! | `commits` | the commits of a package kept in Git |
//! | `play` | hearing a sound before and after |
//! | `small` | the small picture of an entry in the list |
//! | `rows` | the rows of the list |

mod act;
#[cfg(not(feature = "native"))]
mod alone;
#[cfg(feature = "native")]
mod commits;
mod detail;
mod holds;
mod kept;
mod level;
#[cfg(feature = "native")]
mod maps;
mod play;
#[cfg(feature = "native")]
mod pages;
mod points;
mod read;
#[cfg(feature = "native")]
mod shoot;
#[cfg(feature = "native")]
mod shots;
pub mod rows;
mod says;
mod small;
#[cfg(feature = "native")]
mod waits;

use std::collections::HashMap;
use std::sync::Arc;

use super::map_pack::Picture;

pub use holds::{Hold, Holds};
#[cfg(feature = "native")]
pub(crate) use maps::MapChange;
pub use points::SavePoint;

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
    #[cfg(feature = "native")]
    pub review: Option<(super::review::Kind, super::review::State)>,
    /// What took it back, or what it took back, in words.
    pub about: String,
}

impl Entry {
    /// The one who did it, by name where there is one.
    pub fn who_words(&self) -> &str {
        if self.by.is_empty() { self.who.words() } else { &self.by }
    }

    /// Whether everything can be seen as it was after it.
    pub fn looks_back(&self) -> bool {
        !self.key.starts_with("review:") && self.who != Who::Commit && matches!(self.stands, Stands::Kept | Stands::Undone | Stands::Point { .. })
    }

    /// Whether it is a moment with a name.
    pub fn is_point(&self) -> bool {
        matches!(self.stands, Stands::Point { .. })
    }
}

/// Everything that was done, the newest first. What is asked of it every
/// frame is found once, as it is made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    entries: Vec<Arc<Entry>>,
    /// The place of each entry, by its key.
    places: HashMap<String, usize>,
    packages: Vec<String>,
    /// How many wait, are not saved, and are saved.
    pub waiting: usize,
    pub unsaved: usize,
    pub saved: usize,
    /// Older entries are still being read.
    pub more: bool,
}

impl Book {
    pub fn new(entries: Vec<Arc<Entry>>) -> Self {
        let places = entries.iter().enumerate().map(|(n, e)| (e.key.clone(), n)).collect();
        let mut packages: Vec<String> = Vec::new();
        let [mut waiting, mut unsaved, mut saved] = [0; 3];
        for entry in &entries {
            if !entry.package.is_empty() && !packages.contains(&entry.package) {
                packages.push(entry.package.clone());
            }
            match entry.stands {
                Stands::Waiting => waiting += 1,
                Stands::Unsaved => unsaved += 1,
                Stands::Kept | Stands::Undone => saved += 1,
                Stands::Point { .. } => {}
            }
        }
        packages.sort_unstable();
        Self { entries, places, packages, waiting, unsaved, saved, more: false }
    }

    pub fn entries(&self) -> &[Arc<Entry>] {
        &self.entries
    }

    /// Where the entry of `key` is among them.
    pub fn place(&self, key: &str) -> Option<usize> {
        self.places.get(key).copied()
    }

    pub fn entry(&self, key: &str) -> Option<&Entry> {
        Some(&self.entries[self.place(key)?])
    }

    /// The names of the packages in it, in the order of the alphabet.
    pub fn packages(&self) -> &[String] {
        &self.packages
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

/// A file as its package kept it: its name, and the SHA-256 of what it held
/// before and after, `None` where it was not there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptFile {
    pub name: String,
    pub sides: [Option<String>; 2],
    /// Its sides were read, or there is nothing of them to show.
    pub read: bool,
}

/// How far the pictures of a thing are, which another Studio draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Drawing {
    /// Nobody asked for them, or it has none.
    #[default]
    No,
    /// They are being drawn.
    Coming,
    Done,
    /// It looks the same before and after.
    Same,
    /// Why there are none.
    Failed(String),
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
    /// The id of the package it is in.
    pub package: String,
    /// The file it is, whose sides are read when it is first in sight.
    pub file: Option<KeptFile>,
    pub sides: Sides,
    /// What of a level it is, and where that stood and stands.
    pub places: Vec<level::Place>,
    pub drawing: Drawing,
    /// What it looks like, where that did not change.
    pub face: Option<Art>,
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
    #[cfg(feature = "native")]
    pub review: Option<super::review::State>,
    #[cfg(feature = "native")]
    pub reviews_only: bool,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn takes(&self, entry: &Entry) -> bool {
        #[cfg(feature = "native")]
        if (self.reviews_only && entry.review.is_none()) || self.review.is_some_and(|state| entry.review.is_none_or(|(_, actual)| actual != state)) {
            return false;
        }
        if self.what.is_some_and(|k| k != entry.kind)
            || self.who.is_some_and(|w| w != entry.who)
            || self.package.as_ref().is_some_and(|p| *p != entry.package)
        {
            return false;
        }
        if self.find.is_empty() {
            return true;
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
    /// Package selected by a package's History link, even when titles match.
    pub package_id: Option<String>,
    /// Whether the list of individual saves is open.
    pub saves_open: bool,
    /// Full proposal or comparison. None uses the default for this kind of review.
    pub review_details: Option<bool>,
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
    /// Try something from here on, to keep or drop at the end.
    Try,
    /// Keep what was tried, or drop it.
    Tried { keep: bool },
    /// Bring what an entry is of to the front, where it is edited.
    Open(String),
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
    /// The entry whose words are to be typed now.
    pub renames: Option<String>,
    /// The book is an invented one: it is not read again, and what is asked
    /// for is only noted, in `asked`.
    pub fixed: bool,
    pub asked: Option<Ask>,
    /// What the package that is shown changes, by thing.
    pub holds: Holds,
    reading: read::Reading,
}

impl Past {
    pub fn now_ms(&self) -> u64 {
        if self.clock > 0 { self.clock } else { super::dates::now_ms() }
    }

    /// An invented history, which nothing on this machine changes.
    #[cfg(test)]
    pub(crate) fn invented(now: u64) -> Self {
        Self { clock: now, fixed: true, ..Self::default() }
    }

    /// The point that something is tried from, while it is.
    pub fn trying(&self) -> Option<&SavePoint> {
        self.reading.points.trying()
    }

    /// Entry `key` picked, with its first thing shown. While the past is
    /// looked at it is that of `key` from here on.
    pub fn pick(&mut self, key: Option<String>) {
        if self.page.picked != key {
            self.page.thing = 0;
            self.page.choosing = false;
            self.page.review_details = None;
        }
        if self.page.then.is_some() {
            let entry = key.as_deref().and_then(|key| self.book.as_ref()?.entry(key));
            self.page.then = entry.filter(|e| e.looks_back()).map(|e| e.key.clone());
        }
        self.page.picked = key;
        self.page.sought += 1;
    }

    /// The entry picked, and what it changed; while the past is looked at,
    /// what changed since.
    pub fn front(&self) -> Option<(&Entry, Option<&Arc<Detail>>)> {
        let key = self.page.picked.as_deref()?;
        Some((self.book.as_ref()?.entry(key)?, self.details.get(&self.shown_key(key))))
    }

    /// Where the detail that is shown of entry `key` is kept.
    fn shown_key(&self, key: &str) -> String {
        if !self.fixed && self.page.then.as_deref() == Some(key) { format!("then:{key}") } else { key.to_owned() }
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
            // What waits is kept without it, which its own file says too.
            Ask::LeaveOut { ref key, thing, out } => {
                if let Some(thing) = self.details.get_mut(key).and_then(|d| Arc::make_mut(d).things.get_mut(thing)) {
                    thing.left_out = out;
                }
                return Some(ask);
            }
            // What clashes is chosen first.
            Ask::Undo { ref key, thing: None } | Ask::Again(ref key) | Ask::Keep(ref key) if !self.page.choosing && self.clashes(key) => {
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
        assert_eq!(past.turn(Ask::Undo { key: "a".into(), thing: None }), None);
        assert!(past.page.choosing && past.page.picked.as_deref() == Some("a"));
        assert_eq!(past.turn(Ask::Keep("a".into())), Some(Ask::Keep("a".into())), "it is being chosen already");
        past.turn(Ask::Choose { key: "a".into(), clash: None, takes_back: true });
        past.turn(Ask::Choose { key: "a".into(), clash: Some(1), takes_back: false });
        let chosen: Vec<_> = past.details["a"].clashes.iter().map(|c| c.takes_back).collect();
        assert_eq!(chosen, [Some(true), Some(false)]);
        for other in [Ask::Undo { key: "b".into(), thing: None }, Ask::BringBack { key: "a".into(), thing: None }] {
            assert_eq!(past.turn(other.clone()), Some(other), "nothing is to be chosen for it");
        }
    }

    #[test]
    fn another_entry_picked_in_the_past_is_looked_at_as_it_was_then() {
        let waits = Entry { stands: Stands::Waiting, ..entry("c", Who::Assistant, Kind::Level) };
        let entries = vec![waits, entry("b", Who::You, Kind::Sky), entry("a", Who::You, Kind::Level)];
        let mut past = Past { book: Some(Book::new(entries.into_iter().map(Arc::new).collect()).into()), ..Past::default() };
        past.look(Some("a".into()));
        past.pick(Some("b".into()));
        assert_eq!((past.page.then.as_deref(), past.shown_key("b").as_str()), (Some("b"), "then:b"));
        past.pick(Some("c".into()));
        assert_eq!(past.page.then, None, "what waits is of no time yet");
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
