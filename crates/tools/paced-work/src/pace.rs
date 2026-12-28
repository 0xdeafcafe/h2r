//! How fast background work goes: facts in, workers and rests out.

use std::time::Duration;

const GIB: u64 = 1 << 30;

/// Nothing touched for this long is not at work.
pub const STILL: Duration = Duration::from_secs(8);
/// The time between one step up and the next.
pub const STEP: Duration = Duration::from_secs(10);
/// More of the cores than this busy with something else is a busy machine.
pub const BUSY: f32 = 0.5;
/// Memory that is left alone, whatever the machine.
pub const MEMORY: u64 = 3 * GIB;
/// And of the machine's own, so that a big one keeps its room.
pub const MEMORY_PART: u64 = 8;
/// With less than this free on the disk nothing more is written.
pub const DISK: u64 = 5 * GIB;
/// The system's one-minute load follows work with this delay.
const LOAD_LAG: f32 = 60.0;
/// The most a person who waits is given while the machine is in use.
const WAITED_FOR: u32 = 4;

/// When work is done with nobody asking for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Slowly beside a person at work, fast when the machine is quiet.
    #[default]
    Automatic,
    /// Only when the machine is quiet.
    WhenQuiet,
    /// Only what somebody asks for.
    WhenAsked,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Automatic, Mode::WhenQuiet, Mode::WhenAsked];

    /// What it is kept and asked for by.
    pub fn key(self) -> &'static str {
        match self {
            Mode::Automatic => "automatic",
            Mode::WhenQuiet => "quiet",
            Mode::WhenAsked => "asked",
        }
    }

    pub fn of(key: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|mode| mode.key() == key)
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Automatic => "Automatically",
            Mode::WhenQuiet => "Only when the Mac is quiet",
            Mode::WhenAsked => "Only when I ask",
        }
    }
}

/// How warm the machine says it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Heat {
    /// Fine, or it does not say.
    #[default]
    Fine,
    Warm,
    Hot,
}

/// The machine and the person now. What the system does not say is `None`,
/// which is never a reason to wait.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    /// How long ago the person last did something in the window. `None` for
    /// never.
    pub touched: Option<Duration>,
    /// The level is being flown through.
    pub flying: bool,
    /// A game runs from here.
    pub game: bool,
    /// Something is being built.
    pub building: bool,
    pub battery: bool,
    /// The system was asked to save power.
    pub saving: bool,
    pub heat: Heat,
    /// Logical cores.
    pub cores: u32,
    /// The one-minute load over the cores, this work in it.
    pub load: Option<f32>,
    /// Bytes of memory a new process can have, and all there is.
    pub memory: Option<u64>,
    pub memory_total: Option<u64>,
    /// The system says it is short of memory.
    pub pressed: bool,
    /// Bytes free on the disk the work is kept on.
    pub disk: Option<u64>,
}

/// What was asked of the work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ask {
    pub mode: Mode,
    pub paused: bool,
    /// Somebody waits for a piece that is still to do.
    pub wanted: bool,
    /// How many workers are at a unit now.
    pub running: u32,
}

/// How fast a piece goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Speed {
    /// Units done side by side. 0 waits.
    pub workers: u32,
    /// How long a worker rests after a unit, in lengths of that unit.
    pub rest: u32,
    /// Behind everything else on the machine, its disk as well.
    pub behind: bool,
}

/// Why it goes as fast as it does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Why {
    /// Nobody has told of the machine yet: a test, or a run with no window.
    #[default]
    Unpaced,
    Paused,
    /// How many bytes are left.
    Disk(u64),
    Memory,
    Hot,
    Asked,
    Saving,
    Battery,
    Game,
    Building,
    Flying,
    Working,
    Busy,
    Warm,
    /// Somebody waits for a piece.
    Wanted,
    Speeding,
    Full,
}

/// How fast the work goes now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    /// What nobody waits for.
    pub all: Speed,
    /// What somebody waits for.
    pub wanted: Speed,
    /// Bytes the units may take together. `None` when that is not known.
    pub room: Option<u64>,
    pub why: Why,
}

impl Default for Pace {
    /// With no facts nothing is held back.
    fn default() -> Self {
        let speed = Speed { workers: 4, rest: 0, behind: false };
        Pace { all: speed, wanted: speed, room: None, why: Why::Unpaced }
    }
}

impl Pace {
    /// One line: how fast, and why. `wanted` is the name of the piece that
    /// somebody waits for. In the words of a Mac.
    pub fn line(&self, wanted: &str) -> String {
        let waits = self.all.workers == 0;
        let how = if waits { "Waiting" } else { "Going slowly" };
        match self.why {
            Why::Unpaced => "Going at full speed".to_owned(),
            Why::Paused => "Paused".to_owned(),
            Why::Disk(left) => format!("Stopped: the disk has only {} GB free", tenths(left)),
            Why::Memory => "Waiting: this Mac has little memory free".to_owned(),
            Why::Hot => "Waiting: this Mac is hot".to_owned(),
            Why::Asked => "Waiting until you ask for one".to_owned(),
            Why::Saving => "Waiting: low power mode is on".to_owned(),
            Why::Battery => "Waiting: on battery".to_owned(),
            Why::Game => format!("{how} while the game runs"),
            Why::Building => format!("{how} while something is built"),
            Why::Flying => format!("{how} while you fly through the level"),
            Why::Working => format!("{how} while you work"),
            Why::Busy => format!("{how}: this Mac is busy with something else"),
            Why::Warm => format!("{how}: this Mac is warm"),
            Why::Wanted if wanted.is_empty() => "Going faster: you are waiting for it".to_owned(),
            Why::Wanted => format!("Going faster: you are waiting for {wanted}"),
            Why::Speeding => "Speeding up: nothing else is using this Mac".to_owned(),
            Why::Full => "Full speed: nothing else is using this Mac".to_owned(),
        }
    }
}

