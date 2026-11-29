//! Row 15 as the driver's `World` row (docs/engine/effects-parts.md, "How it
//! works"). The walk is `sim_effects::walk`; each effect goes through the
//! alive test, the cull, and then the delete or the update, in retail's
//! order. The first three are `sim_effects::bodies` kernels over
//! [`Host`]; each guest function they call is a declared callee:
//!
//! | Step | Callees |
//! |---|---|
//! | alive `1794e0` | `badc0`, `baf80`, `1794a0`, `bab40`, `bad50`, `177260`, `177310`, `177610`, `3ddd0` |

//! | delete `1774f0` | `1771a0`, `1773a0`, `177460` (the free is the pool's) |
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

const fn callee(entry: u32, name: &'static str, reads: &[StoreId], writes: &[StoreId]) -> Callee {
    Callee { entry, name, reads: StoreSet::of(reads), writes: StoreSet::of(writes) }
}

/// `badc0(-1)` (`eax` the object): whether the object is there.
pub const OBJECT_TEST: Callee = callee(0x000b_adc0, "object_test", &[OBJECTS], &[]);
/// `baf80` (`ecx` the object): its handle.
pub const OBJECT_DATUM: Callee = callee(0x000b_af80, "object_datum", &[OBJECTS], &[]);
/// `1794a0(object)`: whether the object has function values.
pub const ACTIVE: Callee = callee(0x0017_94a0, "effect_active", &[OBJECTS], &[]);
/// `bab40(object, function, &value)`: writes a value into the effect.
pub const FUNCTION_VALUE: Callee = callee(0x000b_ab40, "function_value", &[OBJECTS, EFFECTS], &[EFFECTS]);
/// `bad50` (`eax` the object, `edi` the function, `esi` the colour): writes
/// the effect's colour.
pub const CHANGE_COLOUR: Callee = callee(0x000b_ad50, "change_colour", &[OBJECTS, EFFECTS], &[EFFECTS]);
/// `177260(0)`: restarts the effect (its events draw).
pub const RESTART: Callee = callee(0x0017_7260, "effect_restart", &[OBJECTS, EFFECTS], &[EFFECTS, OBJECTS, RNG]);
/// `177310(handle)`: stops the effect.
pub const STOP: Callee = callee(0x0017_7310, "effect_stop", &[EFFECTS], &[EFFECTS]);
/// `177610` (`eax` the handle): ends the effect.
pub const RETIRE: Callee = callee(0x0017_7610, "effect_retire", &[EFFECTS, OBJECTS], &[EFFECTS, OBJECTS]);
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
/// `1771a0(datum)`: releases the effect's resources.
pub const RELEASE: Callee = callee(0x0017_71a0, "effect_release", &[EFFECTS, OBJECTS], &[EFFECTS, OBJECTS]);
/// `1773a0` (`eax` the handle): unlinks the effect from its owners.
pub const UNLINK: Callee = callee(0x0017_73a0, "effect_unlink", &[EFFECTS], &[EFFECTS, OBJECTS]);
/// `177460(datum)`: clears the effect's links.
pub const CLEAR: Callee = callee(0x0017_7460, "effect_clear", &[EFFECTS], &[EFFECTS]);
/// `1792b0(handle, dt)`: the event clock (`engine::sim_effects::events`).
/// It makes parts: damage, objects, sounds, lights, draws.
pub const UPDATE: Callee = callee(0x0017_92b0, "effect_update", &[EFFECTS, OBJECTS], &[EFFECTS, OBJECTS, RNG]);
/// `16ba40`, the datum free: the pool's `delete`; the lifted callers of
/// the typed delete entry still call it.
pub const FREE: u32 = 0x0016_ba40;

/// Row 15.
pub const EFFECTS_ROW: WorldRow = WorldRow {
    body,
    callees: &[
        OBJECT_TEST,
        OBJECT_DATUM,
        ACTIVE,
        FUNCTION_VALUE,
        CHANGE_COLOUR,
        RESTART,
        STOP,
        RETIRE,
        RENDER_STATE,
        RELEASE,
        UNLINK,
        CLEAR,
        UPDATE,
    ],
};

fn body<'a>(a: &'a mut Access<'_>, t: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        // The tick length, read once for the row, as the bits the update
        // takes on the stack.
        let dt = t.dt.to_bits();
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
                host.update(dt).await?;
            }
            // The next live slot is scanned from the pool as the callees
            // left it, as retail scans the bitmap with its header re-read.
            at = effects::read(a, |table| walk::next(table, handle));
        }
        Ok(())
    })
}
