//! `firefight.*`: the Firefight runtime of the loaded map
//! (docs/extensions/agent/agent-api.md, "firefight"; docs/formats/firefight/firefight.md,
//! "Interfaces"). Wire types only. Game methods: `session.methods` lists
//! them where the game registered them (`game::agent_methods`).
//!
//! [`Command`] has the shape of the director's own command
//! (`firefight::Command`, externally tagged, snake_case), so a call names a
//! command the way the host log writes it. The one difference is
//! [`Command::PlaceSquadAtPoint`], whose point is in world units here and in
//! fixed point in the log.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Method names.
pub mod method {
    /// The runtime: whether it runs and why not, the role, the director,
    /// the log head and the entries the engine refused ([`super::State`];
    /// no params).
    pub const STATE: &str = "firefight.state";
    /// Append one command to the host log, or hold or run the director
    /// ([`super::CommandParams`], [`super::CommandReply`]).
    pub const COMMAND: &str = "firefight.command";
    /// The loaded map's kit, read from its scenario ([`super::Kit`]; no
    /// params).
    pub const KIT: &str = "firefight.kit";

    pub const ALL: &[&str] = &[STATE, COMMAND, KIT];

    /// **Test waves** in a local Forge session: start a wave test, building
    /// the AI ground first when the running map does not hold it, or stop
    /// one ([`super::WavesTestParams`], [`super::WavesTestReply`];
    /// docs/extensions/forge/forge-firefight.md, "Test waves"). A `forge.*` method the
    /// Forge session registers, beside the Firefight runtime's.
    pub const WAVES_TEST: &str = "forge.waves.test";
}

// ---- firefight.state ----

/// What this machine does with the host log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Runs the director, writes the log and applies it.
    Host,
    /// A synchronous peer or a film's playback: applies what it receives.
    Replica,
    /// A distributed client: keeps the log and applies nothing.
    Client,
}

/// `firefight.state`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// The mode runs on this map.
    pub running: bool,
    /// What runs is a wave test in a Forge session, not a match
    /// (`forge.waves.test`): its `Lives` and `Respawn` are not applied, and
    /// its `Finish` ends the test.
    #[serde(default)]
    pub test: bool,
    /// Why it does not: the feature is off, no game, not a multiplayer
    /// game, or the start's refusal (a map without the kit names it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// The loaded map, as the runtime saw it at the game's start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// The team the actors are placed on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u8>,
    /// The director, on the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub director: Option<Director>,
    /// The host log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<Log>,
    /// The latest entries (and AI switch) the engine refused, oldest first.
    #[serde(default)]
    pub errors: Vec<Refusal>,
    /// Placements applied here whose slot showed no actor within 90 ticks
    /// (each also one row in `errors`).
    #[serde(default)]
    pub placements_unseen: u32,
    /// Hunt orders the host renewed for squads that had gone idle.
    #[serde(default)]
    pub hunt_renewals: u32,
    /// The players' drop pods; none until a match runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pods: Option<Pods>,
}

/// The players' drop pods (docs/formats/firefight/firefight.md, "Drop pods").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pods {
    /// Pods are on for this match: the Drop Pods setting is on and the kit
    /// has a pod and a start under open sky.
    pub on: bool,
    /// Why they are not, when the kit is the reason (the row is hidden).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<String>,
    /// Starts under open sky the kit has a fall for.
    pub open_starts: u32,
    /// Players dropped by pod.
    pub pod_spawns: u32,
    /// Players who spawned on foot, or whose drop stopped, by reason
    /// (`no_fall`, `blocked`, `no_free_pod`, `seat_refused`, `pod_gone`,
    /// `never_landed`, `gone`).
    #[serde(default)]
    pub pod_fallbacks: std::collections::BTreeMap<String, u32>,
    /// Squads that fell in a pod.
    #[serde(default)]
    pub squad_falls: u32,
    /// Squads placed on foot instead of by pod, by reason (`no_fall`,
    /// `no_free_pod`).
    #[serde(default)]
    pub squad_fallbacks: std::collections::BTreeMap<String, u32>,
    /// Squad pods parked again after their wreck.
    #[serde(default)]
    pub squad_reparks: u32,
}

