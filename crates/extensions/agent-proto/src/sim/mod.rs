//! `sim.*`: simulated players and direct game state, for testing co-op,
//! multiplayer and Live flows from one running game (docs/extensions/agent/agent-api.md,
//! "sim").
//!
//! - The wire types of `sim.player.*`, `sim.state.set`, `sim.view`,
//!   `sim.expect` and `sim.session` (here), `sim.objects`
//!   ([`objects`]), `sim.events` ([`events`]), `sim.interaction`
//!   ([`interaction`]) and `sim.ledger`
//!   ([`ledger`]).
//! - `sim.view`: the game as one JSON document ([`ROOTS`]), which
//!   `h2 agent run`'s `expect` lines and `sim.expect` check in the same
//!   [`crate::expect`] format.
//! - [`until`]: polls `sim.expect` until it passes (`h2 agent sim until`).
//! - [`menu`]: the lobby steps (`h2 agent sim lobby`): presses checked
//!   against `ui.screen`, with the menu's screen ids and rows (shared with
//!   `h2 coop test --drive`).
//!
//! Scripts are `h2 agent run` scripts whose lines may be `sim ...` verbs.
//! Nothing here has game dependencies.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::expect::Expect;
use crate::{PadStep, RpcError, code};

mod edits;
pub use edits::*;
pub mod events;
pub mod hashes;
pub mod interaction;
pub mod ledger;
pub mod menu;
pub mod objects;
pub mod parity;
pub mod render_writes;

/// Method names. They are host methods: `session.methods` lists them where
/// the game registered them (`agent::sim::install`).
pub mod method {
    /// Add a simulated player ([`super::AddParams`]).
    pub const PLAYER_ADD: &str = "sim.player.add";
    /// Remove one, or all ([`super::RemoveParams`]).
    pub const PLAYER_REMOVE: &str = "sim.player.remove";
    /// The simulated players, and the game's players.
    pub const PLAYER_LIST: &str = "sim.player.list";
    /// Give a simulated player scripted pad steps ([`super::DriveParams`]).
    pub const PLAYER_PAD: &str = "sim.player.pad";
    /// Write a player's state ([`super::SetParams`]): host only, never in a
    /// co-op (synchronous) session.
    pub const STATE_SET: &str = "sim.state.set";
    /// The game as one JSON document ([`super::ViewParams`], [`super::ROOTS`]).
    pub const VIEW: &str = "sim.view";
    /// Judge expectations ([`super::ExpectParams`]) against `sim.view`, all
    /// read at one tick.
    pub const EXPECT: &str = "sim.expect";
    /// What kind of session the game is in ([`super::SessionView`]).
    pub const SESSION: &str = "sim.session";
    /// Give a player's unit a weapon through the game's own functions
    /// ([`super::GiveParams`]): host only, never in a co-op session.
    pub const GIVE: &str = "sim.give";
    /// Make an object from its tag at a position through the game's own
    /// functions ([`super::SpawnParams`]): host only, never in a co-op
    /// session.
    pub const SPAWN: &str = "sim.spawn";
    /// Switch the structure BSP as HaloScript's `switch_bsp` does
    /// ([`super::BspSwitchParams`]): host only, never in a co-op session.
    pub const BSP_SWITCH: &str = "sim.bsp.switch";
    /// The structure BSPs: `{loaded, active, count, pending}` (indices, -1
    /// for none; `pending` the BSP of a switch not yet serviced, or null).
    /// A read; the debug menu's World > Switch BSP and Studio's Rendered
    /// BSP read it.
    pub const BSPS: &str = "sim.bsps";
    /// Resident map paths and checksums plus the active and copying slots.
    pub const MAP_CACHE: &str = "sim.map_cache";
    /// Play a sound tag at a player's unit through the game's own sound
    /// start ([`super::PlayParams`]): presentation only, nothing is
    /// filed or sent.
    pub const AUDIO_PLAY: &str = "audio.play";
    /// Start an effect tag at a point of the world.
    pub const EFFECT_PLAY: &str = "effect.play";
    /// Play one of the scenario's recorded animations on a player's unit
    /// through the engine's own recording player
    /// ([`super::RecordingPlayParams`]).
    pub const RECORDING_PLAY: &str = "recording.play";
    /// Every live object through the simulation's typed views
    /// ([`super::objects`]).
    pub const OBJECTS: &str = "sim.objects";
    /// The last tick's simulation events ([`super::events`]).
    pub const EVENTS: &str = "sim.events";
    /// What a local player can pick up or enter now, and the tests that
    /// decide it ([`super::interaction`]).
    pub const INTERACTION: &str = "sim.interaction";
    /// The guest phases the Rust tick driver still calls
    /// ([`super::ledger`]).
    pub const LEDGER: &str = "sim.ledger";
    /// Arm a parity trace of the next N ticks ([`super::parity`]).
    pub const PARITY_CAPTURE: &str = "sim.parity.capture";
    /// The parity trace running or last run ([`super::parity`]).
    pub const PARITY_STATUS: &str = "sim.parity.status";
    /// End the running parity trace, keeping its ticks ([`super::parity`]).
    pub const PARITY_STOP: &str = "sim.parity.stop";
    /// The render-writes census ([`super::render_writes`],
    /// docs/engine/sim-bridge/sim-render-split.md).
    pub const RENDER_WRITES: &str = "sim.render_writes";
    /// Save a player's position and facing under a slot
    /// ([`super::MarkParams`], [`super::Mark`]).
    pub const PLAYER_MARK: &str = "player.mark";
    /// Put a player back at a slot's mark through the game's own teleport
    /// ([`super::MarkParams`]).
    pub const PLAYER_RECALL: &str = "player.recall";
    /// Put the local player overhead, looking down on a fight or the map,
    /// with the cheats a watcher needs (`agent::sim::overhead`).
    pub const PROFILE_VIEW: &str = "profile.view";
    /// The loaded scenario's AI squads and character palette
    /// ([`super::AiSquad`]).
    pub const AI_SQUADS: &str = "sim.ai.squads";
    /// Place actors of a scenario squad around a point through the game's
    /// own squad placement ([`super::AiPlaceParams`]): host only, never in a
    /// co-op session.
    pub const AI_PLACE: &str = "sim.ai.place";

