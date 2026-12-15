//! The Firefight host runtime (docs/formats/firefight/firefight.md, "The host runtime").
//!
//! [`Host::start`] runs at map load: it refuses a map without the kit,
//! admits the definition against the kit's classes, and picks a team for
//! the actors that no player holds and that is not a player team (0, and 1
//! with two teams). Each tick the caller runs
//! [`Host::pre_tick`] before the game tick, which applies the host log's
//! due entries in sequence order, and [`Host::post_tick`] after it, which
//! reads the game into a [`GameState`], steps the director and appends its commands for the
//! next tick. Only machines that run the simulation of record apply
//! entries: a distributed client applies none and checks the actor
//! channel's digest instead (`crate::actor_net::client`). The director never touches the game; every change goes through a
//! [`Game`] entry.
//!
//! [`Host::start_test`] starts a wave test in a Forge session
//! (docs/extensions/forge/forge-firefight.md, "Test waves"): the host of a match over
//! the same game, whose `apply` has a test arm. `Lives`, `TeamLives` and
//! `Respawn` are not applied (the session's variant respawns players as it
//! does), and `Finish` ends the test, not the game ([`Host::take_test_end`]).

use std::collections::{BTreeMap, BTreeSet};

use ::firefight::director::{Kill, Phase, SQUAD_SLOTS, State, firefight_team};
use ::firefight::spot::hover_height;
use ::firefight::{
    Arrival, Command, Def, Limits, MAX_TEAMS, NO_ZONE, Outcome, PlayerKill, Route, ScoreReason,
    Settings, Skull, Spot,
};
use host_log::{Entry, Log, LogHead, Sha256};

use ::firefight::ShipKind;

use super::guest::PodFall;
use crate::rules::firefight::{
    FirefightHost, GameState, KindSeen, PlayerSeen, PodsSeen, ShipSeen, ZoneSeen,
};
use crate::rules::runtime::Runtime as RulesRuntime;
use super::ship::{Boarding, FLY_TICKS, Launch, Ship, ShipPath, UNLOAD_TICKS};
use super::squad_pods::{Fallback, Falling, Kind, SquadPods};
use crate::actor_net::squads::{Placement, SquadEntry, SquadOp};

/// Teams a game can hold.
pub const TEAMS: u8 = 8;
/// Zone distances are reported in hundredths of a world unit.
pub const DISTANCE_SCALE: f32 = 100.0;
/// The author of an entry the operator appended ([`Host::append`]).
pub const OPERATOR: &str = "agent";

/// What this machine does with the host log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The distributed server, or the host of a synchronous session: runs
    /// the director, writes the log and applies it.
    Host,
    /// A synchronous peer, or a film's playback: applies the entries it
    /// receives and never runs the director.
    Replica,
    /// A distributed client: runs no director and applies nothing. Its
    /// bodies come from replication, the mode state and the host's log
    /// head from the actor channel.
    Client,
}

impl Role {
    /// The machine runs the actors, so it applies entries and needs AI on.
    pub fn applies(self) -> bool {
        !matches!(self, Role::Client)
    }
}

/// The two AI globals bytes `ai_update` gates on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiGlobals {
    /// `+0`, the script's `ai` switch.
    pub on: bool,
    /// `+1`, set once AI is set up for the map.
    pub initialised: bool,
}

/// What the loaded map's kit provides (docs/formats/firefight/firefight.md, "The kit").
#[derive(Clone, Debug, PartialEq)]
pub struct Kit {
    /// The drop zones in kit order.
    pub zones: Vec<[f32; 3]>,
    /// Each class's map-local character tag slot.
    pub classes: BTreeMap<String, u16>,
    /// The team the kit's squads are authored on.
    pub team: u8,
    /// Each player team's base, by Firefight team: base 0 is the home
    /// base, base 1 the second team's. A squad's cleanup hunt goes to its
    /// target's base.
    pub bases: Vec<[f32; 3]>,
    /// The classes whose `auto` arrival is a pod: every one that is not
    /// Covenant.
    pub pod_classes: BTreeSet<String>,
    /// The Flood classes among them: they fall in the Flood pods, the rest
    /// in the insertion pods.
    pub flood_classes: BTreeSet<String>,
}

/// One player in the match, read after the game tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerView {
    /// The roster slot.
    pub slot: u8,
    pub alive: bool,
    pub team: u8,
    /// The player's unit position; none between lives.
    pub position: Option<[f32; 3]>,
}

/// One `SimEvent::ActorKilled` of the tick, with the killer resolved to a
/// roster slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KillSeen {
    /// The killed actor's map-local character tag slot.
    pub character: u16,
    pub killer: Option<u8>,
    /// A second player who damaged the actor in its last five seconds.
    pub assist: Option<u8>,
}

