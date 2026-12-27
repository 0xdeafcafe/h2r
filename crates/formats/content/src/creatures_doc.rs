//! A level's flocks (docs/tools/scenario-edit/creatures-document.md): the
//! birds, fish and herds the game makes come and go, how each steers, and
//! the creatures document that keeps them in a package. A `creatures` item
//! names one, `levels/<map>.creatures.toml`.
//!
//! ```toml
//! version = 1
//! map = "example"
//! scenario = 'scnr:scenarios\test\example'
//!
//! [[flock]]
//! name = "gulls"
//! creature = 'crea:objects\test\gull'
//! bsp = 0
//! area = 2
//! count = [4, 9]
//! from = [
//!   [1.5, 2.0, 0.25, 0.0, 0.0, 1.0, 1.0],
//! ]
//! numbers = { rate = 1.0, forward = 0.5, throttle = 0.75, max_throttle = 1.0 }
//! ```
//!
//! The document holds every flock of the level, the map's own as well: the
//! build puts them in place of the scenario's block. A flock is one element
//! of it ([`FLOCKS`]), and [`NUMBERS`] is what its numbers do.
use std::fmt::Write as _;

use serde::Deserialize;

/// The version this build writes, and the newest it reads.
pub const VERSION: u32 = 1;
/// What a creatures document's file name ends in.
pub const SUFFIX: &str = ".creatures.toml";
/// How a creature's tag starts.
pub const CREATURE: &str = "crea:";
/// The most flocks the game runs at once, and so the most one structure
/// takes (E `0x2930c0`: a pool of ten).
pub const MOST: usize = 10;
/// The most sources or sinks one flock takes here. The game has no limit
/// that was found; the disc's longest list has ten.
pub const MOST_ENDS: usize = 64;
/// The most creatures one flock takes here. The disc's largest has sixty.
pub const MOST_CREATURES: i16 = 128;

/// The scenario's flocks block, and one element of it.
pub const FLOCKS: u32 = 0x350;
pub const FLOCK: usize = 0x84;
/// An element of a flock's sources, and of its sinks.
pub const SOURCE: usize = 0x1c;
pub const SINK: usize = 0x10;

/// Where the fields that are no number of [`NUMBERS`] are in a flock.
pub mod at {
    pub const BSP: usize = 0x00;
    pub const AREA: usize = 0x04;
    pub const FLAGS: usize = 0x06;
    pub const SOURCES: usize = 0x0c;
    pub const SINKS: usize = 0x14;
    pub const CREATURE: usize = 0x28;
    pub const LEAST: usize = 0x30;
    pub const COUNT: usize = 0x32;
    pub const NAME: usize = 0x80;
}

/// Where a package keeps the document of `map`.
pub fn file(map: &str) -> String {
    format!("levels/{}{SUFFIX}", map.to_ascii_lowercase())
}

/// A number of a flock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum N {
    Rate,
    SizeLow,
    SizeHigh,
    Margin,
    Sees,
    Angle,
    Forward,
    Middle,
    MiddleNear,
    MiddleFar,
    Align,
    Apart,
    ApartWithin,
    Wander,
    WanderLow,
    WanderHigh,
    Level,
    Danger,
    DangerWithin,
    Sink,
    Throttle,
    MaxThrottle,
    TurnsOver,
}

/// How many numbers a flock has.
pub const COUNT: usize = 23;

/// What one number is.
#[derive(Clone, Copy, Debug)]
pub struct Number {
    pub of: N,
    /// What the document and the calls name it.
    pub id: &'static str,
    /// Where it is in the element.
    pub at: usize,
    pub name: &'static str,
    /// What it does, as the game's flock step was read (E `0x294380`,
    /// `0x293130`).
    pub does: &'static str,
    pub unit: &'static str,
    /// The least and the most a hand is offered. The game takes any.
    pub ends: [f32; 2],
}

const fn number(of: N, id: &'static str, at: usize, name: &'static str, does: &'static str, unit: &'static str, ends: [f32; 2]) -> Number {
    Number {
        of,
        id,
        at,
        name,
        does,
        unit,
        ends,
    }
}

