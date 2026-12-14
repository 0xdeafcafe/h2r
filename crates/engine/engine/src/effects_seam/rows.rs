//! Row 15 as the driver's `World` row (docs/engine/sim-effects/effects-parts.md, "How it
//! works"). The walk is `sim_effects::walk`; each effect goes through the
//! alive test, the cull, and then the delete or the update, in retail's
//! order. The first three are `sim_effects::bodies` kernels over
//! [`Host`]; each guest function they call is a declared callee:
//!
//! | Step | Callees |
//! |---|---|
//! | alive `1794e0` | `bab40`, `3ddd0`; the restart `177260` is `sim_effects::bodies::restart`, the stop `177310` `sim_effects::lifecycle::stop`; the object tests `badc0`, `baf80` and `1794a0`, the colour `bad50` are `sim_effects::tree` over the objects store, the end `177610` is `sim_effects::bodies::retire` |
//! | delete `1774f0` | none: the clear `177460` is `sim_effects::systems::clear`, the release `1771a0` `sim_effects::lifecycle::release`; the unlink `1773a0` is `sim_effects::bodies::unlink` (the free is the pool's) |
//! | update `1792b0` | itself |
//!
//! A callout's seam scatters the effects the row changed before the call
//! (`sim_bridge::world::scatter_dirty`), so the guest sees them as the row
//! left them, and imports what the callee wrote after it.

use ::sim_effects::{bodies, rows as effects, walk};
use sim_world::{Access, StoreId, StoreSet, Tick};

use super::host::Host;
use crate::sim_tick::{Callee, Callouts, RowFuture, WorldRow};

const OBJECTS: StoreId = StoreId::Objects;
const EFFECTS: StoreId = StoreId::Effects;
const RNG: StoreId = StoreId::Rng;
const LIGHTS: StoreId = StoreId::Lights;

const fn callee(entry: u32, name: &'static str, reads: &[StoreId], writes: &[StoreId]) -> Callee {
    Callee { entry, name, reads: StoreSet::of(reads), writes: StoreSet::of(writes) }
}

/// `bab40(object, function, &value)`: writes a value into the effect.
pub const FUNCTION_VALUE: Callee = callee(0x000b_ab40, "function_value", &[OBJECTS, EFFECTS], &[EFFECTS]);
/// `3ddd0(object)`: the object's render-state record (the render-private
/// cache, not a store).
pub const RENDER_STATE: Callee = callee(0x0003_ddd0, "render_state_record", &[OBJECTS], &[]);
/// `3eb20` (`edx` the cluster): whether the cluster is visible. Not a
/// callee of the row: `sim_effects::visibility::cluster_visible` answers
/// it. The entry stays for the guest-entry cull (`sim_bridge::sim_effect_bodies`).
pub const CLUSTER: Callee = callee(0x0003_eb20, "cluster_test", &[OBJECTS, EFFECTS], &[]);
/// `11c080`, `11c050` (`eax` the effect's location): whether it was seen.
/// Not callees of the row: `sim_effects::visibility::cluster_seen`; the
/// entries stay for the guest-entry cull.
pub const SEEN_B: Callee = callee(0x0011_c080, "seen_test_b", &[EFFECTS], &[]);
pub const SEEN_A: Callee = callee(0x0011_c050, "seen_test_a", &[EFFECTS], &[]);
/// `177590` (`esi` the handle): the delete's salt check. Not a callee of the
/// row: `sim_effects::attachment::forget_effect` does it; the entry stays for
/// the guest-entry delete.
pub const SALT_CHECK: Callee = callee(0x0017_7590, "effect_salt_check", &[EFFECTS], &[EFFECTS]);
/// `1792b0(handle, dt)`: the event clock (`engine::sim_effects::events`).
/// It makes parts: damage, objects, sounds, lights, draws. A light part is
/// `LIGHT_CREATE` (`0xc0350`), a new element of the guest's lights array, so
/// the callee writes the lights: the seam reads the array back after it, and
/// the light walk's next scatter keeps the light rather than freeing a slot
/// the sim's table never held.
pub const UPDATE: Callee = callee(0x0017_92b0, "effect_update", &[EFFECTS, OBJECTS], &[EFFECTS, OBJECTS, RNG, LIGHTS]);
/// `16ba40`, the datum free: the pool's `delete`; the lifted callers of
/// the typed delete entry still call it.
pub const FREE: u32 = 0x0016_ba40;

/// Row 15.
pub const EFFECTS_ROW: WorldRow = WorldRow {
    body,
    callees: &[FUNCTION_VALUE, RENDER_STATE, UPDATE],
};

fn body<'a>(a: &'a mut Access<'_>, t: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        // The tick length, read once for the row, as the bits the update
        // takes on the stack.
        let dt = t.dt.to_bits();
        let reuse = sim_players::REUSE_VIEW_INPUTS.load(std::sync::atomic::Ordering::Relaxed);
        let mut published = false;
        let mut at = effects::read(a, walk::first);
        while let Some(handle) = at {
            let mut host = Host::new(&mut *a, c, handle);
            if bodies::alive(&mut host).await {
                // The effect is gone.
            } else if bodies::culled(&mut host).await {
                // Skipped this tick.
            } else if host.retires() {
                bodies::delete(&mut host, handle).await;
            } else {
                // None of this row's callees writes the players or seats.
                // Publish lazily so an entirely culled walk still writes nothing.
                host.update(dt, !reuse || !published).await?;
                published = true;
            }
            // The next live slot is scanned from the pool as the callees
            // left it, as retail scans the bitmap with its header re-read.
            at = effects::read(a, |table| walk::next(table, handle));
        }
        Ok(())
    })
}