/// The running game, as the host runtime reads and changes it. Each write is
/// one engine entry; docs/formats/firefight/firefight.md, "Guest boundary", lists the
/// entries and which are traced.
pub trait Game: SquadEntry {
    /// The loaded map's kit, or none on a map without it.
    fn kit(&self) -> Option<Kit>;
    /// None before the AI globals exist.
    fn ai(&self) -> Option<AiGlobals>;
    /// Set the AI globals' on byte.
    fn switch_ai_on(&mut self) -> anyhow::Result<()>;
    fn players(&self) -> Vec<PlayerView>;
    /// Live actors in each kit squad slot.
    fn actors_by_squad(&self) -> [u16; SQUAD_SLOTS];
    /// Living actors in each kit squad slot whose combat status is 0 or 1
    /// (asleep or idle).
    fn actors_idle_by_squad(&self) -> [u16; SQUAD_SLOTS];
    /// Some player has line of sight to `point` (the AI's visibility test).
    fn sees(&self, point: [f32; 3]) -> bool;
    /// This tick's actor kills, in event order.
    fn kills(&self) -> Vec<KillSeen>;
    /// This tick's players killed (`SimEvent::Kill`), in event order, with
    /// the killer resolved to a roster slot.
    fn player_kills(&self) -> Vec<PlayerKill>;
    /// Add `points` to the player's score through the engine's score entry.
    fn credit_score(&mut self, player: u8, points: u32) -> anyhow::Result<()>;
    /// The shared pool (`player` none) or one player's lives.
    fn set_lives(&mut self, player: Option<u8>, pool: u16) -> anyhow::Result<()>;
    /// A team's shared pool, with two teams.
    fn set_team_lives(&mut self, team: u8, pool: u16) -> anyhow::Result<()>;
    fn respawn(&mut self, player: u8) -> anyhow::Result<()>;
    fn skull(&mut self, skull: Skull, on: bool) -> anyhow::Result<()>;
    /// End the game through the engine's own game end.
    fn end_game(&mut self, outcome: Outcome) -> anyhow::Result<()>;
    /// The entry whose engine calls follow, before [`Host::pre_tick`]
    /// applies it: a game that makes its calls later reports their errors
    /// by sequence number.
    fn begin_entry(&mut self, _seq: u32) {}
    /// `fly`: begin a ship's flight along its keyed path, which the host
    /// steps every tick (`ship`). A game that holds no ships refuses.
    fn fly(&mut self, _launch: Launch) -> anyhow::Result<()> {
        anyhow::bail!("this game flies no ships")
    }
    /// `place_squad_in`: place `min(count, free seats)` of the squad in the
    /// ship and the rest on foot (`ship::drop_squad`).
    fn drop_squad(&mut self, _boarding: Boarding) -> anyhow::Result<()> {
        anyhow::bail!("this game has no ships to place a squad in")
    }
    /// The kit's ship of `kind`, when it is a live vehicle in the world.
    fn ship(&self, _kind: ShipKind) -> Option<Ship> {
        None
    }
    /// The kind of ship each kit class arrives by: none for a class whose
    /// faction has no ship ([`ShipKind::for_faction`]).
    fn class_ships(&self) -> BTreeMap<String, Option<ShipKind>> {
        BTreeMap::new()
    }
    /// Each kit zone's flight path, in kit order; none for a zone the ship
    /// cannot fly to.
    fn paths(&self) -> Vec<Option<ShipPath>> {
        Vec::new()
    }
    /// `hover`: the ship's hover hold (`VEHICLE_HOVER`).
    fn hover(&mut self, _ship: u32, _on: bool) -> anyhow::Result<()> {
        anyhow::bail!("this game has no ships to hold")
    }
    /// `unload`: everyone aboard the ship leaves (`VEHICLE_UNLOAD`).
    fn unload(&mut self, _ship: u32) -> anyhow::Result<()> {
        anyhow::bail!("this game has no ships to unload")
    }
    /// The kit's squad pods, `ff_pod_NN` in order: each one's datum while
    /// it is a live vehicle in the world.
    fn squad_pods(&self) -> Vec<Option<u32>> {
        Vec::new()
    }
    /// How many of the last of [`Game::squad_pods`] are Flood pods.
    fn flood_pod_count(&self) -> usize {
        0
    }
    /// Each kit zone's fall, in kit order; none for a zone with no fall.
    fn falls(&self) -> Vec<Option<PodFall>> {
        Vec::new()
    }
    /// Put a pod back at its parking place.
    fn park_pod(&mut self, _pod: u32) -> anyhow::Result<()> {
        anyhow::bail!("this game has no pods to park")
    }
    /// The play volume's least and greatest corner (the loaded structure's
    /// world box): a ship flies to a point inside it from one of its
    /// sides. None when it cannot be read.
    fn world_box(&self) -> Option<[[f32; 3]; 2]> {
        None
    }
    /// `fall_at`: fly the pod down to the ground under `at`, live ground
    /// included, once that ground is found. A point with no ground under
    /// it refuses the entry, and [`Host::no_ground`] is told.
    fn fall_at(&mut self, _pod: u32, _at: Spot) -> anyhow::Result<()> {
        anyhow::bail!("this game has no pods to fall")
    }
    /// `drop_squad_at`: once there is ground under the placement's point,
    /// put the ship at the head of `fly_in` with its hover hold on, place
    /// the squad in it (the rest on foot around the point) and fly it in.
    /// A point with no ground refuses the entry and moves no ship, and
    /// [`Host::no_ground`] is told.
    fn drop_squad_at(&mut self, _boarding: Boarding, _fly_in: Vec<[f32; 3]>) -> anyhow::Result<()> {
        anyhow::bail!("this game has no ships to fly to a point")
    }
}

/// Why the mode does not start on this map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The loaded map does not carry the Firefight kit.
    NoKit,
    /// The definition is invalid or names a class the kit lacks.
    Def(::firefight::Refusal),
    /// The definition's rules script did not build or verify.
    Script(String),
    /// Every team is held by a player or is a player team.
    NoFreeTeam,
    /// Two player teams, and the kit marks fewer bases than that.
    Bases { have: usize, need: u8 },
    Log(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NoKit => f.write_str("the map does not carry the Firefight kit"),
            Refusal::Def(refusal) => write!(f, "the Firefight definition: {refusal}"),
            Refusal::Script(refusal) => write!(f, "the director script: {refusal}"),
            Refusal::NoFreeTeam => f.write_str("every team is held by a player"),
            Refusal::Bases { have, need } => write!(
                f,
                "the map's Firefight kit marks {have} bases, and {need} player teams need one each"
            ),
            Refusal::Log(error) => write!(f, "the host log: {error}"),
        }
    }
}

impl std::error::Error for Refusal {}

/// An entry the engine did not take, or a problem of no entry's (the AI
/// switch, an unseen placement, a refused wave).
#[derive(Debug)]
pub struct ApplyError {
    /// The entry's sequence number; none for a problem of no entry's.
    pub seq: Option<u32>,
    pub tick: u32,
    pub error: anyhow::Error,
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.seq {
            Some(seq) => write!(
                f,
                "host log entry {seq} at tick {}: {}",
                self.tick, self.error
            ),
            None => write!(f, "at tick {}: {}", self.tick, self.error),
        }
    }
}

/// One `Score` command as the host's director credited it, with the class
/// of the actor a kill was for (docs/formats/firefight/firefight.md, "Scoring and
/// stats"). The host reports each to Live and the film.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credit {
    /// The tick the director stepped on.
    pub tick: u32,
    pub player: u8,
    pub points: u32,
    pub reason: ScoreReason,
    /// The class killed, on a kill the director scored by class.
    pub class: Option<String>,
}

/// How a match ended, as the host's director said so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub tick: u32,
    /// The definition's name.
    pub set: String,
    /// With two teams the winner is in it (`TeamWon { team }`).
    pub outcome: Outcome,
    /// Rounds whose last wave was cleared (an endless game counts every
    /// set's).
    pub rounds_cleared: u32,
    /// Sets played through, bonus round included (an endless game); a
    /// finite game is one set, cleared when it ends `Won`.
    pub sets_cleared: u32,
    /// Respawns the director has issued.
    pub lives_used: u32,
    /// The definition's player teams: 1, or 2.
    pub teams: u8,
    /// Each Firefight team's points; the second is 0 with one team.
    pub scores: [u32; MAX_TEAMS],
}

/// Where the match was when the director finished it, for [`Ended`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Progress {
    /// The rounds cleared before it ended, when it did not clear them all
    /// (an endless game counts every set's), and the definition's rounds in
    /// one set.
    round: u32,
    rounds: u32,
    /// The sets played through when it ended.
    sets: u32,
    /// The last round's last wave is cleared: no actor of it is alive.
    last_wave_cleared: bool,
    respawns: u32,
    teams: u8,
    scores: [u32; MAX_TEAMS],
}

