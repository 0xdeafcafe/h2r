//! The game state the small tick phases own, as the native simulation
//! holds it (docs/engine/sim-world/sim-world.md, "The phase stores"): each phase's
//! state is a typed record with `Record` write and read, and a system
//! steps it. Retail's layout appears only at the engine's import and
//! scatter (`engine::tick_phases`); this crate reads no guest memory.
//!
//! [`GameState`] is the world's `kind::GAME` section: one record per
//! module, in the order of its fields.
#![deny(clippy::disallowed_methods)]

pub mod king_rules;
pub mod physics_constants;
pub mod kill_volumes;
pub mod allegiance_flags;
pub mod campaign_exit;
pub mod campaign_preferences;
pub mod custom_game_profile;
pub mod engine_flags;
pub mod lsp_reports;
pub mod map_memory_configuration;
pub mod visibility_regions;
pub mod waypoint_occlusion;
pub mod default_rules;
pub mod cheats;
pub mod clock;
pub mod clusters;
pub mod engine;
pub mod inputs;
pub mod over;
pub mod results;
pub mod rounds;
pub mod rows;
pub mod save_policy;
pub mod schedule;
pub mod time;
pub mod timers;

use std::any::Any;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use sim_world::{Reader, Record, RestoreError, Store, Writer, kind};

/// The section's layout version.
pub const VERSION: u16 = 1;

/// Every record the game store holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameState {
    /// Phase 7: the post-game results block ([`results`]).
    pub results: results::State,
    /// Phases 20 and 21: the game-over flag and the after-game countdown ([`over`]).
    pub over: over::State,
    /// Phase 9: the cluster sets ([`clusters`]).
    pub clusters: clusters::State,
    /// Phase 19: the repeating timers and the pair bit tables ([`timers`]).
    pub timers: timers::State,
    /// Phase 23: the timed block ([`clock`]).
    pub clock: clock::State,
    /// Phase 22: the checkpoint request policy ([`save_policy`]).
    pub save_policy: save_policy::State,
    /// The tick count and rate ([`time`]).
    pub time: time::Clock,
    /// Rows 6, 7 and 17's game globals ([`engine`]).
    pub engine: engine::State,
    /// What the `World` rows read from outside the store; derived, neither
    /// saved nor hashed ([`rows::Env`]).
    pub env: rows::Env,
    /// What rows 7, 17 and 22 read from outside the store; derived, neither
    /// saved nor hashed ([`inputs::Inputs`]).
    pub inputs: inputs::Inputs,
    /// The records a row changed since the guest's copy was written;
    /// derived ([`rows::Dirty`]).
    pub dirty: rows::Dirty,
}

impl GameState {
    pub const VERSION: u16 = VERSION;

    /// The section's canonical bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        self.results.write(&mut w);
        self.over.write(&mut w);
        self.clusters.write(&mut w);
        self.timers.write(&mut w);
        self.clock.write(&mut w);
        self.save_policy.write(&mut w);
        self.time.write(&mut w);
        self.engine.write(&mut w);
        w.finish()
    }

    /// A saved section, checked. Every record is dirty, as a decoded pool's
    /// slots are: the guest's copy is not yet written from it.
    pub fn decode(version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        if version != VERSION {
            return Err(RestoreError::SectionVersion { kind: kind::GAME, version });
        }
        let mut r = Reader::new(body);
        let s = Self {
            results: results::State::read(&mut r)?,
            over: over::State::read(&mut r)?,
            clusters: clusters::State::read(&mut r)?,
            timers: timers::State::read(&mut r)?,
            clock: clock::State::read(&mut r)?,
            save_policy: save_policy::State::read(&mut r)?,
            time: time::Clock::read(&mut r)?,
            engine: engine::State::read(&mut r)?,
            dirty: rows::Dirty::ALL,
            ..Self::default()
        };
        r.end(kind::GAME)?;
        Ok(s)
    }
}

/// The game state shared between the world (which saves it) and the tick
/// (which steps it).
pub type Shared = Arc<Mutex<GameState>>;

/// The process's game state.
pub static GAME: LazyLock<Shared> = LazyLock::new(Shared::default);

/// The state, whatever a panicked holder left.
pub fn lock(g: &Mutex<GameState>) -> MutexGuard<'_, GameState> {
    g.lock().unwrap_or_else(|e| e.into_inner())
}

/// The world's game store (`World::attach`).
pub struct GameStore(pub Shared);

impl Store for GameStore {
    fn kind(&self) -> u16 {
        kind::GAME
    }
    fn version(&self) -> u16 {
        VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock(&self.0).encode()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(GameState::decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(s) = state.downcast::<GameState>() {
            *lock(&self.0) = *s;
        }
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests;
