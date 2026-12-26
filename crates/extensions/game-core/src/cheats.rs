//! Our cheats, for the debug menu and `h2 agent` (docs/extensions/debug-menu/debug-menu.md).
//!
//! The retail game ships no usable cheat commands, so these are our own
//! effects, applied after each game tick to the local players' units with
//! the helpers our skulls use (`skulls_custom`):
//!
//! * `god`: the body's cannot-take-damage flag (`BODY_DAMAGE_FLAGS` bit
//!   `CANNOT_TAKE_DAMAGE`), set while on; cleared on the units we set it
//!   on when switched off, never on a unit the game had flagged itself;
//! * `infinite_ammo`: each magazine's reserve to its definition's maximum
//!   (an energy weapon's charge to full) and both grenade counts topped;
//! * `bottomless_clip`: each magazine's loaded rounds to the definition's
//!   rounds-loaded maximum, so no reload is ever needed;
//! * `game_speed`: game time's tick rate, seconds per tick and speed
//!   fields set the way the game's own set-speed helper (`0x146980`) sets
//!   them, from the options' tick rate; held while not 1, restored once;
//! * `fly` ([`flight`]): flight with the player's own controls, through
//!   the game's physics (walls still stop you). On the ground, a crouch
//!   press takes off. In the air the move stick flies where you look (look
//!   up and push forward to climb), jump climbs, crouch sinks, and holding
//!   the stick fully for half a second ramps the speed up to four times.
//!   Coming down onto a floor with crouch held lands; switching fly off in
//!   the air drops you, shielded from the fall;
//! * `noclip` ([`flight`]): the same controls, flying from the moment it
//!   is on, through walls: we hold the body's position ourselves and, before
//!   each tick, move the unit there with the game's own move
//!   (`object_set_position`, `0xb75a0`, as `sim.state.set`'s facing and the
//!   Forge body's flight call it), which tells its physics, pose and
//!   partition, so the unit itself goes through geometry, not only the view.
//!   A body moved between ticks by someone else (a teleport) is held where
//!   it lands. The body takes no damage meanwhile.
//!   Off hands the body back to the physics where it is; for three seconds
//!   it is shielded and watched, and put back on the last floor the
//!   physics stood it on if it is stuck (not moving while airborne or
//!   pushing the stick) or falls 20 units. With fly on too, turning noclip
//!   off leaves you flying;
//! * `hide_hud`: the HUD globals' shown flag, which the HUD's draw test
//!   (`0x13939b`) reads and a script builtin (`0x2aa61a`) writes, held at 0;
//!   the value the game last set is put back when off;
//! * `ai_off`: the AI globals' on byte, which `ai_update` (`0x1c83c0`)
//!   gates every actor on and the script's `ai` switch writes, held at 0
//!   (the actors stand still); the value the game last set is put back
//!   when off;
//! * `hidden`: the AI disregards the local players' units while the actors
//!   keep fighting each other: the unit flag HaloScript's `ai_disregard`
//!   sets (`0x2a5640` calls `0x275160`, which, for each unit of the list,
//!   ors `0x80` into the long at `+0x134`, or clears it for false), set while
//!   on and cleared when off on the units we set it on, never on a unit the
//!   game (a script) had flagged itself.
//!
//! The classic debug menu's own cheats (docs/extensions/debug-menu/cheats.md, "How a cheat
//! acts") are of two kinds, both inside the before-tick row's body ([`hold_and_tick`]) with
//! no lock held:
//!
//! * the switches `bump_possession`, `jetpack`, `medusa`,
//!   `reflexive_damage_effects`, `super_jump`, `valhalla`, `chevy`
//!   and `omnipotent`, the fields of `sim_game::cheats::Cheats`
//!   (here [`Classic`]). While any is on, the game tick's guest call runs
//!   inside a `sim_game::cheats::TickScope` carrying them, and the native
//!   ports that carry a cheat's branch read `sim_game::cheats::active`.
//!   The scope lasts the tick and nothing else: a refusal, the main menu
//!   and a map change enter none, so every port runs as retail and no
//!   cheat state is left behind to undo;
//! * [`powers`]: the one-shot actions `teleport_to_camera` and
//!   `active_camouflage`;
//! * [`drops`]: the one-shot actions `all_weapons`, `all_vehicles` and
//!   `all_powerups`.
//!
//! An action is an [`Action`] queued by `cheat.set {name, value: true}` and
//! run once at the next tick of a running game: never replayed, never kept
//! over a map change or a refusal. A fault in one of these modules' guest
//! work is logged and the game tick still runs.
//!
//! The host methods: `cheat.list` (each cheat, its value, why it is
//! refused if it is, and why it waits if no game is running) and
//! `cheat.set {name, value}`. A cheat set at the main menu is kept and
//! takes hold when a campaign or multiplayer game starts; until then the
//! list says it is `pending`. An action is refused at the main menu
//! instead (it is not kept).
//!
//! Who may cheat, and where ([`policy`]): anyone off Xbox Live; on Live,
//! only the gamertags on [`policy::LIVE_ALLOWED`]. Whoever you are, a
//! lockstep run refuses every cheat, and a co-op session or a networked
//! game's guest refuses the ones that change the simulation (all but
//! `hide_hud`): only this machine would change. A networked game's host
//! keeps them (its simulation is the game) but not `game_speed`. A cheat
//! that becomes refused while on is switched off and undone.
//!
//! Research points (addresses and offsets only):
//! * game time at `[0x510c54]` (`guest_layout::points::GAME_TIME`): `+0x2` the
//!   tick rate (i16), `+0x4` seconds per tick (f32), `+0xc` the speed
//!   (f32). Its update (`0x146660`) runs `rate * speed * dt` ticks a
//!   frame; `0x1465b0` (a new map) puts the speed back to 1;
//! * the options' tick rate: i16 at `+0xe` in the game globals
//!   (`[0x4e6948]`);
//! * a weapon's magazine: loaded rounds at `+0x4` in its state (`0x228 +
//!   0x10 * i`); the definition's rounds-loaded maximum at `+0xa` in its
//!   magazine block (`0x101a10` fills a magazine from it);
//! * the unit control (`0xc6de0`, copied into the unit at `0xc6e02..`):
//!   control flags at unit `+0x148` (bit 0 crouch, read by the biped's
//!   crouch request at `0xe28b1`; bit 1 jump, read by its jump test at
//!   `0xe469c`), throttle at `+0x1b0` (forward, left, up), aiming vector
//!   at `+0x15c`; the object's position at `+0x64` (object_set_position,
//!   `0xb75a0`, stores it at `0xb74c4`);
//! * the HUD globals at `[0x510c4c]`: `+0x1d2` the shown flag (byte; set
//!   to 1 at `0x1391a1`);
//! * the unit flags at `+0x134`: bit 7 the AI's disregard (`0x27520b`,
//!   `0x275213`);
//! * the AI globals at `[0x4f55d0]` (`guest_layout::points::AI_GLOBALS`): `+0`
//!   the on byte. `ai_update` checks it at `0x1c83d8` before running any
//!   actor (docs/live/bots/bots.md 2.4, docs/retail/engine-map/README.md), and the
//!   script's `ai` switch stores its boolean there at `0x2a4d31`
//!   (docs/formats/firefight/firefight.md, `firefight::guest::switch_ai_on`); `world.ai`
//!   reads it as `globals.on` (`agent::ai`).

