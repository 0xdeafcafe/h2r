//! What the Games page lists (docs/apps/studio/design/games.md): every disc
//! and folder of maps there is, what is in each, whether its levels open
//! and the one thing it needs next.
//!
//! | Where a row comes from | Its state is read from |
//! |---|---|
//! | A source of the disc folder, or of a place somebody added (`app::content_sources`) | the installer's look at it, and what the tag store holds of its levels (`app::imports`) |
//! | A place that is not where it was | the list itself: it keeps what was there |
//! | Levels that were converted from a disc that is not here any more | the tag store |
//! | A disc or a file that was opened and is in no place | the open source |
//!
//! The list is the person's, in `<data>/studio/games.json`: the places they
//! added, what they took off, and the levels they left alone. Taking a game
//! off takes nothing off the disk.
//!
//! One conversion runs at a time and it can't stop part way, so another one
//! waits in [`Games::queue`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cmd_import::{Game, Kind, Source};
use h1_store::key::Game as StoreGame;
use level_sources::Mode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::content_sources::{Found, Places, Progress, by_level, opens, source_id};
use super::frame::plural;
use super::games_away::Away;
use super::games_keep::Keep;
use super::games_shared::Copying;
use super::imports::{GameRead, MapRow, kind_name, stem_in, store_game};
use super::imports_titles::{Group, evolved_title, no_level};
use super::kept::Kept;
use super::shell::LinkPage;
use super::{Action, App, store_levels};

#[path = "games_look.rs"]
mod look;

pub use look::{FolderFound, downloads};

const FILE: &str = "games.json";
/// The row of Campaign Evolved while no folder of it was added.
pub const ADD_EVOLVED: &str = "evolved";
/// The one level of Campaign Evolved that can be brought in.
pub const EVOLVED_LEVEL: &str = "e10";

/// A place somebody added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Place {
    path: PathBuf,
    /// The kinds of source that were found there last ([`Kind::slug`]), so
    /// that it still says what it was once it has gone.
    kinds: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct List {
    places: Vec<Place>,
    /// Discs and folders of maps taken off, wherever they are.
    away: BTreeSet<PathBuf>,
    /// Levels that failed and were left alone: `halo1/infinity`.
    alone: BTreeSet<String>,
}

/// Which rows are listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    All,
    /// Those that ask for something.
    Needs,
    Ready,
}

impl Show {
    pub const ALL: [Show; 3] = [Show::All, Show::Needs, Show::Ready];

    pub fn id(self) -> &'static str {
        match self {
            Show::All => "all",
            Show::Needs => "needs",
            Show::Ready => "ready",
        }
    }
}

/// What of a game is converted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct What {
    /// Only these levels, by the name the store gives each. With none, all
    /// of them.
    pub levels: BTreeSet<String>,
    /// Convert it again though it is converted, and as if for the first
    /// time.
    pub again: bool,
}

impl What {
    /// Whatever is left to do.
    pub fn rest() -> Self {
        Self::default()
    }

    pub fn all() -> Self {
        Self { again: true, ..Self::default() }
    }

    pub fn levels(levels: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self { levels: levels.into_iter().map(Into::into).collect(), again: false }
    }

    fn and(self, more: Self) -> Self {
        // With no levels it is all of them, which more levels add nothing to.
        let whole = self.levels.is_empty() || more.levels.is_empty();
        let levels = if whole { BTreeSet::new() } else { self.levels.into_iter().chain(more.levels).collect() };
        Self { levels, again: self.again || more.again }
    }
}

/// How a level of a row stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelState {
    Opens,
    /// It opens, and this ick would make it better.
    Older,
    /// The conversion is on it.
    Now,
    /// It is not converted.
    Waits,
    Failed,
    /// It failed, and somebody said to leave it.
    Alone,
    /// The game has it, and ick does not open it.
    InGame,
    /// It was deleted. While it is `held` its files are still there.
    Deleted {
        held: bool,
    },
}

impl LevelState {
    pub fn words(self) -> &'static str {
        match self {
            Self::Opens => "Opens",
            Self::Older => "Opens, from an older ick",
            Self::Now => "Now",
            Self::Waits => "Not converted",
            Self::Failed => "Failed",
            Self::Alone => "Left alone",
            Self::InGame => "In the game",
            Self::Deleted { held: true } => "Deleted, and can come back",
            Self::Deleted { held: false } => "Deleted",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Opens => "opens",
            Self::Older => "older",
            Self::Now => "converting",
            Self::Waits => "not_converted",
            Self::Failed => "failed",
            Self::Alone => "left_alone",
            Self::InGame => "in_game",
            Self::Deleted { .. } => "deleted",
        }
    }

    pub fn opens(self) -> bool {
        matches!(self, Self::Opens | Self::Older)
    }
}

/// One level of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    /// The name its game's store, or its disc, gives it.
    pub stem: String,
    /// The name of its map file, which may have marks the store takes out.
    pub file: String,
    pub title: String,
    pub group: Group,
    pub state: LevelState,
    /// Why it failed, in a sentence, and what to do about it.
    pub why: Option<(String, String)>,
    /// The files it needs beside it that are not there.
    pub lacks: Vec<&'static str>,
    /// How many things the conversion left out of it.
    pub left_out: usize,
}

impl Level {
    fn new(stem: &str, title: &str, group: Group, state: LevelState) -> Self {
        Self { stem: stem.to_owned(), file: stem.to_owned(), title: title.to_owned(), group, state, why: None, lacks: Vec::new(), left_out: 0 }
    }

    /// Whether it has the `words` that are searched for in its name.
    pub fn fits(&self, words: &str) -> bool {
        has_words(&format!("{} {} {}", self.title, self.stem, self.file), words)
    }
}

fn has_words(name: &str, words: &str) -> bool {
    let name = name.to_lowercase();
    words.to_lowercase().split_whitespace().all(|w| name.contains(w))
}

/// How a row stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// All of it opens.
    Ready,
    /// All of it is in the game, and ick does not open it.
    InGame,
    New,
    /// Some of it opens, and the rest was never converted.
    Part,
    /// How far, in hundredths.
    Converting(Option<u8>),
    /// It is converted after the game named here.
    Next(String),
    /// An older ick converted it.
    Older,
    /// Some of its levels failed.
    Failed,
    /// The conversion stopped, and why.
    Stopped(String),
    /// What is left to do could not be worked out.
    Unchecked,
    /// It is not where it was.
    Gone,
    /// It was converted, and the disc is not here.
    Kept,
    /// It is not a game ick reads, and why.
    Unread(String),
    /// It was never added.
    Missing,
}

impl State {
    pub fn id(&self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::InGame => "in_game",
            Self::New => "new",
            Self::Part => "part",
            Self::Converting(_) => "converting",
            Self::Next(_) => "next",
            Self::Older => "older",
            Self::Failed => "failed",
            Self::Stopped(_) => "stopped",
            Self::Unchecked => "unchecked",
            Self::Gone => "gone",
            Self::Kept => "kept",
            Self::Unread(_) => "unread",
            Self::Missing => "missing",
        }
    }
}

/// The one thing a row needs next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Open,
    Convert,
    Update,
    /// Show what failed, and what can be done.
    Fix,
    Retry,
    Find,
    Add,
}

impl Next {
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Open => ("Open", "Opens the level of it you had open last"),
            Self::Convert => ("Convert", "Makes its levels ones ick opens and the game plays. It is done once"),
            Self::Update => ("Update", "Makes its levels again with what this ick has learned. Your own levels stay as they are"),
            Self::Fix => ("Fix", "Shows what went wrong, and what can be done"),
            Self::Retry => ("Check again", "Looks again at what is left to convert"),
            Self::Find => ("Find", "Says where it is now"),
            Self::Add => ("Add", "Picks the folder it is in"),
        }
    }
}

/// One game of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    /// The game it is grouped under; none for a file that is no game.
    pub game: Option<Game>,
    /// The kind of source it is, when it is one the installer knows.
    pub kind: Option<Kind>,
    pub name: String,
    /// Where it is, short: `Downloads/halo2.iso`.
    pub place: String,
    /// The file or folder it is; empty for one that has none.
    pub path: PathBuf,
    pub disc: bool,
    pub files: usize,
    pub bytes: u64,
    /// The store its converted levels are in.
    pub store: Option<StoreGame>,
    /// The levels to play, not the menus and the shared maps.
    pub levels: Vec<Level>,
    pub state: State,
}

