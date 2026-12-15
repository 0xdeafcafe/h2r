//! The games the engine hosts, Halo 2 included, and each one's answer to
//! every capability ([game-capabilities.md](../../../../docs/dev/game-capabilities.md)).
//!
//! A game is a [`Game`]: a key (the model word, `halo1`), its names and
//! store place ([`Store`]), and an answer to every [`Capability`]. The
//! registry is the one list of games: a site that needs a game's folder,
//! map prefix or words asks it ([`of_store_dir`], [`of_word`],
//! [`of_campaign_level`], [`of_models`]) instead of naming the game.
//!
//! A game's crate answers in one `match` with no wildcard arm, so a new
//! capability does not compile until every game answers it. The
//! composition root hands each game to [`register`], which refuses a game
//! whose answers break a rule ([`Game::problems`]).
//!
//! This crate names no game.

use std::fmt::Write as _;
use std::sync::RwLock;

#[cfg(test)]
mod tests;

/// One thing the engine can make an object do, with one canonical form.
///
/// A capability names a feature, never a game. Adding one is a compile
/// error in every game's `answer` until that game answers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// A biped's walk, jump, crouch and landing (`sim_objects::steps::MovementStep`).
    UnitMovement,
    /// A unit's animation graph and the modes it plays.
    UnitAnimation,
    /// A biped holding a weapon in each hand: its third- and first-person
    /// dual modes. The weapon set decides whether a match dual wields, so
    /// every biped must be able to.
    UnitDualWield,
    /// Body and shield points, recharge, and whether the body heals. The
    /// Gameplay axis picks one model for the match; every biped runs under it.
    UnitHealth,
    /// What a hit leaves on a biped after Halo 2's damage (`DamageStep`).
    UnitHitAftermath,
    /// A factor on the world's gravity for an object (`GravityScale`).
    Gravity,
    /// An object floating in water (`object_floats::FloaterSource`).
    Floating,
    /// A unit's grenade slots, counts and throw (`GrenadeStep`).
    Grenades,
    /// A thrown grenade's placement and velocity at release (`LaunchStep`).
    GrenadeLaunch,
    /// A unit's deployable equipment (`EquipmentStep`).
    Equipment,
    /// A weapon's triggers, barrels, charge and heat (`WeaponStep`).
    WeaponFire,
    /// Whether the game's weapon set offers weapons a unit can hold two of.
    /// The Weapons axis's answer decides a match's dual wield.
    WeaponDualWield,
    /// A projectile's flight and detonation (`ProjectileStep`).
    Projectiles,
    /// A vehicle's drive: its physics type, engine, suspension and boost.
    /// The Gameplay axis picks one model for the match (Halo 1's special
    /// physics, say); every vehicle runs under it, reaching a model with a
    /// record of its own through Halo 2's form (`tags::facets`' reader and
    /// maker).
    VehicleDrive,
    /// Rules on top of a vehicle's drive: flight, hover, turrets (`VehicleBehaviour`).
    VehicleBehaviour,
    /// Which vehicle contacts the solver keeps (`sim_havok`'s `ContactFilter`).
    VehicleContacts,
    /// A turret or weapon a unit can pull off its mount (`DetachRule`).
    VehicleDetach,
    /// Doors, lifts and other devices (`machine_rules`).
    Machines,
    /// The HUD a unit draws: its panels, meters, sensor and reticles.
    Hud,
    /// The HUD drawing two weapons: both panels and both reticles.
    HudDualWield,
    /// The HUD showing what the match's health model needs (a health meter
    /// for a body that does not heal).
    HudHealth,
}

impl Capability {
    /// Every capability, in catalogue order.
    pub const ALL: [Capability; 21] = [
        Capability::UnitMovement,
        Capability::UnitAnimation,
        Capability::UnitDualWield,
        Capability::UnitHealth,
        Capability::UnitHitAftermath,
        Capability::Gravity,
        Capability::Floating,
        Capability::Grenades,
        Capability::GrenadeLaunch,
        Capability::Equipment,
        Capability::WeaponFire,
        Capability::WeaponDualWield,
        Capability::Projectiles,
        Capability::VehicleDrive,
        Capability::VehicleBehaviour,
        Capability::VehicleContacts,
        Capability::VehicleDetach,
        Capability::Machines,
        Capability::Hud,
        Capability::HudDualWield,
        Capability::HudHealth,
    ];