mod drops;
pub mod flight;
pub mod policy;
mod powers;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use agent::Access;
use agent_proto::{RpcError, code};
use guest_layout::entry::{Cx, EntryError, EntryFuture, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use serde_json::{Value, json};

use crate::skulls_custom::{
    BODY_DAMAGE_FLAGS, CANNOT_TAKE_DAMAGE, GAME_GLOBALS, GLOBALS_MODE, LocalUnit, MAGAZINE_STRIDE,
    MAX_MAGAZINES, UNIT_GRENADES, WEAP_MAGAZINE_BLOCK, WEAP_MAGAZINE_COUNT, WEAP_MAGAZINE_STRIDE,
    WEAPON_MAGAZINES, local_units, refill, weapon_definition, weapons_of,
};
use flight::Pilot;
use policy::{Reach, Refusals, Session};

/// The feature id in the plan and `H2_FEATURES`.
pub const FEATURE: &str = "cheats";

/// Game time's tick rate (i16).
pub const TIME_RATE: u32 = 0x2;
/// Game time's seconds per tick (f32).
pub const TIME_TICK_SECONDS: u32 = 0x4;
/// Game time's speed (f32).
pub const TIME_SPEED: u32 = 0xc;
/// The options' tick rate in the game globals (i16).
pub const GLOBALS_TICK_RATE: u32 = 0xe;
/// A magazine's loaded rounds (i16), in the weapon's state.
pub const MAGAZINE_LOADED: u32 = 0x4;
/// The definition's rounds-loaded maximum (i16), in a magazine block.
pub const WEAP_LOADED_MAX: u32 = 0xa;
/// The HUD globals pointer, and its shown flag (byte).
pub const HUD_GLOBALS: u32 = 0x0051_0c4c;
pub const HUD_SHOWN: u32 = 0x1d2;
/// The AI globals' on byte (the pointer is `guest_layout::points::AI_GLOBALS`).
pub const AI_ON: u32 = 0x0;
/// The unit flags (u32), and the bit `ai_disregard` sets in them.
pub const UNIT_FLAGS: u32 = 0x134;
pub const AI_DISREGARD: u32 = 0x80;
/// `object_set_position`: EAX the position (or 0), ECX the forward, EDX the
/// up (or 0), stdcall `(object, 0, 0)`, `ret 0xc`.
pub const OBJECT_SET_POSITION: u32 = 0x000b_75a0;

/// What the noclip row calls itself: the game's move, then the tick.
const OWN_CALLS: &[u32] = &[OBJECT_SET_POSITION, guest_layout::points::GAME_TICK.base];

/// The parts of [`GUEST_CALLS`]: the row's own, then each module's.
const CALL_PARTS: [&[u32]; 3] = [OWN_CALLS, powers::GUEST_CALLS, drops::GUEST_CALLS];

/// How many addresses the parts hold in all.
const CALL_COUNT: usize = {
    let (mut n, mut i) = (0, 0);
    while i < CALL_PARTS.len() {
        n += CALL_PARTS[i].len();
        i += 1;
    }
    n
};

/// The parts one after the other (an address two parts call is listed
/// twice; declaring it twice is one declaration).
const CALLS: [u32; CALL_COUNT] = {
    let mut all = [0; CALL_COUNT];
    let (mut n, mut i) = (0, 0);
    while i < CALL_PARTS.len() {
        let mut j = 0;
        while j < CALL_PARTS[i].len() {
            all[n] = CALL_PARTS[i][j];
            n += 1;
            j += 1;
        }
        i += 1;
    }
    all
};

/// Every guest function the cheats call: the noclip row's move and the
/// tick, and what [`powers`] and [`drops`] call.
pub const GUEST_CALLS: &[u32] = &CALLS;

/// A one-shot of the classic debug menu, run once at the next tick of a
/// running game by [`powers`] or [`drops`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Action {
    TeleportToCamera,
    ActiveCamouflage,
    /// Takes the camouflage `ActiveCamouflage` gave off again (the debug
    /// build's command takes a boolean).
    DisableCamouflage,
    AllWeapons,
    AllVehicles,
    AllPowerups,
}

/// What an action did, as its module reports it: it did what it is for, or
/// it could do nothing and says why (no powerups on this map, no room, no
/// local player). `cheat.list` gives the last one as `last`, so a command
/// that spawned nothing is never shown as a success.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Outcome {
    Done,
    Nothing(String),
}

impl Outcome {
    /// Nothing was done, for `why`.
    pub(super) fn nothing(why: impl Into<String>) -> Self {
        Outcome::Nothing(why.into())
    }
}

impl Action {
    /// Runs the action: the guest work of the module that owns it.
    async fn run(self, cx: &Cx, scratch: u32) -> Result<Outcome, EntryError> {
        match self {
            Action::TeleportToCamera | Action::ActiveCamouflage | Action::DisableCamouflage => {
                powers::execute(cx, self, scratch).await
            }
            Action::AllWeapons | Action::AllVehicles | Action::AllPowerups => drops::execute(cx, self, scratch).await,
        }
    }
}

/// The game modes cheats act in (the game globals' mode): campaign and
/// multiplayer, not the main menu.
const PLAYING: [u32; 2] = [1, 2];

/// Why a cheat that is on does nothing yet: no game is running.
pub const PENDING: &str = "no game is running: takes hold when a campaign or multiplayer game starts";

/// The speeds offered.
pub const SPEEDS: [f32; 7] = [0.1, 0.25, 0.5, 1.0, 1.5, 2.0, 4.0];

/// Whether a campaign or multiplayer game is running (the game globals'
/// mode), where cheats act. False when the globals can't be read.
pub fn playing(m: &dyn GuestMemory) -> bool {
    let Ok(globals) = m.u32(GAME_GLOBALS) else {
        return false;
    };
    globals != 0
        && m
            .u32(globals.wrapping_add(GLOBALS_MODE))
            .is_ok_and(|mode| PLAYING.contains(&mode))
}

/// Seconds per tick when game time can't say (30 ticks a second).
const DEFAULT_TICK: f32 = 1.0 / 30.0;

/// Why cheats are refused, if they are, in a session that is not on
/// Live: `sim_mode` is the simulation's mode (`coop_probe::read_sim`),
/// `lockstep` a lockstep run. The simulation cheats' answer.
pub fn refusal(sim_mode: Option<u32>, lockstep: bool) -> Option<String> {
    policy::refusals(&Session {
        sim_mode,
        lockstep,
        live: policy::Live::Off,
    })
    .simulation
}