/// Every number, in [`N`]'s order.
#[rustfmt::skip]
pub const NUMBERS: [Number; COUNT] = [
    number(N::Rate, "rate", 0x1c, "A second", "How many come each second until the flock is full. 0 counts as 1", "", [0.0, 20.0]),
    number(N::SizeLow, "size_low", 0x20, "Smallest", "The least size one comes in. With 0 here or in Largest, all are the creature's own size", "x", [0.0, 5.0]),
    number(N::SizeHigh, "size_high", 0x24, "Largest", "The greatest size one comes in", "x", [0.0, 5.0]),
    number(N::Margin, "margin", 0x08, "Turns back within", "How far from the edge of the area they start to turn back. 0 counts as 1", "units", [0.0, 10.0]),
    number(N::Sees, "sees", 0x34, "Sees as far as", "How far one looks for the others. Those nearer are its neighbours", "units", [0.0, 20.0]),
    number(N::Angle, "angle", 0x50, "Sees to the side", "How far to each side of straight ahead one sees the others", "degrees", [0.0, 180.0]),
    number(N::Forward, "forward", 0x3c, "Strength", "How much one keeps to the way it goes", "", [0.0, 3.0]),
    number(N::Middle, "middle", 0x5c, "Strength", "How much one makes for the middle of its neighbours", "", [0.0, 3.0]),
    number(N::MiddleNear, "middle_near", 0x60, "Not within", "Nearer the middle than this, one is close enough", "units", [0.0, 20.0]),
    number(N::MiddleFar, "middle_far", 0x64, "Fully from", "This far from the middle, one makes for it with all the strength", "units", [0.0, 40.0]),
    number(N::Align, "align", 0x40, "Strength", "How much one turns the way its neighbours go. The near ones count most", "", [0.0, 3.0]),
    number(N::Apart, "apart", 0x44, "Strength", "How much one turns away from a neighbour that is too near", "", [0.0, 3.0]),
    number(N::ApartWithin, "apart_within", 0x38, "Too near is", "A neighbour nearer than this is too near", "units", [0.0, 20.0]),
    number(N::Wander, "wander", 0x74, "Strength", "How much one drifts off its way for no reason", "", [0.0, 3.0]),
    number(N::WanderLow, "wander_low", 0x78, "Changes after", "The least time before the drift goes another way", "s", [0.0, 20.0]),
    number(N::WanderHigh, "wander_high", 0x7c, "At the latest", "The most time before the drift goes another way", "s", [0.0, 20.0]),
    number(N::Level, "level", 0x48, "Strength", "How much one that flies goes back to level", "", [0.0, 3.0]),
    number(N::Danger, "danger", 0x70, "Strength", "How much one turns away from a player or a loud noise, and how fast it goes", "", [0.0, 3.0]),
    number(N::DangerWithin, "danger_within", 0x6c, "Within", "A player nearer than this frightens it fully, and at twice this no longer. 0 counts as 3", "units", [0.0, 20.0]),
    number(N::Sink, "sink", 0x4c, "Strength", "How much one makes for the end it was given when it came", "", [0.0, 3.0]),
    number(N::Throttle, "throttle", 0x54, "At ease", "The part of the creature's speed it goes at", "", [0.0, 1.0]),
    number(N::MaxThrottle, "max_throttle", 0x58, "In a hurry", "The part of its speed it goes at when it is left behind or frightened", "", [0.0, 1.0]),
    number(N::TurnsOver, "turns_over", 0x68, "Turns from", "How much must pull at one before it turns. Under it, it goes straight on", "", [0.0, 3.0]),
];

impl N {
    pub fn all() -> impl Iterator<Item = Self> {
        NUMBERS.iter().map(|n| n.of)
    }

    pub fn is(self) -> &'static Number {
        &NUMBERS[self as usize]
    }

    pub fn from_id(id: &str) -> Option<Self> {
        NUMBERS.iter().find(|n| n.id == id).map(|n| n.of)
    }
}

/// What makes a creature turn, or go at the speed it does. Each is a step
/// of the game's flock step, so a flock's behaviour is which of them it has
/// and how strong each is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Rule {
    Forward,
    Middle,
    Align,
    Apart,
    Wander,
    Level,
    Danger,
    Sink,
}

