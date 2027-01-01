//! What a running game can hold (docs/engine/pool-sizes/pool-sizes.md).
//!
//! [`TABLE`] is the one list of the pools a running game fills: the
//! original's size, this build's, and what holds a pool that is not raised.
//! The stores that make the pools (`sim_ai::limits`, `sim_effects::table`,
//! `sim_effects::particle::table`, `sim_objects::lights`,
//! `sim_objects::limits`) take their numbers from here, and so do the agent
//! API (`sim.pools`) and the editor.
//!
//! `H2_POOLS=original` runs every pool at the original's size
//! ([`sizes`]): the one switch a comparison with the original needs. Two
//! machines that play together, and a film, a save or a join, must have been
//! made at the same sizes; [`fingerprint`] names them.
//!
//! [`outside`] is where a pool past the original's size lives, and how it
//! travels with the game-state block. The table of named objects is the one
//! larger size in the block itself.

pub mod outside;

use std::sync::OnceLock;

/// A pool a running game fills. The numbers are stable: a saved image of the
/// outside pools names its pools by them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u32)]
pub enum Pool {
    Actors = 1,
    Props = 2,
    PropRefs = 3,
    Tracks = 4,
    Squads = 5,
    SquadGroups = 6,
    CommandScripts = 7,
    Swarms = 8,
    Flocks = 9,
    Vocalisations = 10,
    Effects = 11,
    EffectLocations = 12,
    Particles = 13,
    ParticleEmitters = 14,
    ParticleSystems = 15,
    ParticleLocations = 16,
    Lights = 17,
    Objects = 18,
    ObjectMemory = 19,
    PhysicsParts = 20,
    PhysicsPages = 21,
    Decals = 22,
    ObjectNames = 23,
}

/// What a row counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Things,
    Bytes,
    /// Pages of 8 KB.
    Pages,
}

/// One pool's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub pool: Pool,
    /// The name `sim.pools` reports it under.
    pub name: &'static str,
    /// What it holds, in plain words, for the editor.
    pub what: &'static str,
    /// The original's size.
    pub original: u32,
    /// This build's.
    pub here: u32,
    pub unit: Unit,
    /// Only the picture depends on it: the original's simulation never
    /// reads it, and a film's hash leaves it out.
    pub drawn: bool,
    /// Why it stays at the original's size; `None` for a raised pool.
    pub held: Option<&'static str>,
}

const fn raised(pool: Pool, name: &'static str, what: &'static str, original: u32, here: u32, drawn: bool) -> Row {
    Row { pool, name, what, original, here, unit: Unit::Things, drawn, held: None }
}

/// A raised pool counted in [`Unit::Pages`].
const fn raised_pages(pool: Pool, name: &'static str, what: &'static str, original: u32, here: u32) -> Row {
    Row { pool, name, what, original, here, unit: Unit::Pages, drawn: false, held: None }
}

const fn held(pool: Pool, name: &'static str, what: &'static str, size: u32, unit: Unit, why: &'static str) -> Row {
    Row { pool, name, what, original: size, here: size, unit, drawn: false, held: Some(why) }
}

/// A scenario's object names that have an object: the original's and this
/// build's (`map::limits`, which the editors and the converters read).
const NAMES: (u32, u32) = {
    use map::limits::Limits;
    (Limits::RETAIL.object_names as u32, Limits::ENGINE.object_names as u32)
};

/// Every pool a running game fills, in [`Pool`]'s order.
pub const TABLE: [Row; 23] = [
    raised(Pool::Actors, "actors", "Characters thinking", 256, 512, false),
    raised(Pool::Props, "props", "Things characters know of", 256, 512, false),
    raised(Pool::PropRefs, "prop_refs", "What each character knows", 1024, 2048, false),
    raised(Pool::Tracks, "tracks", "Things characters follow", 100, 200, false),
    raised(Pool::Squads, "squads", "Squads", 335, 670, false),
    raised(Pool::SquadGroups, "squad_groups", "Squad groups", 100, 200, false),
    raised(Pool::CommandScripts, "command_scripts", "Command scripts running", 40, 80, false),
    held(Pool::Swarms, "swarms", "Swarms", 32, Unit::Things, "not asked for: no larger size is written"),
    held(Pool::Flocks, "flocks", "Flocks", 10, Unit::Things, "not asked for: no larger size is written"),
    held(Pool::Vocalisations, "vocalisations", "Lines said at once", 15, Unit::Things, "not asked for: no larger size is written"),
    raised(Pool::Effects, "effects", "Effects", 256, 4096, true),
    raised(Pool::EffectLocations, "effect_locations", "Places effects play at", 512, 8192, true),
    raised(Pool::Particles, "particles", "Particles", 1024, 32768, true),
    raised(Pool::ParticleEmitters, "particle_emitters", "Particle emitters", 256, 4096, true),
    raised(Pool::ParticleSystems, "particle_systems", "Particle systems", 128, 4096, true),
    raised(Pool::ParticleLocations, "particle_locations", "Places particles come from", 256, 4096, true),
    raised(Pool::Lights, "lights", "Lights", 350, 5600, true),
    held(Pool::Objects, "objects", "Objects of every kind", 2048, Unit::Things, "its memory is in the game-state block, and no larger size is fitted to the room there"),
    held(Pool::ObjectMemory, "object_memory", "Object memory", 0x10_0000, Unit::Bytes, "it is in the game-state block, and no larger size is fitted to the room there"),
    held(Pool::PhysicsParts, "components", "Physics parts", 512, Unit::Things, "no run has measured how full it gets, or its memory"),
    raised_pages(Pool::PhysicsPages, "havok_pages", "Physics memory", 0x76, 4 * 0x76),
    held(Pool::Decals, "decals", "Decals", 1024, Unit::Things, "not asked for: no larger size is written"),
    raised(Pool::ObjectNames, "object_names", "Named objects", NAMES.0, NAMES.1, false),
];