impl Row {
    fn new(id: String, game: Option<Game>, name: &str, path: &Path, state: State) -> Self {
        Self {
            id,
            game,
            kind: None,
            name: name.to_owned(),
            place: short_place(path),
            path: path.to_owned(),
            disc: false,
            files: 0,
            bytes: 0,
            store: None,
            levels: Vec::new(),
            state,
        }
    }

    /// Where it stands under its game's heading: the game itself, then what
    /// was made for it, and what was made for another computer last.
    fn place_in_group(&self) -> u8 {
        match self.kind {
            None | Some(Kind::Halo2Xbox | Kind::Halo1Xbox | Kind::Halo3Xbox) => 0,
            Some(Kind::MapPack) => 1,
            Some(Kind::Halo2XboxDlc | Kind::Halo3XboxDlc) => 2,
            Some(Kind::Halo2Vista | Kind::Halo1Ce) => 3,
            Some(Kind::Halo1Pc) => 4,
        }
    }

    pub fn level(&self, stem: &str) -> Option<&Level> {
        self.levels.iter().find(|l| l.stem.eq_ignore_ascii_case(stem))
    }

    /// Whether it, or one of its levels, has the `words` that are searched
    /// for in its name.
    pub fn fits(&self, words: &str) -> bool {
        let own = [self.name.as_str(), &self.place, self.game.map_or("", Game::label)].join(" ");
        has_words(&own, words) || self.levels.iter().any(|l| l.fits(words))
    }

    /// Those of its levels that failed.
    pub fn failed(&self) -> impl Iterator<Item = &Level> {
        self.levels.iter().filter(|l| l.state == LevelState::Failed)
    }

    fn count(&self, is: impl Fn(LevelState) -> bool) -> usize {
        self.levels.iter().filter(|l| is(l.state)).count()
    }

    /// How many of its levels open.
    pub fn open(&self) -> usize {
        self.count(LevelState::opens)
    }

    /// `15 campaign, 12 multiplayer`.
    pub fn holds(&self) -> String {
        let of = |group| self.levels.iter().filter(|l| l.group == group).count();
        let mut parts = Vec::new();
        for (group, word) in [(Group::Campaign, "campaign"), (Group::Multiplayer, "multiplayer")] {
            if of(group) > 0 {
                parts.push(format!("{} {word}", of(group)));
            }
        }
        match of(Group::Other) {
            0 => {}
            n if parts.is_empty() => parts.push(plural(n, "level", "levels")),
            n => parts.push(format!("{n} more")),
        }
        parts.join(", ")
    }

    /// Its state in words.
    pub fn says(&self) -> String {
        match &self.state {
            State::Ready => "Ready".to_owned(),
            State::InGame => "Ready, in the game only".to_owned(),
            State::New => "Not converted".to_owned(),
            State::Part => format!("{} of {} converted", self.open(), self.levels.len()),
            State::Converting(Some(share)) => format!("Converting, {share}%"),
            // With one level to convert there is nothing to count, so its
            // name says where it is.
            State::Converting(None) => match self.levels.iter().find(|l| l.state == LevelState::Now) {
                Some(level) => format!("Converting {}", level.title),
                None => "Converting".to_owned(),
            },
            State::Next(after) => format!("Next, when {after} is done"),
            State::Older => match self.open() {
                n if n == self.levels.len() => format!("From an older ick. All {n} open"),
                n => format!("From an older ick. {n} of {} open", self.levels.len()),
            },
            State::Failed => {
                let failed: Vec<&Level> = self.failed().collect();
                let failed = match failed[..] {
                    [one] => format!("{} failed", one.title),
                    _ => format!("{} failed", failed.len()),
                };
                match self.open() {
                    0 => failed,
                    n => format!("{n} ready, {failed}"),
                }
            }
            State::Stopped(_) => "Stopped before it was done".to_owned(),
            State::Unchecked => "Could not be checked".to_owned(),
            State::Gone => "Not where it was".to_owned(),
            State::Kept => "Converted. Its disc is not here".to_owned(),
            State::Unread(_) => "Not a game ick reads".to_owned(),
            State::Missing => "Needs its Paks folder".to_owned(),
        }
    }

    pub fn next(&self) -> Option<Next> {
        Some(match &self.state {
            State::Ready | State::Kept => Next::Open,
            State::New | State::Part => Next::Convert,
            State::Converting(_) | State::Next(_) if self.open() > 0 => Next::Open,
            State::Converting(_) | State::Next(_) | State::InGame | State::Unread(_) => return None,
            State::Older => Next::Update,
            State::Failed | State::Stopped(_) => Next::Fix,
            State::Unchecked => Next::Retry,
            State::Gone => Next::Find,
            State::Missing => Next::Add,
        })
    }

    /// It asks for somebody: something went wrong with it. One that was
    /// never converted, or could be updated, only offers.
    pub fn needs(&self) -> bool {
        matches!(self.state, State::Failed | State::Stopped(_) | State::Unchecked | State::Gone)
    }

    pub fn ready(&self) -> bool {
        self.open() > 0 || self.state == State::InGame
    }

    pub fn shows(&self, show: Show) -> bool {
        match show {
            Show::All => true,
            Show::Needs => self.needs(),
            Show::Ready => self.ready(),
        }
    }

    /// It has a file or a folder that can be converted.
    pub fn converts(&self) -> bool {
        self.kind.is_some_and(|k| k.game() != Game::Halo2) && !matches!(self.state, State::Gone | State::Unread(_))
    }

    /// Its levels can be converted one by one.
    pub fn by_level(&self) -> bool {
        self.converts() && self.kind.is_some_and(by_level)
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "game": self.game.map(Game::label),
            "kind": self.kind.map(Kind::slug),
            "name": self.name,
            "path": self.path,
            "bytes": self.bytes,
            "state": self.state.id(),
            "says": self.says(),
            "next": self.next().map(|n| n.words().0),
            "needs_you": self.needs(),
            "levels": self.levels.iter().map(|l| json!({
                "map": l.stem, "title": l.title, "group": l.group.id(), "state": l.state.id(),
                "left_out": l.left_out, "why": l.why.as_ref().map(|w| &w.0), "lacks": l.lacks,
                "can_come_back": l.state == LevelState::Deleted { held: true },
            })).collect::<Vec<_>>(),
        })
    }
}

/// What came of adding something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// Nothing at this path is a game ick reads, and why.
    NoGame(PathBuf, String),
    /// What was asked for could not be done.
    Refused(String),
    /// A file a level needs was not copied in, and why.
    NotCopied(String),
}

/// Why a level lacks something: the reason, and each thing it is true of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
    pub why: String,
    /// The conversion could not write it. Otherwise it was left out, or
    /// changed, because Halo 2 has no such thing.
    pub error: bool,
    /// What each is and its name: `Shaders`, `halo3\glass`.
    pub of: Vec<(String, String)>,
}

/// A conversion that waits its turn.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Waiting {
    id: String,
    what: What,
    /// It can't start unless this one is done.
    after: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Pick {
    /// The first of the list that needs somebody, else the first.
    #[default]
    First,
    Row(String),
    /// The first of this store's.
    Store(StoreGame),
}

/// What the rows were made from, and the rows.
struct Read {
    store: Arc<[GameRead]>,
    look: Option<Arc<Found>>,
    /// All else they depend on.
    rest: String,
    rows: Arc<[Row]>,
}

/// What a level lacks, and the read of the store it is from.
type LeftOut = (Arc<[GameRead]>, StoreGame, Vec<String>, Arc<[Reason]>);

pub(crate) struct TourCatalogue {
    pub rows: Arc<[Row]>,
    pub far: Option<Far>,
    pub narrows: Arc<[Reason]>,
    pub last_install: Option<(String, Result<(), String>)>,
    pub notice: Option<Said>,
    pub log: Option<(StoreGame, Vec<super::imports::LogLine>)>,
}