/// The simulation's mode, read as `coop_probe::read_sim` does.
pub fn sim_mode(m: &dyn GuestMemory) -> Option<u32> {
    let g = m.u32(guest_layout::points::SIM_GLOBALS.base).ok()?;
    if g == 0 {
        return None;
    }
    m.u32(g.wrapping_add(0x8)).ok()
}

/// Game time's fields for speed `s`, the way the game's set-speed helper
/// computes them from the options' tick rate: (tick rate, seconds per
/// tick, speed). More ticks a second when slower, each one shorter. Game
/// time runs `rate * speed * seconds per tick` = `speed` seconds a real
/// second, so the speed is `s` itself; the rate is the nearest whole one
/// (4x at 30 ticks a second: 8 ticks a second of game time, 32 run).
pub fn speed_fields(options_rate: i16, s: f32) -> (i16, f32, f32) {
    let base = f32::from(options_rate.max(1));
    let s = s.max(0.01);
    let rate = (base / s).round().clamp(1.0, f32::from(i16::MAX)) as i16;
    (rate, 1.0 / f32::from(rate), s)
}

/// A held byte: what the game last set, and whether ours is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Held {
    game: Option<u8>,
}

/// What is on, and what we did to undo.
#[derive(Debug)]
pub struct Cheats {
    pub god: bool,
    pub ammo: bool,
    pub bottomless: bool,
    pub speed: f32,
    pub fly: bool,
    pub noclip: bool,
    pub hide_hud: bool,
    pub ai_off: bool,
    pub hidden: bool,
    /// The classic switches: the cheats the game tick runs with.
    classic: Classic,
    /// Actions waiting for the next tick of a running game, each once.
    actions: Vec<Action>,
    /// What each action last did, the newest of each (`cheat.list`'s `last`);
    /// cleared when the action is asked again and with the map.
    last: Vec<(Action, Outcome)>,
    /// Units whose damage flag we set (datums).
    flagged: HashSet<u32>,
    /// Units whose AI-disregard flag we set (datums).
    disregarded: HashSet<u32>,
    /// Game time is at a speed we set.
    sped: bool,
    /// Each local unit's flight (datums).
    pilots: HashMap<u32, Pilot>,
    /// The HUD's shown flag, while we hold it.
    hud: Held,
    /// The AI globals' on byte, while we hold it.
    ai: Held,
    /// The feature is in the plan.
    pub installed: bool,
}

impl Default for Cheats {
    fn default() -> Self {
        Cheats {
            god: false,
            ammo: false,
            bottomless: false,
            speed: 1.0,
            fly: false,
            noclip: false,
            hide_hud: false,
            ai_off: false,
            hidden: false,
            classic: Classic::default(),
            actions: Vec::new(),
            last: Vec::new(),
            flagged: HashSet::new(),
            disregarded: HashSet::new(),
            sped: false,
            pilots: HashMap::new(),
            hud: Held::default(),
            ai: Held::default(),
            installed: true,
        }
    }
}

/// How `cheat.list` shows a cheat and `cheat.set` takes it.
#[derive(Clone, Copy)]
enum Kind {
    /// On or off.
    Switch,
    /// One of [`SPEEDS`].
    Speed,
    /// Done once when set to true; when set to false, the second action if
    /// there is one (a command that takes a boolean), else refused.
    Action(Action, Option<Action>),
}

/// One cheat as `cheat.list` lists it.
struct Info {
    name: &'static str,
    label: &'static str,
    about: &'static str,
    reach: Reach,
    kind: Kind,
}

const fn switch(name: &'static str, label: &'static str, about: &'static str, reach: Reach) -> Info {
    Info { name, label, about, reach, kind: Kind::Switch }
}

const fn action(
    name: &'static str,
    label: &'static str,
    about: &'static str,
    what: Action,
    off: Option<Action>,
) -> Info {
    Info { name, label, about, reach: Reach::Command, kind: Kind::Action(what, off) }
}

const GOD: Info = switch("god", "God mode", "the local players take no damage", Reach::Simulation);
const AMMO: Info = switch(
    "infinite_ammo",
    "Infinite ammo",
    "reserve ammo, battery and grenades kept full. Reloads still happen.",
    Reach::Simulation,
);
const BOTTOMLESS: Info = switch(
    "bottomless_clip",
    "Bottomless clip",
    "the loaded magazine stays full, so no reloads. Plasma heat still builds.",
    Reach::Simulation,
);
const SPEED: Info = Info {
    name: "game_speed",
    label: "Game speed",
    about: "game time against real time. Back to 1 on a new map.",
    reach: Reach::Clock,
    kind: Kind::Speed,
};
const FLY: Info = switch(
    "fly",
    "Fly",
    "crouch to take off. Stick flies where you look, jump rises, crouch sinks. Land with crouch.",
    Reach::Simulation,
);
const NOCLIP: Info = switch(
    "noclip",
    "Noclip",
    "fly through walls. Stick flies where you look, jump rises, crouch sinks. Off drops you here.",
    Reach::Simulation,
);
const HUD: Info = switch("hide_hud", "Hide HUD", "the HUD hidden, as a script's HUD switch hides it", Reach::Local);
const AI_OFF: Info = switch(
    "ai_off",
    "AI off",
    "the actors stand still, as the script's ai switch stops them",
    Reach::Simulation,
);
const HIDDEN: Info = switch(
    "hidden",
    "Hidden from AI",
    "the AI ignores you, as a script's ai_disregard does. The actors still fight each other.",
    Reach::Simulation,
);
const BUMP_POSSESSION: Info = switch(
    "bump_possession",
    "Bump possession",
    "a player's biped that bumps a biped or vehicle no player holds takes it over",
    Reach::Simulation,
);
const JETPACK: Info = switch(
    "jetpack",
    "Jetpack",
    "on foot hold LT + RT (Boxer B + RT). Aim to steer, crouch to slow. H2 movement only, no dual wielding.",
    Reach::Simulation,
);
const MEDUSA: Info = switch(
    "medusa",
    "Medusa",
    "an actor that acknowledges an enemy player dies",
    Reach::Simulation,
);
const REFLEXIVE_DAMAGE: Info = switch(
    "reflexive_damage_effects",
    "Reflexive damage effects",
    "a hit on a unit no local user holds plays its damage effect for the first local user",
    Reach::Simulation,
);
const SUPER_JUMP: Info =
    switch("super_jump", "Super jump", "a player's jump launches four times as fast", Reach::Simulation);