    /// The catalogue word: `unit.movement`, `weapon.dual_wield`.
    pub const fn word(self) -> &'static str {
        match self {
            Capability::UnitMovement => "unit.movement",
            Capability::UnitAnimation => "unit.animation",
            Capability::UnitDualWield => "unit.dual_wield",
            Capability::UnitHealth => "unit.health",
            Capability::UnitHitAftermath => "unit.hit_aftermath",
            Capability::Gravity => "object.gravity",
            Capability::Floating => "object.floating",
            Capability::Grenades => "unit.grenades",
            Capability::GrenadeLaunch => "grenade.launch",
            Capability::Equipment => "unit.equipment",
            Capability::WeaponFire => "weapon.fire",
            Capability::WeaponDualWield => "weapon.dual_wield",
            Capability::Projectiles => "projectile.flight",
            Capability::VehicleDrive => "vehicle.drive",
            Capability::VehicleBehaviour => "vehicle.behaviour",
            Capability::VehicleContacts => "vehicle.contacts",
            Capability::VehicleDetach => "vehicle.detach",
            Capability::Machines => "device.machines",
            Capability::Hud => "hud",
            Capability::HudDualWield => "hud.dual_wield",
            Capability::HudHealth => "hud.health",
        }
    }

    /// The capability a catalogue word names.
    pub fn from_word(word: &str) -> Option<Capability> {
        Capability::ALL.into_iter().find(|c| c.word() == word)
    }

    /// The axis of a match's mix that picks this capability for every
    /// object in the match, whatever game the object came from; `None` for
    /// one each object keeps from its own game.
    ///
    /// | Axis | Picks |
    /// |---|---|
    /// | Weapons | dual wield: the weapon set offers it, and is balanced for it |
    /// | Gameplay | movement, health, vehicle physics |
    pub const fn chosen_by(self) -> Option<Axis> {
        match self {
            Capability::UnitDualWield | Capability::HudDualWield => Some(Axis::Weapons),
            Capability::UnitMovement
            | Capability::UnitHealth
            | Capability::HudHealth
            | Capability::VehicleDrive => Some(Axis::Gameplay),
            Capability::UnitAnimation
            | Capability::UnitHitAftermath
            | Capability::Gravity
            | Capability::Floating
            | Capability::Grenades
            | Capability::GrenadeLaunch
            | Capability::Equipment
            | Capability::WeaponFire
            | Capability::WeaponDualWield
            | Capability::Projectiles
            | Capability::VehicleBehaviour
            | Capability::VehicleContacts
            | Capability::VehicleDetach
            | Capability::Machines
            | Capability::Hud => None,
        }
    }

    /// Whether every game must have it: [`Answer::Off`] is refused. A
    /// capability one axis picks for the whole match is required, since any
    /// game's objects can be in any match ([game-capabilities.md](../../../../docs/dev/game-capabilities.md), "Match-wide capabilities").
    pub const fn required(self) -> bool {
        self.chosen_by().is_some()
    }
}

/// A part of a match's mix that picks a model for every object in it
/// (`vfs::level_map::Mix`'s axes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Weapons,
    Gameplay,
}

impl Axis {
    pub const fn word(self) -> &'static str {
        match self {
            Axis::Weapons => "weapons",
            Axis::Gameplay => "gameplay",
        }
    }
}

/// What a game says it does for one capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The game has it, by its own rules: its converter fills the canonical
    /// form and its extension fields, and its registered step runs it.
    Own,
    /// The game has it, by Halo 2's rules: its converter fills Halo 2's
    /// fields and Halo 2's step runs it.
    Host,
    /// The game lacks it and makes it from what it has, at the build.
    Derive,
    /// The game lacks it and takes it from the role donor (the facet ladder).
    Borrow,
    /// The game lacks it, and its objects never do it.
    Off,
}

