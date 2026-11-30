//! What the effect walk's row reaches in the `World`
//! (docs/rewrites/sim-world/sim-world-design.md, "End-state rows", row 15): the
//! effects store it writes and the objects store it reads, behind the
//! row's `Access`. Each panics by name when the world holds no such store.
//! The row's body is `engine::effects_seam::rows`.

use std::sync::{Arc, Mutex};

use sim_objects::ObjectTable;
use sim_world::{Access, StoreId};

use crate::table::{EffectTable, Shared, lock};

/// The effects table's handle, the row declaring `reads` or `writes` of it.
fn effects_handle(world: &sim_world::World, row: &str) -> Shared {
    world
        .held::<Shared>()
        .unwrap_or_else(|| panic!("row {row}: the world holds no effects store"))
        .clone()
}

/// The effects table, to read.
pub fn read<R>(a: &Access<'_>, f: impl FnOnce(&EffectTable) -> R) -> R {
    let shared = effects_handle(a.read(StoreId::Effects), a.row());
    let table = lock(&shared);
    f(&table)
}

/// The effects table, to write: the row declares `writes` of it. No borrow
/// outlives the call, so none is held across a callout.
pub fn with<R>(a: &mut Access<'_>, f: impl FnOnce(&mut EffectTable) -> R) -> R {
    let row = a.row();
    let shared = effects_handle(a.write(StoreId::Effects), row);
    let mut table = lock(&shared);
    f(&mut table)
}

/// The objects table, to read.
pub fn with_objects<R>(a: &Access<'_>, f: impl FnOnce(&ObjectTable) -> R) -> R {
    let shared: Arc<Mutex<ObjectTable>> = a
        .read(StoreId::Objects)
        .held::<Arc<Mutex<ObjectTable>>>()
        .unwrap_or_else(|| panic!("row {}: the world holds no objects store", a.row()))
        .clone();
    let table = shared.lock().unwrap_or_else(|e| e.into_inner());
    f(&table)
}

/// The objects table, to write: the row declares `writes` of the objects
/// store. No borrow outlives the call.
pub fn with_objects_mut<R>(a: &mut Access<'_>, f: impl FnOnce(&mut ObjectTable) -> R) -> R {
    let row = a.row();
    let shared: Arc<Mutex<ObjectTable>> = a
        .write(StoreId::Objects)
        .held::<Arc<Mutex<ObjectTable>>>()
        .unwrap_or_else(|| panic!("row {row}: the world holds no objects store"))
        .clone();
    let mut table = shared.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut table)
}
