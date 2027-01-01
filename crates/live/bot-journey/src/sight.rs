//! What the level offers a player at one tick.

/// A point in the level, in world units.
pub type Vec3 = [f32; 3];

/// Something in the level with a place: a switch, a vehicle, an enemy.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub id: String,
    pub at: Vec3,
}

/// A machine that moves: a door, a lift, a bridge.
#[derive(Clone, Debug, PartialEq)]
pub struct Door {
    pub id: String,
    pub at: Vec3,
    /// How far it has moved, 0 to 1.
    pub open: f32,
    /// It moved since the tick before.
    pub moving: bool,
    /// It has no power: it opens for nobody until a script says so.
    pub locked: bool,
}

impl Door {
    pub fn shut(&self) -> bool {
        self.open < 0.5
    }
}

/// A place a running script waits for the player at. The Clanker weighs
/// it only when hints are on.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub name: String,
    pub at: Vec3,
    /// Ground inside it, when it is known: its own floor can lie under the
    /// level's.
    pub spots: Vec<Vec3>,
    /// The player is inside it now.
    pub inside: bool,
    /// Where it comes in the level, in the order the scripts tell it.
    pub order: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sight {
    pub tick: u32,
    /// The player has a living unit.
    pub alive: bool,
    /// A cutscene holds the player.
    pub cinematic: bool,
    pub at: Vec3,
    /// The structure it is in.
    pub bsp: i32,
    /// It fired at the last tick.
    pub firing: bool,
    /// It rises or sinks without a jump, as on a lift.
    pub climbing: bool,
    pub falling: bool,
    /// The vehicle it drives or rides.
    pub riding: Option<String>,
    /// When the game last saved.
    pub last_save: Option<u32>,
    pub enemies: Vec<Thing>,
    /// Vehicles with a free driver's seat.
    pub vehicles: Vec<Thing>,
    pub doors: Vec<Door>,
    pub switches: Vec<Thing>,
    /// The markers on the screen.
    pub nav_points: Vec<Thing>,
    /// Where the running scripts wait for the player.
    pub hints: Vec<Hint>,
    /// What the scripts wait for, as they say it. It is watched for
    /// change and quoted when stuck, and never steers.
    pub waits: Vec<String>,
}
