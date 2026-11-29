//! The lights as a `World` row (docs/engine/sim-world.md, "Store slots";
//! docs/engine/sim-world-design.md, slice L1). The tick's light walk `c1400`
//! is [`rows::WALK`]: `sim_objects::lights::walk` over the world's light and
//! object stores, with the guest functions it still needs as declared
//! callees. [`host::RowHost`] answers the kernels' questions: the definitions
//! and constants read through the callouts, each guest function one awaited
//! call.
//!
//! The tables are `sim_objects::store`'s; the row reaches them through the
//! stores the world holds, and a callout's seam reaches them through the
//! statics (the world is lent to the row meanwhile). The light record update
//! `c0c80` the guest's other callers make is the lifted original: Rust
//! runs it only inside the walk.
//!
//! - [`rows`] are the row's body and its callees.
//! - [`host`] is the kernels' host.
//! - [`run_row`] is the row with its seam, the way the differential tests run
//!   it without the bridge: [`RowSeam`] scatters the tables before a callout
//!   and imports the lights after one that writes them.

use std::sync::{Arc, Mutex};

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_objects::store::{SharedLights, SharedObjects, import_lights, scatter_lights, scatter_objects};
use sim_world::{StoreId, Tick, World};

use crate::sim_tick::{Ledger, Rows, SYSTEMS, Seam, System, WorldLend, WorldRow};

pub mod host;
pub mod rows;

/// The row's guest entry.
pub const ENTRY: u32 = guest_layout::points::LIGHTS_UPDATE.base;

/// The guest functions the row calls (docs/lifter/lift-pruning.md): they
/// stay in the lift.
pub const GUEST_CALLS: &[u32] = &[
    rows::LINK.entry,
    rows::LIST_REMOVE.entry,
    rows::FUNCTION_VALUE.entry,
    rows::SOURCE_LOOKUP.entry,
    rows::COLOUR_CURVE.entry,
    rows::FADE.entry,
    rows::INTERPOLATE.entry,
    rows::ROOT.entry,
    rows::OWNER_TEST.entry,
    rows::OWNER_TEST_2.entry,
    rows::EVALUATE.entry,
    rows::PACK_COLOUR.entry,
    rows::SOURCE.entry,
];

/// The `SYSTEMS` row of the walk.
pub fn row() -> &'static System {
    SYSTEMS.iter().find(|r| r.entry == ENTRY).expect("the table has the lights row")
}

/// The seam of a lights row run on its own: the tables go out before each
/// callout, and the lights come back after a callee that writes them.
pub struct RowSeam {
    pub lights: SharedLights,
    pub objects: SharedObjects,
}

impl Seam for RowSeam {
    fn before(&self, _: &System, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        scatter_lights(m, &self.lights)?;
        scatter_objects(m, &self.objects)
    }

    fn after(&self, row: &System, m: &dyn GuestMemory) -> Result<(), MemFault> {
        assert!(!row.writes.contains(StoreId::Objects), "lights_seam: no callee writes the objects");
        if row.writes.contains(StoreId::Lights) {
            import_lights(m, &self.lights);
        }
        Ok(())
    }
}

/// The world, lent to the one row.
struct Lend(Mutex<Option<World>>);

impl WorldLend for Lend {
    fn take(&self) -> World {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take().expect("the world is lent once at a time")
    }
    fn put(&self, world: World) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(world);
    }
}

/// `step` (a `World` row over [`CALLEES`](rows::CALLEES)) with [`RowSeam`]:
/// the world is lent to it, each callout is a guest call with the tables
/// scattered before it, and the tables go out once more after. `world` holds
/// the light and object stores over `lights` and `objects`. Returns the ledger
/// the row's callouts were counted in.
pub async fn run_row(
    cx: &Cx,
    world: &mut World,
    lights: &SharedLights,
    objects: &SharedObjects,
    step: WorldRow,
    tick: &Tick,
) -> Result<Ledger, EntryError> {
    let index = SYSTEMS.iter().position(|r| r.entry == ENTRY).expect("the table has the lights row");
    let lend = Lend(Mutex::new(Some(std::mem::replace(world, World::new(1)))));
    let seam = RowSeam { lights: Arc::clone(lights), objects: Arc::clone(objects) };
    let rows = Rows { rate_hz: tick.rate_hz, players: None, after: &|_| None, seam: &seam, world: Some(&lend) };
    let ledger = Mutex::new(Ledger::new());
    let done = crate::sim_tick::run_world_row(cx, &rows, &ledger, index, row(), step, tick).await;
    *world = lend.take();
    done?;
    cx.write(|m| {
        scatter_lights(m, lights)?;
        scatter_objects(m, objects)
    })?;
    Ok(ledger.into_inner().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
mod tests;
