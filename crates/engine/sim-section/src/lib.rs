//! Canonical save sections shared by the world and its stores.
//! See docs/engine/sim-world/sim-world.md.

use std::any::Any;

pub mod hash;
pub use hash::Fnv64;

/// Section kinds, in the order sections are saved and hashed. A store
/// that is not filled yet has a reserved kind and writes no section.
pub mod kind {
    pub const RNG: u16 = 1;
    pub const OBJECTS: u16 = 2;
    /// Reserved for the Havok heap (docs/engine/sim-havok/sim-rewrite-havok.md): a
    /// byte store whose allocation order is part of its state.
    pub const PHYSICS: u16 = 3;
    pub const ANIM: u16 = 4;
    pub const PLAYERS: u16 = 5;
    pub const SOUND: u16 = 6;
    pub const EFFECTS: u16 = 7;
    pub const AI: u16 = 8;
    pub const SCRIPTS: u16 = 9;
    /// The extension records (rules VM state, Forge state) and their
    /// checkpoint slot copies (`sim_world::ext`).
    pub const EXT: u16 = 10;
    /// The lights datum array (`sim_objects::lights::LightTable`).
    pub const LIGHTS: u16 = 11;
    /// The game state (`sim_game::GameState`): results, game over, timers,
    /// the timed block, the save policy and the cluster sets.
    pub const GAME: u16 = 12;
    /// The physics activity pool (`sim_havok::activity`).
    pub const ACTIVITY: u16 = 13;
    /// The sound tags' history counters (`sim_sound::history`).
    pub const SOUND_HISTORY: u16 = 14;
    /// The screen records and the recording playbacks (`sim_players::screen`).
    pub const SCREEN: u16 = 15;
    /// The resource cache's requests (`sim_world::cache`).
    pub const CACHE: u16 = 16;
    /// The net levels (`sim_world::net`).
    pub const NET: u16 = 17;
    /// The particle, emitter and particle system pools
    /// (`sim_effects::particle::table`).
    pub const PARTICLES: u16 = 18;
    /// The first kind a game's crate takes for its own section
    /// (docs/dev/multi-game.md); a game's kind is an offset from here, and
    /// kinds `20` to `63` are reserved for them. Kind 19 is unused.
    pub const GAME_FIRST: u16 = 20;
    /// The test store; the one store wave 1 fills.
    pub const PROBE: u16 = 0x100;
}

/// A subsystem supplies one section. The world saves, hashes and restores it in kind order.
pub trait Store: Send {
    /// The section kind ([`kind`]).
    fn kind(&self) -> u16;
    fn version(&self) -> u16;
    /// The section's canonical bytes.
    fn encode(&self) -> Vec<u8>;
    fn section_hash(&self) -> u64 {
        Fnv64::of(&self.encode())
    }
    /// A saved section checked and decoded; nothing changes yet.
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError>;
    /// Put in what [`Store::decode`] returned.
    fn install(&mut self, state: Box<dyn Any + Send>);
    /// The shared handle this store keeps its state in (an
    /// `Arc<Mutex<T>>`), for `World::held`; a store with no shared handle
    /// answers `None`.
    fn handle(&self) -> Option<&dyn Any> {
        None
    }
    /// The store as `Any`, so a system can reach its typed handle through
    /// `World::store_mut`. A store no system reaches by type keeps this.
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        None
    }
    /// The store as `Any`, for `World::get`.
    fn as_any(&self) -> Option<&dyn Any> {
        None
    }
}

/// Names the layout a save was written under. A save from any other stamp
/// is refused by `World::restore`, with the stamp it carried in the error.
pub const BUILD_STAMP: &str = concat!("sim-world ", env!("CARGO_PKG_VERSION"), " layout 1");

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreError {
    /// Not a world save.
    BadMagic,
    /// Written by another build: `found` is the stamp it carries.
    OtherLayout { found: String },
    /// The save ends inside a field.
    Truncated,
    /// Sections are not in strictly ascending kind order.
    SectionOrder { kind: u16 },
    /// A section kind this build has no store for.
    UnknownKind { kind: u16 },
    /// A store every world has is absent.
    MissingSection { kind: u16 },
    /// A section's version is not the one this build writes.
    SectionVersion { kind: u16, version: u16 },
    /// Bytes left over after a section's records.
    Trailing { kind: u16 },
    /// A section is internally inconsistent (counts, salts, indexes).
    Corrupt { kind: u16, what: &'static str },
}

impl std::fmt::Display for RestoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadMagic => write!(f, "not a world save"),
            Self::OtherLayout { found } => {
                write!(f, "save is from {found:?}, this build is {BUILD_STAMP:?}")
            }
            Self::Truncated => write!(f, "save ends inside a field"),
            Self::SectionOrder { kind } => write!(f, "section {kind} is out of order"),
            Self::UnknownKind { kind } => write!(f, "no store for section kind {kind}"),
            Self::MissingSection { kind } => write!(f, "section {kind} is missing"),
            Self::SectionVersion { kind, version } => {
                write!(f, "section {kind} has version {version}")
            }
            Self::Trailing { kind } => write!(f, "section {kind} has trailing bytes"),
            Self::Corrupt { kind, what } => write!(f, "section {kind}: {what}"),
        }
    }
}

impl std::error::Error for RestoreError {}
