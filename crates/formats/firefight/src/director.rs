//! The Firefight director's interface: the [`Settings`] a match starts
//! with, the [`Command`]s the script answers with, and the [`State`] the
//! mode blob is made of. The director itself is the handwritten rules
//! script ([`crate::script::load`]) run on the rules runtime by
//! `game::rules::firefight::FirefightHost`, which reads the game each tick
//! (`GameState`). It reads no clock, touches no game memory and draws only
//! from its own generator, so the same definition, settings and game
//! sequence always give the same commands.
//! See `docs/formats/firefight/firefight.md`, "The director as a rules script".

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::scoring::ScoreReason;
use crate::spot::Spot;
use crate::{Arrival, Difficulty, MAX_TEAMS, ShipKind, Skull};

/// Squad slots the kit provides on every map.
pub const SQUAD_SLOTS: usize = 16;

/// The zone of a placement that names none. Only a placement at a point
/// may ([`Command::PlaceSquad`] with `at`, [`Command::DropSquadAt`]): its
/// squad then has no zone, so no firing positions of the kit's. On a kit
/// with no zones (the open kit) every placement is one.
pub const NO_ZONE: u8 = u8::MAX;

/// Match options chosen in Game Setup or by the hopper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The match seed from the session data.
    pub seed: u64,
    pub difficulty: Difficulty,
    /// Skulls on from the start, beside the definition's round schedule.
    pub skulls: BTreeSet<Skull>,
}

/// A player killed by a player (`SimEvent` kill of a player's unit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerKill {
    /// The credited player's roster slot; none for a fall or the AI.
    pub killer: Option<u8>,
    pub victim: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kill {
    /// The kit class of the killed actor's character.
    pub class: String,
    /// The credited player's roster slot.
    pub killer: Option<u8>,
    /// A second player who damaged the actor in its last five seconds.
    pub assist: Option<u8>,
}