impl Rule {
    pub const ALL: [Self; 8] = [
        Self::Forward,
        Self::Middle,
        Self::Align,
        Self::Apart,
        Self::Wander,
        Self::Level,
        Self::Danger,
        Self::Sink,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Middle => "middle",
            Self::Align => "align",
            Self::Apart => "apart",
            Self::Wander => "wander",
            Self::Level => "level",
            Self::Danger => "danger",
            Self::Sink => "sink",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.id() == id)
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Forward => "Keep going",
            Self::Middle => "Stay together",
            Self::Align => "Go the same way",
            Self::Apart => "Keep apart",
            Self::Wander => "Wander",
            Self::Level => "Fly level",
            Self::Danger => "Flee",
            Self::Sink => "Go to an end",
        }
    }

    pub const fn does(self) -> &'static str {
        match self {
            Self::Forward => "It keeps to the way it goes",
            Self::Middle => "It makes for the middle of the others it sees",
            Self::Align => "It turns the way the others it sees go",
            Self::Apart => "It turns away from the ones too near it",
            Self::Wander => "It drifts off its way now and then",
            Self::Level => "It stops climbing and diving. Only what flies does this",
            Self::Danger => "It turns away from players and loud noises, and hurries",
            Self::Sink => "It makes for one of the flock's ends, and is gone when it is there",
        }
    }

    /// Its numbers, the strength first: a flock whose strength is 0 is
    /// without the rule.
    pub const fn numbers(self) -> &'static [N] {
        match self {
            Self::Forward => &[N::Forward],
            Self::Middle => &[N::Middle, N::MiddleNear, N::MiddleFar],
            Self::Align => &[N::Align],
            Self::Apart => &[N::Apart, N::ApartWithin],
            Self::Wander => &[N::Wander, N::WanderLow, N::WanderHigh],
            Self::Level => &[N::Level],
            Self::Danger => &[N::Danger, N::DangerWithin],
            Self::Sink => &[N::Sink],
        }
    }

    pub const fn strength(self) -> N {
        self.numbers()[0]
    }

    /// Whether it is about the others a creature sees.
    pub const fn of_others(self) -> bool {
        matches!(self, Self::Middle | Self::Align | Self::Apart)
    }
}

/// A way of going about, to start from. The numbers are this project's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manner {
    pub id: &'static str,
    pub name: &'static str,
    pub does: &'static str,
    pub count: [i16; 2],
    numbers: &'static [(N, f32)],
}

/// The ways there are, the first for a new flock of what flies.
pub const MANNERS: [Manner; 5] = [
    Manner {
        id: "birds",
        name: "Birds",
        does: "A loose flock that wheels about its area",
        count: [4, 8],
        numbers: &[
            (N::Rate, 2.0),
            (N::Margin, 2.0),
            (N::Sees, 4.0),
            (N::Angle, 2.0),
            (N::Forward, 0.5),
            (N::Middle, 0.6),
            (N::MiddleNear, 1.0),
            (N::MiddleFar, 6.0),
            (N::Align, 0.3),
            (N::Apart, 1.0),
            (N::ApartWithin, 1.5),
            (N::Wander, 0.2),
            (N::WanderLow, 1.0),
            (N::WanderHigh, 3.0),
            (N::Level, 0.1),
            (N::Throttle, 0.75),
            (N::MaxThrottle, 1.0),
        ],
    },
    Manner {
        id: "fish",
        name: "Fish",
        does: "A tight shoal that flees players",
        count: [12, 24],
        numbers: &[
            (N::Rate, 6.0),
            (N::Margin, 0.5),
            (N::Sees, 1.0),
            (N::Angle, 2.0),
            (N::Forward, 0.3),
            (N::Middle, 0.3),
            (N::MiddleNear, 0.3),
            (N::MiddleFar, 1.0),
            (N::Align, 0.4),
            (N::Apart, 0.6),
            (N::ApartWithin, 0.3),
            (N::Wander, 0.2),
            (N::WanderLow, 1.0),
            (N::WanderHigh, 3.0),
            (N::Level, 0.2),
            (N::Danger, 1.0),
            (N::DangerWithin, 2.0),
            (N::Throttle, 0.4),
            (N::MaxThrottle, 1.0),
        ],
    },
    Manner {
        id: "herd",
        name: "Herd",
        does: "Goes about on the ground together, slowly, and runs from players",
        count: [5, 10],
        numbers: &[
            (N::Rate, 2.0),
            (N::Margin, 2.0),
            (N::Sees, 6.0),
            (N::Angle, 2.4),
            (N::Forward, 0.8),
            (N::Middle, 0.5),
            (N::MiddleNear, 2.0),
            (N::MiddleFar, 8.0),
            (N::Align, 0.4),
            (N::Apart, 1.0),
            (N::ApartWithin, 1.5),
            (N::Wander, 0.3),
            (N::WanderLow, 3.0),
            (N::WanderHigh, 8.0),
            (N::Danger, 1.5),
            (N::DangerWithin, 4.0),
            (N::Throttle, 0.3),
            (N::MaxThrottle, 1.0),
            (N::TurnsOver, 0.1),
        ],
    },
    Manner {
        id: "swarm",
        name: "Swarm",
        does: "Darts about in a small cloud",
        count: [10, 20],
        numbers: &[
            (N::Rate, 5.0),
            (N::Margin, 0.25),
            (N::Sees, 0.5),
            (N::Angle, 2.4),
            (N::Forward, 0.25),
            (N::Middle, 1.0),
            (N::MiddleNear, 0.2),
            (N::MiddleFar, 0.6),
            (N::Align, 0.1),
            (N::Apart, 0.5),
            (N::ApartWithin, 0.1),
            (N::Wander, 0.8),
            (N::WanderLow, 0.3),
            (N::WanderHigh, 1.0),
            (N::Throttle, 0.4),
            (N::MaxThrottle, 0.7),
        ],
    },
    Manner {
        id: "passing",
        name: "Passing through",
        does: "Goes from where it comes in to an end, in a loose line",
        count: [3, 8],
        numbers: &[
            (N::Rate, 0.5),
            (N::Margin, 0.5),
            (N::Sees, 2.0),
            (N::Angle, 2.0),
            (N::Forward, 0.5),
            (N::Apart, 1.0),
            (N::ApartWithin, 1.0),
            (N::Wander, 0.2),
            (N::WanderLow, 1.0),
            (N::WanderHigh, 3.0),
            (N::Level, 0.1),
            (N::Sink, 0.6),
            (N::Throttle, 0.8),
            (N::MaxThrottle, 1.0),
        ],
    },
];

