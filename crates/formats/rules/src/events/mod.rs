//! Events: "when this, do that", as a list and as rules source
//! (docs/formats/rules/rules-events.md).
//!
//! An [`EventList`] is what an editor shows: each [`Event`] has a trigger,
//! conditions, a delay, how often it happens and its actions. [`write`]
//! turns the list into one block of a script's source, one line a part, and
//! [`read`] turns the block back into the list. Neither loses anything: a
//! statement the list has no row for is an [`Action::Script`], and a change
//! to a line that holds an event together is a [`Finding`] at that event
//! rather than a guess.
//!
//! An event names the level's things as the level does ("Main gate"). A
//! [`Resolver`] says what each name is and which map label it has.
//!
//! [`check`] compiles the block with the script around it and puts every
//! error at its event. Everything a list may hold runs in a match
//! (`game-rules`, `runtime::tests::events`).

mod names;
mod read;
#[cfg(test)]
mod tests;
mod write;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::caps::TICKS_PER_SECOND;
use crate::ir::Ir;
use crate::ty::fixed;
use crate::verify::Report;

pub use read::{Script, block, read};
pub use write::{Written, write};

/// The most characters an event's name has.
pub const MAX_NAME: usize = 64;

/// The events of one script, in the order they are listed and run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventList {
    pub events: Vec<Event>,
}

/// When the trigger happens and every condition holds, wait out the delay
/// and do the actions in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    /// What the list calls it, one of a kind.
    pub name: String,
    pub when: Trigger,
    /// All must hold as the trigger happens.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
    /// How long the actions wait. The trigger is not heard again meanwhile.
    #[serde(default, skip_serializing_if = "Ticks::is_zero")]
    pub delay: Ticks,
    #[serde(default)]
    pub repeat: Repeat,
    pub actions: Vec<Action>,
}

impl Event {
    /// An event with no conditions that happens each time at once.
    pub fn new(name: &str, when: Trigger, actions: Vec<Action>) -> Event {
        Event { name: name.into(), when, conditions: Vec::new(), delay: Ticks(0), repeat: Repeat::Always, actions }
    }

    /// The squads it waits for, asks about or does something with, once
    /// each, in the order an editor lists them. What it removes may be a
    /// squad or an object, and is among them.
    pub fn squads(&self) -> Vec<&str> {
        let when = match &self.when {
            Trigger::SquadDown { squad } | Trigger::SquadBelow { squad, .. } => Some(squad.as_str()),
            _ => None,
        };
        let asked = self.conditions.iter().filter_map(|c| match c {
            Condition::SquadBelow { squad, .. } | Condition::SquadAtLeast { squad, .. } => Some(squad.as_str()),
            _ => None,
        });
        let done = self.actions.iter().flat_map(|a| match a {
            Action::SpawnSquad { squad, .. } | Action::Order { squad, .. } => vec![squad.as_str()],
            Action::Remove { what } => vec![what.as_str()],
            Action::DropShip { squad } => vec![squad.squad.as_str()],
            Action::Spawn { squads } => squads.iter().map(|p| p.squad.as_str()).collect(),
            _ => Vec::new(),
        });
        let mut out: Vec<&str> = Vec::new();
        for name in when.into_iter().chain(asked).chain(done) {
            if !out.iter().any(|had| had.eq_ignore_ascii_case(name)) {
                out.push(name);
            }
        }
        out
    }
}

/// A length of play, in game ticks (30 a second).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Ticks(pub u32);

impl Ticks {
    pub fn seconds(s: u32) -> Ticks {
        Ticks(s.saturating_mul(TICKS_PER_SECOND as u32))
    }

    pub fn is_zero(&self) -> bool {
        self.0 == 0
    }
}

/// A number with a fraction, held as the language holds it (16.16) and
/// saved as the decimal a script writes (`19.5`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "f64", into = "f64")]
pub struct Decimal(pub i32);

impl From<f64> for Decimal {
    fn from(v: f64) -> Decimal {
        Decimal((v * f64::from(fixed::ONE)).round() as i32)
    }
}

impl From<Decimal> for f64 {
    fn from(v: Decimal) -> f64 {
        let near = write::decimal(v).parse::<f64>();
        near.unwrap_or(f64::from(v.0) / f64::from(fixed::ONE))
    }
}

/// How often an event happens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    /// Once in the whole match.
    Once,
    /// Once in each round.
    OnceARound,
    /// Each time the trigger happens.
    #[default]
    Always,
}