/// `3.2`, or `12` from ten on.
fn tenths(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb < 10.0 { format!("{gb:.1}") } else { format!("{gb:.0}") }
}

/// What one decision leaves for the next.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ramp {
    /// Since when nothing has held the work back.
    quiet: Option<Duration>,
    /// This work's own part of the machine's load, in cores.
    own: f32,
    at: Option<Duration>,
}

/// The most workers a machine of `cores` runs: three of every four.
pub fn most(cores: u32) -> u32 {
    (cores * 3 / 4).max(1)
}

/// How fast the work goes now. `now` is a clock that never goes back; `was`
/// is what the last call left.
pub fn pace(ask: Ask, facts: &Facts, was: Ramp, now: Duration) -> (Pace, Ramp) {
    let own = own_load(&was, ask.running, now);
    let keep = facts.memory_total.map_or(MEMORY, |all| MEMORY.max(all / MEMORY_PART));
    let room = facts.memory.map(|free| free.saturating_sub(keep));
    let held = held(&ask, facts, own, room);
    let quiet = match held {
        // Its own setting holds it, not the machine: it need not start again.
        None | Some((_, Hold::Unasked)) => was.quiet.filter(|since| *since <= now).or(Some(now)),
        Some(_) => None,
    };
    let ramp = Ramp { quiet, own, at: Some(now) };
    let most = most(facts.cores);
    let still = Speed::default();
    let one = |rest, behind| Speed { workers: 1, rest, behind };
    let at_speed = || {
        let long = now.saturating_sub(quiet.unwrap_or(now));
        let steps = (long.as_secs() / STEP.as_secs()).min(16) as u32;
        Speed { workers: (1u32 << steps).min(most), rest: 0, behind: false }
    };
    let (all, wanted) = match held.map(|(_, hold)| hold) {
        Some(Hold::Stop) => (still, still),
        // Whoever waits is served even so, by one worker.
        Some(Hold::Wait) => (still, one(0, false)),
        Some(Hold::Heat) => (if ask.mode == Mode::WhenAsked { still } else { one(3, true) }, one(1, false)),
        Some(Hold::Beside) => {
            let all = if ask.mode == Mode::Automatic { one(3, true) } else { still };
            // A game and a build need the machine more than a page does.
            let workers = if facts.game || facts.building { 1 } else { (most / 3).clamp(1, WAITED_FOR) };
            (all, Speed { workers, rest: 0, behind: false })
        }
        Some(Hold::Unasked) => (still, Speed { workers: at_speed().workers.max(WAITED_FOR.min(most)), ..at_speed() }),
        None => (at_speed(), Speed { workers: at_speed().workers.max(WAITED_FOR.min(most)), ..at_speed() }),
    };
    let faster = wanted.workers > all.workers || (wanted.workers == all.workers && wanted.rest < all.rest);
    let why = match held {
        Some((why, Hold::Stop)) => why,
        _ if ask.wanted && faster => Why::Wanted,
        Some((why, _)) => why,
        None if all.workers < most => Why::Speeding,
        None => Why::Full,
    };
    (Pace { all, wanted, room, why }, ramp)
}

/// How hard a reason holds the work back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// Nothing runs, whoever waits.
    Stop,
    /// Only what somebody waits for runs, by itself.
    Wait,
    /// Only what somebody waits for runs, as fast as it can.
    Unasked,
    /// One worker that mostly rests.
    Heat,
    /// One worker that mostly rests, or none when quiet was asked for.
    Beside,
}

/// The first reason to hold the work back, the hardest first.
fn held(ask: &Ask, facts: &Facts, own: f32, room: Option<u64>) -> Option<(Why, Hold)> {
    let left = facts.disk.filter(|left| *left < DISK);
    if ask.paused {
        return Some((Why::Paused, Hold::Stop));
    }
    if let Some(left) = left {
        return Some((Why::Disk(left), Hold::Stop));
    }
    let others = facts.load.map(|load| load - own / facts.cores.max(1) as f32);
    let reasons = [
        (facts.pressed || room == Some(0), Why::Memory, Hold::Stop),
        (facts.heat == Heat::Hot, Why::Hot, Hold::Stop),
        (facts.saving, Why::Saving, Hold::Wait),
        (facts.battery, Why::Battery, Hold::Wait),
        (facts.game, Why::Game, Hold::Beside),
        (facts.building, Why::Building, Hold::Beside),
        (facts.flying, Why::Flying, Hold::Beside),
        (facts.touched.is_some_and(|ago| ago < STILL), Why::Working, Hold::Beside),
        (others.is_some_and(|load| load > BUSY), Why::Busy, Hold::Beside),
        (facts.heat == Heat::Warm, Why::Warm, Hold::Heat),
        (ask.mode == Mode::WhenAsked, Why::Asked, Hold::Unasked),
    ];
    let first = reasons.into_iter().find(|(is, ..)| *is).map(|(_, why, hold)| (why, hold))?;
    // Nothing goes on for these to slow down: what it waits for is an ask.
    let unasked = ask.mode == Mode::WhenAsked && matches!(first.1, Hold::Beside | Hold::Heat);
    Some(if unasked { (Why::Asked, first.1) } else { first })
}

/// This work's part of the one-minute load, which follows it as slowly.
fn own_load(was: &Ramp, running: u32, now: Duration) -> f32 {
    let long = was.at.map_or(0.0, |at| now.saturating_sub(at).as_secs_f32());
    was.own + (running as f32 - was.own) * (1.0 - (-long / LOAD_LAG).exp())
}

#[cfg(test)]
#[path = "pace_tests.rs"]
mod tests;