/// A director command; the host log carries each as `Entry<Command>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    PlaceSquad {
        slot: u8,
        class: String,
        count: u16,
        zone: u8,
        weapon_tier: u8,
        /// Where the squad starts in place of the zone's firing positions:
        /// around a point, each start on the ground under it. The zone
        /// still names the squad's firing positions and orders, and may
        /// then be [`NO_ZONE`], for a squad with neither. Only the
        /// agent API's `firefight.command` makes one; the director's own
        /// placements have none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Spot>,
    },
    /// `PlaceSquad` by drop ship: the ship flies in over the zone and the
    /// squad is placed into it, up to its free seats; the rest of the squad
    /// is placed on foot. The host falls back to `PlaceSquad` when the kit
    /// has no ship or no path for the zone. By pod the squad is placed at
    /// the pod's landing, as a later `PlaceSquad`.
    DropSquad {
        slot: u8,
        class: String,
        count: u16,
        zone: u8,
        weapon_tier: u8,
        /// `Pod`: the squad falls in a pod and is placed when it lands
        /// (the host then logs a `PlaceSquad`); `Ship` and `Auto`: the
        /// drop ship's.
        #[serde(default, skip_serializing_if = "Arrival::is_auto")]
        arrival: Arrival,
        /// The kind of ship that flies it in (`Ship` and `Auto`).
        ship: ShipKind,
    },
    /// `DropSquad` to a point in place of a zone's fall or path: a pod falls
    /// to the ground under the point and the squad is placed around it when
    /// it lands (a `PlaceSquad` with this `at`); a ship flies a straight
    /// approach to hover over the point (`spot::Route`), and the host logs
    /// its `ShipUnload`, its `ShipLeave` and its `ShipHover` off as each
    /// comes due. `zone` may be [`NO_ZONE`]. Only the agent API's
    /// `firefight.command` makes one.
    DropSquadAt {
        slot: u8,
        class: String,
        count: u16,
        zone: u8,
        weapon_tier: u8,
        #[serde(default, skip_serializing_if = "Arrival::is_auto")]
        arrival: Arrival,
        ship: ShipKind,
        at: Spot,
    },
    /// The ship's hover hold (`VEHICLE_HOVER`), on while it flies a drop.
    ShipHover {
        ship: ShipKind,
        on: bool,
    },
    /// Everyone aboard leaves (`VEHICLE_UNLOAD`).
    ShipUnload {
        ship: ShipKind,
    },
    /// The ship flies from the zone's hover point out along its run-out. With
    /// [`NO_ZONE`] it leaves the point it last flew to (`DropSquadAt`), on
    /// along its approach.
    ShipLeave {
        ship: ShipKind,
        zone: u8,
    },
    /// With two teams, right after a `PlaceSquad`: the Firefight team the
    /// squad is sent at. Its cleanup `Hunt` goes to that team's base. With
    /// one team there is no `Target` and every squad's target is team 0.
    Target {
        slot: u8,
        team: u8,
    },
    /// Right after the `PlaceSquad` of an allied squad
    /// ([`crate::Round::allies`]): the Firefight team it serves. The actors
    /// join that team's players and hold its base.
    Ally {
        slot: u8,
        team: u8,
    },
    /// Send the squad at the players (cleanup): at its target's base.
    Hunt {
        slot: u8,
    },
    EraseSquad {
        slot: u8,
    },
    /// The zero-based set starts (endless definitions only). Right after it
    /// the previous set's round skulls switch off (the match's own stay) and
    /// the set's skull switches on, then its first `Round` follows.
    Set {
        index: u8,
    },
    /// The zero-based round of the current set starts.
    Round {
        index: u8,
    },
    /// The zero-based wave of the current round starts.
    Wave {
        index: u8,
    },
    Skull {
        id: Skull,
        on: bool,
    },
    /// The shared pool (one team), or one player's count when lives are
    /// not shared.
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
    Finish {
        outcome: Outcome,
    },
    /// The bonus round starts (`on`, for `ticks`) or ends. Its squads are
    /// ordinary `PlaceSquad`s; no `Respawn` is issued between the two.
    Bonus {
        on: bool,
        ticks: u32,
    },
    /// The HUD's mode blob after the host's step
    /// (docs/formats/firefight/firefight.md, "The HUD"), when it changed. The host's
    /// runtime appends it, not the director (no script makes it), so a
    /// replica and a film's playback draw the host's HUD from the log.
    ModeState {
        blob: Vec<u8>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The last round's boss wave was cleared (one team, finite set).
    Won,
    /// Every player was dead with no lives left (one team, or the only
    /// team present of two).
    Lost,
    /// Two teams: the other team ran out of lives, or this team led when
    /// the last round was cleared.
    TeamWon { team: u8 },
    /// Two teams: level on score and on lives left at the end.
    Draw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Before the first wave, until the tick given.
    Warmup {
        until: u32,
    },
    /// Squads of the wave are still in the reserve.
    Spawning,
    /// Every squad is placed and enough actors are alive.
    Fighting,
    /// The last few actors hunt the players; the rest is erased at the deadline.
    Cleanup {
        since: u32,
    },
    /// Between waves or rounds, until the tick given.
    Intermission {
        until: u32,
    },
    /// The bonus round, which ends at the tick given or when every player
    /// is dead.
    Bonus {
        until: u32,
    },
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Free,
    /// A placed squad. `alive` is the count until the host first reports
    /// actors, then the lowest count reported.
    Placed {
        count: u16,
        alive: u16,
        seen: bool,
        placed_at: u32,
        /// The Firefight team the squad is sent at (0 with one team).
        target: u8,
        /// An allied squad ([`crate::Round::allies`]): not counted for the
        /// wave's clear, never erased by a cleanup, not scored.
        #[serde(default)]
        ally: bool,
    },
    /// Erased; free once the host reports it empty or the timeout passes.
    Draining {
        since: u32,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerState {
    /// The player's own lives when lives are not shared.
    pub lives: u16,
    /// A respawn was issued and the player has not been seen alive since.
    pub respawning: bool,
    /// The player's Firefight team, fixed when the director first sees
    /// the player (0 with one team).
    pub team: u8,
}

/// The director's whole state: the mode blob.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub phase: Phase,
    /// The zero-based set (always 0 in a finite definition).
    pub set: u8,
    pub round: u8,
    pub wave: u8,
    /// The next squad of the wave to place; the rest is the reserve.
    pub next_squad: u8,
    /// Actors placed so far in this wave.
    pub wave_actors: u16,
    pub slots: [Slot; SQUAD_SLOTS],
    /// Each team's shared pool (unused when lives are not shared). With
    /// one team the second stays 0.
    pub pools: [u16; MAX_TEAMS],
    /// Each team's points: the sum of its players' `Score` commands.
    pub scores: [u32; MAX_TEAMS],
    pub players: BTreeMap<u8, PlayerState>,
    pub skulls: BTreeSet<Skull>,
    pub rng: u64,
    pub started: bool,
}

/// The Firefight team of a game team: 0 with one team; with two, game
/// team 0 is the first and every other team the second.
pub fn firefight_team(teams: u8, game_team: u8) -> u8 {
    u8::from(teams > 1 && game_team != 0)
}
