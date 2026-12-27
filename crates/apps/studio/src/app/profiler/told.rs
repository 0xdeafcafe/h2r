//! What the page and `profiler.*` say of a recording, worked out once and
//! kept until something changes.

use perf_recording::costs::{Beside, Kind, beside};
use perf_recording::{Hitch, Recording, Spread};

use super::Line;

/// What a [`Told`] was made of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Key {
    pub revision: u64,
    pub kind: Option<Kind>,
    pub line: Line,
    pub against: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Told {
    pub key: Key,
    pub spread: Option<Spread>,
    /// The same of the one it is held against.
    pub was: Option<Spread>,
    pub gpu: Option<Spread>,
    pub over: usize,
    pub missed: u64,
    pub hitches: Vec<Hitch>,
    /// The costs of the list in front, the most first.
    pub costs: Vec<Beside>,
    /// Why there are none.
    pub lacks: Option<String>,
    /// The time at the top of the strip.
    pub top: f64,
}

impl Told {
    pub fn empty(key: Key) -> Told {
        Told { top: key.line.ms() * 1.5, key, ..Told::default() }
    }

    pub fn of(r: &Recording, then: Option<&Recording>, key: Key) -> Told {
        let kind = key.kind.unwrap_or(Kind::Part);
        let spread = r.spread();
        let costs = match then {
            Some(then) => beside(r.costs(kind), &then.costs(kind)),
            None => r.costs(kind).into_iter().map(|cost| Beside { cost, was: None }).collect(),
        };
        Told {
            // One long frame does not press the rest flat: it is capped.
            top: spread.map_or(0.0, |s| s.p99 * 1.25).clamp(key.line.ms() * 1.5, key.line.ms() * 6.0),
            spread,
            was: then.and_then(Recording::spread),
            gpu: r.gpu_spread(),
            over: r.over(key.line.ms()),
            missed: r.missed(),
            hitches: perf_recording::hitches(&r.frames, 0),
            lacks: costs.is_empty().then(|| r.lacks(kind)).flatten(),
            costs,
            key,
        }
    }
}