/// The director's mode blob, summarised.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Director {
    /// `warmup`, `spawning`, `fighting`, `cleanup`, `intermission`, `bonus`
    /// or `done`.
    pub phase: String,
    /// The tick a warmup, intermission or bonus round lasts until, or a
    /// cleanup began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_tick: Option<u32>,
    /// Zero-based set (always 0 in a finite definition).
    #[serde(default)]
    pub set: u8,
    /// Zero-based round of the set.
    pub round: u8,
    pub wave: u8,
    /// Actors of the wave not placed yet, at the current player count.
    pub reserve: u16,
    /// Player teams: 1, or 2 that also fight each other.
    pub teams: u8,
    /// Each team's shared lives pool, by Firefight team (one entry with
    /// one team; unused when lives are not shared).
    pub pools: Vec<u16>,
    /// Each team's points, by Firefight team.
    pub scores: Vec<u32>,
    /// Enemy actors the director counts as alive, and the cap at the
    /// current player count (allies count toward the cap, not here).
    pub live_actors: u16,
    /// Ally actors alive, apart from the enemies.
    #[serde(default)]
    pub live_allies: u16,
    pub cap: u16,
    /// Players the runtime saw after the last tick.
    pub players: u8,
    /// Active skulls, by their definition names.
    pub skulls: Vec<String>,
    /// `firefight.command`'s `director: "hold"` is in force: the director
    /// is not stepped.
    pub held: bool,
}

/// A position in the host log.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Log {
    /// The head: the last entry's sequence number and tick (0 at genesis),
    /// and its hash in hex.
    pub seq: u32,
    pub tick: u32,
    pub hash: String,
    /// The sequence number of the last entry applied on this machine.
    pub applied: u32,
}

/// An entry, or the AI switch, the engine did not take.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// The entry's sequence number; none for the AI switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u32>,
    pub tick: u32,
    pub error: String,
}

// ---- firefight.command ----

/// `firefight.command`'s params: a command to append, a change to the
/// director, or both (the change first).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Command>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub director: Option<DirectorRun>,
}

/// Whether the host steps its director after each tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectorRun {
    /// Stop stepping it: only appended commands reach the game.
    Hold,
    /// Step it again.
    Run,
}

/// One director command, as the host log carries it.
/// A kind of drop ship (`firefight::ShipKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipKind {
    Phantom,
    Pelican,
}

/// How a dropped squad arrives (`firefight::Arrival`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arrival {
    #[default]
    Auto,
    Foot,
    Ship,
    Pod,
    /// By the Phantom, whatever the class's faction.
    Phantom,
    /// By the Pelican, whatever the class's faction.
    Pelican,
}

impl Arrival {
    fn is_auto(&self) -> bool {
        *self == Self::Auto
    }
}

/// A number of world units or radians in a command: an `f32` on the wire,
/// compared by its bits so a [`Command`] stays `Eq`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Real(pub f32);