const VALHALLA: Info = switch(
    "valhalla",
    "Valhalla",
    "bipeds and vehicles hit get full vitality back, except by damage with flag bit 0x800",
    Reach::Simulation,
);
const CHEVY: Info = switch(
    "chevy",
    "Chevy",
    "vehicle damage is scaled to zero after the definition's own scaling",
    Reach::Simulation,
);
const OMNIPOTENT: Info = switch(
    "omnipotent",
    "Omnipotent",
    "damage a player deals kills its target outright, unless the target cannot die",
    Reach::Simulation,
);
const TELEPORT_TO_CAMERA: Info = action(
    "teleport_to_camera",
    "Teleport to camera",
    "moves the first local user's unit, or its vehicle, to that user's camera",
    Action::TeleportToCamera,
    None,
);
const ACTIVE_CAMOUFLAGE: Info = action(
    "active_camouflage",
    "Active camouflage",
    "puts the first local user's unit in active camouflage, or takes it off",
    Action::ActiveCamouflage,
    Some(Action::DisableCamouflage),
);
const ALL_WEAPONS: Info = action(
    "all_weapons",
    "All weapons",
    "drops every weapon the game lists, in a ring around the first player",
    Action::AllWeapons,
    None,
);
const ALL_VEHICLES: Info = action(
    "all_vehicles",
    "All vehicles",
    "drops every vehicle the game lists, in a ring around the first player",
    Action::AllVehicles,
    None,
);
const ALL_POWERUPS: Info = action(
    "all_powerups",
    "All powerups",
    "drops every powerup the game lists around the first player",
    Action::AllPowerups,
    None,
);

/// The cheats in the order `cheat.list` gives them: ours, then the classic
/// switches, the classic actions, and the classic switches that came last.
const ALL: [&Info; 22] = [
    &GOD,
    &AMMO,
    &BOTTOMLESS,
    &SPEED,
    &FLY,
    &NOCLIP,
    &HUD,
    &AI_OFF,
    &HIDDEN,
    &BUMP_POSSESSION,
    &JETPACK,
    &MEDUSA,
    &REFLEXIVE_DAMAGE,
    &TELEPORT_TO_CAMERA,
    &ACTIVE_CAMOUFLAGE,
    &ALL_WEAPONS,
    &ALL_VEHICLES,
    &ALL_POWERUPS,
    &SUPER_JUMP,
    &VALHALLA,
    &CHEVY,
    &OMNIPOTENT,
];

/// The classic switches, as the ports that carry a cheat's branch read them.
pub(super) type Classic = sim_game::cheats::Cheats;

/// The [`Classic`] field the classic switch `name` sets: the one typed lookup
/// the classic switches share (`on`, `off` and `cheat.set`), none for any
/// other name.
fn classic_flag<'a>(c: &'a mut Classic, name: &str) -> Option<&'a mut bool> {
    Some(match name {
        "bump_possession" => &mut c.bump_possession,
        "jetpack" => &mut c.jetpack,
        "medusa" => &mut c.medusa,
        "reflexive_damage_effects" => &mut c.reflexive_damage_effects,
        "super_jump" => &mut c.super_jump,
        "valhalla" => &mut c.valhalla,
        "chevy" => &mut c.chevy,
        "omnipotent" => &mut c.omnipotent,
        _ => return None,
    })
}

/// What the before-tick row does ([`Cheats::before_tick`]): the guest work
/// it takes the game tick's place for.
#[derive(Debug, Default)]
pub(super) struct Work {
    /// Units noclip moves, and where.
    pub holds: Vec<Hold>,
    /// Actions to run once, in the order they were asked.
    pub actions: Vec<Action>,
    /// The classic switches the game tick runs with, none when off or
    /// refused.
    pub classic: Classic,
}

impl Work {
    pub(super) fn is_empty(&self) -> bool {
        self.holds.is_empty() && self.actions.is_empty() && !self.classic.any()
    }
}

impl Cheats {
    /// Whether any cheat is on: each switch, the speed and the classic switches
    /// read directly, with no name lookup (the tick asks every tick).
    pub fn any(&self) -> bool {
        self.god
            || self.ammo
            || self.bottomless
            || self.speed != 1.0
            || self.fly
            || self.noclip
            || self.hide_hud
            || self.ai_off
            || self.hidden
            || self.classic.any()
    }

    /// Whether the before-tick row has anything to look at: something queued
    /// or on in the classic set, an outcome to clear with the map, or a unit
    /// noclip holds. Nothing else is asked of the guest's memory or of Live.
    fn wants_before(&self) -> bool {
        !self.actions.is_empty()
            || self.classic.any()
            || !self.last.is_empty()
            || self.pilots.values().any(|p| p.at.is_some() || p.put.is_some())
    }

    /// Whether cheat `name` is on. An action is never on: it is queued.
    fn on(&self, name: &str) -> bool {
        match name {
            "god" => self.god,
            "infinite_ammo" => self.ammo,
            "bottomless_clip" => self.bottomless,
            "game_speed" => self.speed != 1.0,
            "fly" => self.fly,
            "noclip" => self.noclip,
            "hide_hud" => self.hide_hud,
            "ai_off" => self.ai_off,
            "hidden" => self.hidden,
            _ => {
                let mut c = self.classic;
                classic_flag(&mut c, name).is_some_and(|f| *f)
            }
        }
    }

    /// Switches cheat `name` off.
    fn off(&mut self, name: &str) {
        match name {
            "god" => self.god = false,
            "infinite_ammo" => self.ammo = false,
            "bottomless_clip" => self.bottomless = false,
            "game_speed" => self.speed = 1.0,
            "fly" => self.fly = false,
            "noclip" => self.noclip = false,
            "hide_hud" => self.hide_hud = false,
            "ai_off" => self.ai_off = false,
            "hidden" => self.hidden = false,
            _ => {
                if let Some(f) = classic_flag(&mut self.classic, name) {
                    *f = false;
                }
            }
        }
    }

    /// Queues `action` for the next tick: once, however often it is asked,
    /// and the latest of an action and its opposite (camouflage on, then off)
    /// is the one that runs.
    fn queue(&mut self, action: Action) {
        let opposite = match action {
            Action::ActiveCamouflage => Some(Action::DisableCamouflage),
            Action::DisableCamouflage => Some(Action::ActiveCamouflage),
            _ => None,
        };
        if let Some(o) = opposite {
            self.actions.retain(|a| *a != o);
        }
        self.last.retain(|(a, _)| *a != action && Some(*a) != opposite);
        if !self.queued(action) {
            self.actions.push(action);
        }
    }

    /// Records what `action` did, replacing what it did before.
    fn note(&mut self, action: Action, outcome: Outcome) {
        self.last.retain(|(a, _)| *a != action);
        self.last.push((action, outcome));
    }

    /// What the last of `on` or `off` did, if it has run since it was asked.
    fn last_of(&self, on: Action, off: Option<Action>) -> Option<&Outcome> {
        self.last
            .iter()
            .rev()
            .find(|(a, _)| *a == on || Some(*a) == off)
            .map(|(_, o)| o)
    }

    /// Whether `action` waits for the next tick.
    fn queued(&self, action: Action) -> bool {
        self.actions.contains(&action)
    }

