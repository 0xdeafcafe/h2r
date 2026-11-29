//! Row 16 (`0xc1400`, `lights`) as the driver's `World` row (docs/engine/sim-world.md,
//! "World rows and callouts"). The walk is `sim_objects::lights::walk` over
//! the world's light and object stores; the record update `c0c80` it calls
//! per light is `sim_objects::lights::record::update`. What stays in the
//! guest is declared here, each callee with the stores it reads and writes:
//!
//! | Callee | Reads | Writes | Called |
//! |---|---|---|---|
//! | `c2d00` link | lights, objects | lights | a light that turns on, or whose anchor is POST |
//! | `1cae40` list removal | lights | lights | a light that leaves the lists |
//! | `bab40`, `bad50`, `baf80`, `b9ce0`, `b9d20`, `13bb90` | objects | none | the owner's function values, root and tests |
//! | `131d60`, `17ca10`, `131c20`, `13b390`, `13bc00` | none | none | the colour and fade curves, the packed colour |
//!
//! A callout's seam is the bridge's (`sim_bridge::world::scatter_dirty`,
//! `import_stores`): the light table goes out before a callee that reads it
//! and comes back after one that writes it. The kernel holds the table
//! across the callout, so [`RowHost`] hands it back to the store around the
//! call ([`RowHost::publish`], [`RowHost::adopt`]).

use std::sync::Arc;

use guest_layout::memory::MemFault;
use guest_layout::points;
use sim_objects::lights::{self, Clock, record};
use sim_objects::store::{LightsStore, ObjectStore, SharedLights, SharedObjectAccess, SharedObjects, lock_lights};
use sim_world::{Access, Handle, StoreId, StoreSet, Tick, kind};

use super::host::RowHost;
use crate::sim_tick::{Callee, Callouts, RowFuture, WorldRow};

const fn set(ids: &[StoreId]) -> StoreSet {
    StoreSet::of(ids)
}

const LIGHTS: StoreSet = set(&[StoreId::Lights]);
const OBJECTS: StoreSet = set(&[StoreId::Objects]);
const LIGHTS_AND_OBJECTS: StoreSet = set(&[StoreId::Lights, StoreId::Objects]);

/// `c2d00(light)`: links the light into the cluster lists.
pub const LINK: Callee = Callee { entry: points::LIGHT_LINK.base, name: "light_link", reads: LIGHTS_AND_OBJECTS, writes: LIGHTS };
/// `1cae40(light, &element[+10])` with the lists in `edi`.
pub const LIST_REMOVE: Callee =
    Callee { entry: 0x001c_ae40, name: "light_list_remove", reads: LIGHTS, writes: LIGHTS };
/// `OBJECT_FUNCTION_VALUE`: an object function's value for the owner.
pub const FUNCTION_VALUE: Callee = Callee {
    entry: points::OBJECT_FUNCTION_VALUE.base,
    name: "object_function_value",
    reads: OBJECTS,
    writes: StoreSet::EMPTY,
};
/// `bad50`: the owner's colour source.
pub const SOURCE_LOOKUP: Callee =
    Callee { entry: 0x000b_ad50, name: "source_lookup", reads: OBJECTS, writes: StoreSet::EMPTY };
/// `131d60`: a colour function's curve.
pub const COLOUR_CURVE: Callee =
    Callee { entry: 0x0013_1d60, name: "colour_curve", reads: StoreSet::EMPTY, writes: StoreSet::EMPTY };
/// `17ca10`: the fade curve.
pub const FADE: Callee =
    Callee { entry: 0x0017_ca10, name: "fade_curve", reads: StoreSet::EMPTY, writes: StoreSet::EMPTY };
/// `131c20`: the colour interpolation.
pub const INTERPOLATE: Callee =
    Callee { entry: 0x0013_1c20, name: "colour_interpolate", reads: StoreSet::EMPTY, writes: StoreSet::EMPTY };
/// `baf80`: the root of an object tree.
pub const ROOT: Callee =
    Callee { entry: points::OBJECT_ROOT.base, name: "object_root", reads: OBJECTS, writes: StoreSet::EMPTY };
/// `b9ce0`.
pub const OWNER_TEST: Callee =
    Callee { entry: 0x000b_9ce0, name: "owner_test", reads: OBJECTS, writes: StoreSet::EMPTY };