impl PartialEq for Real {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for Real {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    PlaceSquad {
        slot: u8,
        class: String,
        count: u16,
        zone: u8,
        weapon_tier: u8,
    },
    /// `place_squad` with its starts around a point in place of the zone's
    /// firing positions, each on the ground under it, live ground included.
    /// The zone still names the squad's firing positions and orders.
    /// `firefight.command` reads a `place_squad` that carries `at` as this
    /// command, so a caller writes either name. The host log holds it as a
    /// `place_squad` whose `at` is in fixed point (`firefight::Spot`).
    PlaceSquadAtPoint {
        slot: u8,
        class: String,
        count: u16,
        /// The kit zone whose firing positions and orders the squad takes.
        /// Absent, the squad has none (`firefight::NO_ZONE` in the log): the
        /// only way on a kit with no zones.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<u8>,
        weapon_tier: u8,
        /// The point, in world units.
        at: [Real; 3],
        /// The radius the starts stay within, in world units: 0 to 32, 3
        /// when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        radius: Option<Real>,
        /// The yaw every start faces, in radians from +x towards +y.
        /// Absent, each start keeps the facing the kit authored.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        facing: Option<Real>,
    },
    /// `place_squad` by drop ship (up to the ship's free seats, the rest on
    /// foot), or on foot where the kit has no ship or path for the zone.
    DropSquad {
        slot: u8,
        class: String,
        count: u16,
        zone: u8,
        weapon_tier: u8,
        /// `pod`: the squad falls in a pod and is placed when it lands.
        #[serde(default, skip_serializing_if = "Arrival::is_auto")]
        arrival: Arrival,
        /// The kind of ship that flies it in.
        ship: ShipKind,
    },
    /// `drop_squad` to a point in place of a zone's fall or path: a pod falls
    /// to the ground under the point, a ship flies a straight approach from
    /// the play volume's edge, hovers over the point, unloads and leaves.
    /// The squad is placed around the point as `place_squad_at_point`
    /// places it. `firefight.command` reads a `drop_squad` that carries `at`
    /// as this command. The host log holds a `drop_squad_at` whose `at` is
    /// in fixed point.
    DropSquadAtPoint {
        slot: u8,
        class: String,
        count: u16,
        /// Absent, the squad has no zone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<u8>,
        weapon_tier: u8,
        #[serde(default, skip_serializing_if = "Arrival::is_auto")]
        arrival: Arrival,
        /// The kind of ship that flies it in: absent, the Pelican for the
        /// `pelican` arrival and the Phantom for any other.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ship: Option<ShipKind>,
        /// The point, in world units.
        at: [Real; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        radius: Option<Real>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        facing: Option<Real>,
    },
    /// The drop ship's hover hold.
    ShipHover {
        ship: ShipKind,
        on: bool,
    },
    /// Everyone aboard the drop ship leaves.
    ShipUnload {
        ship: ShipKind,
    },
    /// The drop ship flies from the zone's hover point out along its path.
    ShipLeave {
        ship: ShipKind,
        zone: u8,
    },
    /// Two teams, after a `place_squad`: the Firefight team the squad is
    /// sent at; its `hunt` goes to that team's base.
    Target {
        slot: u8,
        team: u8,
    },
    /// After the `place_squad` of an allied squad: the Firefight team it
    /// serves; the actors join its players and hold its base.
    Ally {
        slot: u8,
        team: u8,
    },
    Hunt {
        slot: u8,
    },
    EraseSquad {
        slot: u8,
    },
    /// An endless definition's zero-based set begins.
    Set {
        index: u8,
    },
    Round {
        index: u8,
    },
    Wave {
        index: u8,
    },
    Skull {
        id: Skull,
        on: bool,
    },
    Lives {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        player: Option<u8>,
        pool: u16,
    },
    /// A team's shared pool, with two teams.
    TeamLives {
        team: u8,
        pool: u16,
    },
    Score {
        player: u8,
        points: u32,
        reason: ScoreReason,
    },
    Respawn {
        player: u8,
    },
    /// The bonus round starts (`on`, for `ticks`) or ends.
    Bonus {
        on: bool,
        ticks: u32,
    },
    Finish {
        outcome: Outcome,
    },
}

/// The skulls a definition names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skull {
    Assassins,
    Thunderstorm,
    Famine,
    BlackEye,
    Ghost,
    Catch,
    /// The bonus round's: a director rule, no engine skull.
    Iron,
    Mythic,
    Angry,
    LowGravity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoreReason {
    Kill,
    Assist,
    /// A kill of a player on the other team (two teams).
    PlayerKill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Won,
    Lost,
    /// Two teams: this Firefight team won.
    TeamWon { team: u8 },
    /// Two teams: level on score and lives.
    Draw,
}

/// `firefight.command`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CommandReply {
    /// The appended entry: its sequence number and the tick it applies at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appended: Option<Appended>,
    /// Whether the director is held now.
    pub held: bool,
    /// The log after the call.
    pub log: Log,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appended {
    pub seq: u32,
    pub tick: u32,
}

// ---- firefight.kit ----

/// `firefight.kit`'s answer: the kit as the scenario holds it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Kit {
    /// The scenario carries the kit (an `ff_slot_NN` squad).
    pub kit: bool,
    /// Each slot's scenario squad index, `null` where the kit has none.
    #[serde(default)]
    pub slots: Vec<Option<u16>>,
    /// The team the first slot's squad is authored on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u8>,
    #[serde(default)]
    pub zones: Vec<KitZone>,
    /// Each class the kit maps, to its character palette row.
    #[serde(default)]
    pub classes: BTreeMap<String, u16>,
    /// Each player team's base point, by Firefight team: base 0 is the
    /// home base. A squad's hunt goes to its target team's base.
    #[serde(default)]
    pub bases: Vec<[f32; 3]>,
    /// Rows in the scenario's character palette.
    pub characters: u16,
    /// The scenario orders the kit authors for hunting, by base
    /// (`ff_hunt_00`, `ff_hunt_01`), `null` for a base without one.
    #[serde(default)]
    pub hunt_orders: Vec<Option<u16>>,
    /// Each base's hold order, `ff_hold_NN`, the same way; empty on a kit
    /// that predates allies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hold_orders: Vec<Option<u16>>,
    /// The drop ships the kit parks, one a kind it carries.
    #[serde(default)]
    pub ships: Vec<KitShip>,
    /// The drop pods the kit parks and the falls it authors.
    #[serde(default)]
    pub pods: KitPods,
    /// The kit authors no drop zone (the open kit): squads are placed and
    /// dropped at points (`place_squad` and `drop_squad` with `at`), and
    /// the director places none of its own.
    #[serde(default)]
    pub open: bool,
    /// The play volume, its least and greatest corner in world units (the
    /// loaded structure's world box): a ship flies to a point inside its
    /// sides. Absent when the box cannot be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<[[f32; 3]; 2]>,
}

/// One drop ship the kit carries (`ff_ship_<kind>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KitShip {
    pub kind: ShipKind,
    /// A `drop_squad` with this ship can fly: the ship is parked, and a
    /// zone has a path cleared for it or the kit gives its `volume` (a
    /// `drop_squad` with `at` flies to a point with no path).
    pub ready: bool,
    /// Drop zones whose `ff_path_NN` has a hover point for this kind.
    pub zones_with_path: usize,
}

