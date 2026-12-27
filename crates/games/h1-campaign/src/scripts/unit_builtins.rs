//! Retail equivalents for Halo 1's unit, object and miscellaneous builtins.
//! Slot evidence is in docs/games/h1-runtime/script-builtins.md.

use crate::scripts::identified::id;

/// Additional retail descriptors identified by reading their evaluators.
pub(crate) use hs::identified::UNIT_BUILTINS as RETAIL_BUILTINS;

/// The host-answered slots `boot` installs, kept in `h1-contract`.
pub use h1_contract::unit_builtins::{RUNTIME_SLOTS, RuntimeBuiltin, RuntimeSlot};

pub(crate) fn name_runtime_slots(
    builtins: &mut std::collections::HashMap<String, crate::scripts::translate::H2Builtin>,
    catalog: &hs::Catalog,
) {
    for slot in RUNTIME_SLOTS {
        let Ok(f) = catalog.function(slot.index) else {
            continue;
        };
        if f.evaluate() == slot.evaluate && f.flags() & 2 == 0 {
            crate::scripts::identified::name_one(
                builtins,
                catalog,
                &id(slot.name, slot.index, slot.returns, slot.parameters),
            );
        }
    }
}