impl Manner {
    pub fn from_id(id: &str) -> Option<&'static Self> {
        MANNERS.iter().find(|m| m.id == id)
    }

    /// The number the manner gives `n`, 0 for one it says nothing of.
    pub fn number(&self, n: N) -> f32 {
        self.numbers.iter().find(|(of, _)| *of == n).map_or(0.0, |(_, v)| *v)
    }
}

/// The numbers of a flock, each at its [`N`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Numbers(pub [f32; COUNT]);

impl std::ops::Index<N> for Numbers {
    type Output = f32;
    fn index(&self, n: N) -> &f32 {
        &self.0[n as usize]
    }
}

impl std::ops::IndexMut<N> for Numbers {
    fn index_mut(&mut self, n: N) -> &mut f32 {
        &mut self.0[n as usize]
    }
}

/// Where creatures come in. The game takes a place in a cube of `radius`
/// about it (a creature that walks keeps `at`'s height) and starts it off
/// at `yaw`. It does not read `pitch`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Source {
    pub at: [f32; 3],
    /// Radians.
    pub yaw: f32,
    pub pitch: f32,
    pub radius: f32,
    /// How often this one is taken beside the others. All 0: each as often.
    pub weight: f32,
}

/// Where creatures go, and are gone within `radius` of (0 counts as 1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sink {
    pub at: [f32; 3],
    pub radius: f32,
}

/// One flock.
#[derive(Clone, Debug, PartialEq)]
pub struct Flock {
    /// What scripts call it (`flock_start`, `flock_stop`).
    pub name: String,
    /// The creature, `crea:<tag path>`. The game makes no flock with none.
    pub creature: String,
    /// The structure it is in: it runs while that one is loaded.
    pub bsp: i16,
    /// The trigger volume it stays in; -1 for none.
    pub area: i16,
    pub flags: u16,
    /// The least and the most there are. The game was only seen to read the
    /// most.
    pub count: [i16; 2],
    pub sources: Vec<Source>,
    pub sinks: Vec<Sink>,
    pub numbers: Numbers,
}

impl Default for Flock {
    fn default() -> Self {
        Self {
            name: String::new(),
            creature: String::new(),
            bsp: 0,
            area: -1,
            flags: 0,
            count: [0; 2],
            sources: Vec::new(),
            sinks: Vec::new(),
            numbers: Numbers::default(),
        }
    }
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn i16_at(b: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([b[at], b[at + 1]])
}

impl Source {
    pub fn numbers(&self) -> [f32; 7] {
        let [x, y, z] = self.at;
        [x, y, z, self.yaw, self.pitch, self.radius, self.weight]
    }