    /// Whether a tick has anything to do: something on or left to undo.
    pub fn busy(&self) -> bool {
        self.any()
            || !self.flagged.is_empty()
            || !self.disregarded.is_empty()
            || self.sped
            || self.hud.game.is_some()
            || self.ai.game.is_some()
            || self.pilots.values().any(|p| !p.idle())
            || !self.actions.is_empty()
    }

    /// `cheat.list`'s answer. `playing`: a campaign or multiplayer game
    /// runs ([`playing`]); else every cheat that is on is `pending`, and an
    /// action says it cannot run.
    pub fn list(&self, refused: &Refusals, playing: bool) -> Value {
        let pending = (!playing).then_some(PENDING);
        let cheats: Vec<Value> = ALL
            .iter()
            .map(|i| {
                let waits = |held: bool| pending.filter(|_| held && refused.of(i.reach).is_none());
                let mut v = json!({
                    "name": i.name, "label": i.label, "about": i.about,
                    "refused": refused.of(i.reach), "reach": i.reach.name(),
                });
                match i.kind {
                    Kind::Speed => {
                        // As decimals (0.1, not 0.10000000149); cheat.set takes
                        // either.
                        let shown = |s: f32| (f64::from(s) * 1000.0).round() / 1000.0;
                        let choices: Vec<Value> = SPEEDS
                            .iter()
                            .map(|s| json!({"value": shown(*s), "label": format!("{s}x")}))
                            .collect();
                        v["pending"] = json!(waits(self.on(i.name)));
                        v["kind"] = json!("choice");
                        v["value"] = json!(shown(self.speed));
                        v["choices"] = json!(choices);
                    }
                    Kind::Switch => {
                        v["pending"] = json!(waits(self.on(i.name)));
                        v["kind"] = json!("bool");
                        v["value"] = json!(self.on(i.name));
                    }
                    Kind::Action(a, off) => {
                        // Never kept at the menu: `pending` says why it cannot run.
                        v["pending"] = json!(waits(true));
                        v["kind"] = json!("action");
                        // True while an action of it waits for the next tick; the
                        // command keeps no state of its own to report.
                        v["value"] = json!(self.queued(a) || off.is_some_and(|o| self.queued(o)));
                        // What it last did, once it has run: `{done: true}`, or
                        // `{done: false, why}` when it could do nothing.
                        v["last"] = match self.last_of(a, off) {
                            None => Value::Null,
                            Some(Outcome::Done) => json!({"done": true}),
                            Some(Outcome::Nothing(why)) => json!({"done": false, "why": why}),
                        };
                    }
                }
                v
            })
            .collect();
        json!({ "refused": refused.all, "pending": pending, "cheats": cheats })
    }

    /// `cheat.set {name, value}`; the effect follows at the next tick of a
    /// running game (the answer's `pending` says when none runs). An
    /// action takes `true` only, and not at the main menu: it is queued
    /// once, run once at the next tick, and never kept.
    pub fn set(&mut self, p: &Value, refused: &Refusals, playing: bool) -> Result<Value, RpcError> {
        let invalid = |m: String| RpcError::new(code::INVALID_PARAMS, m);
        let name = p["name"]
            .as_str()
            .ok_or_else(|| invalid("name: the cheat (cheat.list lists them)".into()))?;
        let Some(info) = ALL.iter().find(|i| i.name == name) else {
            return Err(invalid(format!("no cheat {name:?}")));
        };
        if let Some(why) = refused.of(info.reach) {
            return Err(RpcError::new(
                code::UNAVAILABLE,
                format!("cheats are off: {why}"),
            ));
        }
        let v = &p["value"];
        let flag = |v: &Value| {
            v.as_bool()
                .ok_or_else(|| invalid(format!("{name}: true or false, not {v}")))
        };
        match info.kind {
            Kind::Action(on, off) => {
                let run = match (flag(v)?, off) {
                    (true, _) => on,
                    (false, Some(off)) => off,
                    (false, None) => {
                        return Err(invalid(format!("{name}: an action, set it to true to run it once")));
                    }
                };
                if !playing {
                    return Err(RpcError::new(code::UNAVAILABLE, format!("{name}: {PENDING}")));
                }
                self.queue(run);
            }
            Kind::Speed => {
                let s = v
                    .as_f64()
                    .ok_or_else(|| invalid(format!("{name}: a number, not {v}")))?
                    as f32;
                if !SPEEDS.contains(&s) {
                    return Err(invalid(format!("{name}: one of {SPEEDS:?}")));
                }
                self.speed = s;
            }
            Kind::Switch => {
                let on = flag(v)?;
                match name {
                    "god" => self.god = on,
                    "infinite_ammo" => self.ammo = on,
                    "bottomless_clip" => self.bottomless = on,
                    "fly" => self.fly = on,
                    "noclip" => self.noclip = on,
                    "hide_hud" => self.hide_hud = on,
                    "ai_off" => self.ai_off = on,
                    "hidden" => self.hidden = on,
                    // The classic switches; a name that is none of them is a
                    // table error, never a success.
                    _ => match classic_flag(&mut self.classic, name) {
                        Some(f) => *f = on,
                        None => return Err(invalid(format!("no switch {name:?}"))),
                    },
                }
            }
        }
        Ok(self.list(refused, playing))
    }

    /// After a game tick: applies what is on to the local players, and
    /// undoes what was switched off. Nothing is read when nothing is on
    /// and nothing needs undoing.
    pub fn tick(
        &mut self,
        m: &mut dyn GuestMemory,
        refused: &Refusals,
    ) -> Result<Vec<String>, MemFault> {
        let mut said = Vec::new();
        // Only a cheat that is on can be refused into off: nothing to look up when
        // none is.
        if self.any() {
            for i in ALL {
                if self.on(i.name)
                    && let Some(why) = refused.of(i.reach)
                {
                    self.off(i.name);
                    said.push(format!("cheats: {} switched off: {why}", i.name));
                }
            }
        }
        if !self.actions.is_empty()
            && let Some(why) = refused.of(Reach::Command)
        {
            self.actions.clear();
            said.push(format!("cheats: queued actions dropped: {why}"));
        }
        if !self.busy() {
            return Ok(said);
        }
        let globals = m.u32(GAME_GLOBALS)?;
        let playing = globals != 0 && PLAYING.contains(&m.u32(globals.wrapping_add(GLOBALS_MODE))?);
        if !playing {
            // The menus: a new map resets the speed, the HUD and the AI,
            // and the units go. What is on waits for the next game.
            self.flagged.clear();
            self.disregarded.clear();
            self.sped = false;
            self.pilots.clear();
            self.hud = Held::default();
            self.ai = Held::default();
            // An action does not outlive its map, nor what it last did.
            self.actions.clear();
            self.last.clear();
            return Ok(said);
        }
        self.time(m, globals)?;
        self.hud(m)?;
        self.ai(m)?;
        let units = local_units(m)?;
        let dt = self.tick_seconds(m)?;
        said.extend(self.flight(m, &units, dt)?);
        self.units(m, &units)?;
        Ok(said)
    }