/// One match on one machine.
pub struct Host {
    role: Role,
    /// The host's director (the definition's rules script on the VM); none
    /// on a replica or a client.
    director: Option<FirefightHost>,
    log: Log<Command>,
    /// The sequence number of the last applied entry.
    applied: u32,
    /// The bonus round is on (`Bonus { on }` applied): no respawn is made
    /// in it.
    bonus: bool,
    kit: Kit,
    by_character: BTreeMap<u16, String>,
    team: u8,
    /// The definition's player teams, on every role.
    teams: u8,
    ai_checked: bool,
    /// The director is not stepped (`firefight.command`'s hold).
    held: bool,
    /// Scores credited since the last [`Host::take_credits`].
    credits: Vec<Credit>,
    /// The result, once the director has issued `Finish`.
    ended: Option<Ended>,
    /// The director has finished the match (once).
    finished: bool,
    /// Respawn commands the director has issued.
    respawns: u32,
    /// The Firefight team each squad slot was last sent at (`Target`; 0
    /// with one team): its cleanup hunt goes to that team's base.
    targets: [u8; SQUAD_SLOTS],
    /// The mode blob of the last `ModeState` entry applied here.
    mode: Option<Vec<u8>>,
    /// The mode blob of the last `ModeState` entry the host appended.
    mode_sent: Option<Vec<u8>>,
    /// A wave test, not a match ([`Host::start_test`]).
    test: bool,
    /// The outcome of the test's `Finish`, until the runtime takes it.
    test_end: Option<Outcome>,
    /// Placements applied here whose slot has shown no actor yet: the slot
    /// to the tick it was applied and its class.
    unseen: BTreeMap<u8, (u32, String)>,
    /// Placements that showed no actor within [`UNSEEN_AFTER`] ticks.
    placements_unseen: u32,
    /// Their error rows, until the runtime takes them.
    unseen_errors: Vec<ApplyError>,
    /// The kit's squad pods, which squads fall in.
    pods: SquadPods,
    /// The current wave's placements on this machine and which of them
    /// the engine refused.
    wave: WavePlacements,
    /// Set when a wave's every placement was refused: the director is
    /// stopped there, so the wave is never counted as cleared.
    stopped: Option<String>,
    /// Its error row, until the runtime takes it.
    stop_error: Option<ApplyError>,
    /// A placement was made by the entry being applied.
    placed_now: bool,
    /// The tick each squad slot was last given its hunt order (a `Hunt`
    /// applied or appended, or a placement's own).
    last_hunt: [Option<u32>; SQUAD_SLOTS],
    /// Slots made allies (`Ally` applied, until the slot is placed again).
    allied: [bool; SQUAD_SLOTS],
    /// Slots erased (`EraseSquad` applied, until the slot is placed again).
    erased: [bool; SQUAD_SLOTS],
    /// Hunt orders the host renewed for squads gone idle.
    hunt_renewals: u32,
    /// Each ship kind's route to the point it last flew to
    /// (`DropSquadAt`): a `ShipLeave` with [`NO_ZONE`] flies out along it.
    routes: [Option<Route>; ShipKind::ALL.len()],
    /// Each ship kind's errand to a point, from the `DropSquadAt` that sent
    /// it to the `ShipHover` off that ends it.
    errands: [Option<Errand>; ShipKind::ALL.len()],
    /// Each ship kind's hover hold as the applied entries leave it: on
    /// while the ship is out.
    aloft: [bool; ShipKind::ALL.len()],
    /// What the entry being applied began that a point with no ground
    /// takes back.
    undo: Option<Undo>,
    /// The same for this tick's applied entries, by sequence number.
    undos: BTreeMap<u32, Undo>,
}

/// A ship's errand to a point: the tick it was sent, and how many of its
/// three later entries (the unload, the leaving, the hold's end) the host
/// has logged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Errand {
    sent: u32,
    logged: u8,
}

/// What an arrival at a point began before its ground was looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Undo {
    /// The squad of this slot took a pod.
    Pod { slot: u8 },
    /// The ship of this kind was sent.
    Ship { kind: ShipKind },
}

/// The placements of the wave under way: the sequence numbers of the
/// entries that placed a squad (on foot, by ship, or at a pod's landing),
/// and the engine's reason for each it refused. A `Wave` or `Bonus` entry
/// starts the next.
#[derive(Debug, Default)]
struct WavePlacements {
    round: u8,
    wave: u8,
    placed: BTreeSet<u32>,
    refused: BTreeMap<u32, String>,
}

impl WavePlacements {
    /// Every placement of the wave refused, and at least one made.
    fn all_refused(&self) -> bool {
        !self.placed.is_empty() && self.placed.len() == self.refused.len()
    }
}

/// Ticks after a placement is applied at which a slot with no actor counts
/// as a placement nobody sees: the director's slot timeout (3 s).
pub const UNSEEN_AFTER: u32 = 90;

/// Ticks a squad that has gone idle (combat status 0 or 1) is left before its
/// hunt order is renewed: a hunted squad runs for about 10 s and then
/// wanders, so the host sends `Hunt` again at most this often per slot (3 s).
pub const HUNT_RENEW: u32 = 90;

impl Host {
    /// Start the mode at map load, or refuse it.
    pub fn start(
        role: Role,
        def: Def,
        settings: Settings,
        game: &impl Game,
    ) -> Result<Self, Refusal> {
        // A kit with no drop zone (the open kit) starts: its squads are
        // placed at points.
        let kit = game.kit().ok_or(Refusal::NoKit)?;
        ::firefight::validate(&def, &Limits::new(kit.classes.keys().cloned()))
            .map_err(Refusal::Def)?;
        if def.teams > 1 && kit.bases.len() < usize::from(def.teams) {
            return Err(Refusal::Bases {
                have: kit.bases.len(),
                need: def.teams,
            });
        }
        let held: BTreeSet<u8> = game.players().iter().map(|p| p.team).collect();
        let team = actor_team(def.teams, kit.team, &held)?;
        let teams = def.teams;
        let genesis = genesis(&def, settings.seed)?;
        let log = Log::new(LogHead::genesis(genesis)).map_err(|e| Refusal::Log(e.to_string()))?;
        let director = match role {
            Role::Host => Some(
                RulesRuntime::start_firefight(def, settings)
                    .map_err(|refusal| Refusal::Script(refusal.to_string()))?,
            ),
            Role::Replica | Role::Client => None,
        };
        let by_character = kit
            .classes
            .iter()
            .map(|(class, &character)| (character, class.clone()))
            .collect();
        Ok(Self {
            role,
            director,
            log,
            applied: 0,
            bonus: false,
            kit,
            by_character,
            team,
            teams,
            ai_checked: false,
            held: false,
            credits: Vec::new(),
            ended: None,
            finished: false,
            respawns: 0,
            targets: [0; SQUAD_SLOTS],
            mode: None,
            mode_sent: None,
            test: false,
            test_end: None,
            unseen: BTreeMap::new(),
            placements_unseen: 0,
            unseen_errors: Vec::new(),
            pods: SquadPods::new(
                game.squad_pods().len() - game.flood_pod_count(),
                game.flood_pod_count(),
            ),
            wave: WavePlacements::default(),
            stopped: None,
            stop_error: None,
            placed_now: false,
            last_hunt: [None; SQUAD_SLOTS],
            allied: [false; SQUAD_SLOTS],
            erased: [false; SQUAD_SLOTS],
            hunt_renewals: 0,
            routes: [None; ShipKind::ALL.len()],
            errands: [None; ShipKind::ALL.len()],
            aloft: [false; ShipKind::ALL.len()],
            undo: None,
            undos: BTreeMap::new(),
        })
    }

    /// Start a wave test in a Forge session: the host of a match, on this
    /// machine, whose `Lives`, `TeamLives` and `Respawn` are not applied
    /// and whose `Finish` ends the test ([`Host::take_test_end`]).
    pub fn start_test(def: Def, settings: Settings, game: &impl Game) -> Result<Self, Refusal> {
        let mut host = Host::start(Role::Host, def, settings, game)?;
        host.test = true;
        Ok(host)
    }

    /// Whether this is a wave test, not a match.
    pub fn test(&self) -> bool {
        self.test
    }

    /// The outcome of the test's `Finish`, once: the runtime ends the test.
    pub fn take_test_end(&mut self) -> Option<Outcome> {
        self.test_end.take()
    }

    pub fn role(&self) -> Role {
        self.role
    }

    /// The team the actors are placed on.
    pub fn team(&self) -> u8 {
        self.team
    }

    /// The definition's player teams: 1, or 2.
    pub fn teams(&self) -> u8 {
        self.teams
    }

    /// The Firefight team each squad slot is sent at.
    pub fn targets(&self) -> &[u8; SQUAD_SLOTS] {
        &self.targets
    }

    pub fn log(&self) -> &Log<Command> {
        &self.log
    }

    pub fn head(&self) -> LogHead {
        self.log.head()
    }

