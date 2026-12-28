//! What a running game says is wrong, as a person reads it
//! (docs/tools/game-errors/game-errors.md): a log line or a stopped script
//! becomes a [`Said`], and [`Reports`] keeps the same complaint as one line
//! with a count.
//!
//! The crate reads words only. It knows no level, so a tag the game gives as
//! an id stays an id ([`Subject::Tag`]) and a position is what the caller
//! found ([`Report::position`]).

mod log;
mod reports;
mod script;

pub use log::{heard, tag_ids};
pub use reports::{FADES, GONE, Now, Reports, strength};
pub use script::{Stop, stopped};

/// How bad it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Something is missing and the level carries on.
    Warning,
    /// Something did not happen.
    Error,
}

/// What a complaint is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A script the game stopped.
    Script,
    /// Characters, squads and how they are told to act.
    People,
    /// A model or what it wears.
    Model,
    /// A picture, a mark on a wall or a sky.
    Picture,
    /// An effect, a light or particles.
    Effect,
    /// The level's own structure and its light.
    Structure,
    /// The game ran out of room for something.
    Room,
    /// The program is not finished here. Nothing in the level puts it right.
    Program,
}

impl Kind {
    pub const ALL: [Kind; 8] =
        [Kind::Script, Kind::People, Kind::Model, Kind::Picture, Kind::Effect, Kind::Structure, Kind::Room, Kind::Program];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Script => "script",
            Kind::People => "people",
            Kind::Model => "model",
            Kind::Picture => "picture",
            Kind::Effect => "effect",
            Kind::Structure => "structure",
            Kind::Room => "room",
            Kind::Program => "program",
        }
    }

    /// Whether whoever makes the level can put it right.
    pub fn of_level(self) -> bool {
        self != Kind::Program
    }
}

/// What the game named.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Subject {
    /// Nothing: it is about the level as a whole.
    Level,
    /// A tag, by the id the running game has for it.
    Tag(u32),
    /// A script, by its name.
    Script(String),
    /// A name in the game's own words: a model, a squad.
    Name(String),
}

/// Where a script stopped.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct At {
    /// The script whose text it is in. A script that calls another can stop
    /// in the other's.
    pub within: String,
    /// The atom of its body, as the game counts them.
    pub token: u32,
    /// Its line in the text the game writes, the first being 1.
    pub line: u32,
}

/// One complaint, before it is joined to the ones like it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub level: Level,
    pub kind: Kind,
    pub subject: Subject,
    /// What is wrong, to follow the subject's name: `has no material`.
    pub said: String,
    /// The same as a sentence of its own: `It has no material`.
    pub sentence: String,
    /// The field of the subject's tag it is about.
    pub field: Option<&'static str>,
    pub at: Option<At>,
    /// The game's own words.
    pub raw: String,
}

/// The same complaint, however often it was said.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// Its own number while the level runs.
    pub id: u64,
    pub level: Level,
    pub kind: Kind,
    pub subject: Subject,
    pub said: String,
    pub sentence: String,
    pub field: Option<&'static str>,
    pub at: Option<At>,
    /// Where in the level its subject is, when that is known.
    pub position: Option<[f32; 3]>,
    /// How often it was read. The game logs most complaints once, so one can
    /// be more.
    pub times: u32,
    /// Seconds into the level when it was first and last read. None when the
    /// game did not say how long the level has run.
    pub first: Option<f32>,
    pub last: Option<f32>,
    /// The game's own words, the first time.
    pub raw: String,
    /// When it was first and last read, on the reader's own clock.
    pub came: f64,
    pub heard: f64,
}

impl Report {
    /// How long the level had run when it was first read: `0:42`.
    pub fn first_words(&self) -> String {
        self.first.map(clock).unwrap_or_default()
    }
}

/// Seconds as `0:42`.
pub fn clock(seconds: f32) -> String {
    let whole = seconds.max(0.0) as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}