/// The kit's drop pods (docs/formats/firefight/firefight.md, "Drop pods").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KitPods {
    /// Parked squad pods: `ff_pod_NN` and the Flood's `ff_fpod_NN`.
    pub squad: usize,
    /// Parked player pods, `ff_ppod_NN`.
    pub player: usize,
    /// Drop zones with a fall, `ff_fall_NN`.
    pub falls: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KitZone {
    /// The scenario zone index.
    pub index: u16,
    /// Its first area's mean.
    pub point: [f32; 3],
    /// Its firing positions: where a squad placed there starts.
    pub starts: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn commands_take_the_host_logs_shape_and_nothing_else() {
        for value in [
            json!({"place_squad": {"slot": 0, "class": "elite", "count": 2, "zone": 1, "weapon_tier": 0}}),
            json!({"drop_squad": {"slot": 0, "class": "elite", "count": 2, "zone": 1, "weapon_tier": 0, "ship": "pelican"}}),
            json!({"drop_squad": {"slot": 1, "class": "flood", "count": 3, "zone": 2, "weapon_tier": 0, "arrival": "pod", "ship": "phantom"}}),
            json!({"drop_squad": {"slot": 2, "class": "elite", "count": 2, "zone": 0, "weapon_tier": 0, "arrival": "pelican", "ship": "pelican"}}),
            json!({"drop_squad": {"slot": 3, "class": "marine", "count": 2, "zone": 0, "weapon_tier": 0, "arrival": "phantom", "ship": "phantom"}}),
            json!({"ship_hover": {"ship": "phantom", "on": true}}),
            json!({"ship_unload": {"ship": "pelican"}}),
            json!({"ship_leave": {"ship": "phantom", "zone": 1}}),
            json!({"target": {"slot": 0, "team": 1}}),
            json!({"ally": {"slot": 0, "team": 1}}),
            json!({"hunt": {"slot": 3}}),
            json!({"erase_squad": {"slot": 0}}),
            json!({"set": {"index": 2}}),
            json!({"round": {"index": 1}}),
            json!({"wave": {"index": 4}}),
            json!({"bonus": {"on": true, "ticks": 1800}}),
            json!({"skull": {"id": "low_gravity", "on": true}}),
            json!({"skull": {"id": "black_eye", "on": false}}),
            json!({"skull": {"id": "iron", "on": true}}),
            json!({"lives": {"pool": 3}}),
            json!({"lives": {"player": 1, "pool": 2}}),
            json!({"team_lives": {"team": 1, "pool": 9}}),
            json!({"score": {"player": 0, "points": 50, "reason": "assist"}}),
            json!({"score": {"player": 2, "points": 50, "reason": "player_kill"}}),
            json!({"respawn": {"player": 0}}),
            json!({"finish": {"outcome": "won"}}),
            json!({"finish": {"outcome": {"team_won": {"team": 1}}}}),
            json!({"finish": {"outcome": "draw"}}),
        ] {
            let command: Command = from_value(value.clone()).unwrap();
            assert_eq!(to_value(command).unwrap(), value);
        }
        for value in [
            json!({"hunt": {"slot": 3, "zone": 1}}),
            json!({"skip_wave": {}}),
            json!({"skull": {"id": "blind", "on": true}}),
            json!({"bonus": {"on": true}}),
            json!({"finish": {"outcome": "tie"}}),
            json!({"finish": {"outcome": {"team_won": {}}}}),
            json!({"target": {"slot": 0}}),
            json!({"team_lives": {"pool": 3}}),
            json!({"respawn": {}}),
        ] {
            assert!(from_value::<Command>(value.clone()).is_err(), "{value}");
        }
    }

    #[test]
    fn a_squad_at_a_point_names_it_in_world_units() {
        let value = json!({"place_squad_at_point": {
            "slot": 2, "class": "grunt", "count": 4, "zone": 1, "weapon_tier": 0,
            "at": [12.5, -3.0, 7.25], "radius": 2.0, "facing": 1.5,
        }});
        let command: Command = from_value(value.clone()).unwrap();
        assert_eq!(
            command,
            Command::PlaceSquadAtPoint {
                slot: 2,
                class: "grunt".into(),
                count: 4,
                zone: Some(1),
                weapon_tier: 0,
                at: [Real(12.5), Real(-3.0), Real(7.25)],
                radius: Some(Real(2.0)),
                facing: Some(Real(1.5)),
            }
        );
        assert_eq!(to_value(command).unwrap(), value);
        // The radius and the facing are optional; whole numbers are numbers.
        let bare = json!({"place_squad_at_point": {"slot": 2, "class": "grunt", "count": 4, "zone": 1, "weapon_tier": 0, "at": [12, -3, 7]}});
        let Command::PlaceSquadAtPoint { at, radius: None, facing: None, .. } = from_value(bare).unwrap() else {
            panic!("a place_squad_at_point");
        };
        assert_eq!(at, [Real(12.0), Real(-3.0), Real(7.0)]);
        // A point is three numbers, and a plain `place_squad` takes none:
        // `firefight.command` renames one that carries `at` first.
        for value in [
            json!({"place_squad_at_point": {"slot": 2, "class": "grunt", "count": 4, "zone": 1, "weapon_tier": 0}}),
            json!({"place_squad_at_point": {"slot": 2, "class": "grunt", "count": 4, "zone": 1, "weapon_tier": 0, "at": [1, 2]}}),
            json!({"place_squad_at_point": {"slot": 2, "class": "grunt", "count": 4, "zone": 1, "weapon_tier": 0, "at": [1, 2, null]}}),
            json!({"place_squad": {"slot": 2, "class": "grunt", "count": 4, "zone": 1, "weapon_tier": 0, "at": [1, 2, 3]}}),
        ] {
            assert!(from_value::<Command>(value.clone()).is_err(), "{value}");
        }
        // Compared by bits: a command with a point is equal to itself.
        assert_eq!(Real(f32::NAN), Real(f32::NAN));
        assert_ne!(Real(0.0), Real(-0.0));
    }

    #[test]
    fn a_placement_at_a_point_may_name_no_zone_and_a_drop_takes_a_point() {
        // No zone: the only way on a kit with none.
        let bare = json!({"place_squad_at_point": {"slot": 0, "class": "elite", "count": 2, "weapon_tier": 0, "at": [1, 2, 3]}});
        let Command::PlaceSquadAtPoint { zone: None, .. } = from_value(bare.clone()).unwrap() else {
            panic!("a place_squad_at_point with no zone");
        };
        assert_eq!(to_value(from_value::<Command>(bare.clone()).unwrap()).unwrap()["place_squad_at_point"].get("zone"), None);

        let value = json!({"drop_squad_at_point": {
            "slot": 3, "class": "elite", "count": 4, "weapon_tier": 1,
            "arrival": "pod", "at": [400.5, 50.0, 3.0], "radius": 2.0,
        }});
        let command: Command = from_value(value.clone()).unwrap();
        assert_eq!(
            command,
            Command::DropSquadAtPoint {
                slot: 3,
                class: "elite".into(),
                count: 4,
                zone: None,
                weapon_tier: 1,
                arrival: Arrival::Pod,
                ship: None,
                at: [Real(400.5), Real(50.0), Real(3.0)],
                radius: Some(Real(2.0)),
                facing: None,
            }
        );
        assert_eq!(to_value(command).unwrap(), value);
        // A ship, a zone and a facing may be named; the arrival is auto
        // when absent; the point is not optional.
        let full = json!({"drop_squad_at_point": {
            "slot": 3, "class": "elite", "count": 4, "zone": 2, "weapon_tier": 1,
            "ship": "pelican", "at": [1, 2, 3], "facing": 0.5,
        }});
        let Command::DropSquadAtPoint { zone: Some(2), arrival: Arrival::Auto, ship: Some(ShipKind::Pelican), .. } =
            from_value(full).unwrap()
        else {
            panic!("a drop_squad_at_point");
        };
        let no_point = json!({"drop_squad_at_point": {"slot": 3, "class": "elite", "count": 4, "weapon_tier": 1}});
        assert!(from_value::<Command>(no_point).is_err());
        // The plain drop takes no point: `firefight.command` renames one
        // that carries `at` first.
        let plain = json!({"drop_squad": {"slot": 3, "class": "elite", "count": 4, "zone": 0, "weapon_tier": 1, "ship": "phantom", "at": [1, 2, 3]}});
        assert!(from_value::<Command>(plain).is_err());
    }

    #[test]
    fn command_params_take_a_command_a_director_change_or_both() {
        let p: CommandParams =
            from_value(json!({"command": {"respawn": {"player": 0}}, "director": "hold"})).unwrap();
        assert_eq!(p.command, Some(Command::Respawn { player: 0 }));
        assert_eq!(p.director, Some(DirectorRun::Hold));
        let p: CommandParams = from_value(json!({"director": "run"})).unwrap();
        assert_eq!(p.director, Some(DirectorRun::Run));
        assert!(from_value::<CommandParams>(json!({"director": "pause"})).is_err());
        assert!(from_value::<CommandParams>(json!({"op": "respawn"})).is_err());
    }
}