    /// The director's mode blob, on the host.
    pub fn state(&self) -> Option<State> {
        self.director.as_ref().map(FirefightHost::state)
    }

    /// The director, on the host.
    pub fn director(&self) -> Option<&FirefightHost> {
        self.director.as_ref()
    }

    /// The sequence number of the last entry applied here.
    pub fn applied(&self) -> u32 {
        self.applied
    }

    /// The mode blob the last applied `ModeState` entry carried: what a
    /// replica or a film's playback draws (docs/formats/firefight/firefight.md, "The
    /// HUD").
    pub fn mode_state(&self) -> Option<&[u8]> {
        self.mode.as_deref()
    }

    /// On the host, after [`Host::post_tick`]: append the step's mode blob
    /// as a `ModeState` entry for the next tick, when it differs from the
    /// last one appended. Returns whether it appended. Elsewhere nothing is
    /// appended: the host writes the log.
    pub fn note_mode(&mut self, tick: u32, blob: &[u8]) -> Result<bool, host_log::Error> {
        if self.role != Role::Host || self.mode_sent.as_deref() == Some(blob) {
            return Ok(false);
        }
        let head = self.log.head();
        self.log.push(Entry {
            seq: head.next_seq()?,
            tick: tick.saturating_add(1).max(head.tick),
            author: None,
            op: Command::ModeState {
                blob: blob.to_vec(),
            },
            prev_hash: head.hash,
        })?;
        self.mode_sent = Some(blob.to_vec());
        Ok(true)
    }

    /// The squads' pods: the counters `firefight.state` reports.
    pub fn squad_pod_counts(&self) -> &super::squad_pods::Counts {
        self.pods.counts()
    }

    pub fn kit(&self) -> &Kit {
        &self.kit
    }

    /// Whether [`Host::post_tick`] leaves the director alone.
    pub fn held(&self) -> bool {
        self.held
    }

    /// Hold the director (only appended commands reach the game) or run it
    /// again. Refused where no director runs.
    pub fn set_held(&mut self, held: bool) -> anyhow::Result<()> {
        anyhow::ensure!(self.director.is_some(), "only the host runs the director");
        self.held = held;
        Ok(())
    }

    /// Append one command of the operator's (the agent API's
    /// `firefight.command`) on the host, to apply at `tick` or at the log
    /// head's tick if that is later. Its entry carries [`OPERATOR`] as
    /// the author, so the log tells it from the director's. Clients and
    /// replicas refuse: the host writes the log.
    pub fn append(&mut self, tick: u32, op: Command) -> anyhow::Result<Entry<Command>> {
        anyhow::ensure!(self.role == Role::Host, "the host writes its own log");
        let head = self.log.head();
        let entry = Entry {
            seq: head.next_seq()?,
            tick: tick.max(head.tick),
            author: Some(OPERATOR.to_string()),
            op,
            prev_hash: head.hash,
        };
        self.log.push(entry.clone())?;
        Ok(entry)
    }

    /// Before the game tick: switch AI on if it is off, then apply every
    /// entry due by `tick` once, in sequence order. An entry the engine
    /// refuses is reported and not retried.
    pub fn pre_tick(&mut self, tick: u32, game: &mut impl Game) -> Vec<ApplyError> {
        let mut errors = Vec::new();
        if !self.role.applies() {
            return errors;
        }
        if let Err(error) = self.check_ai(game) {
            errors.push(ApplyError {
                seq: None,
                tick,
                error,
            });
        }
        let due: Vec<Entry<Command>> = self
            .log
            .since(self.applied)
            .iter()
            .take_while(|entry| entry.tick <= tick)
            .cloned()
            .collect();
        // The last tick's arrivals had their ground looked for by now.
        self.undos.clear();
        for entry in due {
            self.applied = entry.seq;
            game.begin_entry(entry.seq);
            self.placed_now = false;
            self.undo = None;
            let applied = self.apply(&entry.op, entry.tick, game);
            if let (Some(undo), true) = (self.undo.take(), applied.is_ok()) {
                self.undos.insert(entry.seq, undo);
            }
            if self.placed_now {
                self.wave.placed.insert(entry.seq);
            }
            match applied {
                Ok(()) => match &entry.op {
                    Command::PlaceSquad { slot, class, .. } => {
                        self.unseen.insert(*slot, (entry.tick, class.clone()));
                        self.pods.landed(*slot, entry.tick);
                        self.note_placed(*slot, entry.tick);
                    }
                    Command::DropSquad { slot, .. } | Command::DropSquadAt { slot, .. } => {
                        // A pod's fall places nothing yet: its landing is a
                        // later `PlaceSquad`.
                        if self.placed_now {
                            self.note_placed(*slot, entry.tick);
                        }
                    }
                    Command::Hunt { slot } => {
                        if let Some(at) = self.last_hunt.get_mut(usize::from(*slot)) {
                            *at = Some(entry.tick);
                        }
                    }
                    Command::Ally { slot, .. } => {
                        if let Some(ally) = self.allied.get_mut(usize::from(*slot)) {
                            *ally = true;
                        }
                    }
                    Command::EraseSquad { slot } => {
                        self.unseen.remove(slot);
                        self.pods.cancel(*slot);
                        if let Some(erased) = self.erased.get_mut(usize::from(*slot)) {
                            *erased = true;
                        }
                    }
                    // A skull that is not the director's own (an entry
                    // with an author: the operator's) is recorded in the
                    // director's mask, which the HUD's skull slots and the
                    // score's skull factor read. The script set its own
                    // entries' bits as it made them. Where no director
                    // runs the entry is the game's alone.
                    Command::Skull { id, on } if entry.author.is_some() => {
                        if let Some(director) = self.director.as_mut() {
                            director.set_skull(*id, *on);
                        }
                    }
                    _ => {}
                },
                Err(error) => {
                    self.refused_entry(entry.seq, &error);
                    errors.push(ApplyError {
                        seq: Some(entry.seq),
                        tick: entry.tick,
                        error,
                    })
                }
            }
        }
        // The pods whose wreck is over go back to their parking places.
        for pod in self.pods.parked(tick, &game.squad_pods()) {
            if let Err(error) = game.park_pod(pod) {
                errors.push(ApplyError { seq: None, tick, error });
            }
        }
        errors
    }

    /// After the game tick, on the host: step the director on what the game
    /// shows and append its commands for the next tick. Returns how many
    /// entries were appended.
    pub fn post_tick(&mut self, tick: u32, game: &impl Game) -> Result<usize, host_log::Error> {
        if self.director.is_none() || self.stopped.is_some() {
            return Ok(0);
        }
        if self.held {
            // A held director issues nothing, but an arrival under way
            // still lands and a squad it sent still goes idle.
            let at = tick.saturating_add(1);
            let mut owed = self.arrivals(at);
            if !self.finished {
                owed.extend(self.renew_hunts(tick, game));
            }
            return self.append_commands(at, owed);
        }
        if self.wave_refused(tick) {
            return Ok(0);
        }
        let teams = self.director.as_ref().map_or(1, |d| d.def().teams);
        let seen = observe(&self.kit, &self.by_character, teams, &self.pods, &self.errands, game);
        self.check_unseen(tick, &seen.actors_alive_by_squad);
        let Some(director) = self.director.as_mut() else {
            return Ok(0);
        };
        let commands = director.step(tick, &seen);
        let set = director.def().name.clone();
        let progress = progress(director);
        let by_class = &director.def().scoring.by_class;
        self.credits.extend(credits(tick, &seen, &commands, |class| {
            by_class.contains_key(class)
        }));
        self.respawns += commands
            .iter()
            .filter(|op| matches!(op, Command::Respawn { .. }))
            .count() as u32;
        let progress = Progress {
            respawns: self.respawns,
            ..progress
        };
        if !self.finished
            && let Some(ended) = result(tick, set, progress, &commands)
        {
            self.finished = true;
            self.ended = Some(ended);
        }
        let at = tick.saturating_add(1);
        let mut commands = commands;
        commands.extend(self.arrivals(at));
        if !self.finished {
            commands.extend(self.renew_hunts(tick, game));
        }
        self.append_commands(at, commands)
    }