impl Answer {
    /// The word `h2 games explain` prints.
    pub const fn word(self) -> &'static str {
        match self {
            Answer::Own => "own",
            Answer::Host => "host",
            Answer::Derive => "derive",
            Answer::Borrow => "borrow",
            Answer::Off => "off",
        }
    }
}

/// Whether the code does what the answer says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Today's code does it.
    Built,
    /// The answer is the design; today's code does less. The reply's note
    /// says what happens instead.
    Owed,
}

/// A game's reply for one capability: the answer, whether it is built, and
/// one line on how (or, for an owed answer, what runs instead).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply {
    pub answer: Answer,
    pub state: State,
    pub note: &'static str,
}

impl Reply {
    pub const fn own(note: &'static str) -> Reply {
        Reply { answer: Answer::Own, state: State::Built, note }
    }
    pub const fn host(note: &'static str) -> Reply {
        Reply { answer: Answer::Host, state: State::Built, note }
    }
    pub const fn derive(note: &'static str) -> Reply {
        Reply { answer: Answer::Derive, state: State::Built, note }
    }
    pub const fn borrow(note: &'static str) -> Reply {
        Reply { answer: Answer::Borrow, state: State::Built, note }
    }
    pub const fn off(note: &'static str) -> Reply {
        Reply { answer: Answer::Off, state: State::Built, note }
    }
    /// The same answer, not yet built.
    pub const fn owed(self) -> Reply {
        Reply { state: State::Owed, ..self }
    }
}

/// A health model: what the engine does to every unit of a match whose
/// Gameplay names it (the sandbox's `health` word; `unit.health` and
/// `hud.health` are match-wide). The run and the build read these rules,
/// never which game the model is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Health {
    /// The body regenerates once its stun runs out, after the shield (the
    /// host's damage update does it). When it does not, the run holds the
    /// regeneration back (`game_core::health`) and every player HUD needs a
    /// health meter (`hud.health`).
    pub body_heals: bool,
}

/// Where a HUD model centres the motion sensor's blips: the host draws the
/// sensor itself, around a point from its own table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensorCentre {
    /// The host's own table, as the executable holds it.
    Host,
    /// The converted map's own measured centre, for every screen mode; the
    /// host's table for a map that has none.
    Map,
    /// The HUD layout's, under the model's word
    /// (`content/modes/hud-layouts.yaml`): `sensor` full screen,
    /// `split_sensor` in the split modes.
    Layout,
}

/// A HUD model: what the engine does for a HUD of this model beyond
/// drawing its `nhdt` (the sandbox's `hud` word).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hud {
    pub sensor: SensorCentre,
    /// The weapon HUDs (`nhdt` paths), most wanted first, that an energy
    /// weapon with no HUD of this model draws (the Pogo Stick,
    /// `game_core::hud`); the host's model's list follows them.
    pub energy_huds: &'static [&'static str],
}

/// Where a game's imported levels sit in the level store, and what they are
/// called (`level_store::key::Game` is filled from it at boot). The host has
/// none: its maps are the disc's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Store {
    /// The store folder (`<store>/<dir>/`), the tags' key prefix's word
    /// (`<dir>\`) and a qualified level's game (`halo1/beavercreek`): `halo1`.
    pub dir: &'static str,
    /// The prefix of its tags' keys: `halo1\`.
    pub key_prefix: &'static str,
    /// What a map file of one of its levels starts with: `halo1_`
    /// (`halo1_beavercreek`), so no level takes a host map's name.
    pub map_prefix: &'static str,
    /// The format word its stored tags carry (`tags::repo::TagFormat::word`).
    pub format: &'static str,
}