// ---- forge.waves.test ----

/// `forge.waves.test`'s params: none starts a test, `stop` stops one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WavesTestParams {
    #[serde(default)]
    pub stop: bool,
}

/// `forge.waves.test`'s answer: once the test has started or stopped, or
/// at once when the ground must be built first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WavesTestReply {
    /// A wave test runs now.
    pub testing: bool,
    /// The running map does not hold the current AI ground: it is being
    /// built, and the test starts once the map is reloaded onto it
    /// (`firefight.state`'s `test` says when).
    #[serde(default)]
    pub building: bool,
    /// A stop found a test to stop.
    #[serde(default)]
    pub stopped: bool,
    /// The wave set the test plays, by its name and `Def::id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// How many game ticks `forge.waves.test` waits for its answer: the
/// runtime takes a start or a stop at its next tick boundary.
pub const WAVES_TEST_WAIT_TICKS: u64 = 30;

#[cfg(test)]
mod kit_tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn a_kit_reports_its_ships_and_pods_and_an_older_answer_has_none() {
        let kit = Kit {
            kit: true,
            ships: vec![KitShip { kind: ShipKind::Pelican, ready: false, zones_with_path: 0 }],
            pods: KitPods { squad: 4, player: 8, falls: 5 },
            ..Kit::default()
        };
        let v = to_value(&kit).unwrap();
        assert_eq!(v["ships"], json!([{"kind": "pelican", "ready": false, "zones_with_path": 0}]));
        assert_eq!(v["pods"], json!({"squad": 4, "player": 8, "falls": 5}));
        assert_eq!(from_value::<Kit>(v).unwrap(), kit);
        let old: Kit = from_value(json!({"kit": true, "characters": 1})).unwrap();
        assert!(old.ships.is_empty());
        assert_eq!(old.pods, KitPods::default());
    }

    #[test]
    fn an_open_kit_says_so_and_gives_the_play_volume() {
        let kit = Kit {
            kit: true,
            open: true,
            volume: Some([[-32.0, -224.0, -32.0], [1312.0, 224.0, 160.0]]),
            ..Kit::default()
        };
        let v = to_value(&kit).unwrap();
        assert_eq!(v["open"], json!(true));
        assert_eq!(v["zones"], json!([]));
        assert_eq!(v["volume"], json!([[-32.0, -224.0, -32.0], [1312.0, 224.0, 160.0]]));
        assert_eq!(from_value::<Kit>(v).unwrap(), kit);
        // A kit with zones, and an answer with no box read.
        let zoned: Kit = from_value(json!({"kit": true, "characters": 1})).unwrap();
        assert!(!zoned.open);
        assert!(to_value(&zoned).unwrap().get("volume").is_none());
    }
}