    fn tick_seconds(&self, m: &dyn GuestMemory) -> Result<f32, MemFault> {
        let t = m.u32(guest_layout::points::GAME_TIME.base)?;
        if t == 0 {
            return Ok(DEFAULT_TICK);
        }
        let s = m.f32(t.wrapping_add(TIME_TICK_SECONDS))?;
        Ok(if s.is_finite() && s > 0.0 && s < 1.0 {
            s
        } else {
            DEFAULT_TICK
        })
    }

    fn time(&mut self, m: &mut dyn GuestMemory, globals: u32) -> Result<(), MemFault> {
        if self.speed == 1.0 && !self.sped {
            return Ok(());
        }
        let t = m.u32(guest_layout::points::GAME_TIME.base)?;
        if t == 0 {
            return Ok(());
        }
        let opt = m.u16(globals.wrapping_add(GLOBALS_TICK_RATE))? as i16;
        if opt <= 0 {
            return Ok(());
        }
        let (rate, secs, speed) = speed_fields(opt, self.speed);
        if m.u16(t.wrapping_add(TIME_RATE))? as i16 != rate {
            m.set_u16(t.wrapping_add(TIME_RATE), rate as u16)?;
        }
        if m.f32(t.wrapping_add(TIME_TICK_SECONDS))? != secs {
            m.set_f32(t.wrapping_add(TIME_TICK_SECONDS), secs)?;
        }
        if m.f32(t.wrapping_add(TIME_SPEED))? != speed {
            m.set_f32(t.wrapping_add(TIME_SPEED), speed)?;
        }
        self.sped = self.speed != 1.0;
        Ok(())
    }

    /// Hide HUD: the shown flag held at 0. A value the game writes while
    /// we hold it (a script showing or hiding the HUD) is what goes back.
    fn hud(&mut self, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        hold_zero(m, &mut self.hud, self.hide_hud, HUD_GLOBALS, HUD_SHOWN)
    }

    /// AI off: the AI globals' on byte held at 0. A value the game writes
    /// while we hold it (a script's `ai` switch) is what goes back.
    fn ai(&mut self, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        hold_zero(m, &mut self.ai, self.ai_off, guest_layout::points::AI_GLOBALS.base, AI_ON)
    }

    /// Fly and noclip for each local biped on foot.
    fn flight(
        &mut self,
        m: &mut dyn GuestMemory,
        units: &[LocalUnit],
        dt: f32,
    ) -> Result<Vec<String>, MemFault> {
        let mut said = Vec::new();
        if !self.fly && !self.noclip && self.pilots.values().all(Pilot::idle) {
            self.pilots.clear();
            return Ok(said);
        }
        for u in units {
            if !flight::on_foot(m, u)? {
                // In a vehicle or a seat: the vehicle moves it.
                self.pilots.remove(&u.unit);
                continue;
            }
            let p = self.pilots.entry(u.unit).or_default();
            if let Some(line) = flight::step(m, u, p, self.fly, self.noclip, dt)? {
                said.push(line);
            }
        }
        // Units gone (dead, a new map): nothing to fly.
        self.pilots
            .retain(|d, p| units.iter().any(|u| u.unit == *d) && !(p.idle() && !self.fly));
        Ok(said)
    }

    fn units(&mut self, m: &mut dyn GuestMemory, units: &[LocalUnit]) -> Result<(), MemFault> {
        for u in units {
            let b = u.body;
            let at = b.wrapping_add(BODY_DAMAGE_FLAGS);
            let f = m.u16(at)?;
            let shield = self.god || self.pilots.get(&u.unit).is_some_and(Pilot::shielded);
            if shield {
                if f & CANNOT_TAKE_DAMAGE == 0 {
                    m.set_u16(at, f | CANNOT_TAKE_DAMAGE)?;
                    self.flagged.insert(u.unit);
                }
            } else if self.flagged.remove(&u.unit) && f & CANNOT_TAKE_DAMAGE != 0 {
                m.set_u16(at, f & !CANNOT_TAKE_DAMAGE)?;
            }
            if self.hidden || self.disregarded.contains(&u.unit) {
                let at = b.wrapping_add(UNIT_FLAGS);
                let f = m.u32(at)?;
                if self.hidden {
                    if f & AI_DISREGARD == 0 {
                        m.set_u32(at, f | AI_DISREGARD)?;
                        self.disregarded.insert(u.unit);
                    }
                } else if self.disregarded.remove(&u.unit) && f & AI_DISREGARD != 0 {
                    m.set_u32(at, f & !AI_DISREGARD)?;
                }
            }
            if self.ammo {
                let now = [
                    m.u8(b.wrapping_add(UNIT_GRENADES))? as i8,
                    m.u8(b.wrapping_add(UNIT_GRENADES + 1))? as i8,
                ];
                let want = crate::skulls_custom::Dials::default().topped(now);
                if want != now {
                    m.set_u8(b.wrapping_add(UNIT_GRENADES), want[0] as u8)?;
                    m.set_u8(b.wrapping_add(UNIT_GRENADES + 1), want[1] as u8)?;
                }
            }
            if self.ammo || self.bottomless {
                for w in weapons_of(m, b)? {
                    let Some((wb, def)) = weapon_definition(m, w)? else {
                        continue;
                    };
                    if self.ammo {
                        refill(m, wb, def)?;
                    }
                    if self.bottomless {
                        load(m, wb, def)?;
                    }
                }
            }
        }
        // Units gone (dead, a new map): nothing left to undo on them.
        self.flagged.retain(|d| units.iter().any(|u| u.unit == *d));
        self.disregarded.retain(|d| units.iter().any(|u| u.unit == *d));
        Ok(())
    }