    /// The running game's `state_hashes_v1` rows ([`super::hashes`]). Not
    /// in [`ALL`]: boot's agent glue registers it, not `agent::sim::install`.
    pub const HASHES: &str = "sim.hashes";

    /// Per-brain controller decisions and match combat counters, registered by the game.
    pub const BOT_STATS: &str = "bots.stats";
    /// What the bots cost per tick, stage by stage (`bots::timing`), registered by the game.
    pub const BOT_TIMING: &str = "bots.timing";

    /// Object and map edits for a paired editor. A host lists each only
    /// when it serves it, so a client decides from `session.methods`.
    pub const OBJECT_SET: &str = "world.object.set";
    pub const OBJECT_DELETE: &str = "world.object.delete";
    pub const OBJECT_RESPAWN: &str = "world.object.respawn";
    pub const MAP_RELOAD: &str = "map.reload";
    /// Reload the running level in the sandbox the `game.sandbox.*`
    /// settings name ([`super::SandboxApplyParams`], answered with a
    /// [`super::MapReloadResult`] naming the sandbox). The image is built
    /// first; a refusal leaves the game as it was. Listed when the host
    /// serves store levels. Not in [`EDITS`]: it changes no placement.
    pub const SANDBOX_APPLY: &str = "sandbox.apply";
    /// One transaction on a scenario placement block ([`super::PlacementEditParams`]).
    pub const PLACEMENT_EDIT: &str = "world.placement.edit";
    /// Make an object for every scenario placement that has none, and every
    /// netgame equipment entry that has none; a second call makes nothing.
    pub const PLACEMENT_FILL: &str = "world.placement.fill";
    /// Play a named animation of an object's own graph from its first
    /// frame ([`super::AnimateParams`]): host only, never in a co-op
    /// session. Not in [`EDITS`]: it changes no placement.
    pub const OBJECT_ANIMATE: &str = "world.object.animate";
    /// Seat a unit in a vehicle through the guest's own seat entry
    /// ([`super::UnitEnterParams`]): host only, never in a co-op session.
    pub const UNIT_ENTER: &str = "sim.unit.enter";
    /// Read every seat on a live vehicle and the label for its entry.
    pub const VEHICLE_SEATS: &str = "sim.vehicle.seats";
    /// Ask the vehicle to release its occupants. Host only, outside co-op.
    pub const VEHICLE_UNLOAD: &str = "sim.vehicle.unload";

    /// The edit methods above.
    pub const EDITS: &[&str] =
        &[OBJECT_SET, OBJECT_DELETE, OBJECT_RESPAWN, MAP_RELOAD, PLACEMENT_EDIT, PLACEMENT_FILL];

    pub const ALL: &[&str] = &[
        PLAYER_ADD,
        PLAYER_REMOVE,
        PLAYER_LIST,
        PLAYER_PAD,
        STATE_SET,
        VIEW,
        EXPECT,
        SESSION,
        GIVE,
        SPAWN,
        BSP_SWITCH,
        BSPS,
        MAP_CACHE,
        AUDIO_PLAY,
        EFFECT_PLAY,
        RECORDING_PLAY,
        OBJECTS,
        EVENTS,
        INTERACTION,
        LEDGER,
        PARITY_CAPTURE,
        PARITY_STATUS,
        PARITY_STOP,
        RENDER_WRITES,
        PLAYER_MARK,
        PLAYER_RECALL,
        PROFILE_VIEW,
        AI_SQUADS,
        AI_PLACE,
        OBJECT_SET,
        OBJECT_DELETE,
        OBJECT_RESPAWN,
        MAP_RELOAD,
        PLACEMENT_EDIT,
        PLACEMENT_FILL,
        OBJECT_ANIMATE,
        UNIT_ENTER,
        VEHICLE_SEATS,
        VEHICLE_UNLOAD,
    ];
}

/// The seating kind returned by the sim API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerKind {
    /// A remote System Link peer made on the host.
    Phantom,
}

/// Where a simulated player's pad comes from (bots.md's `PadSource`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// Pad steps given with the player (`steps`) or later (`sim.player.pad`).
    Script,
    /// An input log in the cache directory's `inputs/` (`recording`).
    Recording,
    /// The bot brain.
    Brain,
}

/// A server-issued identity for a phantom: the local embedded Live server
/// issues it, and accepts `bot: true` only for xuids it issued. Sim never
/// makes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub xuid: String,
    pub gamertag: String,
}

/// `sim.player.add`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddParams {
    pub kind: PlayerKind,
    pub source: SourceKind,
    /// The team to put it on (multiplayer team index).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<i32>,
    /// `script`: the steps it starts with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<PadStep>,
    /// `recording`: the input log's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<String>,
    /// Its server-issued identity (required).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<Identity>,
}