    /// The entries the host owes at tick `at` for the arrivals under way,
    /// the director's and the operator's: the placement of each squad whose
    /// pod lands by then (around the fall's point when it fell to one), and
    /// the next step of each ship's errand to a point. The ship unloads
    /// [`FLY_TICKS`] after it was sent, leaves [`UNLOAD_TICKS`] later along
    /// its route, and its hover hold ends when that flight is over.
    fn arrivals(&mut self, at: u32) -> Vec<Command> {
        let mut out: Vec<Command> = self
            .pods
            .due(at)
            .into_iter()
            .map(|f| Command::PlaceSquad {
                slot: f.slot,
                class: f.class,
                count: f.count,
                zone: f.zone,
                weapon_tier: f.weapon_tier,
                at: f.at,
            })
            .collect();
        for ship in ShipKind::ALL {
            let Some(errand) = self.errands[ship.index()].as_mut() else {
                continue;
            };
            let (after, op) = match errand.logged {
                0 => (FLY_TICKS, Command::ShipUnload { ship }),
                1 => (FLY_TICKS + UNLOAD_TICKS, Command::ShipLeave { ship, zone: NO_ZONE }),
                2 => (2 * FLY_TICKS + UNLOAD_TICKS, Command::ShipHover { ship, on: false }),
                _ => continue,
            };
            if at >= errand.sent.saturating_add(after) {
                errand.logged += 1;
                out.push(op);
            }
        }
        out
    }

    /// The arrival of entry `seq` found no ground under its point (the
    /// runtime looks after [`Host::pre_tick`]): the pod it took is free
    /// again and no landing is logged, or the ship it sent stays parked
    /// with no errand.
    pub fn no_ground(&mut self, seq: u32) {
        match self.undos.remove(&seq) {
            Some(Undo::Pod { slot }) => self.pods.refused(slot),
            Some(Undo::Ship { kind }) => {
                let i = kind.index();
                self.errands[i] = None;
                self.routes[i] = None;
                self.aloft[i] = false;
            }
            None => {}
        }
    }

    /// Append the director's commands at tick `at`, as no operator's.
    fn append_commands(&mut self, at: u32, commands: Vec<Command>) -> Result<usize, host_log::Error> {
        let appended = commands.len();
        for op in commands {
            let head = self.log.head();
            self.log.push(Entry {
                seq: head.next_seq()?,
                tick: at,
                author: None,
                op,
                prev_hash: head.hash,
            })?;
        }
        Ok(appended)
    }

    /// A squad of `slot` was placed at `tick`, with its hunt order.
    fn note_placed(&mut self, slot: u8, tick: u32) {
        let i = usize::from(slot);
        if i < SQUAD_SLOTS {
            self.last_hunt[i] = Some(tick);
            self.allied[i] = false;
            self.erased[i] = false;
        }
    }

    /// A `Hunt` for each enemy squad that has gone idle: a hunted squad
    /// runs at the players for about 10 s, then its actors' combat status
    /// decays to idle and they wander. A slot is renewed when a living
    /// actor of it is asleep or idle and no hunt was given it within
    /// [`HUNT_RENEW`] ticks. Allied, erased and pod-waiting slots are left.
    fn renew_hunts(&mut self, tick: u32, game: &impl Game) -> Vec<Command> {
        let idle = game.actors_idle_by_squad();
        let mut out = Vec::new();
        for (i, &n) in idle.iter().enumerate() {
            let Ok(slot) = u8::try_from(i) else { break };
            let recent = self.last_hunt[i].is_some_and(|at| tick < at.saturating_add(HUNT_RENEW));
            if n == 0 || recent || self.allied[i] || self.erased[i] || self.pods.waiting(slot) {
                continue;
            }
            self.last_hunt[i] = Some(tick);
            self.hunt_renewals = self.hunt_renewals.saturating_add(1);
            out.push(Command::Hunt { slot });
        }
        out
    }

    /// Hunt orders renewed for squads that had gone idle.
    pub fn hunt_renewals(&self) -> u32 {
        self.hunt_renewals
    }

    /// A placement whose slot shows no actor [`UNSEEN_AFTER`] ticks after it
    /// was applied is reported once: a counter and one error row. A wave
    /// whose actors nobody counts would otherwise clear at the director's
    /// slot timeout with no error.
    fn check_unseen(&mut self, tick: u32, alive: &[u16]) {
        self.unseen
            .retain(|slot, _| alive.get(usize::from(*slot)).is_none_or(|&n| n == 0));
        let due: Vec<u8> = self
            .unseen
            .iter()
            .filter(|(_, (at, _))| tick >= at.saturating_add(UNSEEN_AFTER))
            .map(|(slot, _)| *slot)
            .collect();
        for slot in due {
            let Some((at, class)) = self.unseen.remove(&slot) else {
                continue;
            };
            self.placements_unseen = self.placements_unseen.saturating_add(1);
            self.unseen_errors.push(ApplyError {
                seq: None,
                tick,
                error: anyhow::anyhow!("slot {slot}: {class} placed at tick {at}, none seen"),
            });
        }
    }

    /// Placements that showed no actor, since the game started.
    pub fn placements_unseen(&self) -> u32 {
        self.placements_unseen
    }

    /// The error rows of placements newly found unseen.
    pub fn take_unseen_errors(&mut self) -> Vec<ApplyError> {
        std::mem::take(&mut self.unseen_errors)
    }

    /// The engine refused entry `seq`'s calls (the runtime makes them after
    /// [`Host::pre_tick`]). A placement of the wave under way is kept with
    /// the reason, for [`Host::stopped`].
    pub fn refused_entry(&mut self, seq: u32, error: &dyn std::fmt::Display) {
        if self.wave.placed.contains(&seq) {
            self.wave.refused.insert(seq, error.to_string());
        }
    }

    /// Why the director is stopped: a wave whose every placement the engine
    /// refused. Such a wave is not cleared, so the match goes no further.
    pub fn stopped(&self) -> Option<&str> {
        self.stopped.as_deref()
    }

    /// The error row of the stop, once.
    pub fn take_stop_error(&mut self) -> Option<ApplyError> {
        self.stop_error.take()
    }

    /// Before the director steps: once every squad of the wave is placed
    /// (the director fights it) and the engine refused every placement,
    /// the wave has no actor to clear. The director would count it as
    /// cleared at its slot timeout and announce the next, so it is stopped
    /// here instead, with the refusal named.
    fn wave_refused(&mut self, tick: u32) -> bool {
        if !self.wave.all_refused() {
            return false;
        }
        let fighting = self
            .director
            .as_ref()
            .is_some_and(|d| matches!(d.state().phase, Phase::Fighting | Phase::Cleanup { .. }));
        if !fighting {
            return false;
        }
        let first = self.wave.refused.values().next().cloned().unwrap_or_default();
        let n = self.wave.placed.len();
        let why = format!(
            "round {} wave {} is refused, not cleared: the engine placed none of its {n} squad{} ({first}); the director is stopped",
            u32::from(self.wave.round) + 1,
            u32::from(self.wave.wave) + 1,
            if n == 1 { "" } else { "s" },
        );
        self.stop_error = Some(ApplyError {
            seq: None,
            tick,
            error: anyhow::anyhow!("{why}"),
        });
        self.stopped = Some(why);
        true
    }