    fn of([x, y, z, yaw, pitch, radius, weight]: [f32; 7]) -> Self {
        Self {
            at: [x, y, z],
            yaw,
            pitch,
            radius,
            weight,
        }
    }

    /// One element of a flock's sources.
    ///
    /// # Panics
    /// With fewer bytes than [`SOURCE`].
    pub fn decode(raw: &[u8]) -> Self {
        Self::of(std::array::from_fn(|i| f32_at(raw, i * 4)))
    }
}

impl Sink {
    pub fn numbers(&self) -> [f32; 4] {
        let [x, y, z] = self.at;
        [x, y, z, self.radius]
    }

    fn of([x, y, z, radius]: [f32; 4]) -> Self {
        Self { at: [x, y, z], radius }
    }

    /// One element of a flock's sinks.
    ///
    /// # Panics
    /// With fewer bytes than [`SINK`].
    pub fn decode(raw: &[u8]) -> Self {
        Self::of(std::array::from_fn(|i| f32_at(raw, i * 4)))
    }
}

impl Flock {
    /// They are held inside the area's walls, not only turned back.
    pub const HELD: u16 = 1;
    /// None come until a script says `flock_start`.
    pub const WAITS: u16 = 2;

    pub fn is(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }

    pub fn set(&mut self, flag: u16, on: bool) {
        if on { self.flags |= flag } else { self.flags &= !flag }
    }

    /// Whether the flock's behaviour has `rule`.
    pub fn has(&self, rule: Rule) -> bool {
        self.numbers[rule.strength()] != 0.0
    }

    /// Give the behaviour `rule`, with the numbers of the first manner that
    /// has it where the flock has none, or take it away.
    pub fn rule(&mut self, rule: Rule, on: bool) {
        if !on {
            self.numbers[rule.strength()] = 0.0;
            return;
        }
        let like = MANNERS.iter().find(|m| m.number(rule.strength()) != 0.0);
        for n in rule.numbers() {
            if self.numbers[*n] == 0.0 {
                self.numbers[*n] = like.map_or(0.5, |m| m.number(*n));
            }
        }
        if rule.of_others() && self.numbers[N::Sees] == 0.0 {
            self.numbers[N::Sees] = 4.0;
            self.numbers[N::Angle] = 2.0;
        }
    }

    /// Go about as `manner` says. How many there are stays.
    pub fn go_about(&mut self, manner: &Manner) {
        let size = [self.numbers[N::SizeLow], self.numbers[N::SizeHigh]];
        for n in N::all() {
            self.numbers[n] = manner.number(n);
        }
        [self.numbers[N::SizeLow], self.numbers[N::SizeHigh]] = size;
    }

    /// The manner its numbers are exactly those of, sizes aside.
    pub fn manner(&self) -> Option<&'static Manner> {
        MANNERS
            .iter()
            .find(|m| N::all().all(|n| matches!(n, N::SizeLow | N::SizeHigh) || self.numbers[n] == m.number(n)))
    }

    /// The flock an element says, all but its name, its creature and its
    /// two lists, which the element only points at.
    ///
    /// # Panics
    /// With fewer bytes than [`FLOCK`].
    pub fn decode(raw: &[u8]) -> Self {
        let mut numbers = Numbers::default();
        for n in &NUMBERS {
            numbers[n.of] = f32_at(raw, n.at);
        }
        Self {
            bsp: i16_at(raw, at::BSP),
            area: i16_at(raw, at::AREA),
            flags: i16_at(raw, at::FLAGS) as u16,
            count: [i16_at(raw, at::LEAST), i16_at(raw, at::COUNT)],
            numbers,
            ..Self::default()
        }
    }

    /// Its element, with nothing where it points at something.
    pub fn element(&self) -> [u8; FLOCK] {
        let mut raw = [0; FLOCK];
        let mut word = |at: usize, v: i16| raw[at..at + 2].copy_from_slice(&v.to_le_bytes());
        word(at::BSP, self.bsp);
        word(at::AREA, self.area);
        word(at::FLAGS, self.flags as i16);
        word(at::LEAST, self.count[0]);
        word(at::COUNT, self.count[1]);
        for n in &NUMBERS {
            raw[n.at..n.at + 4].copy_from_slice(&self.numbers[n.of].to_le_bytes());
        }
        raw
    }