/// One simulated player, as `sim.player.add` and `sim.player.list` give it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimPlayer {
    /// `sim.<n>`, never reused while the game runs.
    pub id: String,
    pub kind: PlayerKind,
    pub source: SourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<i32>,
    /// Its xuid and gamertag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<Identity>,
    /// The game's player it became (`player.<index>`), once the game lists
    /// one for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
    /// Live brain state for a brain-driven player, when the backend provides it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain: Option<BotBrain>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotBrain {
    pub skill: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<BotProfile>,
    pub personality: BotPersonality,
    pub mood: BotMood,
}

/// Name-derived identity and the weights active at this seat's difficulty and style.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotProfile {
    pub archetype: String,
    pub favorite_weapon: String,
    pub summary: String,
    pub try_hard: f32,
    pub weights: BotWeights,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotWeights {
    pub radar_use: f32,
    pub noob_combo: f32,
    pub dual_wield: f32,
    pub aggression: f32,
    pub grenades: f32,
    pub melee: f32,
    pub weapon_preference: f32,
    pub range_preference: f32,
    pub strafe: f32,
    pub jump: f32,
    pub reaction_jitter: f32,
    pub retreat: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotPersonality {
    pub aggression: f32,
    pub caution: f32,
    pub teamwork: f32,
    pub objective_focus: f32,
    pub composure: f32,
    pub patience: f32,
    pub showboating: f32,
    pub weapon_loyalty: f32,
    pub chattiness: f32,
    pub favorite_weapon: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BotMood {
    pub confidence: f32,
    pub tilt: f32,
    pub fear: f32,
    pub streak: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revenge_target: Option<String>,
}

/// A brain-driven bot on the host, whether added by sim or by the game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClankerView {
    pub name: String,
    pub kind: PlayerKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
    pub brain: BotBrain,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim: Option<PhantomAim>,
}

/// Latest phantom gather and its unit's aim at the time of the query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhantomAim {
    pub tick: u32,
    pub stick: [f32; 2],
    pub arrived_stick: [f32; 2],
    pub trigger: f32,
    pub arrived_trigger: f32,
    /// Validated slot angles [yaw, pitch] in degrees, absent on rejection.
    pub action_deg: Option<[f32; 2]>,
    pub fire_primary: bool,
    pub assist_strength: [f32; 2],
    pub unit_forward: [f32; 3],
    pub assist_player: Option<String>,
}

/// `sim.player.remove`: one by id, or `all`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all: bool,
}

/// `sim.player.pad`: pad steps for a player with a script source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriveParams {
    pub id: String,
    pub steps: Vec<PadStep>,
    /// Queue after what's queued (default: replace it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub append: bool,
}

/// Grenades carried, by type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grenades {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frag: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plasma: Option<i8>,
}

/// The held weapon's first magazine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ammo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loaded: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve: Option<i16>,
}

/// `sim.state.set`: writes to one player's record and unit, at a tick
/// boundary. Only the fields given are written.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetParams {
    /// `player.<index>`, or a simulated player's `sim.<n>`.
    pub player: String,
    /// Teleport the unit here (world units), as the game's own teleport
    /// places a player (`PLAYER_PLACE_NEAR`, `0x14e970`): out of a vehicle,
    /// a little above the point, its physics told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 3]>,
    /// With `pos`: put the unit exactly there with the game's object move
    /// (`object_set_position`, `0xb75a0`) instead of the placement, which
    /// searches for room and refuses a point outside the level's rooms
    /// (above the map). The unit stays in a vehicle it rides and falls from
    /// the point unless something holds it (the `noclip` cheat).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exact: bool,
    /// Turn the unit and its player's view: degrees about +z from +x
    /// (`world.query`'s `yaw`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f64>,
    /// With `yaw`: degrees up from level, -89 to 89 (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
    /// Or the facing as a direction (normalised); not with `yaw`/`pitch`.
    /// Also taken as `forward`, the name `world.query` gives it.
    #[serde(default, alias = "forward", skip_serializing_if = "Option::is_none")]
    pub facing: Option<[f64; 3]>,
    /// The player's team and its unit's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<i32>,
    /// Body vitality, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<f64>,
    /// Shield vitality, 0 to 1 (more is overshield, up to 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shield: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grenades: Option<Grenades>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ammo: Option<Ammo>,
}

impl SetParams {
    /// The facing asked for, as a unit vector: `facing` normalised, or
    /// `yaw`/`pitch` in degrees. `None` when neither is given.
    pub fn facing_vector(&self) -> Result<Option<[f64; 3]>, String> {
        facing_vector(self.yaw, self.pitch, self.facing)
    }
}

/// One squad of the loaded scenario (`sim.ai.squads`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiSquad {
    pub index: u16,
    pub name: String,
    /// The squad's team (`+0x24`).
    pub team: u16,
    /// Its character palette row (`+0x36`, -1 for none), and that row's
    /// `char` tag datum and name where the host names tags.
    pub character: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_name: Option<String>,
    /// Its starting locations.
    pub starts: u16,
    /// Its live actors now.
    pub actors: u32,
}

/// A squad by its index or its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SquadRef {
    Index(u16),
    Name(String),
}

/// `sim.ai.place`: `count` actors of `squad`, one at each of `count` points
/// spread over a disc of radius `spread` around `pos`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiPlaceParams {
    pub squad: SquadRef,
    /// 1 to [`AI_PLACE_MAX`].
    pub count: u16,
    pub pos: [f64; 3],
    /// World units (default [`AI_PLACE_SPREAD`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spread: Option<f64>,
    /// Put the squad on this team after placing (the game's `ai_set_team`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u16>,
}

/// The most actors one `sim.ai.place` asks for.
pub const AI_PLACE_MAX: u16 = 64;
/// `sim.ai.place`'s default disc radius.
pub const AI_PLACE_SPREAD: f64 = 8.0;

