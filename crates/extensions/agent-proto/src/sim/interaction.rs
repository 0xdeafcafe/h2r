//! `sim.interaction`: what a local player can pick up or enter now, as
//! the retail interaction search sees it (docs/extensions/agent/agent-api-sim.md,
//! "sim.interaction"). The record the search chose, the prompt it shows,
//! and for the vehicles and weapons near the unit the tests that decide
//! them: a seat entry point's distance, aim angle, cone and relative
//! speed (`0xc9040`), a weapon's reach (`0x151780`). Read at a tick
//! boundary; it changes nothing.

use serde::{Deserialize, Serialize};

/// `sim.interaction`'s params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InteractionParams {
    /// The local user (0 to 3, default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<u32>,
    /// Vehicles and weapons whose origin is within this many world units
    /// of the unit (default [`InteractionParams::RADIUS`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
}

impl InteractionParams {
    pub const RADIUS: f32 = 6.0;
}

/// `sim.interaction`'s answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InteractionReply {
    pub user: u32,
    /// The user's unit; `null` between lives (then nothing below is read).
    pub unit: Option<String>,
    /// The unit's sight point as `0xcafc0` gives it on foot: its origin
    /// raised by the biped's standing to crouching camera height.
    pub eye: Option<[f32; 3]>,
    /// The unit's aim (unit `+0x168`), the vector the facing test uses.
    pub aim: Option<[f32; 3]>,
    /// The record the search chose this tick; `null` when none.
    pub record: Option<Record>,
    /// The prompt's text while the user's HUD shows it.
    pub prompt: Option<String>,
    /// Vehicles near the unit, nearest first.
    pub vehicles: Vec<VehicleGates>,
    /// Weapons lying near the unit (no parent), nearest first.
    pub weapons: Vec<WeaponReach>,
}

/// The interaction record (`[0x4ed284] + user * 0x94 + 0x80`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// The kind word at `+0`: 1 or 7 a weapon pickup, 4 to 6 a seat,
    /// 8 a vehicle's other branch.
    pub kind: u16,
    /// `weapon`, `seat` or `other`.
    pub what: String,
    /// The byte at `+2`: the seat index for a seat; for a weapon the
    /// pickup flags (1 add, 2 swap, 4 and 8 dual wield).
    pub detail: u8,
    /// The object at `+4`.
    pub object: String,
}

/// One vehicle's seats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VehicleGates {
    pub id: String,
    /// The unit's origin to the vehicle's.
    pub distance: f32,
    pub seats: Vec<SeatGates>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeatGates {
    pub index: u16,
    /// `driver`, `gunner` or `passenger`.
    pub role: String,
    /// The unit riding it.
    pub rider: Option<String>,
    /// The seat boards the seat of this index (vehicle tag seat flag
    /// bit 11).
    pub boards: Option<u16>,
    /// Each entry point the engine tests; none when the seat is never
    /// offered (flag bit 16, or a boarding seat with no target).
    pub entries: Vec<EntryGate>,
}

/// One entry point against the tests of `0xc9040`. Angles in degrees.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntryGate {
    /// The entry marker's world position (the vehicle's origin when the
    /// seat names no marker).
    pub at: [f32; 3],
    /// The eye to the entry point, against `entry_radius` (seat `+0x98`).
    pub distance: f32,
    pub radius: f32,
    /// The aim to the entry point, against `entry_marker_facing_angle`
    /// (seat `+0xa0`).
    pub aim_angle: f32,
    pub aim_limit: f32,
    /// 180 less the angle between the marker's forward and the way to it,
    /// against `entry_marker_cone_angle` (seat `+0x9c`).
    pub approach_angle: f32,
    pub cone: f32,
    /// The unit's speed relative to the vehicle, against
    /// `maximum_relative_velocity` (seat `+0xa4`).
    pub relative_speed: f32,
    pub speed_limit: f32,
    /// The tests it fails: `distance`, `aim`, `cone`, `speed`. Empty when
    /// the point admits the unit.
    pub fails: Vec<String>,
}

/// One weapon against the reach of `0x151780`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeaponReach {
    pub id: String,
    /// The unit's bounding-sphere centre to the weapon's.
    pub distance: f32,
    /// The unit's bounding radius plus 0.3, and 0.1 more for a weapon
    /// with a multiplayer type (`weap +0x290`).
    pub reach: f32,
    pub in_reach: bool,
}