    fn problem(&self) -> Option<String> {
        if self.name.len() > 31 || !self.name.bytes().all(|b| b.is_ascii_graphic()) {
            return Some("needs a name of up to 31 letters, digits and underscores".into());
        }
        if !self.creature.is_empty() && (!self.creature.starts_with(CREATURE) || self.creature.len() == CREATURE.len()) {
            return Some(format!("is of {:?}, which is no creature: {CREATURE}<path>", self.creature));
        }
        if self.bsp < 0 || self.area < -1 {
            return Some("names a structure or an area below 0".into());
        }
        let [least, most] = self.count;
        if least < 0 || most < least || most > MOST_CREATURES {
            return Some(format!("holds {least} to {most} creatures: it takes 0 to {MOST_CREATURES}, the least first"));
        }
        if self.sources.len() > MOST_ENDS || self.sinks.len() > MOST_ENDS {
            return Some(format!("has over {MOST_ENDS} places they come from or go to"));
        }
        let ends = self.sources.iter().flat_map(Source::numbers).chain(self.sinks.iter().flat_map(Sink::numbers));
        if !ends.chain(self.numbers.0).all(f32::is_finite) {
            return Some("holds something that is no number".into());
        }
        if self.sources.iter().any(|s| s.radius < 0.0 || s.weight < 0.0) || self.sinks.iter().any(|s| s.radius < 0.0) {
            return Some("has a radius or a weight below 0".into());
        }
        None
    }

    /// What keeps it from doing anything in the game, or from doing what it
    /// says: words for the author. `volumes` is how many the level has.
    pub fn faults(&self, volumes: usize) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.creature.is_empty() {
            out.push("No creature is picked, so the game makes no flock");
        }
        if self.is(Self::WAITS) && self.name.is_empty() {
            out.push("It waits for a script, and has no name for one to call");
        }
        if self.sources.is_empty() {
            out.push("They come from nowhere: put down a place they come from");
        }
        if self.count[1] == 0 {
            out.push("The most there are is 0, so none come");
        }
        if usize::try_from(self.area).is_ok_and(|a| a >= volumes) {
            out.push("Its area is gone from the level");
        }
        if self.area < 0 && self.sinks.is_empty() {
            out.push("With no area and no end they fly off and are taken away out of sight");
        }
        if self.has(Rule::Sink) && self.sinks.is_empty() {
            out.push("Go to an end does nothing: the flock has no end");
        }
        if Rule::ALL.iter().any(|r| r.of_others() && self.has(*r)) && self.numbers[N::Sees] <= 0.0 {
            out.push("They see no neighbours: Sees as far as is 0");
        }
        if self.numbers[N::Throttle] <= 0.0 && self.numbers[N::MaxThrottle] <= 0.0 {
            out.push("They stay where they are: both speeds are 0");
        }
        out
    }
}

/// Why `flocks` cannot be a level's, in words for the author.
pub fn problem(flocks: &[Flock]) -> Option<String> {
    for (i, f) in flocks.iter().enumerate() {
        if let Some(why) = f.problem() {
            let name = if f.name.is_empty() { format!("flock {i}") } else { f.name.clone() };
            return Some(format!("{name} {why}"));
        }
        if flocks[..i].iter().filter(|o| o.bsp == f.bsp).count() >= MOST {
            return Some(format!("structure {} would have over {MOST} flocks, the most the game runs", f.bsp));
        }
    }
    None
}

/// A creatures document.
#[derive(Clone, Debug, PartialEq)]
pub struct CreaturesDoc {
    /// The map it is for, as the disc names its file.
    pub map: String,
    /// The map's scenario, `scnr:<tag path>`.
    pub scenario: String,
    pub flocks: Vec<Flock>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    version: u32,
    map: String,
    scenario: String,
    #[serde(default)]
    flock: Vec<ReadFlock>,
}