/// Who or what sets off an area.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    /// Any player.
    #[default]
    Players,
    /// A player of this team, 0 to 7.
    Team(u8),
    /// A player, a vehicle, a crate: whatever moves in.
    Anything,
    /// This object of the level.
    Object(String),
}

/// What starts an event. Every name is the level's own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Enters { area: String, who: Who },
    Leaves { area: String, who: Who },
    /// The last of a squad died.
    SquadDown { squad: String },
    /// A squad that had `count` or more has fewer.
    SquadBelow { squad: String, count: u32 },
    /// A player, of `team` when there is one, pressed the switch.
    Pressed {
        switch: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team: Option<u8>,
    },
    /// An object that had health has none, or is gone.
    Destroyed { object: String },
    /// This long into each round; with [`Repeat::Always`], as often again.
    Timer { after: Ticks },
    /// Another event set the objective of this text.
    ObjectiveSet { text: String },
    RoundStart,
    /// Another event started this one ([`Action::Start`]), and nothing else
    /// does.
    Started,
}

/// What must hold for an event to happen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    SquadBelow { squad: String, count: u32 },
    SquadAtLeast { squad: String, count: u32 },
    PlayersIn { area: String, at_least: u32 },
    /// The object has health left.
    Standing { object: String },
    /// Another event has happened.
    Happened { event: String },
    NotHappened { event: String },
    /// So many times in a hundred, 1 to 99.
    Chance { percent: u8 },
    /// A test in the rules language, on one line.
    Script { test: String },
}

/// What is done to a door.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Door {
    Open,
    Close,
    /// Close it, and let no event open it until one unlocks it or the round
    /// starts again.
    Lock,
    Unlock,
}

/// Who a message is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    All,
    Team(u8),
    /// The player who set the event off.
    Player,
    /// That player's team.
    TheirTeam,
}

/// One squad to place: `count` of a kit class at an object, an area or a
/// squad place, in a slot of the kit ([`Kind::Squad`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placing {
    pub squad: String,
    /// The kit's class, such as `elite`.
    pub class: String,
    pub count: u32,
    pub at: String,
}

/// What an event does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Door { door: String, to: Door },
    /// Sends a door or a lift ([`Kind::Machine`]) to a part of the way
    /// along its own travel: `percent` of it, 0 its start and 100 its end.
    GoTo { machine: String, percent: u8 },
    /// Moves an object to where another thing of the level is. A door or a
    /// lift goes by its own machine: [`Action::GoTo`]. [`Action::moving`]
    /// makes the right one of the two.
    Move { object: String, to: String, over: Ticks },
    /// One squad, or the squads of a wave at once.
    Spawn { squads: Vec<Placing> },
    /// One squad, brought by the drop ship of its kind: it flies in, unloads
    /// at the place and leaves.
    DropShip { squad: Placing },
    PlayMusic { track: String },
    StopMusic,
    /// A sound for everyone, or at one of the level's things.
    PlaySound {
        sound: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<String>,
    },
    Message { to: Audience, text: String },
    /// A line across everyone's screen for three seconds.
    Title { text: String },
    /// The objective line, for one team or for every team.
    Objective {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team: Option<u8>,
        text: String,
    },
    /// Players spawn near where they stand now, until the next one.
    Checkpoint,
    /// Takes `percent` of a full body from an object's health.
    Damage { object: String, percent: u8 },
    /// A squad of the level's own ([`Kind::LevelSquad`]) comes out as the
    /// level has it: its characters, its count, at its own starts. It goes
    /// by `order`, one of the level's, from the first.
    SpawnSquad {
        squad: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        order: Option<String>,
    },
    /// Gives a squad an order of the level's, by its name in the scenario.
    Order { squad: String, order: String },
    /// Removes an object, or every member of a squad.
    Remove { what: String },
    /// Plays a cinematic of the map to everyone, by its script's name. The
    /// match goes on under it.
    Cinematic { name: String },
    /// Puts the match's sun at an hour, 0 to 24, moving `pace` clock hours a
    /// minute of play (0 stands still).
    TimeOfDay { hour: Decimal, pace: Decimal },
    /// The game type's hour again, or the map's own light.
    ResetTimeOfDay,
    /// Starts another event, one of [`Trigger::Started`], this long from
    /// now: at once, on the next tick, for 0. Started again before then, it
    /// waits from the later time.
    Start {
        event: String,
        #[serde(default, skip_serializing_if = "Ticks::is_zero")]
        after: Ticks,
    },
    /// The actions under it come this long after those over it. The trigger
    /// is not heard again until the last of them.
    Wait { time: Ticks },
    /// Statements in the rules language, a line each.
    Script { lines: String },
}