    /// Before a tick: the units to move with the game's move
    /// (`object_set_position`), and where, for the noclip row: those noclip
    /// holds, and a body a rescue puts back on its floor. A body moved since
    /// the last tick by someone else is held where it is instead
    /// ([`flight::hold`]). Nothing when no game runs.
    pub fn holds(&mut self, m: &dyn GuestMemory) -> Result<Vec<Hold>, MemFault> {
        if self.pilots.values().all(|p| p.at.is_none() && p.put.is_none()) || !playing(m) {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for u in local_units(m)? {
            if !flight::on_foot(m, &u)? {
                continue;
            }
            if let Some(p) = self.pilots.get_mut(&u.unit)
                && let Some(at) = flight::hold(m, u.body, p)?
            {
                out.push(Hold { unit: u.unit, at });
            }
        }
        Ok(out)
    }

    /// Before a tick: everything the cheats do in the guest ahead of it.
    /// The noclip holds ([`Cheats::holds`]); the queued actions, taken so
    /// each runs once; and the classic switches the tick runs with.
    /// `refused` is asked only when there is queued or classic work: a
    /// session that refuses the commands drops the actions, one that refuses
    /// the simulation cheats gives the tick no switch.
    /// Nothing is done when no game runs.
    pub(super) fn before_tick(
        &mut self,
        m: &dyn GuestMemory,
        refused: impl FnOnce() -> Refusals,
    ) -> Result<Work, MemFault> {
        if !playing(m) {
            self.actions.clear();
            self.last.clear();
            return Ok(Work::default());
        }
        let mut work = Work { holds: self.holds(m)?, ..Work::default() };
        if self.actions.is_empty() && !self.classic.any() {
            return Ok(work);
        }
        // The commands and the switches have their own refusals: a networked
        // host keeps the switches, not the commands (nothing replicates them).
        let refused = refused();
        if refused.of(Reach::Command).is_some() {
            self.actions.clear();
        } else {
            work.actions = std::mem::take(&mut self.actions);
        }
        if refused.of(Reach::Simulation).is_none() {
            work.classic = self.classic;
        }
        Ok(work)
    }
}

/// A unit noclip moves before the tick, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hold {
    pub unit: u32,
    pub at: [f32; 3],
}

/// The before-tick row's body: each held unit moved with the game's own
/// move (`object_set_position` with the position alone, as the Forge
/// body's flight calls it), then each queued action, then the tick itself
/// (inside the classic switches' scope), its chain run again with this row
/// standing aside. The modules share `scratch`, one after the other.
async fn hold_and_tick(
    cx: Cx,
    work: Work,
    scratch: u32,
    reentry: Arc<AtomicBool>,
    cheats: Arc<Mutex<Cheats>>,
) -> Result<Ret, EntryError> {
    for h in work.holds {
        cx.write(|m| {
            for (i, c) in h.at.iter().enumerate() {
                m.set_f32(scratch + 4 * i as u32, *c)?;
            }
            Ok::<_, MemFault>(())
        })?;
        cx.call(
            GuestCall::new(OBJECT_SET_POSITION)
                .eax(scratch)
                .ecx(0)
                .edx(0)
                .args([h.unit, 0, 0]),
        )
        .await?;
    }
    for a in work.actions {
        // No lock is held while the action runs; its outcome is recorded after.
        let outcome = settle(a, a.run(&cx, scratch).await)?;
        lock(&cheats).note(a, outcome);
    }
    // Both guards below live only across the tick's guest call, and are
    // dropped on success, error, cancellation and unwinding alike; the scope
    // goes first, then the flag. A refusal and the menus give `before_tick`
    // no switch, so no scope is entered. The ports that carry a cheat's
    // branch read the scope.
    let _standing_aside = Standing::aside(&reentry);
    let _scope = work.classic.any().then(|| sim_game::cheats::TickScope::enter(work.classic));
    cx.call(GuestCall::new(guest_layout::points::GAME_TICK.base))
        .await?;
    Ok(Ret::new(0, 0))
}

/// The before-tick row standing aside while its own tick runs: set on
/// creation and cleared when dropped, so a tick future that is cancelled or
/// unwinds cannot leave the row skipping every later tick.
struct Standing<'a>(&'a AtomicBool);

impl<'a> Standing<'a> {
    fn aside(flag: &'a AtomicBool) -> Self {
        flag.store(true, Ordering::SeqCst);
        Standing(flag)
    }
}

impl Drop for Standing<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// A memory fault in an action's guest work is logged and the tick goes on:
/// a cheat never stops the game. It is also what the action did: nothing,
/// for that reason. Any other error (a stall, an isolated call) is the
/// game's and goes up.
fn settle(a: Action, r: Result<Outcome, EntryError>) -> Result<Outcome, EntryError> {
    match r {
        Err(EntryError::Fault(e)) => {
            logging::info!(target: "cheats", "{a:?}: {e:?}");
            Ok(Outcome::nothing("the game's memory could not be used"))
        }
        r => r,
    }
}

/// A byte at `[pointer] + field` held at 0 while `on`: the value the game
/// last wrote is kept in `held` and put back once `on` goes, unless the
/// game changed it meanwhile. A null pointer (no globals yet) forgets it.
fn hold_zero(
    m: &mut dyn GuestMemory,
    held: &mut Held,
    on: bool,
    pointer: u32,
    field: u32,
) -> Result<(), MemFault> {
    if !on && held.game.is_none() {
        return Ok(());
    }
    let g = m.u32(pointer)?;
    if g == 0 {
        *held = Held::default();
        return Ok(());
    }
    let at = g.wrapping_add(field);
    let now = m.u8(at)?;
    if on {
        if now != 0 || held.game.is_none() {
            held.game = Some(now);
        }
        if now != 0 {
            m.set_u8(at, 0)?;
        }
    } else if let Some(v) = held.game.take()
        && now == 0
    {
        m.set_u8(at, v)?;
    }
    Ok(())
}

/// Bottomless clip for one weapon: each magazine's loaded rounds to the
/// definition's rounds-loaded maximum; an energy weapon's charge to full.
/// Returns whether anything changed.
pub fn load(m: &mut dyn GuestMemory, weapon_body: u32, def: u32) -> Result<bool, MemFault> {
    let count = m.i32(def.wrapping_add(WEAP_MAGAZINE_COUNT))?;
    if count <= 0 {
        return refill(m, weapon_body, def);
    }
    let block = m.u32(def.wrapping_add(WEAP_MAGAZINE_BLOCK))?;
    let mut changed = false;
    for i in 0..(count as u32).min(MAX_MAGAZINES) {
        let max = m.u16(block.wrapping_add(i * WEAP_MAGAZINE_STRIDE + WEAP_LOADED_MAX))? as i16;
        let at = weapon_body.wrapping_add(WEAPON_MAGAZINES + i * MAGAZINE_STRIDE + MAGAZINE_LOADED);
        if max > 0 && (m.u16(at)? as i16) < max {
            m.set_u16(at, max as u16)?;
            changed = true;
        }
    }
    Ok(changed)
}

/// Live as the cheats need it: who is signed in, by gamertag.
pub type LiveProbe = Box<dyn Fn() -> policy::Live + Send + Sync>;

/// The Live probe over the Live client: its signed-in users, named from
/// this machine's accounts file (re-read only when the users change).
pub fn live_probe(hle: Option<Arc<live_hle::Hle>>) -> LiveProbe {
    let Some(hle) = hle else {
        return Box::new(|| policy::Live::Off);
    };
    let names: Mutex<(Vec<u64>, HashMap<u64, String>)> = Mutex::default();
    Box::new(move || {
        let users: Vec<u64> = (0..4).map(|c| hle.user(c)).collect();
        let mut n = names.lock().unwrap_or_else(|e| e.into_inner());
        if n.0 != users {
            let entries = hle.config().local_entries().unwrap_or_default();
            *n = (
                users.clone(),
                entries
                    .into_iter()
                    .map(|e| (e.xuid.0, e.gamertag))
                    .collect(),
            );
        }
        policy::live_from(&users, |x| n.1.get(&x).cloned())
    })
}

