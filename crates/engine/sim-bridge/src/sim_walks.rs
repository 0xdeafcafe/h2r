//! Guest entry registration for the typed object walks and type update.
//! The tick invokes the same walk kernels through
//! `engine::tick_phases::object_walks`.

use guest_layout::entry::EntryFuture;
use guest_layout::points;
use hooks::Builder;

pub use engine::tick_phases::object_walks::{GUEST_CALLS, finalize_entry, post_entry, pre_entry, type_update_entry};

/// The label of the entries.
pub const LABEL: &str = "object walks: typed";

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 4] = [
    &points::OBJECTS_PRE_PHYSICS,
    &points::OBJECTS_POST_PHYSICS,
    &points::OBJECTS_FINALIZE,
    &points::OBJECT_TYPE_UPDATE,
];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::OBJECTS_PRE_PHYSICS, LABEL, |cx| -> EntryFuture { Box::pin(pre_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECTS_POST_PHYSICS, LABEL, |cx| -> EntryFuture { Box::pin(post_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECTS_FINALIZE, LABEL, |cx| -> EntryFuture { Box::pin(finalize_entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_TYPE_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(type_update_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