/// The slot `player.mark` and `player.recall` use when none is given.
pub const DEFAULT_MARK_SLOT: &str = "quick";
/// The most marks kept at once.
pub const MAX_MARKS: usize = 32;
/// The longest slot name.
pub const MAX_MARK_SLOT: usize = 32;

/// A mark's slot: a name, or a number taken as its decimal name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MarkSlot {
    Name(String),
    Number(u32),
}

impl MarkSlot {
    /// The slot's name: 1 to [`MAX_MARK_SLOT`] characters.
    pub fn name(&self) -> Result<String, String> {
        let n = match self {
            MarkSlot::Name(s) => s.trim().to_owned(),
            MarkSlot::Number(n) => n.to_string(),
        };
        if n.is_empty() || n.chars().count() > MAX_MARK_SLOT {
            return Err(format!("slot: 1 to {MAX_MARK_SLOT} characters"));
        }
        Ok(n)
    }
}

/// `player.mark` and `player.recall`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkParams {
    /// Default [`DEFAULT_MARK_SLOT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<MarkSlot>,
    /// `player.<index>` or `sim.<n>`. Default: the player on local user 0
    /// (for a recall, the mark's own player when no local player is
    /// found).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
}

impl MarkParams {
    pub fn slot_name(&self) -> Result<String, String> {
        self.slot
            .as_ref()
            .map_or_else(|| Ok(DEFAULT_MARK_SLOT.to_owned()), MarkSlot::name)
    }
}

/// A saved place: `player.mark`'s answer, and what `player.recall` puts
/// back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub slot: String,
    /// The player it was taken from.
    pub player: String,
    pub pos: [f64; 3],
    /// The unit's aiming vector (`world.query`'s `forward`), when read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
    /// The map it was taken on; a recall elsewhere is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
}

impl Mark {
    /// The `sim.state.set` that puts `player` back here: the position,
    /// and the facing as the aiming vector, else as yaw and pitch (pitch
    /// kept within what `sim.state.set` takes).
    pub fn recall(&self, player: String) -> SetParams {
        let mut p = SetParams {
            player,
            pos: Some(self.pos),
            ..SetParams::default()
        };
        let usable = |f: &[f64; 3]| {
            f.iter().all(|v| v.is_finite()) && f.iter().map(|v| v * v).sum::<f64>() > 1e-12
        };
        match (self.forward, self.yaw) {
            (Some(f), _) if usable(&f) => p.facing = Some(f),
            (_, Some(y)) if y.is_finite() => {
                p.yaw = Some(y);
                p.pitch = self.pitch.filter(|v| v.is_finite()).map(|v| v.clamp(-89.0, 89.0));
            }
            _ => {}
        }
        p
    }
}

/// A facing from `yaw`/`pitch` (degrees) or a direction, as a unit vector.
pub fn facing_vector(
    yaw: Option<f64>,
    pitch: Option<f64>,
    facing: Option<[f64; 3]>,
) -> Result<Option<[f64; 3]>, String> {
    match (yaw, pitch, facing) {
        (None, None, None) => Ok(None),
        (Some(_), _, Some(_)) | (_, Some(_), Some(_)) => {
            Err("facing, or yaw and pitch: not both".into())
        }
        (None, Some(_), None) => Err("pitch goes with yaw".into()),
        (None, None, Some(f)) => {
            let len = f.iter().map(|v| v * v).sum::<f64>().sqrt();
            if !f.iter().all(|v| v.is_finite()) || len < 1e-6 {
                return Err("facing: a direction, not zero".into());
            }
            Ok(Some(f.map(|v| v / len)))
        }
        (Some(y), p, None) => {
            let p = p.unwrap_or(0.0);
            if !y.is_finite() {
                return Err("yaw: degrees".into());
            }
            if !(p.is_finite() && (-89.0..=89.0).contains(&p)) {
                return Err("pitch: -89 to 89 degrees".into());
            }
            let (y, p) = (y.to_radians(), p.to_radians());
            Ok(Some([p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]))
        }
    }
}

/// A facing's yaw and pitch in degrees (yaw 0 to 360 from +x about +z).
pub fn yaw_pitch(v: [f64; 3]) -> Option<(f64, f64)> {
    let len = v.iter().map(|c| c * c).sum::<f64>().sqrt();
    if !v.iter().all(|c| c.is_finite()) || len < 1e-6 {
        return None;
    }
    let yaw = v[1].atan2(v[0]).to_degrees().rem_euclid(360.0);
    let pitch = (v[2] / len).clamp(-1.0, 1.0).asin().to_degrees();
    Some((yaw, pitch))
}

/// `sim.give`: a weapon for a player's unit, made and added by the game's
/// own functions, as a starting profile gives one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GiveParams {
    /// `player.<index>`, or a simulated player's `sim.<n>`.
    pub player: String,
    /// The `weap` tag: a datum (`0xe1230045`) or a name
    /// (`objects\weapons\rifle\battle_rifle\battle_rifle`), as
    /// `edit.tags` lists them.
    pub weapon: String,
    /// The new weapon's first magazine, written once it is made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ammo: Option<Ammo>,
    /// Keep the unit's weapons and add this one as a spare (the game's
    /// mode 1: held only if the unit's own choice picks it). Default: the
    /// unit's weapons go and it holds the new one (mode 2).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
}

