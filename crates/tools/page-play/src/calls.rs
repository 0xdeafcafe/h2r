//! The calls that are on their way to the game, and what they were for.

use serde_json::{Value, json};

/// How long after a refusal the same is asked again, in seconds.
pub(crate) const RETRY: f64 = 0.5;
/// How long a Spartan may take to be there after the first picture, in
/// seconds.
const PATIENCE: f64 = 30.0;

/// Where a Spartan is put: his eyes, and the way he looks in degrees, as
/// `sim.state.set` takes them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub pos: [f32; 3],
    pub yaw: f64,
    pub pitch: f64,
}

impl Place {
    pub(crate) fn params(self) -> Value {
        json!({"player": "player.0", "pos": self.pos, "yaw": self.yaw, "pitch": self.pitch.clamp(-89.0, 89.0)})
    }
}

/// A camera as `render.view` takes it: radians, and the lens in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub eye: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
}

impl Eye {
    pub(crate) fn params(self) -> Value {
        json!({"eye": self.eye, "yaw": self.yaw, "pitch": self.pitch, "fov": self.fov})
    }
}

/// A Spartan on his way to a place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Walk {
    pub place: Place,
    pub next: f64,
    until: f64,
}

impl Walk {
    pub fn to(place: Place, now: f64) -> Self {
        Self { place, next: now, until: now + PATIENCE }
    }

    /// The level is up only now.
    pub fn from(&mut self, now: f64) {
        *self = Self::to(self.place, now);
    }

    /// Whether he is asked for again.
    pub fn again(&mut self, now: f64) -> bool {
        self.next = now + RETRY;
        now < self.until
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Kind {
    Pause(bool),
    Look(Eye),
    Hour(Option<f32>),
    Walk,
    /// Anything else, by what a refusal calls it.
    Other(&'static str),
}

#[derive(Debug)]
pub(crate) struct Sent {
    id: u32,
    pub kind: Kind,
}

#[derive(Debug, Default)]
pub(crate) struct Calls {
    waiting: Vec<Sent>,
    /// The camera the game draws from; none while it is the Spartan's.
    pub eye: Option<Eye>,
    pub look_after: f64,
    pub hour: Option<f32>,
}

/// Counts over every game, so a late answer of one that ended finds nothing.
static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

impl Calls {
    pub fn send(&mut self, kind: Kind) -> u32 {
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.waiting.push(Sent { id, kind });
        id
    }

    pub fn landed(&mut self, id: u32) -> Option<Sent> {
        let n = self.waiting.iter().position(|sent| sent.id == id)?;
        Some(self.waiting.swap_remove(n))
    }

    pub fn waits(&self, of: impl Fn(&Kind) -> bool) -> bool {
        self.waiting.iter().any(|sent| of(&sent.kind))
    }

    /// Whether a camera can't be sent: one is on its way, or was just refused.
    pub fn looks_away(&self, now: f64) -> bool {
        now < self.look_after || self.waits(|kind| matches!(kind, Kind::Look(_)))
    }
}
