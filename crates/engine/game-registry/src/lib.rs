//! The games the engine hosts, Halo 2 included, and each one's answer to
//! every capability ([game-capabilities.md](../../../../docs/dev/game-capabilities.md)).
//!
//! A game is a [`Game`]: a key (the model word, `halo1`), a name, and an
//! answer to every [`Capability`]. A game's crate answers in one `match`
//! with no wildcard arm, so a new capability does not compile until every
//! game answers it. The composition root hands each game to [`register`],
//! which refuses a game whose answers break a rule ([`Game::problems`]).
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

/// A game the engine hosts.
pub trait Game: Send + Sync {
    /// The model word: `halo1`, `halo2`, `halo3`.
    fn key(&self) -> &'static str;
    /// The name players see.
    fn name(&self) -> &'static str;
    /// The game's reply for one capability. Answer in one `match` with no
    /// wildcard arm (`#[deny(clippy::wildcard_enum_match_arm)]`).
    fn answer(&self, capability: Capability) -> Reply;

    /// What breaks a rule in this game's answers: a required capability
    /// answered [`Answer::Off`], an empty note.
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
    /// The game's answers break a rule.
    Problems(Vec<Problem>),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Duplicate(key) => write!(f, "game {key} is registered twice"),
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
        self.games.push(game);
        Ok(())
    }

    /// The game a model word names.
    pub fn find(&self, key: &str) -> Option<&'static dyn Game> {
        self.games.iter().copied().find(|g| g.key() == key)
    }

    /// Every registered game, in registration order.
    pub fn games(&self) -> &[&'static dyn Game] {
        &self.games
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

/// One game's answers as a table: capability, answer, state, note.
pub fn explain(game: &dyn Game) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{} ({})", game.name(), game.key());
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
    out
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