/// `sim.bsp.switch`: the structure BSP the game switches to, through the
/// request HaloScript's `switch_bsp` stores.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BspSwitchParams {
    /// The index in the scenario's structure BSP block.
    pub bsp: u16,
    /// Answer as soon as the request is stored (`{from, to, queued}`)
    /// rather than after the switch; `sim.bsps` says when the game has
    /// switched. An editor's link is not held through the load.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queue: bool,
}

/// `audio.play`: a sound tag started at a player's unit by the game's own
/// sound start (`SOUND_START_AT_MARKER`, the unit's head marker), as it
/// starts a dialogue line.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayParams {
    /// The `snd!` tag: a datum (`0xe1230045`) or a name, as `edit.tags`
    /// lists them.
    pub sound: String,
    /// `player.<index>`, or a simulated player's `sim.<n>`. Default
    /// `player.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
    /// Start it at this point of the world instead, by the game's own start
    /// for one (`SOUND_START_AT_POINT`). Not with `player`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 3]>,
}

/// `effect.play`: an effect tag started at a point of the world, as a
/// projectile's burst starts its own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectParams {
    /// The `effe` tag: a datum or a name, as `edit.tags` lists them.
    pub effect: String,
    pub at: [f64; 3],
    /// Where it points, of any length but none. Default straight up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<[f64; 3]>,
}

/// `world.object.animate`: an animation of an object's own graph, started
/// on its first channel at frame 0.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimateParams {
    /// The object, as `world.object` spells it (`scenery.12340000`).
    pub id: String,
    /// The animation's name in the object's graph (`idle`), one the graph
    /// itself holds: an inherited one is refused.
    pub animation: String,
}

/// `sim.unit.enter`: a unit put in a vehicle's seat by the guest's seat
/// entry (`UNIT_ENTER_VEHICLE`, `0x11ade0`), as the script call
/// `unit_enter_vehicle` does.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnitEnterParams {
    /// `player.<index>` (that player's unit) or a unit as `world.object`
    /// spells it (`actor.12340000`).
    pub unit: String,
    /// The vehicle, as `world.object` spells it (`vehicle.12340000`).
    pub vehicle: String,
    /// The seat's label in the vehicle tag (`warthog_d`), a string ID the
    /// loaded map names. Default: the vehicle's first seat, the driver's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<String>,
}

/// `sim.vehicle.unload` requests an exit from every occupied seat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleUnloadParams {
    /// A vehicle object ID such as `vehicle.12340000`.
    pub vehicle: String,
}

/// `recording.play`: a recorded animation of the loaded scenario
/// (`scnr +0x110`) played on a player's unit by the recording player
/// (`0x1fb360`), as the script call `recording_play` and its relatives do.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingPlayParams {
    /// The recording's name (without case), as the scenario's block names
    /// it.
    pub recording: String,
    /// `player.<index>`, or a simulated player's `sim.<n>`. Default
    /// `player.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
    /// What happens at the end: `play` (the unit keeps what it was given;
    /// default), `delete` (`recording_play_and_delete`: the unit is
    /// deleted) or `hover` (`recording_play_and_hover`: a vehicle hovers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

/// `sim.spawn`: an object made from its tag at a position.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnParams {
    /// An object tag (`weap`, `vehi`, `eqip`, `bipd`, `scen`, ...): a datum
    /// or a name.
    pub tag: String,
    /// Where (world units).
    pub pos: [f64; 3],
    /// Which way it faces: degrees about +z from +x (default: the tag's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f64>,
}

/// The tag groups `sim.spawn` makes objects of: the object types
/// `object_new` (`0xb7b40`) knows (its type table at `0x468630`).
pub const OBJECT_GROUPS: &[&str] = &[
    "bipd", "vehi", "weap", "eqip", "garb", "proj", "scen", "mach", "ctrl", "lifi", "ssce", "bloc",
    "crea",
];

/// What kind of session the game is in, from the simulation mode
/// (`docs/live/coop/live-coop.md` 1.1) and the squad session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    /// No game simulation (the menus).
    None,
    /// One machine: campaign, split screen.
    Local,
    /// The host of a synchronous (co-op, lockstep) game.
    CoopHost,
    /// A guest in a synchronous game.
    CoopGuest,
    /// The host of a distributed (multiplayer, host-authoritative) game.
    MpHost,
    /// A client in a distributed game.
    MpClient,
    /// The game didn't say (no session probe, or the read failed).
    #[default]
    Unknown,
}

impl SessionKind {
    /// From the simulation world's mode word (`[0x4cf77c]+8`): 0 none, 1
    /// local, 2 sync-server, 3 sync-client, 4 dist-server, 5 dist-client.
    /// This is not the game mode's numbering (options `+4`: 2 sync client,
    /// 3 sync server, 4 dist client, 5 dist server); the world's setup maps
    /// one to the other through the jump table at `0x68da8`.
    pub fn from_sim_mode(mode: u32) -> SessionKind {
        match mode {
            0 => SessionKind::None,
            1 => SessionKind::Local,
            2 => SessionKind::CoopHost,
            3 => SessionKind::CoopGuest,
            4 => SessionKind::MpHost,
            5 => SessionKind::MpClient,
            _ => SessionKind::Unknown,
        }
    }

    /// Whether a host write keeps the session sound. A synchronous game
    /// runs the same simulation on every machine and compares hashes: a
    /// write on one desyncs the rest. A distributed client's writes are
    /// overwritten by its host. An unknown session is refused rather than
    /// guessed.
    pub fn writes(self) -> Result<(), &'static str> {
        match self {
            SessionKind::None | SessionKind::Local | SessionKind::MpHost => Ok(()),
            SessionKind::CoopHost | SessionKind::CoopGuest => Err(
                "a co-op (synchronous) session: a host write desyncs the guests and trips the sim hash; \
                 drive the player with pads instead (sim.player.pad, input.pad)",
            ),
            SessionKind::MpClient => Err(
                "a multiplayer client: the host owns the game state and overwrites a client's writes; \
                 send the request to the host",
            ),
            SessionKind::Unknown => Err(
                "the session kind is unknown (no session probe, or it couldn't be read), so a write \
                 can't be shown not to desync a co-op session",
            ),
        }
    }
}