/// The most actors a match holds at once: what the host sends its players
/// (`actor_net::wire::MAX_ACTORS`).
const ACTORS: i64 = 32;

impl Trigger {
    /// Whether it names the player who set it off.
    fn gives_player(&self) -> bool {
        match self {
            Trigger::Enters { who, .. } | Trigger::Leaves { who, .. } => matches!(who, Who::Players | Who::Team(_)),
            Trigger::Pressed { .. } => true,
            _ => false,
        }
    }
}

impl Action {
    /// What a person who picks "move" for `name` means: [`Action::GoTo`]
    /// the end of its way for a door or a lift, and [`Action::Move`] to
    /// `to` for the rest. An editor offers this and never picks between the
    /// two itself.
    pub fn moving(name: &str, to: &str, over: Ticks, level: &dyn Resolver) -> Action {
        if level.find(name).is_some_and(|t| t.kind == Kind::Machine) {
            Action::GoTo { machine: name.into(), percent: 100 }
        } else {
            Action::Move { object: name.into(), to: to.into(), over }
        }
    }
}

/// What a name of the level is to an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One placed object with no travel of its own: a switch, a crate, a
    /// vehicle.
    Object,
    /// One of the map's machines, which goes along its own travel: a door,
    /// a lift. It is an object too, and is taken wherever one is, but for
    /// [`Action::Move`].
    Machine,
    /// One area: a trigger volume or a netgame flag's.
    Area,
    /// Many things of one label, which a script has only as a set: where
    /// a squad is placed. A squad is placed at an object, a machine or an
    /// area too.
    SquadPlace,
    /// A squad of the map's Firefight kit, by its slot, 0 to 15.
    Squad(u8),
    /// A squad the level's maker placed, which the script finds by the name
    /// itself.
    LevelSquad,
}

impl Kind {
    pub fn words(self) -> &'static str {
        match self {
            Kind::Object => "an object",
            Kind::Machine => "a door or a lift",
            Kind::Area => "an area",
            Kind::SquadPlace => "a squad place",
            Kind::Squad(_) => "a squad",
            Kind::LevelSquad => "a squad of the level's own",
        }
    }

    pub fn is_squad(self) -> bool {
        matches!(self, Kind::Squad(_) | Kind::LevelSquad)
    }

    /// The word the source keeps for it.
    fn word(self) -> &'static str {
        match self {
            Kind::Object => "object",
            Kind::Machine => "machine",
            Kind::Area => "area",
            Kind::SquadPlace => "place",
            Kind::Squad(_) => "squad",
            Kind::LevelSquad => "own_squad",
        }
    }

    fn of_word(word: &str) -> Option<Kind> {
        [Kind::Object, Kind::Machine, Kind::Area, Kind::SquadPlace, Kind::Squad(0), Kind::LevelSquad]
            .into_iter()
            .find(|k| k.word() == word)
    }
}

/// A thing of the level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    pub kind: Kind,
    /// The label the map gives it, which the script finds it by; not read
    /// for a squad.
    pub label: String,
}

/// The level's names, as whoever holds the level answers them.
pub trait Resolver {
    fn find(&self, name: &str) -> Option<Thing>;

    /// Every name, for the nearest one in a message.
    fn names(&self) -> Vec<String> {
        Vec::new()
    }

    /// What `name` is, for a name the level has and no script can find:
    /// "a trigger volume, and ...".
    fn why_not(&self, _name: &str) -> Option<String> {
        None
    }

    /// Whether the level has an order of this name for a squad, for whoever
    /// knows.
    fn has_order(&self, _name: &str) -> bool {
        true
    }
}

impl Resolver for BTreeMap<String, Thing> {
    fn find(&self, name: &str) -> Option<Thing> {
        self.get(name).cloned()
    }

    fn names(&self) -> Vec<String> {
        self.keys().cloned().collect()
    }
}

/// The level's names, and behind them those a script already has
/// ([`Script::things`], [`Script::list`]). An editor writes with it, so an
/// event that names a thing or an order the level has lost keeps it and the
/// others can still be edited; [`check`] with the level alone then says what
/// is gone.
pub struct Known<'a> {
    pub level: &'a dyn Resolver,
    pub script: &'a BTreeMap<String, Thing>,
    pub list: &'a EventList,
}

