//! The calls that are on their way to the game, and what they were for.

use serde_json::{Value, json};

/// The person at the page.
pub(crate) const PLAYER: &str = "player.0";
/// How long after a refusal the same is asked again, in seconds.
pub(crate) const RETRY: f64 = 0.5;
/// How long a Spartan may take to be there after the first picture, in
/// seconds.
pub(crate) const PATIENCE: f64 = 30.0;

/// How long the bots' round may take to begin after the menu's first picture, in
/// seconds: the level loads, and where they can walk is worked out.
pub(crate) const LOBBY: f64 = 240.0;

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
        json!({"player": PLAYER, "pos": self.pos, "yaw": self.yaw, "pitch": self.pitch.clamp(-89.0, 89.0)})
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

/// What keeps the Spartan of a level that runs with nobody in it out of it
/// (docs/extensions/debug-menu/cheats.md): nothing hurts him, the characters
/// disregard him, he hangs where he was put, and his HUD is not drawn.
pub(crate) const UNSEEN: [&str; 4] = ["noclip", "god", "hidden", "hide_hud"];
/// How far over the camera he hangs then, in world units: over any level.
const OVER: f32 = 200.0;

/// A Spartan on his way to a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Walk {
    place: Place,
    /// Out of the level.
    pub away: bool,
    pub next: f64,
    until: f64,
}

impl Walk {
    pub fn to(place: Place, now: f64) -> Self {
        Self { place, away: false, next: now, until: now + PATIENCE }
    }

    /// Out of the level, high over `place`.
    pub fn away(place: Place, now: f64) -> Self {
        let [x, y, z] = place.pos;
        Self { away: true, ..Self::to(Place { pos: [x, y, z + OVER], ..place }, now) }
    }

    /// To the same place, however often it was asked.
    pub fn goes_as(&self, other: &Self) -> bool {
        self.place == other.place && self.away == other.away
    }

    pub fn params(&self) -> Value {
        let mut params = self.place.params();
        if self.away {
            // A plain placement looks for room in the level and refuses this.
            params["exact"] = json!(true);
        }
        params
    }

    /// The level is up only now.
    pub fn from(&mut self, now: f64) {
        *self = Self { away: self.away, ..Self::to(self.place, now) };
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
    Walk(Walk),
    /// A step of what is tried ([`crate::Trial`]).
    Trial,
    /// Whether the round the bots join has begun.
    Lobby,
    /// Somebody else's, who takes the answer.
    Apart,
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