/// `sim.session`'s answer, and the `session` root of `sim.expect`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionView {
    pub kind: SessionKind,
    /// The raw simulation mode, when read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim_mode: Option<u32>,
    /// The squad session, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peers: Option<u32>,
    /// The people on the other machines of a game this one hosts: its peers
    /// less itself and the bots, each of which is a peer of its own. None
    /// when the counts do not agree yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub people: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub players: Option<u32>,
    /// `local`, `synchronous` or `distributed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campaign: Option<bool>,
    /// The campaign the session holds (Halo 2's is 1); -1 for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campaign_id: Option<i32>,
    /// The campaign level the session holds, by map id; -1 for none. What
    /// a co-op lobby's Start loads, and what it advertises to a guest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_id: Option<i32>,
    /// The session's difficulty: 0 easy, 1 normal, 2 heroic, 3 legendary;
    /// 65535 for none (a session counts as a campaign only once it is set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<u32>,
    /// Whether `sim.state.set` and `world.poke` may write in this session.
    pub writes: bool,
    /// Why not, when it may not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl SessionView {
    /// Fills `writes` and `why` from `kind`.
    pub fn settle(mut self) -> SessionView {
        match self.kind.writes() {
            Ok(()) => {
                self.writes = true;
                self.why = None;
            }
            Err(why) => {
                self.writes = false;
                self.why = Some(why.into());
            }
        }
        self
    }
}

/// `sim.view`'s params: which roots to read (default [`DEFAULT_ROOTS`]:
/// all but `object`, which lists every object in the world).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roots: Option<Vec<String>>,
}

/// `sim.expect`'s params: expectations as `h2 agent run` writes them
/// (`"/player/1/team == 1"`, or `{"pointer", "op", "want"}`), with
/// pointers into `sim.view`'s document.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectParams {
    pub checks: Vec<Expect>,
}

/// The roots of `sim.view`'s document:
///
/// | root | what | pointer |
/// |---|---|---|
/// | `at` | the stamp ([`crate::At`]) | `/at/phase` |
/// | `session` | [`SessionView`] | `/session/kind` |
/// | `ui` | `ui.screen`'s answer, `null` without one | `/ui/screen` |
/// | `player` | players by index: the `world` object plus `health`, `shield`, `grenades`, `ammo` | `/player/1/team` |
/// | `object` | every `world` object by id | `/object/vehicle.e2000003/occupied` |
/// | `count` | objects by kind, `team` by team, `total` | `/count/player`, `/count/team/1` |
/// | `sim` | simulated players by the `<n>` of `sim.<n>`, and `count` | `/sim/1/player` |
/// | `input` | `input.state`'s answer | `/input/pad/active` |
pub const ROOTS: &[&str] = &[
    "at", "session", "ui", "player", "object", "count", "sim", "input",
];

/// The roots read when none are named.
pub const DEFAULT_ROOTS: &[&str] = &["at", "session", "ui", "player", "count", "sim", "input"];

/// The roots a set of expectations points into (an empty pointer: all).
pub fn roots(checks: &[Expect]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for c in checks {
        match c.pointer.split('/').nth(1) {
            None => return ROOTS.iter().map(|r| (*r).into()).collect(),
            Some(r) => v.push(r.into()),
        }
    }
    v.sort_unstable();
    v.dedup();
    v
}

/// Checks root names against [`ROOTS`].
pub fn check_roots(roots: &[String]) -> Result<(), RpcError> {
    match roots.iter().find(|r| !ROOTS.contains(&r.as_str())) {
        Some(r) => Err(RpcError::new(
            code::INVALID_PARAMS,
            format!("no root {r:?}; roots are {}", ROOTS.join(" ")),
        )),
        None => Ok(()),
    }
}

/// A call to the game: [`crate::Client`], or a fake in tests.
pub trait Rpc {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError>;
}

impl Rpc for crate::Client {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        crate::Client::call(self, method, params).map_err(|e| match e {
            crate::CallError::Rpc(e) => e,
            e => RpcError::new(code::UNAVAILABLE, format!("{method}: {e}")),
        })
    }
}