/// A game the engine hosts.
pub trait Game: Send + Sync {
    /// The model word, which a sandbox file writes for the game's `health`,
    /// `hud`, `movement` and `homes` (the sandbox word): `halo1`, `halo2`,
    /// `halo3`.
    fn key(&self) -> &'static str;
    /// The name players see.
    fn name(&self) -> &'static str;
    /// The short name a list or a notice shows: `Halo 1`, `Halo 3`.
    fn label(&self) -> &'static str;
    /// The word a level of this game is keyed by in light and sky packages
    /// (`content::package::SKY_GAMES`, `level_light`): `h1`, `h2`, `h3`.
    fn level_word(&self) -> &'static str;
    /// Other words a person types for it in a search ("h1", "ce", "halo 1"),
    /// beyond its key and level word.
    fn words(&self) -> &'static [&'static str] {
        &[]
    }
    /// Its place in the level store; `None` for the host, whose maps are
    /// the disc's.
    fn store(&self) -> Option<Store>;
    /// Its campaign levels' stems as a converted map's header names them
    /// (`a10`): what marks a loaded map as one of its converted campaign
    /// levels.
    fn campaign_levels(&self) -> &'static [&'static str] {
        &[]
    }
    /// The game's reply for one capability. Answer in one `match` with no
    /// wildcard arm (`#[deny(clippy::wildcard_enum_match_arm)]`).
    fn answer(&self, capability: Capability) -> Reply;
    /// The health model a sandbox gets by naming this game's key as its
    /// `health`, as built; `None` when the game has no model of its own a
    /// match can run.
    fn health(&self) -> Option<Health>;
    /// The HUD model a sandbox gets by naming this game's key as its
    /// `hud`, as built; `None` when it has none of its own.
    fn hud(&self) -> Option<Hud>;
    /// Whether this game is the host: the engine's own updates are its
    /// rules, the `host` answer of every other game names them, and a level
    /// served from its own file runs its models. One game registers as it.
    fn hosts(&self) -> bool {
        false
    }

    /// What breaks a rule in this game's answers: a required capability
    /// answered [`Answer::Off`], an empty note, a built `own` answer for
    /// `unit.health` or `hud` with no model, a host without both models.
    fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        for capability in Capability::ALL {
            let reply = self.answer(capability);
            if capability.required() && reply.answer == Answer::Off {
                out.push(Problem { game: self.key(), capability, what: "required, answered off" });
            }
            if reply.note.trim().is_empty() {
                out.push(Problem { game: self.key(), capability, what: "no note" });
            }
            let own = reply.answer == Answer::Own && reply.state == State::Built;
            let model = match capability {
                Capability::UnitHealth => Some(self.health().is_some()),
                Capability::Hud => Some(self.hud().is_some()),
                _ => None,
            };
            if model == Some(false) && (own || self.hosts()) {
                out.push(Problem { game: self.key(), capability, what: "its own, with no model registered" });
            }
        }
        out
    }
}

/// A rule a game's answers break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Problem {
    pub game: &'static str,
    pub capability: Capability,
    pub what: &'static str,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}: {}", self.game, self.capability.word(), self.what)
    }
}

/// The games a process hosts, in registration order.
#[derive(Default)]
pub struct Registry {
    games: Vec<&'static dyn Game>,
}

/// Why [`Registry::register`] refused a game.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Another game holds the key.
    Duplicate(&'static str),
    /// Another game holds the store folder: the second key.
    StoreTaken(&'static str),
    /// Another game is the host already ([`Game::hosts`]): the second key.
    SecondHost(&'static str),
    /// The game's answers break a rule.
    Problems(Vec<Problem>),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Duplicate(key) => write!(f, "game {key} is registered twice"),
            Refused::StoreTaken(key) => write!(f, "game {key}'s store folder is another game's"),
            Refused::SecondHost(key) => write!(f, "game {key} says it is the host, and another game is"),
            Refused::Problems(problems) => {
                let lines: Vec<String> = problems.iter().map(Problem::to_string).collect();
                write!(f, "{}", lines.join("; "))
            }
        }
    }
}