pub struct Games {
    pub(crate) tour: Option<TourCatalogue>,
    list: Kept<List>,
    pick: Pick,
    queue: Vec<Waiting>,
    /// What was added, until a look has been in it.
    adding: Vec<PathBuf>,
    /// A folder that is looked in, and what one holds.
    looking: Option<look::Looking>,
    found: Option<FolderFound>,
    pub said: Option<Said>,
    /// The files that are copied in beside a game's levels.
    pub(super) copying: Option<Copying>,
    /// The levels that were deleted, and the room they take.
    pub(crate) away: Away,
    /// The folder the converted levels are in, and a move to another.
    pub(super) keep: Keep,
    /// Goes up as anything above changes.
    rev: u64,
    read: Option<Read>,
    left_out: Option<LeftOut>,
}

impl Default for Games {
    fn default() -> Self {
        Self::with(Kept::named(FILE))
    }
}

impl Games {
    fn with(list: Kept<List>) -> Self {
        Self {
            tour: None,
            list,
            pick: Pick::First,
            queue: Vec::new(),
            adding: Vec::new(),
            looking: None,
            found: None,
            said: None,
            copying: None,
            away: Away::default(),
            keep: Keep::default(),
            rev: 0,
            read: None,
            left_out: None,
        }
    }

    pub(super) fn at(root: &Path) -> Self {
        Self::with(Kept::at(root, FILE))
    }

    pub(super) fn places(&self) -> Places {
        let list = self.list.now();
        Places { added: list.places.iter().map(|p| p.path.clone()).collect(), away: list.away.iter().cloned().collect() }
    }
}

fn leaf(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// A place in a few words: the folder it is in, then itself.
fn short_place(path: &Path) -> String {
    let parts: Vec<String> = path.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).filter(|p| p != "/").collect();
    parts[parts.len().saturating_sub(2)..].join("/")
}

/// What somebody calls a kind of source.
pub fn kind_words(kind: Kind) -> &'static str {
    match kind {
        Kind::Halo2Xbox => "Halo 2",
        Kind::MapPack => "Multiplayer Map Pack",
        Kind::Halo2XboxDlc => "Halo 2 downloaded levels",
        Kind::Halo2Vista => "Halo 2 for Windows",
        Kind::Halo1Xbox => "Halo",
        Kind::Halo1Pc => "Halo for Windows",
        Kind::Halo1Ce => "Halo Custom Edition",
        Kind::Halo3Xbox => "Halo 3",
        Kind::Halo3XboxDlc => "Halo 3 downloaded maps",
    }
}

/// The game a disc or folder of maps is known by. The levels Halo for
/// Windows added are read from their Custom Edition files, so a folder of
/// those alone is Halo for Windows; with a community map it is Custom
/// Edition's.
pub(crate) fn known_as(kind: Kind, maps: &[String]) -> Kind {
    let mut levels = maps.iter().filter(|m| !no_level(m)).peekable();
    let windows = |m: &String| h1_store::sources::PC_LEVELS.iter().any(|l| l.eq_ignore_ascii_case(m));
    if kind == Kind::Halo1Ce && levels.peek().is_some() && levels.all(windows) { Kind::Halo1Pc } else { kind }
}

fn source_words(s: &Source) -> &'static str {
    kind_words(known_as(s.kind, &s.maps))
}

/// Two folders of one name have their own after it, or where they are when
/// that is the same too.
fn tell_apart(rows: &mut [Row]) {
    let names: Vec<(String, String)> = rows.iter().map(|r| (r.name.clone(), leaf(&r.path))).collect();
    let folder = |r: &Row| !r.disc && !r.path.as_os_str().is_empty();
    let twins = |name: &str| names.iter().filter(|(n, _)| n == name).count() > 1;
    for (n, row) in rows.iter_mut().enumerate().filter(|(_, r)| folder(r)) {
        let (name, own) = &names[n];
        if twins(name) {
            let same = names.iter().filter(|of| *of == &names[n]).count() > 1;
            row.name = format!("{name}, {}", if same { short_place(&row.path) } else { own.clone() });
        }
    }
}

fn is_disc(kind: Kind) -> bool {
    matches!(kind, Kind::Halo2Xbox | Kind::MapPack | Kind::Halo1Xbox | Kind::Halo3Xbox)
}

/// The place to keep for what was picked: a disc image is itself, one file
/// of a game is the folder it is in.
fn place_of(path: &Path) -> PathBuf {
    let of_a_folder = |ext: &str| ["map", "utoc", "ucas", "pak", "xbe"].iter().any(|e| ext.eq_ignore_ascii_case(e));
    let whole = path.is_dir() || !path.extension().and_then(|e| e.to_str()).is_some_and(of_a_folder);
    if whole { path.to_owned() } else { path.parent().unwrap_or(path).to_owned() }
}

/// How far the conversion that runs is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Far {
    /// The source that is converted.
    pub source: String,
    /// In hundredths, once a level is done.
    pub share: Option<u8>,
    /// The level it is on.
    pub now: Option<String>,
    /// Those it is done with, whether they were converted or failed.
    pub done: Vec<String>,
}

/// How far `p` is. A level is done when the next one starts.
fn far_of(p: &Progress, stem_of: impl Fn(&str) -> String) -> Far {
    let started: Vec<String> = p.starts.iter().map(|(l, _)| stem_of(l)).collect();
    let (now, done) = started.split_last().map_or((None, &[][..]), |(now, done)| (Some(now.clone()), done));
    let is = |level: &str| p.todo.iter().any(|(l, _)| l == level);
    let of_todo = done.iter().filter(|l| is(l)).count();
    let share = if p.todo.len() > 1 { (of_todo * 100).checked_div(p.todo.len()) } else { (p.done as usize * 100).checked_div(p.total as usize) };
    Far { source: p.source.clone(), share: share.filter(|s| *s > 0).map(|s| s.min(100) as u8), now, done: done.to_vec() }
}

/// How long `p` still takes, judged by the levels that are done: those of
/// the story take longer than the rest, so each is judged by its own kind
/// where there is one. None until two are done.
fn time_left(p: &Progress, stem_of: impl Fn(&str) -> String, now: Instant) -> Option<Duration> {
    let group = |level: &str| p.todo.iter().find(|(l, _)| l == level).map(|(_, g)| *g);
    let starts: Vec<(String, Instant)> = p.starts.iter().map(|(l, at)| (stem_of(l), *at)).collect();
    let took: Vec<(Group, Duration)> = starts.windows(2).filter_map(|w| Some((group(&w[0].0)?, w[1].1.saturating_duration_since(w[0].1)))).collect();
    if took.len() < 2 {
        return None;
    }
    let mean = |of: Option<Group>| {
        let some: Vec<Duration> = took.iter().filter(|(g, _)| of.is_none_or(|of| *g == of)).map(|(_, d)| *d).collect();
        (!some.is_empty()).then(|| some.iter().sum::<Duration>() / some.len() as u32)
    };
    let one = |g: Group| mean(Some(g)).or_else(|| mean(None)).unwrap_or_default();
    let waits: Duration = p.todo.iter().filter(|(l, _)| !starts.iter().any(|(s, _)| s == l)).map(|(_, g)| one(*g)).sum();
    let on = starts.last().and_then(|(l, at)| Some(one(group(l)?).saturating_sub(now.saturating_duration_since(*at))));
    Some(waits + on.unwrap_or_default())
}

/// `left` in words, no finer than it can be known.
pub(super) fn left_words(left: Duration) -> String {
    match left.as_secs().div_ceil(60) {
        0 => "Nearly done".to_owned(),
        1 => "About a minute left".to_owned(),
        n @ 2..=59 => format!("About {n} minutes left"),
        n => match (n / 60, n % 60 / 10 * 10) {
            (h, 0) => format!("About {} left", plural(h as usize, "hour", "hours")),
            (h, m) => format!("About {} and {m} minutes left", plural(h as usize, "hour", "hours")),
        },
    }
}

/// Which of `stems` the installer's `line` is about: the longest it names.
fn named_in<'a>(line: &str, stems: impl Iterator<Item = &'a String>) -> Option<String> {
    let line = line.to_lowercase();
    stems.filter(|s| line.contains(&s.to_lowercase())).max_by_key(|s| s.len()).cloned()
}