/// `h2 agent sim until`: `sim.expect` every `every` ticks until it passes
/// or `timeout_ticks` have passed. The last verdict, with the `ticks`
/// waited; a timeout is an error whose data is that verdict.
pub fn until(
    rpc: &mut dyn Rpc,
    checks: &[Expect],
    timeout_ticks: u64,
    every: u64,
) -> Result<Value, RpcError> {
    let every = every.max(1);
    let params = serde_json::to_value(ExpectParams {
        checks: checks.to_vec(),
    })
    .expect("expectations serialise");
    let mut waited = 0;
    loop {
        let mut v = rpc.call(method::EXPECT, params.clone())?;
        v["ticks"] = json!(waited);
        if v["pass"] == true {
            return Ok(v);
        }
        if waited >= timeout_ticks {
            let mut e = RpcError::new(
                code::TIMEOUT,
                format!("the expectations didn't hold within {timeout_ticks} ticks"),
            );
            e.data = Some(v);
            return Err(e);
        }
        let step = every.min(timeout_ticks - waited);
        // Generous wall time: a loading or slow game ticks slowly.
        rpc.call(
            crate::method::WAIT,
            json!({ "until": { "ticks": step }, "timeout_ms": 5000 + step * 200 }),
        )?;
        waited += step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_slots_are_names_or_numbers() {
        let p: MarkParams = serde_json::from_value(json!({})).unwrap();
        assert_eq!(p.slot_name().unwrap(), DEFAULT_MARK_SLOT);
        let p: MarkParams = serde_json::from_value(json!({"slot": 2})).unwrap();
        assert_eq!(p.slot_name().unwrap(), "2");
        let p: MarkParams = serde_json::from_value(json!({"slot": " ledge "})).unwrap();
        assert_eq!(p.slot_name().unwrap(), "ledge");
        for bad in [json!(""), json!("x".repeat(MAX_MARK_SLOT + 1))] {
            let p: MarkParams = serde_json::from_value(json!({"slot": bad})).unwrap();
            assert!(p.slot_name().is_err());
        }
        assert!(serde_json::from_value::<MarkParams>(json!({"slots": 1})).is_err());
    }

    #[test]
    fn unit_enter_params_take_a_seat_by_name_and_refuse_unknown_fields() {
        let p: UnitEnterParams =
            serde_json::from_value(json!({"unit": "player.0", "vehicle": "vehicle.12340000"})).unwrap();
        assert_eq!((p.unit.as_str(), p.seat), ("player.0", None));
        let p: UnitEnterParams = serde_json::from_value(
            json!({"unit": "player.0", "vehicle": "vehicle.12340000", "seat": "warthog_p"}),
        )
        .unwrap();
        assert_eq!(p.seat.as_deref(), Some("warthog_p"));
        assert!(serde_json::from_value::<UnitEnterParams>(json!({"unit": "player.0"})).is_err());
        assert!(serde_json::from_value::<UnitEnterParams>(
            json!({"unit": "a", "vehicle": "b", "seats": 1})
        )
        .is_err());
        assert!(method::ALL.contains(&method::UNIT_ENTER));
    }

    #[test]
    fn a_recall_teleports_with_the_aim_else_yaw_and_pitch() {
        let mut m = Mark {
            slot: "quick".into(),
            player: "player.0".into(),
            pos: [1.0, 2.0, 3.0],
            forward: Some([0.0, 1.0, 0.0]),
            yaw: Some(90.0),
            pitch: Some(0.0),
            map: Some("lockout".into()),
        };
        let p = m.recall("player.0".into());
        assert_eq!((p.pos, p.facing, p.yaw), (Some([1.0, 2.0, 3.0]), Some([0.0, 1.0, 0.0]), None));
        assert!(p.facing_vector().unwrap().is_some());
        m.forward = Some([0.0; 3]);
        m.pitch = Some(95.0);
        let p = m.recall("sim.1".into());
        assert_eq!((p.facing, p.yaw, p.pitch), (None, Some(90.0), Some(89.0)));
        assert!(p.facing_vector().is_ok());
        m.forward = None;
        m.yaw = None;
        let p = m.recall("player.0".into());
        assert_eq!(p.facing_vector().unwrap(), None);
        assert_eq!(p.player, "player.0");
    }

    #[test]
    fn session_kinds_come_from_the_sim_mode() {
        let kinds: Vec<SessionKind> = (0..7).map(SessionKind::from_sim_mode).collect();
        assert_eq!(
            kinds,
            [
                SessionKind::None,
                SessionKind::Local,
                SessionKind::CoopHost,
                SessionKind::CoopGuest,
                SessionKind::MpHost,
                SessionKind::MpClient,
                SessionKind::Unknown
            ]
        );
    }

    #[test]
    fn only_local_and_multiplayer_hosts_take_writes() {
        for k in [SessionKind::None, SessionKind::Local, SessionKind::MpHost] {
            assert!(k.writes().is_ok(), "{k:?}");
        }
        for k in [
            SessionKind::CoopHost,
            SessionKind::CoopGuest,
            SessionKind::MpClient,
            SessionKind::Unknown,
        ] {
            assert!(k.writes().is_err(), "{k:?}");
        }
        let v = SessionView {
            kind: SessionKind::CoopHost,
            ..Default::default()
        }
        .settle();
        assert!(!v.writes);
        assert!(v.why.unwrap().contains("co-op"));
    }

    #[test]
    fn add_params_parse_and_refuse_strays() {
        let p: AddParams = serde_json::from_value(json!({
            "kind": "phantom", "source": "script", "team": 1,
            "steps": [{"buttons": ["a"], "ticks": 2}]
        }))
        .unwrap();
        assert_eq!(
            (p.kind, p.source, p.team),
            (PlayerKind::Phantom, SourceKind::Script, Some(1))
        );
        assert_eq!(p.steps.len(), 1);
        assert!(
            serde_json::from_value::<AddParams>(json!({"kind": "ai", "source": "brain"})).is_err()
        );
        assert!(
            serde_json::from_value::<AddParams>(
                json!({"kind": "phantom", "source": "brain", "bot": true})
            )
            .is_err()
        );
    }

    #[test]
    fn set_params_take_only_known_fields() {
        let p: SetParams = serde_json::from_value(json!({
            "player": "player.1", "pos": [1, 2, 3], "health": 0.5,
            "grenades": {"frag": 2}
        }))
        .unwrap();
        assert_eq!(p.pos, Some([1.0, 2.0, 3.0]));
        assert_eq!(p.grenades.unwrap().frag, Some(2));
        let p: SetParams = serde_json::from_value(json!({
            "player": "player.0", "pos": [1, 2, 3], "forward": [0, 1, 0]
        }))
        .unwrap();
        assert_eq!(p.facing, Some([0.0, 1.0, 0.0]), "forward is facing");
        assert!(
            serde_json::from_value::<SetParams>(json!({"player": "player.1", "god": true}))
                .is_err()
        );
    }

    #[test]
    fn facings_come_from_yaw_and_pitch_or_a_direction() {
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9);
        assert_eq!(facing_vector(None, None, None), Ok(None));
        let f = facing_vector(Some(90.0), None, None).unwrap().unwrap();
        assert!(near(f, [0.0, 1.0, 0.0]), "{f:?}");
        let f = facing_vector(Some(180.0), Some(30.0), None)
            .unwrap()
            .unwrap();
        assert!(near(f, [-(3f64.sqrt()) / 2.0, 0.0, 0.5]), "{f:?}");
        let f = facing_vector(None, None, Some([0.0, 0.0, 2.0]))
            .unwrap()
            .unwrap();
        assert!(near(f, [0.0, 0.0, 1.0]));
        assert!(facing_vector(None, Some(10.0), None).is_err());
        assert!(facing_vector(Some(0.0), Some(90.0), None).is_err());
        assert!(facing_vector(Some(0.0), None, Some([1.0, 0.0, 0.0])).is_err());
        assert!(facing_vector(None, None, Some([0.0; 3])).is_err());
        let (y, p) = yaw_pitch([-0.939, -0.343, 0.0]).unwrap();
        assert!((y - 200.06).abs() < 0.01 && p.abs() < 1e-9, "{y} {p}");
        let (y, p) = yaw_pitch([0.0, 0.5, 0.5]).unwrap();
        assert!((y - 90.0).abs() < 1e-9 && (p - 45.0).abs() < 1e-9);
        assert_eq!(yaw_pitch([0.0; 3]), None);
    }

    #[test]
    fn give_and_spawn_params_parse() {
        let p: GiveParams = serde_json::from_value(json!({
            "player": "player.0", "weapon": "0xe1230045", "ammo": {"loaded": 3}
        }))
        .unwrap();
        assert!(!p.keep);
        assert_eq!(p.ammo.unwrap().loaded, Some(3));
        assert!(
            serde_json::from_value::<GiveParams>(json!({"player": "player.0"})).is_err(),
            "a weapon is required"
        );
        let s: SpawnParams =
            serde_json::from_value(json!({"tag": "vehicles\\warthog", "pos": [1, 2, 3]})).unwrap();
        assert_eq!((s.pos, s.yaw), ([1.0, 2.0, 3.0], None));
        assert!(serde_json::from_value::<SpawnParams>(json!({"tag": "x"})).is_err());
    }

    #[test]
    fn bsp_switch_params_parse() {
        let p: BspSwitchParams = serde_json::from_value(json!({"bsp": 2})).unwrap();
        assert_eq!(p.bsp, 2);
        for bad in [json!({}), json!({"bsp": -1}), json!({"bsp": 1.5}), json!({"bsp": 1, "x": 0})] {
            assert!(serde_json::from_value::<BspSwitchParams>(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn roots_come_from_the_pointers() {
        let checks: Vec<Expect> = serde_json::from_value(json!([
            "/player/0/team == 1",
            "/at/phase == \"gameplay\"",
            {"pointer": "/player/1/team", "op": "==", "want": 0}
        ]))
        .unwrap();
        assert_eq!(roots(&checks), ["at", "player"]);
        assert!(check_roots(&roots(&checks)).is_ok());
        assert!(check_roots(&["nope".into()]).is_err());
        let whole = Expect::new("", crate::expect::Op::Exists, None).unwrap();
        assert_eq!(roots(&[whole]).len(), ROOTS.len());
    }

    /// A game whose player 1 changes team after `turn` polls.
    struct Game {
        polls: u32,
        turn: u32,
        waits: Vec<Value>,
    }

    impl Rpc for Game {
        fn call(&mut self, m: &str, p: Value) -> Result<Value, RpcError> {
            match m {
                method::EXPECT => {
                    self.polls += 1;
                    let team = if self.polls > self.turn { 1 } else { 0 };
                    let view = json!({"player": {"1": {"team": team}}});
                    let p: ExpectParams = serde_json::from_value(p).unwrap();
                    Ok(crate::expect::verdict(&view, &p.checks))
                }
                crate::method::WAIT => {
                    self.waits.push(p);
                    Ok(json!({}))
                }
                _ => Err(RpcError::new(code::METHOD_NOT_FOUND, m)),
            }
        }
    }

    #[test]
    fn until_polls_and_gives_up_with_the_last_verdict() {
        let checks = [Expect::parse("/player/1/team == 1").unwrap()];
        let mut g = Game {
            polls: 0,
            turn: 2,
            waits: vec![],
        };
        let v = until(&mut g, &checks, 100, 10).unwrap();
        assert_eq!(
            (v["pass"].clone(), v["ticks"].clone()),
            (json!(true), json!(20))
        );
        assert_eq!(g.waits[0]["until"]["ticks"], 10);
        let mut g = Game {
            polls: 0,
            turn: 9,
            waits: vec![],
        };
        let e = until(&mut g, &checks, 15, 10).unwrap_err();
        assert_eq!(e.code, code::TIMEOUT);
        let last = e.data.unwrap();
        assert_eq!(last["ticks"], 15);
        assert_eq!(last["expects"][0]["got"], 0);
        assert_eq!(
            g.waits[1]["until"]["ticks"], 5,
            "the last wait stops at the timeout"
        );
    }
}