impl Registry {
    /// Adds a game. The same game again is a no-op; another game with its
    /// key, or answers that break a rule, are refused.
    pub fn register(&mut self, game: &'static dyn Game) -> Result<(), Refused> {
        if let Some(held) = self.find(game.key()) {
            return if std::ptr::addr_eq(held, game) { Ok(()) } else { Err(Refused::Duplicate(game.key())) };
        }
        let problems = game.problems();
        if !problems.is_empty() {
            return Err(Refused::Problems(problems));
        }
        if game.hosts() && self.host().is_some() {
            return Err(Refused::SecondHost(game.key()));
        }
        if let Some(store) = game.store()
            && self.of_store_dir(store.dir).is_some()
        {
            return Err(Refused::StoreTaken(game.key()));
        }
        self.games.push(game);
        Ok(())
    }

    /// The game a model word names.
    pub fn find(&self, key: &str) -> Option<&'static dyn Game> {
        self.games.iter().copied().find(|g| g.key() == key)
    }

    /// The host ([`Game::hosts`]), once registered.
    pub fn host(&self) -> Option<&'static dyn Game> {
        self.games.iter().copied().find(|g| g.hosts())
    }

    /// The health model the word `key` names: a registered game's own
    /// ([`Game::health`]), with the game.
    pub fn health_model(&self, key: &str) -> Option<(&'static dyn Game, Health)> {
        self.find(key).and_then(|g| Some((g, g.health()?)))
    }

    /// The HUD model the word `key` names ([`Game::hud`]), with the game.
    pub fn hud_model(&self, key: &str) -> Option<(&'static dyn Game, Hud)> {
        self.find(key).and_then(|g| Some((g, g.hud()?)))
    }

    /// Every registered game, in registration order.
    pub fn games(&self) -> &[&'static dyn Game] {
        &self.games
    }

    /// The game whose store folder is `dir`, any case.
    pub fn of_store_dir(&self, dir: &str) -> Option<&'static dyn Game> {
        self.games.iter().copied().find(|g| g.store().is_some_and(|s| s.dir.eq_ignore_ascii_case(dir)))
    }

    /// The game whose word `word` is, any case: its key, its level word or
    /// one of its [`Game::words`].
    pub fn of_word(&self, word: &str) -> Option<&'static dyn Game> {
        let w = word.trim();
        self.games.iter().copied().find(|g| {
            [g.key(), g.level_word()].into_iter().chain(g.words().iter().copied()).any(|x| x.eq_ignore_ascii_case(w))
        })
    }

    /// The game one of whose campaign levels the map `name` (a converted
    /// map's header name, any case) is ([`Game::campaign_levels`]).
    pub fn of_campaign_level(&self, name: &str) -> Option<&'static dyn Game> {
        let n = name.trim();
        self.games.iter().copied().find(|g| g.campaign_levels().iter().any(|l| l.eq_ignore_ascii_case(n)))
    }

    /// The game a level built for these model words is of: the movement
    /// word's game when it is not the host, else the health word's, else the
    /// host. The words a sky or light package keys a loaded level by.
    pub fn of_models(&self, movement: &str, health: &str) -> Option<&'static dyn Game> {
        let guest = |w: &str| self.find(w).filter(|g| !g.hosts());
        guest(movement).or_else(|| guest(health)).or_else(|| self.host())
    }
}

static REGISTRY: RwLock<Registry> = RwLock::new(Registry { games: Vec::new() });

/// Adds a game to the process's registry. Panics on a refusal: a game that
/// breaks a rule is a bug in its crate, found at the first start.
pub fn register(game: &'static dyn Game) {
    let mut registry = REGISTRY.write().unwrap_or_else(|e| e.into_inner());
    if let Err(refused) = registry.register(game) {
        panic!("game registry: {refused}");
    }
}

/// The registered game a model word names.
pub fn find(key: &str) -> Option<&'static dyn Game> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).find(key)
}

/// Every registered game, in registration order.
pub fn games() -> Vec<&'static dyn Game> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).games().to_vec()
}

/// The registered game whose store folder is `dir` ([`Registry::of_store_dir`]).
pub fn of_store_dir(dir: &str) -> Option<&'static dyn Game> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).of_store_dir(dir)
}

