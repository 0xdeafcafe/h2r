//! Guest entry registration for the typed type update `108c60`
//! (`engine::tick_phases::object_walks::type_update_entry`). The walks
//! themselves are the tick's object rows (`engine::tick_phases::object_walks::rows`),
//! which the driver runs as Rust; no guest code calls their entries, so no
//! hook answers them. The walks' ABI entries stay as the lifted
//! differential's drivers (`tests`).

use guest_layout::entry::EntryFuture;
use guest_layout::points;
use hooks::Builder;

pub use engine::tick_phases::object_walks::type_update_entry;
#[cfg(test)]
use engine::tick_phases::object_walks::{finalize_entry, post_entry, pre_entry};

/// The label of the entry.
pub const LABEL: &str = "object walks: typed";

/// The points whose lifted bodies this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::OBJECT_TYPE_UPDATE];

/// This module's row in the typed entry registry (`crate::typed_entries`).
/// The type update calls only the type slots, indirect through the
/// descriptors.
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::OBJECT_TYPE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(type_update_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