/// The files that parts of a level can be in.
const SECOND: [&str; 4] = ["bitmaps.map", "sounds.map", "loc.map", "shared.map"];

/// The files a Custom Edition level has not got beside it, of those that
/// can be copied in (`h1_store::shared_maps`), by what its conversion said.
fn lacks(errors: &[String]) -> Vec<&'static str> {
    let of = errors.iter().find(|e| e.contains("none has them")).map(|e| e.to_lowercase()).unwrap_or_default();
    SECOND.into_iter().take(2).filter(|f| of.contains(f)).collect()
}

/// What went wrong with a level, in a sentence, and what to do. `file` is
/// the disc or the folder it is from.
fn failure(errors: &[String], disc: bool) -> (String, String) {
    let source = if disc { "disc" } else { "folder" };
    let Some(first) = errors.first() else {
        return ("It is made of parts that could not be converted.".to_owned(), "The log says which.".to_owned());
    };
    let lower = first.to_lowercase();
    if lower.contains("no bsp") {
        return ("There is no level in its file, only its other parts.".to_owned(), "Check that the file is all there, then try again.".to_owned());
    }
    if lower.contains("disc lacks") || lower.contains("not found") {
        return (format!("It is not on this {source}."), "Another copy of the game may have it.".to_owned());
    }
    match SECOND.into_iter().filter(|f| lower.contains(f)).collect::<Vec<_>>()[..] {
        [] => {}
        [file] => return (format!("Part of it is in a second file, {file}, which should be in the same folder."), format!("Put {file} beside it, then try again.")),
        ref files => {
            let files = files.join(" and ");
            return (format!("Parts of it are in other files, {files}, which should be in the same folder."), format!("Put {files} beside it, then try again."));
        }
    }
    let (kind, rest) = first.split_once(' ').unwrap_or(("", first));
    let thing = rest.split(':').next().unwrap_or(rest).rsplit(['\\', '/']).next().unwrap_or(rest);
    let what = match kind_name(kind) {
        "" => thing.to_owned(),
        name => format!("{thing}, one of its {}", name.to_lowercase()),
    };
    (format!("ick could not convert {what}."), "The log has the reason.".to_owned())
}

/// `<kind> <path>: <why>`, as a reason and what it is true of.
fn reason_of(line: &str) -> (String, (String, String)) {
    let (what, why) = line.split_once(": ").unwrap_or((line, "Left out"));
    let (kind, path) = what.split_once(' ').unwrap_or(("other", what));
    let mut why = why.trim().trim_end_matches('.').to_owned();
    if let Some(first) = why.get(..1) {
        let first = first.to_uppercase();
        why.replace_range(..1, &first);
    }
    (why, (kind_name(kind).to_owned(), path.to_owned()))
}

/// The reasons in the store's lines, what went wrong first and the biggest
/// of each first.
fn reasons<'a>(errors: impl Iterator<Item = &'a String>, losses: impl Iterator<Item = &'a String>) -> Vec<Reason> {
    let mut by: BTreeMap<(bool, String), Vec<(String, String)>> = BTreeMap::new();
    for (left_out, line) in errors.map(|l| (false, l)).chain(losses.map(|l| (true, l))) {
        let (why, of) = reason_of(line);
        by.entry((left_out, why)).or_default().push(of);
    }
    let mut out: Vec<Reason> = by.into_iter().map(|((left_out, why), of)| Reason { why, error: !left_out, of }).collect();
    out.sort_by_key(|r| (!r.error, std::cmp::Reverse(r.of.len())));
    out
}

/// How a row of the installer's `state` stands. `wrong` is why the last
/// conversion of it stopped.
fn state_of(row: &Row, install: &str, wrong: Option<&str>) -> State {
    let failed = row.count(|s| s == LevelState::Failed) > 0;
    // Levels the store does not keep one by one are older all together.
    let older = row.count(|s| s == LevelState::Older) > 0 || (install == "stale" && row.store.is_none());
    let there = row.count(|s| s.opens() || s == LevelState::InGame);
    let waits = row.count(|s| s == LevelState::Waits) > 0;
    match (install, wrong) {
        _ if failed => State::Failed,
        (_, Some(why)) => State::Stopped(why.to_owned()),
        ("probe_failed", _) => State::Unchecked,
        _ if older && there > 0 => State::Older,
        _ if there == 0 && waits => State::New,
        _ if waits => State::Part,
        _ if row.open() == 0 && there > 0 => State::InGame,
        // Every level that failed was left alone.
        _ if there == 0 && !row.levels.is_empty() => State::New,
        _ => State::Ready,
    }
}

impl App {
    /// The rows of the page, made again only when what they are from has
    /// changed.
    pub fn games_rows(&mut self) -> Arc<[Row]> {
        if let Some(tour) = &self.games.tour {
            return tour.rows.clone();
        }
        let store = self.imports_read(false);
        let look = self.content_look();
        let rest = format!(
            "{} {} {:?} {:?} {:?} {:?} {:?} {}",
            self.games.rev,
            self.levels_named(),
            self.games_far(),
            self.content_last_install(),
            self.source().map(|s| s.path()),
            self.halo1_source().map(|s| s.path()),
            self.mappack().map(|p| p.path()),
            self.campaign_evolved_import_latest().map(|v| v.to_string()).unwrap_or_default(),
        );
        if let Some(read) = &self.games.read
            && Arc::ptr_eq(&read.store, &store)
            && read.look.as_ref().map(Arc::as_ptr) == look.as_ref().map(Arc::as_ptr)
            && read.rest == rest
        {
            return read.rows.clone();
        }
        let rows: Arc<[Row]> = self.games_read(look.as_deref()).into();
        self.games.read = Some(Read { store, look, rest, rows: rows.clone() });
        rows
    }

    /// How far the conversion that runs is; none while none runs.
    pub fn games_far(&self) -> Option<Far> {
        if let Some(tour) = &self.games.tour {
            return tour.far.clone();
        }
        let p = self.content_progress().filter(|p| p.finished.is_none())?;
        let source = self.content_source(&p.source).ok();
        let mut far = far_of(&p, stem_of(source.as_ref()));
        if far.now.is_none() {
            let stem = stem_of(source.as_ref());
            far.now = named_in(&p.line, source.iter().flat_map(|s| &s.maps)).map(|m| stem(&m));
        }
        Some(far)
    }

    /// The conversion `p` in words, with the level it is on, and the share
    /// of it that is done once that is known.
    pub(super) fn converting_words(&self, p: &Progress) -> (String, Option<f32>) {
        let source = self.content_source(&p.source).ok();
        // Its id begins with its kind, which is known before the folder has
        // been read.
        let kind = || Kind::from_slug(p.source.split(':').next().unwrap_or_default()).map(kind_words);
        let mut words = format!("Converting {}", source.as_ref().map(source_words).or_else(kind).unwrap_or("a game"));
        let far = self.games_far().filter(|far| far.source == p.source);
        if let Some((source, now)) = source.as_ref().zip(far.as_ref().and_then(|far| far.now.as_deref())) {
            let stem = stem_of(Some(source));
            let file = source.maps.iter().find(|map| stem(map) == now).map_or(now, String::as_str);
            words = format!("{words}: {}", self.level_name(source.kind, &source.path, file).0);
        }
        (words, far.and_then(|far| far.share).map(|share| f32::from(share) / 100.0))
    }

    /// How long the conversion that runs still takes, in words, once two
    /// levels are done to judge it by.
    pub fn games_time_left(&self) -> Option<String> {
        let p = self.content_progress().filter(|p| p.finished.is_none())?;
        let source = self.content_source(&p.source).ok();
        time_left(&p, stem_of(source.as_ref()), Instant::now()).map(left_words)
    }

    /// The levels `what` of the source `id` converts, as far as the list
    /// knows.
    pub(super) fn games_todo(&mut self, id: &str, what: &What) -> Vec<(String, Group)> {
        let rows = self.games_rows();
        let Some(row) = rows.iter().find(|r| r.id == id) else { return Vec::new() };
        let is = |l: &&Level| match (what.levels.is_empty(), what.again) {
            (false, _) => what.levels.contains(&l.stem),
            (true, true) => !matches!(l.state, LevelState::Deleted { .. }),
            (true, false) => matches!(l.state, LevelState::Waits | LevelState::Older),
        };
        row.levels.iter().filter(is).map(|l| (l.stem.clone(), l.group)).collect()
    }