impl Resolver for Known<'_> {
    fn find(&self, name: &str) -> Option<Thing> {
        self.level.find(name).or_else(|| self.script.get(name).cloned())
    }

    fn names(&self) -> Vec<String> {
        self.level.names()
    }

    fn why_not(&self, name: &str) -> Option<String> {
        self.level.why_not(name)
    }

    fn has_order(&self, name: &str) -> bool {
        let named = |a: &Action| match a {
            Action::SpawnSquad { order, .. } => order.as_deref() == Some(name),
            Action::Order { order, .. } => order == name,
            _ => false,
        };
        self.level.has_order(name) || self.list.events.iter().flat_map(|e| &e.actions).any(named)
    }
}

/// The part of an event a finding is about. Conditions and actions count
/// from 0 here and from 1 in a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Event,
    Trigger,
    Condition(usize),
    Action(usize),
}

/// One thing wrong, and where. The script cannot be built with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The event's place in the list; none for the script round the block.
    pub event: Option<usize>,
    /// The event's name, as the list has it.
    pub name: String,
    pub part: Part,
    pub problem: Problem,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.event.is_some() {
            write!(f, "event \"{}\"", self.name)?;
            match self.part {
                Part::Event => {}
                Part::Trigger => write!(f, ", trigger")?,
                Part::Condition(i) => write!(f, ", condition {}", i + 1)?,
                Part::Action(i) => write!(f, ", action {}", i + 1)?,
            }
            write!(f, ": ")?;
        }
        write!(f, "{}", self.problem)
    }
}

/// What is wrong.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    #[error("an event needs a name of 1 to 64 characters")]
    Name,
    #[error("another event has this name")]
    NameTwice,
    #[error("an event needs an action")]
    NoActions,
    #[error("{0}")]
    Text(&'static str),
    #[error("the level has nothing named \"{name}\"{}", .near.as_ref().map(|n| format!(". Did you mean \"{n}\"?")).unwrap_or_default())]
    Unknown { name: String, near: Option<String> },
    #[error("\"{name}\" is {why}")]
    OutOfReach { name: String, why: String },
    #[error("\"{name}\" is {is}, and this takes {wants}")]
    WrongKind { name: String, is: &'static str, wants: &'static str },
    #[error("\"{name}\" is a door or a lift, and it goes along its own way: use Go to and not Move")]
    GoTo { name: String },
    #[error("\"{name}\" has the label \"{label}\", and a label is 1 to 32 lowercase letters, digits, _, - and .")]
    BadLabel { name: String, label: String },
    #[error("\"{name}\" and \"{other}\" have one label, so a script cannot tell them apart")]
    SameLabel { name: String, other: String },
    #[error("\"{name}\" is squad {slot}, and squads are 0 to 15")]
    Slot { name: String, slot: u8 },
    #[error("{what} is {value}, and it goes from {lo} to {hi}")]
    Range { what: &'static str, value: i64, lo: i64, hi: i64 },
    #[error("no player sets this event off, so there is nobody to send it to")]
    NoPlayer,
    #[error("no event is named \"{0}\"")]
    UnknownEvent(String),
    #[error("an event cannot wait on itself: say it happens once")]
    Itself,
    #[error("\"{0}\" does not wait for another event to start it. Say it happens when another event starts it")]
    NotStarted(String),
    #[error("the level has no order \"{0}\"")]
    NoOrder(String),
    #[error("no event sets the objective \"{0}\"")]
    NeverSet(String),
    /// The compiler's own message, at a line of the source.
    #[error("line {line}: {message}")]
    Script { line: u32, message: String },
    #[error("line {line} was changed in a way the list cannot show. Put it back, or move the event out of the block")]
    Changed { line: u32 },
    #[error("line {line} is in no event. Move it out of the block")]
    Stray { line: u32 },
    #[error("the events block has no end line")]
    NoEnd,
}

/// Everything there is to say about the list in the script `base`: what the
/// list has wrong, then the compiler's errors at the events they came from.
pub fn check(base: &str, list: &EventList, level: &dyn Resolver) -> Vec<Finding> {
    match write(base, list, level) {
        Ok(w) => crate::diagnose(&w.source).errors().map(|d| w.finding(d)).collect(),
        Err(findings) => findings,
    }
}

/// The script with its events, compiled and held to the budget as
/// [`crate::ship`] does; else every finding.
pub fn build(base: &str, list: &EventList, level: &dyn Resolver) -> Result<(Ir, Report), Vec<Finding>> {
    let findings = check(base, list, level);
    if !findings.is_empty() {
        return Err(findings);
    }
    let source = write(base, list, level)?.source;
    crate::ship(&source).map_err(|e| {
        vec![Finding {
            event: None,
            name: String::new(),
            part: Part::Event,
            problem: Problem::Script { line: 1, message: e.to_string() },
        }]
    })
}
