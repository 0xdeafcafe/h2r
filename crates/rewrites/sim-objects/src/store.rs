//! The object table as the world's objects store (docs/engine/sim-world.md,
//! "Store slots"): the process's shared table and the [`ObjectStore`] the
//! `World` holds it as. The table lives here, not in the bridge, so a
//! `World` row in `engine` reaches it through the world's typed lookup
//! (`World::get::<ObjectStore>()`) and a test world holds its own.

use std::any::Any;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use sim_world::{RestoreError, Store, kind};

use crate::table::ObjectTable;

/// The shared object table: the pool is the truth for the objects array,
/// and the world saves it in its objects section.
pub type SharedObjects = Arc<Mutex<ObjectTable>>;

/// The process's object table.
pub static OBJECT_TABLE: LazyLock<SharedObjects> = LazyLock::new(SharedObjects::default);

/// The table, whatever a panicked holder left.
pub fn lock_objects(t: &Mutex<ObjectTable>) -> MutexGuard<'_, ObjectTable> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

/// The object table as the world's objects store. A restore puts the
/// decoded pool in the table; the guest arena comes back with the machine
/// snapshot it was taken with, so the two halves are one checkpoint
/// (docs/engine/sim-world.md, "Store slots").
pub struct ObjectStore(pub SharedObjects);

impl Store for ObjectStore {
    fn kind(&self) -> u16 {
        kind::OBJECTS
    }
    fn version(&self) -> u16 {
        ObjectTable::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock_objects(&self.0).encode()
    }
    fn section_hash(&self) -> u64 {
        lock_objects(&self.0).section_hash()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(lock_objects(&self.0).decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(table) = state.downcast::<ObjectTable>() {
            *lock_objects(&self.0) = *table;
        }
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}