fn none() -> i16 {
    -1
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadFlock {
    name: String,
    #[serde(default)]
    creature: String,
    #[serde(default)]
    bsp: i16,
    #[serde(default = "none")]
    area: i16,
    #[serde(default)]
    flags: u16,
    count: [i16; 2],
    #[serde(default)]
    from: Vec<[f32; 7]>,
    #[serde(default)]
    to: Vec<[f32; 4]>,
    #[serde(default)]
    numbers: std::collections::BTreeMap<String, f32>,
}

impl ReadFlock {
    fn flock(self) -> Result<Flock, String> {
        let mut numbers = Numbers::default();
        for (id, v) in self.numbers {
            let n = N::from_id(&id).ok_or_else(|| format!("{} has a number {id:?}, which no flock has", self.name))?;
            numbers[n] = v;
        }
        Ok(Flock {
            name: self.name,
            creature: self.creature,
            bsp: self.bsp,
            area: self.area,
            flags: self.flags,
            count: self.count,
            sources: self.from.into_iter().map(Source::of).collect(),
            sinks: self.to.into_iter().map(Sink::of).collect(),
            numbers,
        })
    }
}

impl CreaturesDoc {
    pub fn parse(text: &str) -> Result<Self, String> {
        /// The version alone, so a newer document is named as one.
        #[derive(Deserialize)]
        struct Newer {
            version: u32,
        }
        let found = toml::from_str::<Newer>(text).map_err(|e| e.message().to_owned())?;
        if found.version > VERSION {
            return Err(format!(
                "the creatures document is version {}: this build reads up to {VERSION}",
                found.version
            ));
        }
        let read: Read = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        debug_assert_eq!(read.version, found.version);
        let flocks = read.flock.into_iter().map(ReadFlock::flock).collect::<Result<Vec<_>, _>>()?;
        match problem(&flocks) {
            Some(why) => Err(why),
            None => Ok(Self {
                map: read.map,
                scenario: read.scenario,
                flocks,
            }),
        }
    }

    /// A number a flock has as 0 is not written.
    pub fn to_toml(&self) -> Result<String, String> {
        if let Some(why) = problem(&self.flocks) {
            return Err(why);
        }
        let text = |s: &str| toml::Value::String(s.to_owned()).to_string();
        // `{:?}` keeps the point, and reads back to the same bits.
        let row = |v: &[f32]| v.iter().map(|v| format!("{v:?}")).collect::<Vec<_>>().join(", ");
        let mut out = format!(
            "version = {VERSION}\nmap = {}\nscenario = {}\n",
            text(&self.map),
            text(&self.scenario)
        );
        for f in &self.flocks {
            let mut line = |l: String| writeln!(out, "{l}").expect("a string");
            line(format!("\n[[flock]]\nname = {}", text(&f.name)));
            if !f.creature.is_empty() {
                line(format!("creature = {}", text(&f.creature)));
            }
            line(format!("bsp = {}", f.bsp));
            if f.area >= 0 {
                line(format!("area = {}", f.area));
            }
            if f.flags != 0 {
                line(format!("flags = {}", f.flags));
            }
            line(format!("count = [{}, {}]", f.count[0], f.count[1]));
            let mut rows = |name: &str, rows: Vec<String>| {
                if !rows.is_empty() {
                    line(format!("{name} = [\n  [{}],\n]", rows.join("],\n  [")));
                }
            };
            rows("from", f.sources.iter().map(|s| row(&s.numbers())).collect());
            rows("to", f.sinks.iter().map(|s| row(&s.numbers())).collect());
            let numbers = N::all().filter(|n| f.numbers[*n] != 0.0);
            let numbers: Vec<_> = numbers.map(|n| format!("{} = {:?}", n.is().id, f.numbers[n])).collect();
            if !numbers.is_empty() {
                line(format!("numbers = {{ {} }}", numbers.join(", ")));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gulls() -> Flock {
        let mut f = Flock {
            name: "gulls".into(),
            creature: r"crea:objects\test\gull".into(),
            area: 2,
            flags: Flock::WAITS,
            count: [4, 9],
            sources: vec![Source {
                at: [1.0 / 3.0, 2.0, -3.0],
                yaw: 1.5,
                radius: 1.0,
                ..Source::default()
            }],
            sinks: vec![Sink {
                at: [9.0, 0.0, 1.0],
                radius: 2.0,
            }],
            ..Flock::default()
        };
        f.go_about(&MANNERS[0]);
        f
    }

    fn doc(flocks: Vec<Flock>) -> CreaturesDoc {
        CreaturesDoc {
            map: "example".into(),
            scenario: r"scnr:scenarios\test\example".into(),
            flocks,
        }
    }

    #[test]
    fn every_number_has_its_own_place_in_the_element() {
        let mut seen = std::collections::BTreeSet::new();
        for (i, n) in NUMBERS.iter().enumerate() {
            assert_eq!(n.of as usize, i, "{}", n.id);
            assert_eq!(N::from_id(n.id), Some(n.of));
            assert!(seen.insert(n.at) && n.at % 4 == 0 && n.at < FLOCK, "{}", n.id);
            assert!(n.ends[0] < n.ends[1] && !n.does.is_empty());
        }
        let other = [at::BSP, at::AREA, at::SOURCES, at::SINKS, at::CREATURE, at::LEAST, at::NAME];
        let pairs = [at::SOURCES + 4, at::SINKS + 4, at::CREATURE + 4];
        assert!(other.iter().chain(&pairs).all(|at| !seen.contains(at)));
        assert_eq!((seen.len() + other.len() + pairs.len()) * 4, FLOCK, "every word is something's");
        for m in &MANNERS {
            assert!(m.numbers.iter().all(|(n, v)| (n.is().ends[0]..=n.is().ends[1]).contains(v)), "{}", m.id);
        }
    }

    #[test]
    fn a_flock_comes_back_from_its_element() {
        let f = gulls();
        let back = Flock::decode(&f.element());
        assert_eq!(
            back,
            Flock {
                name: String::new(),
                creature: String::new(),
                sources: Vec::new(),
                sinks: Vec::new(),
                ..f.clone()
            }
        );
        assert_eq!(f.manner().map(|m| m.id), Some("birds"));
    }

    #[test]
    fn a_document_reads_back_as_it_was() {
        let lone = Flock {
            name: "lone".into(),
            ..Flock::default()
        };
        let doc = doc(vec![gulls(), lone]);
        let text = doc.to_toml().unwrap();
        assert_eq!(CreaturesDoc::parse(&text).unwrap(), doc, "{text}");
        assert!(!text.contains("sink ="), "a number that is 0 is left out:\n{text}");
    }

    #[test]
    fn a_document_that_cannot_be_laid_is_refused_with_the_reason() {
        let good = doc(vec![gulls()]).to_toml().unwrap();
        let refuse = |text: &str, why: &str| {
            assert_ne!(text, good, "nothing was changed for {why:?}");
            let said = CreaturesDoc::parse(text).unwrap_err();
            assert!(said.contains(why), "{said}");
        };
        refuse(&good.replace("version = 1", "version = 2"), "reads up to 1");
        refuse(&good.replace("crea:", "bipd:"), "no creature");
        refuse(&good.replace("\"gulls\"", "\"two gulls\""), "needs a name");
        refuse(&good.replace("[4, 9]", "[9, 4]"), "the least first");
        refuse(&good.replace("rate =", "speed ="), "no flock has");
        refuse(&good.replace("rate = 2.0", "rate = inf"), "no number");
        let many = vec![gulls(); MOST + 1];
        assert!(problem(&many).unwrap().contains("over 10 flocks"));
        let apart: Vec<_> = (0..=MOST).map(|i| Flock { bsp: i as i16 / 6, ..gulls() }).collect();
        assert_eq!(problem(&apart), None, "each structure runs its own");
    }

    #[test]
    fn a_rule_is_given_with_numbers_that_work_and_taken_away() {
        let mut f = Flock::default();
        f.rule(Rule::Apart, true);
        assert!(f.has(Rule::Apart) && f.numbers[N::ApartWithin] > 0.0 && f.numbers[N::Sees] > 0.0);
        f.numbers[N::ApartWithin] = 7.0;
        f.rule(Rule::Apart, false);
        assert!(!f.has(Rule::Apart));
        f.rule(Rule::Apart, true);
        assert_eq!(f.numbers[N::ApartWithin], 7.0, "its other numbers stay");
        for rule in Rule::ALL {
            let mut f = Flock::default();
            f.rule(rule, true);
            assert!(rule.numbers().iter().all(|n| f.numbers[*n] > 0.0), "{}", rule.id());
            assert_eq!(Rule::from_id(rule.id()), Some(rule));
        }
    }

    #[test]
    fn a_flock_says_what_keeps_it_from_flying() {
        assert!(gulls().faults(3).is_empty(), "{:?}", gulls().faults(3));
        assert_eq!(gulls().faults(2), ["Its area is gone from the level"]);
        let mut f = gulls();
        f.rule(Rule::Sink, true);
        assert!(f.faults(3).is_empty());
        f.sinks.clear();
        f.sources.clear();
        assert_eq!(f.faults(3).len(), 2);
        assert!(Flock::default().faults(0).len() >= 4);
    }
}
