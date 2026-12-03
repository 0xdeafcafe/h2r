//! The object and light tables as the `World`'s stores (docs/rewrites/sim-world/sim-world.md,
//! "Store slots"). Each table is a process static behind its own `Mutex`,
//! shared between the world (which saves, hashes and restores it) and the
//! tick (whose seams scatter and import it around a guest call). A `World`
//! row reaches a table through the store it holds ([`ObjectStore`],
//! [`LightsStore`]); the seam of a row's callout reaches the same table
//! through the static, because the world is lent to the row then. A world
//! also finds them by type: `World::get::<ObjectStore>()` for the store, and
//! `World::held::<SharedObjects>()` for its handle.
//!
//! [`import_lights`] and [`scatter_lights`] are the seam's two moves for the
//! lights array: guest writers that remain (the object update's attachment
//! walk, `light_new`) change the array, and the guest readers that remain
//! (the frame's light gather, the link `c2d00`) read it.

use std::any::Any;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use guest_layout::memory::MemFault;
use sim_world::{RestoreError, Store, kind};

use crate::lights::{LightTable, ObjectAccess};
use crate::table::{ImportError, ObjectTable};

/// The shared object table: the pool is the truth for the objects array,
/// and the world saves it in its objects section.
pub type SharedObjects = Arc<Mutex<ObjectTable>>;

/// The process's object table.
pub static OBJECT_TABLE: LazyLock<SharedObjects> = LazyLock::new(SharedObjects::default);

pub fn lock_objects(t: &Mutex<ObjectTable>) -> MutexGuard<'_, ObjectTable> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

/// The object table as the world's objects store. A restore puts the
/// decoded pool in the table; the guest arena comes back with the machine
/// snapshot it was taken with, so the two halves are one checkpoint
/// (docs/rewrites/sim-world/sim-world.md, "Store slots").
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
    fn handle(&self) -> Option<&dyn Any> {
        Some(&self.0)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// The objects a `World` row reads and writes: [`ObjectAccess`] over the
/// shared table, locked for one access and never across an await.
pub struct SharedObjectAccess(pub SharedObjects);

impl ObjectAccess for SharedObjectAccess {
    fn flags(&self, slot: u16) -> Option<u8> {
        lock_objects(&self.0).flags(slot)
    }
    fn body_u8(&self, slot: u16, at: usize) -> Option<u8> {
        lock_objects(&self.0).body_u8(slot, at)
    }
    fn body_u32(&self, slot: u16, at: usize) -> Option<u32> {
        lock_objects(&self.0).body_u32(slot, at)
    }
    fn set_body_u32(&mut self, slot: u16, at: usize, v: u32) -> bool {
        lock_objects(&self.0).set_body_u32(slot, at, v)
    }
}

/// The objects' dirty slots into the guest's array, and the table clean.
pub fn scatter_objects(m: &mut dyn guest_layout::memory::GuestMemory, objects: &Mutex<ObjectTable>) -> Result<(), MemFault> {
    scatter_objects_at(m, objects, "store::scatter_objects")
}

/// [`scatter_objects`], naming the calling seam in the stale-write
/// diagnostic ([`ObjectTable::scatter_dirty_at`]). Only the dirty slots and
/// block headers go: a slot the table did not change agrees with the guest
/// already, and its body's page stays unwritten for the next watched read.
pub fn scatter_objects_at(
    m: &mut dyn guest_layout::memory::GuestMemory,
    objects: &Mutex<ObjectTable>,
    site: &'static str,
) -> Result<(), MemFault> {
    Ok(lock_objects(objects).scatter_dirty_at(&mut *m, site)?)
}

/// The shared light table: the pool is the truth for the lights array, and
/// the world saves it in its lights section.
pub type SharedLights = Arc<Mutex<LightTable>>;

/// The process's light table.
pub static LIGHTS: LazyLock<SharedLights> = LazyLock::new(SharedLights::default);

pub fn lock_lights(t: &Mutex<LightTable>) -> MutexGuard<'_, LightTable> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

/// Read the guest's lights array into `lights`, as the objects' import does
/// for the objects: no map loaded leaves an empty table. An array that
/// disagrees with itself is a bug in the writer that left it so.
pub fn import_lights(m: &(impl guest_layout::Mem + ?Sized), lights: &Mutex<LightTable>) {
    let table = match LightTable::import(m) {
        Ok(Some(t)) => t,
        Ok(None) | Err(ImportError::Fault(_)) => LightTable::default(),
        Err(e) => panic!("lights: the guest's lights array is corrupt: {e:?}"),
    };
    *lock_lights(lights) = table;
}

/// [`import_lights`] into `held`, kept as it is when `unwritten` vouches that
/// the guest's array is unchanged since the table was read from it
/// ([`LightTable::agrees_with`]). `true` when the table was replaced by a
/// whole import. A debug build checks a kept table against a whole import.
pub fn import_lights_with(m: &(impl guest_layout::Mem + ?Sized), held: &mut LightTable, unwritten: &dyn crate::Unwritten) -> bool {
    if held.agrees_with(m, unwritten) {
        if cfg!(debug_assertions) {
            let full = LightTable::import(m).ok().flatten().expect("lights: the arena imports after a kept read");
            assert!(held.encode() == full.encode(), "lights: a kept table differs from a whole import");
        }
        return false;
    }
    *held = match LightTable::import(m) {
        Ok(Some(t)) => t,
        Ok(None) | Err(ImportError::Fault(_)) => LightTable::default(),
        Err(e) => panic!("lights: the guest's lights array is corrupt: {e:?}"),
    };
    true
}

/// The table's dirty slots into the guest's array, and the table clean. A
/// table nothing changed since the array was written costs a check. A
/// fault leaves the slots dirty.
pub fn scatter_lights(m: &mut dyn guest_layout::memory::GuestMemory, lights: &Mutex<LightTable>) -> Result<(), MemFault> {
    let t = lock_lights(lights);
    if !t.is_dirty() {
        return Ok(());
    }
    let sent = t.scatter(&mut *m);
    if sent.is_ok() {
        t.clear_dirty();
    }
    sent
}

/// The light table as the world's lights store; a restore puts the decoded
/// pool in the table, like [`ObjectStore`].
pub struct LightsStore(pub SharedLights);

impl Store for LightsStore {
    fn kind(&self) -> u16 {
        kind::LIGHTS
    }
    fn version(&self) -> u16 {
        LightTable::VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock_lights(&self.0).encode()
    }
    fn section_hash(&self) -> u64 {
        lock_lights(&self.0).section_hash()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(lock_lights(&self.0).decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(table) = state.downcast::<LightTable>() {
            *lock_lights(&self.0) = *table;
        }
    }
    fn handle(&self) -> Option<&dyn Any> {
        Some(&self.0)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}