    fn games_read(&mut self, look: Option<&Found>) -> Vec<Row> {
        let stores: Vec<(StoreGame, Vec<MapRow>)> = StoreGame::all().into_iter().map(|g| (g, self.imports_rows(g, false))).collect();
        let mut rows: Vec<Row> = Vec::new();
        // One taken off is gone at once, not when the next look lands.
        let away = &self.games.list.now().away;
        for s in look.map_or(&[][..], |l| l.scan.sources.as_slice()) {
            if away.contains(&s.path) {
                continue;
            }
            let row = self.source_row(s, look, &stores);
            rows.push(row);
        }
        tell_apart(&mut rows);
        rows.extend(self.opened_rows());
        for place in self.games.list.now().places.iter().filter(|p| look.is_some_and(|l| l.gone.contains(&p.path))) {
            let kind = place.kinds.iter().find_map(|k| Kind::from_slug(k));
            let evolved = place.kinds.iter().any(|k| k == campaign_evolved_view::GAME);
            let game = kind.map(Kind::game).or(evolved.then_some(Game::CampaignEvolved));
            let name = kind.map_or_else(|| leaf(&place.path), |k| kind_words(k).to_owned());
            let mut row = Row::new(format!("gone:{}", place.path.display()), game, &name, &place.path, State::Gone);
            (row.kind, row.disc, row.store) = (kind, kind.is_some_and(is_disc), game.and_then(store_game));
            rows.push(row);
        }
        self.kept_rows(&stores, &mut rows);
        rows.extend(self.evolved_rows(look, &stores));
        for file in look.map_or(&[][..], |l| l.scan.unknown.as_slice()) {
            let mut row = Row::new(format!("unread:{}", file.path.display()), None, &leaf(&file.path), &file.path, State::Unread(file.reason.clone()));
            row.place = short_place(file.path.parent().unwrap_or(Path::new("")));
            rows.push(row);
        }
        rows.sort_by_key(|r| (r.game.is_none(), r.game, r.place_in_group()));
        rows
    }

    /// A disc or a folder of maps that is there.
    fn source_row(&self, s: &Source, look: Option<&Found>, stores: &[(StoreGame, Vec<MapRow>)]) -> Row {
        let id = source_id(s);
        let install = self.content_state(s);
        let store = store_game(s.kind.game());
        let held = store.and_then(|g| stores.iter().find(|(game, _)| *game == g)).map_or(&[][..], |(_, rows)| rows.as_slice());
        let now = self.games_far().filter(|f| f.source == id);
        let known = look.and_then(|l| l.levels.iter().find(|f| f.slug == s.kind.slug() && f.path == s.path));
        let alone = &self.games.list.now().alone;

        let mut row = Row::new(id.clone(), Some(s.kind.game()), source_words(s), &s.path, State::Ready);
        (row.kind, row.disc, row.files, row.bytes, row.store) = (Some(s.kind), is_disc(s.kind), s.maps.len(), s.bytes, store);
        if s.kind == Kind::Halo1Pc {
            row.state = State::Unread(opens(s.kind).err().unwrap_or_default().to_owned());
            return row;
        }
        for file in &s.maps {
            let mode = known.and_then(|f| f.levels.iter().find(|l| l.stem.eq_ignore_ascii_case(file))).map(|l| l.mode);
            let stem = stem_of(Some(s))(file);
            let map = held.iter().find(|m| m.stem == stem);
            let group = match (mode, map) {
                (Some(Mode::Shared), _) => continue,
                (Some(Mode::Campaign), _) => Group::Campaign,
                (Some(Mode::Multiplayer), _) => Group::Multiplayer,
                // The menus and the shared files are no levels. A map that is
                // neither is one, whether or not it is known how it is played.
                (None, _) if no_level(&stem) => continue,
                (None, Some(map)) => map.group,
                (None, None) => Group::Other,
            };
            let there = map.is_some_and(|m| m.kind.is_some());
            let wrong = map.is_some_and(|m| !m.errors.is_empty() || m.refused > 0);
            let done = now.as_ref().is_some_and(|n| n.done.contains(&stem));
            let state = match (s.kind, store) {
                (Kind::Halo2Vista, _) if matches!(install, "installed" | "stale") => LevelState::InGame,
                (Kind::Halo2Vista, _) => LevelState::Waits,
                (_, None) => LevelState::Opens,
                _ if now.as_ref().is_some_and(|n| n.now.as_ref() == Some(&stem)) => LevelState::Now,
                _ if there && install == "stale" && !done && !map.is_some_and(|m| m.current) => LevelState::Older,
                _ if there => LevelState::Opens,
                _ if map.is_some_and(|m| m.deleted.is_some()) => LevelState::Deleted { held: map.and_then(|m| m.deleted) == Some(true) },
                (_, Some(g)) if alone.contains(&alone_key(g, &stem)) => LevelState::Alone,
                _ if wrong && (now.is_none() || done) => LevelState::Failed,
                _ => LevelState::Waits,
            };
            row.levels.push(Level {
                stem,
                file: file.clone(),
                title: self.level_name(s.kind, &s.path, file).0,
                group,
                state,
                why: (state == LevelState::Failed).then(|| failure(map.map_or(&[][..], |m| m.errors.as_slice()), row.disc)),
                lacks: map.filter(|_| s.kind == Kind::Halo1Ce && state == LevelState::Failed).map_or_else(Vec::new, |m| lacks(&m.errors)),
                left_out: map.filter(|m| m.deleted.is_none()).map_or(0, MapRow::gaps),
            });
        }
        sort_levels(&mut row.levels);
        let last = self.content_last_install().filter(|(of, _)| *of == id).and_then(|(_, r)| r.as_ref().err());
        row.state = match (now, self.games_before(&id)) {
            (Some(far), _) => State::Converting(far.share),
            (_, Some(before)) => State::Next(before),
            // Halo 2 opens as it is: the files made of it for the game are
            // no business of this list unless making them went wrong.
            _ if s.kind.game() == Game::Halo2 && s.kind != Kind::Halo2Vista => last.map_or(State::Ready, |why| State::Stopped(why.clone())),
            _ => state_of(&row, install, last.map(String::as_str)),
        };
        row
    }

    /// The game `id` waits for, while it does.
    fn games_before(&self, id: &str) -> Option<String> {
        let at = self.games.queue.iter().position(|w| w.id == id)?;
        let before = match at.checked_sub(1) {
            Some(n) => self.games.queue[n].id.clone(),
            None => self.games_far()?.source,
        };
        Some(self.content_source(&before).map_or(before, |s| source_words(&s).to_owned()))
    }