    /// The scores credited since the last call, in the order the director
    /// issued them.
    pub fn take_credits(&mut self) -> Vec<Credit> {
        std::mem::take(&mut self.credits)
    }

    /// The match's result, once, when the director has finished it.
    pub fn take_ended(&mut self) -> Option<Ended> {
        self.ended.take()
    }

    /// Take an entry from the host (a synchronous peer, a client's digest)
    /// or from a film. The log checks the chain; the host writes its own.
    pub fn receive(&mut self, entry: Entry<Command>) -> anyhow::Result<LogHead> {
        anyhow::ensure!(self.role != Role::Host, "the host writes its own log");
        Ok(self.log.push(entry)?)
    }

    /// Switch AI on once its globals are initialised, only if it is off
    /// (probe P2, docs/live/actor-net/ai-networking.md).
    fn check_ai(&mut self, game: &mut impl Game) -> anyhow::Result<()> {
        if self.ai_checked {
            return Ok(());
        }
        let Some(ai) = game.ai().filter(|ai| ai.initialised) else {
            return Ok(());
        };
        self.ai_checked = true;
        if !ai.on {
            game.switch_ai_on()?;
        }
        Ok(())
    }

    /// Place an enemy squad and send it at once: the squad is given its
    /// hunt order and made aware of the players (`SquadOp::Hunt`), so a
    /// wave goes for the players from the tick it is placed.
    fn place_and_hunt(&self, game: &mut impl Game, placement: Placement) -> anyhow::Result<()> {
        squad(game, SquadOp::Place(placement))?;
        self.hunt_placed(game, placement.slot)
    }

    /// The hunt order for a squad just placed, at its target base.
    fn hunt_placed(&self, game: &mut impl Game, slot: u8) -> anyhow::Result<()> {
        let base = self.targets.get(usize::from(slot)).copied().unwrap_or(0);
        squad(game, SquadOp::Hunt { slot, base })
    }

    /// The placement of a squad of `class` at kit zone `zone`, around `at`
    /// when it is given. A squad at a point may name no zone ([`NO_ZONE`]);
    /// any other names one of the kit's.
    fn placement(
        &self,
        slot: u8,
        class: &str,
        count: u16,
        zone: u8,
        weapon_tier: u8,
        at: Option<Spot>,
    ) -> anyhow::Result<Placement> {
        let character = *self
            .kit
            .classes
            .get(class)
            .ok_or_else(|| anyhow::anyhow!("the kit has no class {class}"))?;
        if zone == NO_ZONE {
            anyhow::ensure!(at.is_some(), "a squad with no zone is placed at a point");
        } else {
            anyhow::ensure!(
                usize::from(zone) < self.kit.zones.len(),
                "the kit has no zone {zone}"
            );
        }
        if let Some(spot) = at {
            spot.check_count(count)?;
        }
        Ok(Placement {
            slot,
            character,
            count,
            zone,
            team: self.team,
            weapon_tier,
            at,
        })
    }

    fn ship_of(game: &impl Game, kind: ShipKind) -> anyhow::Result<Ship> {
        game.ship(kind)
            .ok_or_else(|| anyhow::anyhow!("the kit's {} is not in the world", kind.name()))
    }

