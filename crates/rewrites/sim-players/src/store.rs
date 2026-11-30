//! The players state as a store the `World` holds by value (docs/rewrites/sim-world/sim-world.md,
//! "The players store"): no static and no lock. A system reaches it through
//! the world's typed lookup, `World::get::<PlayersState>()`.

use std::any::Any;

use sim_world::{RestoreError, Store};

use crate::{KIND, PlayersState};

impl Store for PlayersState {
    fn kind(&self) -> u16 {
        KIND
    }
    fn version(&self) -> u16 {
        Self::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        PlayersState::encode(self)
    }
    fn section_hash(&self) -> u64 {
        PlayersState::section_hash(self)
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(PlayersState::decode(version, body)?))
    }
    /// A restore puts the decoded arrays in; the guest arena comes back with
    /// the machine snapshot it was taken with, so the two halves are one
    /// checkpoint.
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(state) = state.downcast::<PlayersState>() {
            *self = *state;
        }
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