    /// The disc and the files that are open and in no place.
    fn opened_rows(&self) -> Vec<Row> {
        let listed = |path: &Path| self.content().is_some_and(|f| f.scan.sources.iter().any(|s| s.path == path));
        let mut rows = Vec::new();
        let halo2 = self.source().map(|s| (Game::Halo2, "Halo 2", s.path().to_owned(), self.halo2_map_entries()));
        let halo1 = self.halo1_source().map(|s| (Game::Halo1, "Halo", s.path().to_owned(), self.halo1_map_entries()));
        for (game, name, path, maps) in [halo2, halo1].into_iter().flatten().filter(|(_, _, path, _)| !listed(path)) {
            let mut row = Row::new(format!("opened:{}", path.display()), Some(game), name, &path, State::Ready);
            row.disc = path.is_file() && path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("map"));
            row.files = maps.len();
            row.bytes = if path.is_file() { std::fs::metadata(&path).map_or(0, |m| m.len()) } else { 0 };
            for m in maps {
                let group = match super::level_catalog::mode_of_group(m.group) {
                    Mode::Campaign => Group::Campaign,
                    Mode::Multiplayer => Group::Multiplayer,
                    Mode::Shared => continue,
                };
                row.levels.push(Level::new(m.stem, &m.label, group, LevelState::Opens));
            }
            sort_levels(&mut row.levels);
            rows.push(row);
        }
        rows
    }

    /// The converted levels no disc here has: those of a disc that is not
    /// where it was, or a row of their own.
    fn kept_rows(&self, stores: &[(StoreGame, Vec<MapRow>)], rows: &mut Vec<Row>) {
        let evolved = campaign_evolved_import::game();
        for (game, maps) in stores.iter().filter(|(g, _)| *g != evolved) {
            let claimed: BTreeSet<String> = rows.iter().filter(|r| r.store == Some(*game)).flat_map(|r| &r.levels).map(|l| l.stem.to_lowercase()).collect();
            let mut left: Vec<Level> = maps
                .iter()
                .filter(|m| (m.kind.is_some() || m.deleted == Some(true)) && m.group != Group::Other && !claimed.contains(&m.stem.to_lowercase()))
                .map(|m| match m.deleted {
                    Some(held) => Level::new(&m.stem, &m.title, m.group, LevelState::Deleted { held }),
                    None => Level { left_out: m.gaps(), ..Level::new(&m.stem, &m.title, m.group, LevelState::Opens) },
                })
                .collect();
            if left.is_empty() {
                continue;
            }
            sort_levels(&mut left);
            if let Some(gone) = rows.iter_mut().find(|r| r.state == State::Gone && r.store == Some(*game)) {
                gone.levels = left;
                continue;
            }
            let of = Game::ALL.into_iter().find(|g| store_game(*g) == Some(*game));
            let mut row = Row::new(format!("kept:{}", game.dir()), of, store_levels::label(*game), Path::new(""), State::Kept);
            row.place = "Converted before".to_owned();
            (row.store, row.levels, row.disc) = (Some(*game), left, true);
            rows.push(row);
        }
    }

    fn evolved_rows(&self, look: Option<&Found>, stores: &[(StoreGame, Vec<MapRow>)]) -> Vec<Row> {
        let game = Some(Game::CampaignEvolved);
        let name = Game::CampaignEvolved.label();
        let store = campaign_evolved_import::game();
        let brought = stores.iter().find(|(g, _)| *g == store).and_then(|(_, rows)| rows.iter().find(|m| m.stem == EVOLVED_LEVEL));
        let mut rows = Vec::new();
        for f in look.map_or(&[][..], |l| l.levels.as_slice()).iter().filter(|f| f.game == campaign_evolved_view::GAME) {
            let mut row = Row::new(format!("evolved:{}", f.path.display()), game, name, &f.path, State::Ready);
            (row.files, row.store) = (f.levels.len(), Some(store));
            let title = |stem: &str| evolved_title(stem).unwrap_or_else(|| stem.to_owned());
            row.levels = f.levels.iter().map(|l| Level::new(&l.stem, &title(&l.stem), Group::Campaign, LevelState::Opens)).collect();
            if let Some(m) = brought {
                let state = match m.state {
                    "converting" => LevelState::Now,
                    "failed" => LevelState::Failed,
                    _ if m.kind.is_some() => LevelState::Opens,
                    _ => LevelState::Waits,
                };
                let why = (state == LevelState::Failed).then(|| failure(&m.errors, false));
                // The same level is there twice: as it is in the game, and
                // as it is brought in.
                let title = format!("{} as a grey box", m.title);
                row.levels.insert(0, Level { why, left_out: m.gaps(), ..Level::new(&m.stem, &title, m.group, state) });
                row.state = match state {
                    LevelState::Now => State::Converting(self.imports_share().and_then(|s| s.trim_end_matches('%').parse().ok())),
                    LevelState::Failed => State::Failed,
                    _ => State::Ready,
                };
            }
            rows.push(row);
        }
        if rows.is_empty() && !self.games.list.now().places.iter().any(|p| p.kinds.iter().any(|k| k == campaign_evolved_view::GAME)) {
            let mut row = Row::new(ADD_EVOLVED.to_owned(), game, name, Path::new(""), State::Missing);
            row.place = "Not added".to_owned();
            rows.push(row);
        }
        rows
    }

    /// The row that is picked: until one is, the first of `rows` that needs
    /// somebody, else the first.
    pub fn games_picked<'a>(&self, rows: &'a [Row]) -> Option<&'a Row> {
        let first = || rows.iter().find(|r| r.needs()).or_else(|| rows.iter().find(|r| r.state != State::Missing));
        match &self.games.pick {
            Pick::First => first(),
            Pick::Row(id) => rows.iter().find(|r| r.id == *id).or_else(first),
            Pick::Store(game) => rows.iter().find(|r| r.store == Some(*game) && r.ready()).or_else(|| rows.iter().find(|r| r.store == Some(*game))).or_else(first),
        }
    }

    /// Pick the row `id`, with none of its levels picked.
    pub fn games_pick(&mut self, id: &str) {
        let rows = self.games_rows();
        if self.games_picked(&rows).is_some_and(|r| r.id == id) {
            self.games.pick = Pick::Row(id.to_owned());
            return;
        }
        self.games.pick = Pick::Row(id.to_owned());
        (self.imports.picked, self.imports.log) = (None, None);
        if let Some(at) = rows.iter().find(|r| r.id == id).and_then(|r| r.store).and_then(|g| StoreGame::all().iter().position(|x| *x == g)) {
            self.imports.tab = at;
        }
    }

    /// Pick the first row whose levels are of `game`'s store.
    pub(super) fn games_pick_store(&mut self, game: StoreGame) {
        self.games.pick = Pick::Store(game);
    }

    /// Show the page with the source `id` picked.
    pub fn games_show(&mut self, id: &str) {
        self.open_link_page(LinkPage::Games);
        (self.imports.query, self.imports.show) = (String::new(), Show::All);
        self.games_pick(id);
    }

    fn games_changed(&mut self) {
        self.games.rev += 1;
        let places = self.games.places();
        self.set_content_places(places);
    }

    fn games_keep(&mut self, change: impl FnOnce(&mut List)) {
        if let Err(why) = self.games.list.change(change) {
            self.error(format!("The list of games could not be kept: {why}"));
        }
    }

    /// Add the disc, the folder or the file of maps at `path`. What is there
    /// is looked at, and one that holds no game does not stay.
    pub fn games_add(&mut self, path: &Path) {
        let place = place_of(path);
        self.games.said = None;
        if !place.exists() {
            self.games.said = Some(Said::NoGame(place, "There is nothing there".to_owned()));
            return;
        }
        let listed = self.content().and_then(|f| f.scan.sources.iter().find(|s| s.path == place || (place.is_dir() && s.path.starts_with(&place)))).map(source_id);
        if let Some(id) = listed {
            // It is in the list already, and was looked for.
            return self.games_show(&id);
        }
        self.games_take_in(vec![place], &[]);
    }

    /// Put `places` on the list. What somebody `left` in a folder that is
    /// listed whole is taken off it.
    fn games_take_in(&mut self, places: Vec<PathBuf>, left: &[PathBuf]) {
        self.games.said = None;
        self.games.adding.extend(places.iter().cloned());
        self.games_keep(|list| {
            list.away.retain(|a| !places.iter().any(|p| a.starts_with(p)));
            list.away.extend(left.iter().filter(|l| places.iter().any(|p| l.starts_with(p))).cloned());
            for path in places {
                if !list.places.iter().any(|p| p.path == path) {
                    list.places.push(Place { path, kinds: Vec::new() });
                }
            }
        });
        self.games_changed();
    }

    /// A folder of games was opened: it is listed from now on, as one that
    /// was added is.
    pub(super) fn games_folder(&mut self, folder: &Path) {
        let Some(own) = self.content_folder() else { return self.set_content_folder(folder.to_owned()) };
        let listed = folder.parent() == Some(own.as_path()) || folder == own;
        if listed || self.games.list.now().places.iter().any(|p| folder.starts_with(&p.path)) {
            return self.content_rescan();
        }
        let path = folder.to_owned();
        self.games_keep(|list| list.places.push(Place { path, kinds: Vec::new() }));
        self.games_changed();
    }

    /// The disc that is at `path` now is the one that was at `was`.
    pub fn games_moved(&mut self, was: &Path, path: &Path) {
        let was = was.to_owned();
        self.games_keep(|list| list.places.retain(|p| p.path != was));
        self.games_add(path);
    }

    /// A look at the places has landed: say what there was in the one that
    /// was added, and keep what each is.
    pub(super) fn games_looked(&mut self) {
        let Some(look) = self.content_look().filter(|l| l.places == self.games.places()) else { return };
        let kinds = |place: &Path| -> Vec<String> {
            let sources = look.scan.sources.iter().filter(|s| s.path.starts_with(place)).map(|s| s.kind.slug());
            let evolved = look.levels.iter().filter(|f| f.game == campaign_evolved_view::GAME && f.path.starts_with(place)).map(|f| f.game);
            sources.chain(evolved).collect::<BTreeSet<_>>().into_iter().map(str::to_owned).collect()
        };
        let now: Vec<(PathBuf, Vec<String>)> = look.places.added.iter().filter(|p| !look.gone.contains(p)).map(|p| (p.clone(), kinds(p))).collect();
        let list = self.games.list.now();
        if list.places.iter().any(|p| now.iter().any(|(path, kinds)| *path == p.path && *kinds != p.kinds && !kinds.is_empty())) {
            self.games_keep(|list| {
                for p in &mut list.places {
                    if let Some((_, kinds)) = now.iter().find(|(path, kinds)| *path == p.path && !kinds.is_empty()) {
                        p.kinds = kinds.clone();
                    }
                }
            });
        }
        let added = std::mem::take(&mut self.games.adding);
        let id = |place: &Path| {
            let source = look.scan.sources.iter().find(|s| s.path.starts_with(place)).map(source_id);
            let evolved = look.levels.iter().find(|f| f.game == campaign_evolved_view::GAME && f.path.starts_with(place));
            source.or_else(|| evolved.map(|f| format!("evolved:{}", f.path.display())))
        };
        if let Some(id) = added.iter().find_map(|place| id(place)) {
            self.games.pick = Pick::Row(id);
            (self.imports.picked, self.imports.log) = (None, None);
        }
        // Those that hold no game go again, and the first says why.
        let none: Vec<PathBuf> = added.into_iter().filter(|place| id(place).is_none()).collect();
        let Some(place) = none.first().cloned() else { return };
        let why = look.scan.unknown.iter().find(|u| u.path.starts_with(&place)).map_or_else(
            || if place.is_dir() { "There are no discs and no .map files in it".to_owned() } else { "There are no levels on it".to_owned() },
            |u| u.reason.clone(),
        );
        self.games_keep(|list| list.places.retain(|p| !none.contains(&p.path)));
        self.games.said = Some(Said::NoGame(place, why));
        self.games_changed();
    }

    /// A cancelled look leaves no unlisted disc in the saved list.
    pub(super) fn cancel_games_add(&mut self) {
        let left = std::mem::take(&mut self.games.adding);
        if !left.is_empty() {
            self.games_keep(|list| list.places.retain(|p| !left.contains(&p.path)));
            self.games.rev += 1;
        }
    }

    /// Something that was added is being looked at.
    pub fn games_notice(&self) -> Option<&Said> {
        self.games.tour.as_ref().and_then(|tour| tour.notice.as_ref()).or(self.games.said.as_ref())
    }

    pub fn games_adding(&self) -> Option<&Path> {
        self.games.adding.first().map(PathBuf::as_path)
    }

    /// Why the row can't be taken off the list, if it can't.
    pub fn games_stays(&self, row: &Row) -> Option<&'static str> {
        match row.state {
            State::Converting(_) => Some("Cancel its conversion before taking it off the list"),
            State::Kept => Some("Its levels are all there is of it, and they stay"),
            State::Missing => Some("It was never added"),
            _ if row.id.starts_with("opened:") => Some("It is only open. It goes when something else is opened"),
            _ => None,
        }
    }

    /// Take a row off the list. Its disc, the levels that were converted
    /// from it and every package stay.
    pub fn games_take_off(&mut self, id: &str) -> Result<(), String> {
        let rows = self.games_rows();
        let row = rows.iter().find(|r| r.id == id).ok_or_else(|| format!("no game {id} in the list"))?;
        if let Some(why) = self.games_stays(row) {
            return Err(why.to_owned());
        }
        let (path, gone) = (row.path.clone(), row.state == State::Gone);
        self.games.queue.retain(|w| w.id != id);
        self.games_keep(|list| {
            list.places.retain(|p| p.path != path);
            if !gone {
                list.away.insert(path);
            }
        });
        self.games.pick = Pick::First;
        (self.imports.picked, self.imports.log) = (None, None);
        self.games_changed();
        Ok(())
    }

    /// Put back every disc and folder that was taken off.
    pub fn games_put_back(&mut self) {
        self.games_keep(|list| list.away.clear());
        self.games_changed();
    }

    /// How many were taken off the list and are not looked for.
    pub fn games_taken_off(&self) -> usize {
        self.games.list.now().away.len()
    }

    /// What is left to do of `source`: what was never converted and what
    /// an older ick converted. With none of that, the levels that failed,
    /// and with none of those, all of it again. The levels are named, or a
    /// conversion of one disc or folder would do another's of the same game as well.
    fn games_rest(&mut self, source: &Source) -> What {
        if !by_level(source.kind) {
            return if self.content_state(source) == "installed" { What::all() } else { What::rest() };
        }
        let id = source_id(source);
        let rows = self.games_rows();
        let Some(row) = rows.iter().find(|r| r.id == id) else { return What::rest() };
        let of = |some: &[LevelState]| What::levels(row.levels.iter().filter(|l| some.contains(&l.state)).map(|l| l.stem.clone()));
        let left = of(&[LevelState::Waits, LevelState::Older]);
        if !left.levels.is_empty() {
            let others = rows.iter().any(|r| r.id != id && r.store == row.store && r.levels.iter().any(|l| matches!(l.state, LevelState::Waits | LevelState::Older)));
            return if others { left } else { What::rest() };
        }
        let whole = if self.content_state(source) == "installed" { What::all() } else { What::rest() };
        // What was deleted is asked for when there is nothing else to.
        let deleted = if row.open() == 0 { of(&[LevelState::Deleted { held: true }, LevelState::Deleted { held: false }]) } else { What::rest() };
        [of(&[LevelState::Failed]), of(&[LevelState::Alone]), deleted].into_iter().find(|w| !w.levels.is_empty()).unwrap_or(whole)
    }

    /// Convert `what` of the source `id`, now or when the one that runs is
    /// done. Every other game is built on Halo 2's own files, which are
    /// made first the first time.
    pub fn games_convert(&mut self, id: &str, what: What) -> Result<(), String> {
        let source = self.content_source(id)?;
        let id = source_id(&source);
        let Some(what) = self.games_have_back(&source, what)? else { return Ok(()) };
        if let Some(waits) = self.games.queue.iter_mut().find(|w| w.id == id) {
            // One more level of a game that waits is converted with it.
            if what != What::rest() {
                waits.what = std::mem::take(&mut waits.what).and(what);
            }
            return Ok(());
        }
        let runs = self.content_progress().filter(|p| p.finished.is_none() && p.source == id);
        if runs.is_some_and(|p| what.levels.iter().all(|l| p.todo.iter().any(|(t, _)| t == l))) {
            return Ok(());
        }
        let what = if what == What::rest() { self.games_rest(&source) } else { what };
        let Some(what) = self.games_have_back(&source, what)? else { return Ok(()) };
        let mut after = None;
        if source.kind != Kind::Halo2Xbox {
            let look = self.content().ok_or("the games have not been looked at yet")?;
            let halo2 = look.scan.sources.iter().find(|s| s.kind == Kind::Halo2Xbox);
            let halo2 = halo2.ok_or("It is built on Halo 2's own files. Add your Halo 2 disc first")?.clone();
            if self.content_state(&halo2) != "installed" {
                let base = source_id(&halo2);
                if self.content_state(&halo2) != "installing" && !self.games.queue.iter().any(|w| w.id == base) {
                    self.games.queue.push(Waiting { id: base.clone(), what: What::rest(), after: None });
                }
                after = Some(base);
            }
        }
        self.games.said = None;
        self.games.queue.push(Waiting { id, what, after });
        self.games.rev += 1;
        self.games_next();
        Ok(())
    }

    /// Cancel the current conversion, or remove this source from the queue.
    pub(crate) fn games_cancel_conversion(&mut self, id: &str) -> Result<(), String> {
        if let Some(p) = self.content_progress().filter(|p| p.source == id && p.finished.is_none()) {
            return self.jobs.stop(p.job);
        }
        let queued = self.games.queue.len();
        self.games.queue.retain(|w| w.id != id && w.after.as_deref() != Some(id));
        if self.games.queue.len() != queued {
            self.games.rev += 1;
        }
        Ok(())
    }

    /// Those levels of `what` that were deleted and are still there are put
    /// back, which is no work. What is left to convert, if anything is.
    fn games_have_back(&mut self, source: &Source, mut what: What) -> Result<Option<What>, String> {
        let Some(game) = store_game(source.kind.game()).filter(|_| !what.levels.is_empty()) else { return Ok(Some(what)) };
        let id = source_id(source);
        let rows = self.games_rows();
        let held = rows.iter().find(|r| r.id == id).into_iter().flat_map(Row::held);
        let back: Vec<String> = held.map(|l| l.stem.clone()).filter(|l| what.levels.contains(l)).collect();
        if back.is_empty() {
            return Ok(Some(what));
        }
        self.games_undelete(game, &back)?;
        if !what.again {
            what.levels.retain(|l| !back.contains(l));
        }
        Ok(Some(what).filter(|w| !w.levels.is_empty()))
    }

    /// The games whose conversion waits.
    pub(super) fn games_waiting(&self) -> impl Iterator<Item = &str> {
        self.games.queue.iter().map(|w| w.id.as_str())
    }

    /// What the rows are made from has changed.
    pub(super) fn games_moved_on(&mut self) {
        self.games.rev += 1;
    }

    /// Start the first conversion that waits, once nothing runs and there
    /// is room for it.
    pub(super) fn games_next(&mut self) {
        while !self.games.queue.is_empty() && self.content_progress().is_none() && !self.games_moving() && !self.games_room_first() {
            let next = self.games.queue.remove(0);
            self.games.rev += 1;
            if let Err(why) = self.content_install_with(&next.id, &next.what) {
                // One that turns out to be done already is no news.
                if self.content_source(&next.id).is_ok_and(|s| self.content_state(&s) != "installed") {
                    self.games.said = Some(Said::Refused(why));
                }
            }
        }
    }

    /// The conversion of `id` has ended.
    pub(super) fn games_converted(&mut self, id: &str, worked: bool) {
        self.games.rev += 1;
        if !worked {
            // What is built on it would only fail as well.
            self.games.queue.retain(|w| w.after.as_deref() != Some(id));
        }
    }

    /// Leave a level that failed alone, or `back` in the count.
    pub fn games_leave_alone(&mut self, game: StoreGame, stem: &str, back: bool) {
        let key = alone_key(game, stem);
        self.games_keep(|list| {
            if back {
                list.alone.remove(&key)
            } else {
                list.alone.insert(key)
            };
        });
        self.games.rev += 1;
    }

    /// What opens the level `stem` of `row`, if anything does.
    pub fn games_open(&self, row: &Row, stem: &str) -> Option<Action> {
        let level = row.level(stem)?;
        let map = level.stem.clone();
        if row.id.starts_with("opened:") {
            return Some(if row.game == Some(Game::Halo1) { Action::SelectHalo1Map(map) } else { Action::SelectMap(map) });
        }
        if let Some(game) = row.store.filter(|_| level.state.opens() && !(row.game == Some(Game::CampaignEvolved) && map != EVOLVED_LEVEL)) {
            return Some(Action::OpenStoreLevel { game, map });
        }
        if row.game == Some(Game::CampaignEvolved) {
            return (map != EVOLVED_LEVEL).then(|| Action::SelectEvolvedMap { path: row.path.clone(), map });
        }
        // Halo's own levels can be looked at on the disc before they are
        // converted.
        let kind = row.kind.filter(|k| opens(*k).is_ok() && store_levels::store_game(*k).is_none() && row.state != State::Gone)?;
        Some(Action::OpenContent { kind, path: row.path.clone(), map: level.file.clone() })
    }

    /// The level of `row` to open when none is picked: the one opened last,
    /// else the first that opens.
    pub fn games_first(&mut self, row: &Row) -> Option<String> {
        let recent = self.recent_levels();
        let named = |l: &&Level| {
            let own = row.store.map_or_else(|| l.stem.clone(), |g| g.map_name(&l.stem));
            recent.iter().position(|r| r.with.to_json_pub()["map"].as_str().is_some_and(|m| m.eq_ignore_ascii_case(&own) || m.eq_ignore_ascii_case(&l.stem)))
        };
        let there = || row.levels.iter().filter(|l| l.state.opens());
        there().filter(|l| named(l).is_some()).min_by_key(|l| named(l)).or_else(|| there().next()).map(|l| l.stem.clone())
    }

    /// What the conversion left out of the levels `stems` of `game`, by
    /// reason.
    pub fn games_left_out(&mut self, game: StoreGame, stems: &[String]) -> Arc<[Reason]> {
        if let Some(tour) = &self.games.tour {
            return if game == StoreGame::Halo3 && stems.iter().any(|stem| stem == "chill") {
                tour.narrows.clone()
            } else {
                Arc::from([])
            };
        }
        let read = self.imports_read(false);
        if let Some((of, g, s, out)) = &self.games.left_out
            && Arc::ptr_eq(of, &read)
            && *g == game
            && s == stems
        {
            return out.clone();
        }
        let store = read.iter().find(|r| r.game == Some(game));
        let lines = |all: &'static str| stems.iter().filter_map(move |s| store.and_then(|r| if all == "errors" { r.errors.get(s) } else { r.losses.get(s) })).flatten();
        let out: Arc<[Reason]> = reasons(lines("errors"), lines("losses")).into();
        self.games.left_out = Some((read, game, stems.to_vec(), out.clone()));
        out
    }

    /// `games.list`: the rows, which is picked, and what is under way.
    pub fn games_json(&mut self) -> Value {
        let rows = self.games_rows();
        let found = self.games.found.as_ref().map(|f| {
            let held = f.held.iter().map(|h| json!({ "path": h.path, "name": h.name, "says": h.says(), "listed": h.listed, "off": h.off() }));
            json!({ "folder": f.folder, "held": held.collect::<Vec<_>>() })
        });
        json!({
            "games": rows.iter().map(Row::json).collect::<Vec<_>>(),
            "picked": self.games_picked(&rows).map(|r| &r.id),
            "adding": self.games_adding(),
            "looking": self.games_looking(),
            "found": found,
            "copying": self.games_copying(),
            "making_room": self.games_freeing(),
            "kept": self.games_keep_json(),
            "waiting": self.games.queue.iter().map(|w| &w.id).collect::<Vec<_>>(),
            "time_left": self.games_time_left(),
            "taken_off": self.games.list.now().away,
            "said": self.games.said.as_ref().map(|s| match s {
                Said::NoGame(path, why) => format!("{}: {why}", path.display()),
                Said::Refused(why) | Said::NotCopied(why) => why.clone(),
            }),
        })
    }
}

/// The name the store of `source`'s game gives a map file.
fn stem_of(source: Option<&Source>) -> impl Fn(&str) -> String + use<> {
    let game = source.and_then(|s| store_game(s.kind.game()));
    move |map| game.map_or_else(|| map.to_owned(), |g| stem_in(g, map))
}

fn alone_key(game: StoreGame, stem: &str) -> String {
    format!("{}/{}", game.dir(), stem.to_lowercase())
}

/// The campaign in the order it is played, then the rest by name.
fn sort_levels(levels: &mut [Level]) {
    levels.sort_by(|a, b| {
        let key = |l: &Level| (l.group, if l.group == Group::Campaign { l.stem.to_lowercase() } else { l.title.to_lowercase() });
        key(a).cmp(&key(b))
    });
}

#[cfg(test)]
#[path = "games_tests.rs"]
pub(crate) mod tests;