/// Bytes of a physics memory page.
const PHYSICS_PAGE: u32 = 0x2000;

// The game commits the physics heap whole at boot from the memory after the
// arena: its extra pages need their own room there, or live tag edits lose it.
const _: () = {
    let row = Pool::PhysicsPages.row();
    assert!((row.here - row.original) * PHYSICS_PAGE <= map::arena::HEAP_ROOM);
};

impl Pool {
    /// The pool's row in [`TABLE`].
    pub const fn row(self) -> &'static Row {
        &TABLE[self as usize - 1]
    }
    /// The original's size.
    pub const fn original(self) -> u32 {
        self.row().original
    }
    /// This build's size.
    pub const fn here(self) -> u32 {
        self.row().here
    }
    /// The pool numbered `id`.
    pub fn from_id(id: u32) -> Option<Self> {
        TABLE.get(id.checked_sub(1)? as usize).map(|r| r.pool)
    }
}

/// Which column of [`TABLE`] the game runs at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sizes {
    Original,
    Here,
}

impl Sizes {
    /// What `H2_POOLS` asks for.
    pub fn from_setting(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some(v) if v.eq_ignore_ascii_case("original") => Self::Original,
            _ => Self::Here,
        }
    }

    pub const fn of(self, pool: Pool) -> u32 {
        match self {
            Self::Original => pool.original(),
            Self::Here => pool.here(),
        }
    }

    /// A number for these sizes: two machines with the same one make every
    /// pool the same size.
    pub const fn fingerprint(self) -> u32 {
        let mut h = 0x811c_9dc5u32;
        let mut i = 0;
        while i < TABLE.len() {
            h = (h ^ TABLE[i].pool as u32).wrapping_mul(0x0100_0193);
            h = (h ^ self.of(TABLE[i].pool)).wrapping_mul(0x0100_0193);
            i += 1;
        }
        h
    }
}

/// The sizes this process runs at, read from `H2_POOLS` once.
pub fn sizes() -> Sizes {
    static SIZES: OnceLock<Sizes> = OnceLock::new();
    *SIZES.get_or_init(|| Sizes::from_setting(std::env::var("H2_POOLS").ok().as_deref()))
}

/// [`Sizes::fingerprint`] of this process's sizes.
pub fn fingerprint() -> u32 {
    sizes().fingerprint()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_row_is_at_its_pools_number() {
        for (i, row) in TABLE.iter().enumerate() {
            assert_eq!(row.pool as usize, i + 1, "{}", row.name);
            assert_eq!(Pool::from_id(i as u32 + 1), Some(row.pool));
            assert_eq!(row.held.is_none(), row.here > row.original, "{}: raised, or it says why not", row.name);
            assert!(row.unit != Unit::Things || row.here <= 0xffff, "{}: a handle's slot is 16 bits", row.name);
        }
        assert_eq!(Pool::from_id(0), None);
        assert_eq!(Pool::from_id(TABLE.len() as u32 + 1), None);
    }

    #[test]
    fn one_setting_gives_the_originals_sizes() {
        assert_eq!(Sizes::from_setting(None), Sizes::Here);
        assert_eq!(Sizes::from_setting(Some(" Original ")), Sizes::Original);
        assert_eq!(Sizes::Original.of(Pool::Actors), 256);
        assert_eq!(Sizes::Here.of(Pool::Actors), 512);
        assert_eq!((Sizes::Original.of(Pool::ObjectNames), Sizes::Here.of(Pool::ObjectNames)), (640, 2048));
        assert_ne!(Sizes::Original.fingerprint(), Sizes::Here.fingerprint());
    }
}