/// The cheats' after-tick hook.
pub struct CheatsFeature(pub Arc<Mutex<Cheats>>, pub Arc<Policy>);

/// What decides the refusals: the run and Live.
pub struct Policy {
    pub lockstep: bool,
    pub live: LiveProbe,
}

impl Policy {
    pub fn refusals(&self, m: &dyn GuestMemory, installed: bool) -> Refusals {
        if !installed {
            return Refusals::every("the cheats feature is switched off (H2_FEATURES)");
        }
        policy::refusals(&Session {
            sim_mode: sim_mode(m),
            lockstep: self.lockstep,
            live: (self.live)(),
        })
    }
}

fn lock(c: &Mutex<Cheats>) -> std::sync::MutexGuard<'_, Cheats> {
    c.lock().unwrap_or_else(|e| e.into_inner())
}

/// Why `cheats` can't be snapshotted now (docs/runtime/snapshot/snapshots.md): a
/// cheat is on or has something left to undo (units we flagged, a game
/// speed we set, the HUD flag we hold, a flight). That is host state a
/// load would not put back. With nothing on and nothing to undo the tick
/// hook does nothing.
pub fn snapshot_live(c: &Mutex<Cheats>) -> Option<String> {
    lock(c)
        .busy()
        .then(|| "a cheat is on or has something to undo".into())
}

impl hooks::Feature for CheatsFeature {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new(
            FEATURE,
            "Our cheats: god mode, ammo, game speed, fly, noclip, HUD, AI, hidden, the classic debug menu's switches and commands",
        )
        .doc("docs/extensions/debug-menu/cheats.md")
    }
    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        b.calls_guest_slice(GUEST_CALLS);
        let scratch = b.guest_alloc(0x400, runtime::guest::Permissions::RW)?;
        let reentry = Arc::new(AtomicBool::new(false));
        let c = Arc::clone(&self.0);
        let policy = Arc::clone(&self.1);
        b.tick()
            .before("cheats: noclip, actions and classic switches", move |call| {
                if reentry.load(Ordering::SeqCst) {
                    return Ok(hooks::TickFlow::Continue);
                }
                let work = {
                    let mut c = lock(&c);
                    // Idle: nothing queued, on, held or to clear. The guest's
                    // memory is not taken and Live is not asked.
                    if !c.wants_before() {
                        return Ok(hooks::TickFlow::Continue);
                    }
                    let mem = call.ctx.memory();
                    match c.before_tick(&*mem, || policy.refusals(&*mem, true)) {
                        Ok(w) => w,
                        Err(e) => {
                            logging::info!(target: "cheats", "before the tick: {e:?}");
                            Work::default()
                        }
                    }
                };
                if work.is_empty() {
                    return Ok(hooks::TickFlow::Continue);
                }
                let reentry = Arc::clone(&reentry);
                let cheats = Arc::clone(&c);
                call.answer_async(move |cx| -> EntryFuture {
                    Box::pin(hold_and_tick(cx, work, scratch, reentry, cheats))
                })
            })
            // Inside every other `before` that answers the tick: a teleport
            // the agent's calls make lands first, and is held where it lands.
            // Forge's park of its body's biped is also last; it runs outside,
            // and the held unit is never the parked one.
            .last()
            .after_feature(crate::editor_bots::host::FEATURE)
            .after_feature(crate::feature_ids::FORGE)
            // Inside sim-metrics too, which seeds the match and sets the
            // drills' words before any gameplay hook moves something.
            .after_feature(crate::sim_glue::FEATURE);
        let c = Arc::clone(&self.0);
        let policy = Arc::clone(&self.1);
        b.tick()
            .after("our cheats", move |cx| {
                let mut c = lock(&c);
                if !c.busy() {
                    return Ok(());
                }
                let rt = Arc::clone(cx.ctx.runtime());
                let mut mem = rt.memory();
                let m: &mut dyn GuestMemory = &mut *mem;
                let refused = policy.refusals(m, true);
                match c.tick(m, &refused) {
                    Ok(said) => said.iter().for_each(|l| eprintln!("{l}")),
                    Err(e) => logging::info!(target: "cheats", "{e:?}"),
                }
                Ok(())
            })
            // touch-glue and skulls-custom also hook after the tick. Cheats run
            // outside them (after them), so a cheat's writes (health, ammo, speed,
            // position) are what the next tick starts from, whatever they set.
            // The Halo 1 weapon HUD's sample runs outside cheats and only reads,
            // so it shows the state a cheat left (a bottomless-clip refill).
            .after_feature(crate::touch_glue::FEATURE)
            .after_feature(crate::skulls_custom::FEATURE)
            .after_feature(crate::feature_ids::H1_HUD_TEXT);
        let live = Arc::clone(&self.0);
        b.snapshot(hooks::SnapshotPolicy::forbid_while(move || {
            snapshot_live(&live)
        }));
        Ok(())
    }
}

/// Adds the cheats to `registry` and `cheat.list`/`cheat.set` to `agent`.
/// `lockstep`: a lockstep run, which refuses them; `live`: the Live
/// client, whose signed-in gamertags decide on Live.
pub fn install(
    registry: &mut hooks::Registry,
    agent: &agent::Agent,
    rt: &Arc<runtime::Runtime>,
    lockstep: bool,
    live: Option<Arc<live_hle::Hle>>,
) -> anyhow::Result<bool> {
    let cheats = Arc::new(Mutex::new(Cheats::default()));
    let policy = Arc::new(Policy {
        lockstep,
        live: live_probe(live),
    });
    let added = registry
        .add(&CheatsFeature(Arc::clone(&cheats), Arc::clone(&policy)))
        .map_err(|e| anyhow::anyhow!("cheats: {e}"))?;
    lock(&cheats).installed = added;
    let (c, r, p) = (Arc::clone(&cheats), Arc::clone(rt), Arc::clone(&policy));
    agent.add_method(
        debug_menu::sources::method::CHEAT_LIST,
        Access::Read,
        move |_| {
            let c = lock(&c);
            let refused = p.refusals(&*r.memory(), c.installed);
            let in_game = playing(&*r.memory());
            Ok(c.list(&refused, in_game))
        },
    );
    let (c, r, p) = (Arc::clone(&cheats), Arc::clone(rt), Arc::clone(&policy));
    agent.add_method(
        debug_menu::sources::method::CHEAT_SET,
        Access::Act,
        move |params| {
            let mut c = lock(&c);
            let refused = p.refusals(&*r.memory(), c.installed);
            let in_game = playing(&*r.memory());
            c.set(&params, &refused, in_game)
        },
    );
    if !added {
        logging::info!(target: "cheats", "off: switched off (H2_FEATURES)");
    }
    Ok(added)
}

#[cfg(test)]
mod tests;