    fn apply(&mut self, op: &Command, tick: u32, game: &mut impl Game) -> anyhow::Result<()> {
        if self.test {
            match op {
                // A test charges no lives, and the session's variant
                // respawns its players as it does.
                Command::Lives { .. } | Command::TeamLives { .. } | Command::Respawn { .. } => {
                    return Ok(());
                }
                // The end of the waves ends the test: the runtime erases
                // the squads and the session goes on.
                Command::Finish { outcome } => {
                    self.test_end = Some(*outcome);
                    return Ok(());
                }
                _ => {}
            }
        }
        match op {
            Command::PlaceSquad {
                slot,
                class,
                count,
                zone,
                weapon_tier,
                at,
            } => {
                let placement = self.placement(*slot, class, *count, *zone, *weapon_tier, *at)?;
                self.placed_now = true;
                self.place_and_hunt(game, placement)
            }
            // By ship when the kit has one and a path to the zone, else on
            // foot as `PlaceSquad` does.
            Command::DropSquad {
                slot,
                class,
                count,
                zone,
                weapon_tier,
                arrival,
                ship: kind,
            } => {
                let placement = self.placement(*slot, class, *count, *zone, *weapon_tier, None)?;
                // Every way below places the squad now but a pod's fall,
                // whose landing is a later `PlaceSquad`.
                self.placed_now = true;
                if *arrival == Arrival::Foot {
                    return self.place_and_hunt(game, placement);
                }
                // By pod: the squad falls, and the host logs its placement
                // when the pod lands. No fall, or no free pod, is on foot.
                if *arrival == Arrival::Pod {
                    let fall = game.falls().get(usize::from(*zone)).copied().flatten();
                    let Some(fall) = fall else {
                        self.pods.fell_back(Fallback::NoFall);
                        return self.place_and_hunt(game, placement);
                    };
                    let kind = if self.kit.flood_classes.contains(class) {
                        Kind::Flood
                    } else {
                        Kind::Human
                    };
                    let falling = Falling {
                        slot: *slot,
                        class: class.clone(),
                        count: *count,
                        zone: *zone,
                        weapon_tier: *weapon_tier,
                        at: None,
                        started: tick,
                        landed: false,
                    };
                    return match self.pods.start(&game.squad_pods(), kind, fall, tick, falling) {
                        Some(launch) => {
                            self.placed_now = false;
                            game.fly(launch)
                        }
                        None => self.place_and_hunt(game, placement),
                    };
                }
                let path = game.paths().get(usize::from(*zone)).copied().flatten();
                let Some((ship, flight)) = game
                    .ship(*kind)
                    .zip(path.and_then(|path| path.fly_in(*kind)))
                else {
                    return self.place_and_hunt(game, placement);
                };
                game.fly(Launch {
                    ship: ship.object,
                    path: flight,
                    ticks: FLY_TICKS,
                })?;
                game.drop_squad(Boarding {
                    placement,
                    ship: ship.object,
                    capacity: ship.capacity,
                })?;
                self.hunt_placed(game, placement.slot)
            }
            // To a point: on foot around it, by a pod that falls to the
            // ground under it, or by a ship that flies a straight route to
            // hover over it. The ground is looked for at the tick boundary,
            // so a point with none refuses the entry after this
            // ([`Host::no_ground`]).
            Command::DropSquadAt {
                slot,
                class,
                count,
                zone,
                weapon_tier,
                arrival,
                ship: kind,
                at,
            } => {
                let placement =
                    self.placement(*slot, class, *count, *zone, *weapon_tier, Some(*at))?;
                self.placed_now = true;
                if *arrival == Arrival::Foot {
                    return self.place_and_hunt(game, placement);
                }
                // `auto` is the class's faction's way, as the director's
                // own choice is: every class that is not Covenant falls.
                let falls = match arrival {
                    Arrival::Pod => true,
                    Arrival::Auto => self.kit.pod_classes.contains(class),
                    _ => false,
                };
                if falls {
                    let pods = if self.kit.flood_classes.contains(class) {
                        Kind::Flood
                    } else {
                        Kind::Human
                    };
                    let falling = Falling {
                        slot: *slot,
                        class: class.clone(),
                        count: *count,
                        zone: *zone,
                        weapon_tier: *weapon_tier,
                        at: Some(*at),
                        started: tick,
                        landed: false,
                    };
                    // No free pod is on foot, around the point.
                    return match self.pods.start_at(&game.squad_pods(), pods, tick, falling) {
                        Some(pod) => {
                            self.placed_now = false;
                            self.undo = Some(Undo::Pod { slot: *slot });
                            game.fall_at(pod, *at)
                        }
                        None => self.place_and_hunt(game, placement),
                    };
                }
                // No ship of the kind, a ship already out, or a point
                // outside the play volume's sides is on foot too.
                let i = kind.index();
                let route = game
                    .world_box()
                    .and_then(|bounds| Route::to(at.point(), hover_height(*kind), bounds));
                let (Some(ship), Some(route), false) = (game.ship(*kind), route, self.aloft[i]) else {
                    return self.place_and_hunt(game, placement);
                };
                game.drop_squad_at(
                    Boarding {
                        placement,
                        ship: ship.object,
                        capacity: ship.capacity,
                    },
                    route.fly_in(),
                )?;
                self.routes[i] = Some(route);
                self.errands[i] = Some(Errand { sent: tick, logged: 0 });
                self.aloft[i] = true;
                self.undo = Some(Undo::Ship { kind: *kind });
                self.hunt_placed(game, placement.slot)
            }
            Command::ShipHover { ship: kind, on } => {
                // The hold's end is the end of a ship's errand to a point.
                self.aloft[kind.index()] = *on;
                if !*on {
                    self.errands[kind.index()] = None;
                }
                let ship = Self::ship_of(&*game, *kind)?;
                game.hover(ship.object, *on)
            }
            Command::ShipUnload { ship: kind } => {
                let ship = Self::ship_of(&*game, *kind)?;
                game.unload(ship.object)
            }
            Command::ShipLeave { ship: kind, zone } => {
                let ship = Self::ship_of(&*game, *kind)?;
                let flight = if *zone == NO_ZONE {
                    self.routes[kind.index()].map(|route| route.fly_out()).ok_or_else(|| {
                        anyhow::anyhow!("the {} has flown to no point to leave from", kind.name())
                    })?
                } else {
                    game.paths()
                        .get(usize::from(*zone))
                        .copied()
                        .flatten()
                        .and_then(|path| path.fly_out(*kind))
                        .ok_or_else(|| {
                            anyhow::anyhow!("the kit has no {} path for zone {zone}", kind.name())
                        })?
                };
                game.fly(Launch {
                    ship: ship.object,
                    path: flight,
                    ticks: FLY_TICKS,
                })
            }
            Command::Target { slot, team } => {
                anyhow::ensure!(
                    usize::from(*team) < MAX_TEAMS && usize::from(*team) < self.kit.bases.len(),
                    "the kit has no base for team {team}"
                );
                let target = self.targets.get_mut(usize::from(*slot)).ok_or_else(|| {
                    anyhow::anyhow!("squad slot {slot} is outside the map's {SQUAD_SLOTS} slots")
                })?;
                *target = *team;
                Ok(())
            }
            // An allied squad takes the engine team its Firefight team's
            // players are on, and that team's hold order at its base.
            Command::Ally { slot, team } => {
                anyhow::ensure!(
                    usize::from(*team) < MAX_TEAMS && usize::from(*team) < self.kit.bases.len(),
                    "the kit has no base for team {team}"
                );
                let teams = self.teams;
                let engine = game
                    .players()
                    .iter()
                    .find(|p| firefight_team(teams, p.team) == *team)
                    .map(|p| p.team)
                    .ok_or_else(|| anyhow::anyhow!("no player is on team {team} to ally with"))?;
                squad(
                    game,
                    SquadOp::Ally {
                        slot: *slot,
                        team: engine,
                        base: *team,
                    },
                )
            }
            Command::Hunt { slot } => {
                let base = self.targets.get(usize::from(*slot)).copied().unwrap_or(0);
                squad(game, SquadOp::Hunt { slot: *slot, base })
            }
            Command::EraseSquad { slot } => squad(game, SquadOp::Erase { slot: *slot }),
            // The HUD reads sets, rounds and waves from the mode blob.
            Command::Round { index } => {
                self.wave.round = *index;
                Ok(())
            }
            Command::Wave { index } => {
                self.wave = WavePlacements {
                    round: self.wave.round,
                    wave: *index,
                    ..WavePlacements::default()
                };
                Ok(())
            }
            Command::Set { .. } => Ok(()),
            // The bonus round is a director rule (docs/formats/firefight/firefight.md,
            // "The bonus round"): the host keeps whether it is on, and
            // [`Command::Respawn`] is refused while it is. Its enemies are
            // ordinary `PlaceSquad`s and its skulls ordinary `Skull`s.
            Command::Bonus { on, .. } => {
                self.bonus = *on;
                Ok(())
            }
            // Iron is a director rule, never an engine skull.
            Command::Skull {
                id: ::firefight::Skull::Iron,
                ..
            } => Ok(()),
            Command::Skull { id, on } => game.skull(*id, *on),
            // The engine keeps no pool: the director's is the pool its
            // respawns spend, so a `Lives` or `TeamLives` sets it there (the
            // director's own set the pool it holds; an operator's changes
            // it). Where no director runs the entry is the game's alone.
            Command::Lives { player, pool } => {
                if let Some(director) = self.director.as_mut() {
                    director
                        .set_lives(*player, *pool)
                        .map_err(anyhow::Error::msg)?;
                }
                game.set_lives(*player, *pool)
            }
            Command::TeamLives { team, pool } => {
                anyhow::ensure!(usize::from(*team) < MAX_TEAMS, "no player team {team}");
                if let Some(director) = self.director.as_mut() {
                    director
                        .set_team_pool(*team, *pool)
                        .map_err(anyhow::Error::msg)?;
                }
                game.set_team_lives(*team, *pool)
            }
            Command::Score { player, points, .. } => game.credit_score(*player, *points),
            Command::Respawn { .. } if self.bonus => {
                anyhow::bail!("no respawn is made in the bonus round (Iron)")
            }
            Command::Respawn { player } => game.respawn(*player),
            Command::Finish { outcome } => game.end_game(*outcome),
            // The game takes no call: the HUD draws the blob.
            Command::ModeState { blob } => {
                self.mode = Some(blob.clone());
                Ok(())
            }
        }
    }
}