/// `b9d20`.
pub const OWNER_TEST_2: Callee =
    Callee { entry: 0x000b_9d20, name: "owner_test_2", reads: OBJECTS, writes: StoreSet::EMPTY };
/// `13b390`: a tag function's evaluator.
pub const EVALUATE: Callee =
    Callee { entry: 0x0013_b390, name: "function_evaluate", reads: StoreSet::EMPTY, writes: StoreSet::EMPTY };
/// `13bc00`: the packed colour of a function value.
pub const PACK_COLOUR: Callee =
    Callee { entry: 0x0013_bc00, name: "colour_pack", reads: StoreSet::EMPTY, writes: StoreSet::EMPTY };
/// `13bb90`: a source function.
pub const SOURCE: Callee =
    Callee { entry: 0x0013_bb90, name: "source_function", reads: OBJECTS, writes: StoreSet::EMPTY };

/// Every callee of the row.
pub const CALLEES: &[Callee] = &[
    LINK,
    LIST_REMOVE,
    FUNCTION_VALUE,
    SOURCE_LOOKUP,
    COLOUR_CURVE,
    FADE,
    INTERPOLATE,
    ROOT,
    OWNER_TEST,
    OWNER_TEST_2,
    EVALUATE,
    PACK_COLOUR,
    SOURCE,
];

/// Row 16.
pub const WALK: WorldRow = WorldRow { body: walk_body, callees: CALLEES };

/// `c0c80` as a row, for a test that runs it on its own: the light whose
/// handle is in [`UPDATE_LIGHT`].
pub const UPDATE: WorldRow = WorldRow { body: update_body, callees: CALLEES };

std::thread_local! {
    /// The light [`UPDATE`] updates; the test sets it on the thread that runs the row.
    pub static UPDATE_LIGHT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The tables behind the row's declared stores. A store the world does not
/// hold, or holds as another type, is a bug in who built the world.
fn tables(a: &mut Access<'_>) -> (SharedLights, SharedObjects) {
    let row = a.row();
    let lights = {
        let world = a.write(StoreId::Lights);
        let store = world.store_mut(kind::LIGHTS).unwrap_or_else(|| panic!("row {row}: the world holds no lights store"));
        let store = store
            .as_any_mut()
            .and_then(|s| s.downcast_mut::<LightsStore>())
            .unwrap_or_else(|| panic!("row {row}: the lights store is not a LightsStore"));
        Arc::clone(&store.0)
    };
    let objects = {
        let world = a.write(StoreId::Objects);
        let store =
            world.store_mut(kind::OBJECTS).unwrap_or_else(|| panic!("row {row}: the world holds no objects store"));
        let store = store
            .as_any_mut()
            .and_then(|s| s.downcast_mut::<ObjectStore>())
            .unwrap_or_else(|| panic!("row {row}: the objects store is not an ObjectStore"));
        Arc::clone(&store.0)
    };
    (lights, objects)
}

fn walk_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let (lights, objects) = tables(a);
        let mut table = std::mem::take(&mut *lock_lights(&lights));
        if table.is_empty() {
            // No map, or no light: nothing to walk, and no clock to read.
            *lock_lights(&lights) = table;
            return Ok(());
        }
        let clock = c.read(|m| -> Result<Clock, MemFault> {
            let t = m.u32(points::GAME_TIME.base)?;
            Ok(Clock { tick: m.u32(t.wrapping_add(8))? as i32, ticks_per_second: m.u16(t.wrapping_add(2))? as i16 })
        })?;
        let mut host = RowHost::new(c, Arc::clone(&lights), Arc::clone(&objects));
        let mut access = SharedObjectAccess(objects);
        lights::walk(&mut table, &mut access, &mut host, clock).await;
        host.publish(&mut table);
        Ok(())
    })
}

fn update_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        update(a, c, Handle::from_raw(UPDATE_LIGHT.with(std::cell::Cell::get))).await;
        Ok(())
    })
}

/// `c0c80(light)` over the world's stores: the light is evaluated and its
/// active bit and link follow. A light that is not live does nothing.
pub async fn update<'a>(a: &mut Access<'_>, c: &'a Callouts<'a>, light: Handle) {
    let (lights, objects) = tables(a);
    let mut table = std::mem::take(&mut *lock_lights(&lights));
    let mut host = RowHost::new(c, Arc::clone(&lights), Arc::clone(&objects));
    let access = SharedObjectAccess(objects);
    record::update(&mut table, &access, &mut host, light).await;
    host.publish(&mut table);
}