/// The registered game a typed word names ([`Registry::of_word`]).
pub fn of_word(word: &str) -> Option<&'static dyn Game> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).of_word(word)
}

/// The registered game whose campaign level `name` is ([`Registry::of_campaign_level`]).
pub fn of_campaign_level(name: &str) -> Option<&'static dyn Game> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).of_campaign_level(name)
}

/// The registered game a level of these model words is of ([`Registry::of_models`]).
pub fn of_models(movement: &str, health: &str) -> Option<&'static dyn Game> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).of_models(movement, health)
}

/// Every registered game with a place in the level store, in
/// registration order, with that place.
pub fn stores() -> Vec<(&'static dyn Game, Store)> {
    games().into_iter().filter_map(|g| Some((g, g.store()?))).collect()
}

/// The registered host ([`Registry::host`]).
pub fn host() -> Option<&'static dyn Game> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).host()
}

/// The registered health model a word names ([`Registry::health_model`]).
pub fn health_model(key: &str) -> Option<(&'static dyn Game, Health)> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).health_model(key)
}

/// The registered HUD model a word names ([`Registry::hud_model`]).
pub fn hud_model(key: &str) -> Option<(&'static dyn Game, Hud)> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).hud_model(key)
}

/// One game's answers as a table: capability, answer, state, note.
pub fn explain(game: &dyn Game) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{} ({})", game.name(), game.key());
    match game.store() {
        Some(s) => {
            let _ = writeln!(out, "  store:        {}/ (maps {}*, tags {}), level word {}", s.dir, s.map_prefix, s.format, game.level_word());
        }
        None => {
            let _ = writeln!(out, "  store:        none (its maps are the disc's), level word {}", game.level_word());
        }
    }
    let width = Capability::ALL.iter().map(|c| c.word().len()).max().unwrap_or(0);
    for capability in Capability::ALL {
        let reply = game.answer(capability);
        let state = match reply.state {
            State::Built => "",
            State::Owed => " owed",
        };
        let required = match capability.chosen_by() {
            Some(axis) => format!(" [match-wide: {}]", axis.word()),
            None => String::new(),
        };
        let _ = writeln!(
            out,
            "  {:width$}  {:6}{:5}  {}{}",
            capability.word(),
            reply.answer.word(),
            state,
            reply.note,
            required,
        );
    }
    let _ = writeln!(out, "  health model: {}", health_line(game.health()));
    let _ = writeln!(out, "  HUD model:    {}", hud_line(game.hud()));
    if game.hosts() {
        let _ = writeln!(out, "  the host: a level served from its own file runs its models");
    }
    out
}

fn health_line(h: Option<Health>) -> &'static str {
    match h {
        None => "none of its own",
        Some(Health { body_heals: true }) => "the body heals",
        Some(Health { body_heals: false }) => "the body does not heal: the HUD shows a health meter",
    }
}

fn hud_line(h: Option<Hud>) -> String {
    let Some(h) = h else { return "none of its own".into() };
    let sensor = match h.sensor {
        SensorCentre::Host => "the host's sensor table",
        SensorCentre::Map => "the sensor at the converted map's centre",
        SensorCentre::Layout => "the sensor at its HUD layout's centre",
    };
    format!("{sensor}; {} energy weapon HUDs", h.energy_huds.len())
}

/// Every game's answer to one capability, one line each.
pub fn explain_capability(games: &[&dyn Game], capability: Capability) -> String {
    let mut out = String::new();
    let required = match capability.chosen_by() {
        Some(axis) => format!(" [match-wide: {}]", axis.word()),
        None => String::new(),
    };
    let _ = writeln!(out, "{}{}", capability.word(), required);
    let width = games.iter().map(|g| g.key().len()).max().unwrap_or(0);
    for game in games {
        let reply = game.answer(capability);
        let state = if reply.state == State::Owed { " owed" } else { "" };
        let _ = writeln!(out, "  {:width$}  {:6}{:5}  {}", game.key(), reply.answer.word(), state, reply.note);
    }
    out
}