/// The `Score` commands of one step, each with the class it was for. The
/// director scores each seen kill that has a killer and a scored class, in
/// order, then that kill's assist; a score it cannot pair with a kill is
/// kept without a class, so no points are lost.
fn credits(
    tick: u32,
    seen: &GameState,
    commands: &[Command],
    scored: impl Fn(&str) -> bool,
) -> Vec<Credit> {
    let mut scores: std::collections::VecDeque<(u8, u32, ScoreReason)> = commands
        .iter()
        .filter_map(|op| match op {
            Command::Score {
                player,
                points,
                reason,
            } => Some((*player, *points, *reason)),
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    let mut credit = |(player, points, reason): (u8, u32, ScoreReason), class: Option<String>| {
        out.push(Credit {
            tick,
            player,
            points,
            reason,
            class,
        });
    };
    for kill in &seen.kills {
        let Some(killer) = kill.killer.filter(|_| scored(&kill.class)) else {
            continue;
        };
        if let Some(s) = scores.pop_front_if(|s| s.2 == ScoreReason::Kill && s.0 == killer) {
            credit(s, Some(kill.class.clone()));
        }
        if let Some(assist) = kill.assist.filter(|&assist| assist != killer)
            && scores
                .front()
                .is_some_and(|s| s.2 == ScoreReason::Assist && s.0 == assist)
        {
            credit(scores.pop_front().expect("fronted"), None);
        }
    }
    for rest in scores {
        credit(rest, None);
    }
    out
}

/// Where the director is after a step: the rounds and sets cleared, whether
/// the last round's last wave is cleared, and the teams' points. The
/// respawns are the host's to fill in.
///
/// An endless game counts across sets: a set played through is
/// `rounds` rounds and a set. The bonus round follows a set, so in it the
/// set is already played through.
fn progress(director: &FirefightHost) -> Progress {
    let (state, def) = (director.state(), director.def());
    let rounds = def.rounds.len() as u32;
    let round = u32::from(state.round);
    let waves = def
        .rounds
        .get(usize::from(state.round))
        .map_or(0, |r| r.waves.len());
    let (sets, cleared) = if def.set.endless {
        let set = u32::from(state.set);
        let bonus = matches!(state.phase, Phase::Bonus { .. });
        (
            set + u32::from(bonus),
            set * rounds + if bonus { rounds } else { round },
        )
    } else {
        (0, round)
    };
    Progress {
        round: cleared,
        rounds,
        sets,
        last_wave_cleared: round + 1 == rounds
            && usize::from(state.wave) + 1 == waves
            && director.live_actors() == 0,
        respawns: 0,
        teams: def.teams,
        scores: state.scores,
    }
}

/// The result a step's `Finish` makes: a won match cleared every round, a
/// lost one the rounds before the one it was in. Two teams' result (a team
/// won, or a draw) cleared every round when the last round's last wave was
/// cleared, else the rounds before the one it was in.
fn result(tick: u32, set: String, progress: Progress, commands: &[Command]) -> Option<Ended> {
    let outcome = commands.iter().find_map(|op| match op {
        Command::Finish { outcome } => Some(*outcome),
        _ => None,
    })?;
    let all = match outcome {
        Outcome::Won => true,
        Outcome::Lost => false,
        Outcome::TeamWon { .. } | Outcome::Draw => progress.last_wave_cleared,
    };
    Some(Ended {
        tick,
        set,
        outcome,
        rounds_cleared: if all { progress.rounds } else { progress.round },
        sets_cleared: if progress.sets > 0 { progress.sets } else { u32::from(all) },
        lives_used: progress.respawns,
        teams: progress.teams,
        scores: progress.scores,
    })
}

/// The actors' team: the kit's, unless a player holds it or it is a player
/// team (team 0, and team 1 with two teams), else the lowest team that is
/// neither. With two player teams the actors are always a third.
pub fn actor_team(teams: u8, kit: u8, held: &BTreeSet<u8>) -> Result<u8, Refusal> {
    let taken = |team: u8| held.contains(&team) || team < teams.max(1);
    if !taken(kit) {
        return Ok(kit);
    }
    (0..TEAMS).find(|&team| !taken(team)).ok_or(Refusal::NoFreeTeam)
}

fn squad(game: &mut impl Game, op: SquadOp) -> anyhow::Result<()> {
    op.check(SQUAD_SLOTS)?;
    game.squad(op)
}

/// The log's starting hash: the definition and the match seed.
fn genesis(def: &Def, seed: u64) -> Result<Sha256, Refusal> {
    let id = def.id().map_err(Refusal::Def)?;
    let mut bytes = id.0.to_vec();
    bytes.extend_from_slice(&seed.to_le_bytes());
    Ok(Sha256::of(&bytes))
}

/// The mean of `positions`, or none without one.
fn centre<'a>(positions: impl IntoIterator<Item = &'a [f32; 3]>) -> Option<[f32; 3]> {
    let mut sum = [0.0f32; 3];
    let mut n = 0usize;
    for position in positions {
        for (total, value) in sum.iter_mut().zip(position) {
            *total += value;
        }
        n += 1;
    }
    (n > 0).then(|| sum.map(|total| total / n as f32))
}

/// What the director sees this tick, for a definition of `teams` player
/// teams. A kill of a character the kit does not name scores nothing, so
/// it is left out. Each zone's distance is from the centre of the players
/// who have a unit, and from each Firefight team's such players
/// (`u32::MAX` for a team with none).
fn observe(
    kit: &Kit,
    by_character: &BTreeMap<u16, String>,
    teams: u8,
    pods: &SquadPods,
    errands: &[Option<Errand>; ShipKind::ALL.len()],
    game: &impl Game,
) -> GameState {
    let players = game.players();
    let all = centre(players.iter().filter_map(|p| p.position.as_ref()));
    let by_team: [Option<[f32; 3]>; MAX_TEAMS] = std::array::from_fn(|team| {
        centre(
            players
                .iter()
                .filter(|p| usize::from(firefight_team(teams, p.team)) == team)
                .filter_map(|p| p.position.as_ref()),
        )
    });
    let zones = kit
        .zones
        .iter()
        .map(|&zone| ZoneSeen {
            seen: game.sees(zone),
            distance: all.map_or(0, |centre| distance(centre, zone)),
            team_distance: by_team.map(|c| c.map_or(u32::MAX, |centre| distance(centre, zone))),
            // Until the kit's own roles are read back, a zone serves every role.
            roles: ::firefight::ALL_ZONE_ROLES,
        })
        .collect();
    let kills = game
        .kills()
        .into_iter()
        .filter_map(|kill| {
            Some(Kill {
                class: by_character.get(&kill.character)?.clone(),
                killer: kill.killer,
                assist: kill.assist,
            })
        })
        .collect();
    GameState {
        players: players
            .iter()
            .map(|p| PlayerSeen {
                slot: p.slot,
                alive: p.alive,
                team: p.team,
            })
            .collect(),
        actors_alive_by_squad: game.actors_by_squad(),
        zones,
        kills,
        player_kills: game.player_kills(),
        pods: PodsSeen {
            free: pods.free(&game.squad_pods(), Kind::Human),
            free_flood: pods.free(&game.squad_pods(), Kind::Flood),
            falls: {
                let falls = game.falls();
                (0..kit.zones.len())
                    .map(|zone| falls.get(zone).is_some_and(Option::is_some))
                    .collect()
            },
            classes: kit.pod_classes.clone(),
            flood_classes: kit.flood_classes.clone(),
        },
        ship: {
            let paths = game.paths();
            ShipSeen {
                kinds: ShipKind::ALL
                    .into_iter()
                    .map(|kind| KindSeen {
                        // A ship on an errand to a point is not the
                        // director's to send.
                        ready: game.ship(kind).is_some() && errands[kind.index()].is_none(),
                        paths: (0..kit.zones.len())
                            .map(|zone| {
                                paths
                                    .get(zone)
                                    .copied()
                                    .flatten()
                                    .is_some_and(|path| path.hovers[kind.index()].is_some())
                            })
                            .collect(),
                    })
                    .collect(),
                class_ships: game.class_ships(),
            }
        },
    }
}

/// Distance in hundredths of a world unit; the cast saturates.
fn distance(a: [f32; 3], b: [f32; 3]) -> u32 {
    let squared: f32 = a.iter().zip(&b).map(|(a, b)| (a - b) * (a - b)).sum();
    (squared.sqrt() * DISTANCE_SCALE) as u32
}

#[cfg(test)]
mod tests;
