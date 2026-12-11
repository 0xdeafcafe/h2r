//! Typed tag records for the stages that read a tag's fields
//! (docs/engine/sim-tags/tag-store.md): a record decoded once per epoch
//! from the guest's tag index and held by the store the memory gives
//! ([`GuestRead::with_tag_store`]), else decoded afresh.

use std::sync::Arc;

use sim_objects::defs::GuestTags;
use sim_tags::{Record, TagStore};

use crate::guest::{GuestRead, WordMem};

/// The `T` record of tag `datum`. `None` when the tag does not resolve, is
/// not of `T`'s group, or does not read.
pub fn record<T: Record>(mem: &dyn GuestRead, datum: u32) -> Option<Arc<T>> {
    let src = WordMem(mem);
    let mut out = None;
    let mut read = |store: &mut TagStore| {
        out = store.get::<T>(&GuestTags(&src), &sim_core::epoch::SIM, datum).ok().flatten();
    };
    if mem.with_tag_store(&mut read) {
        return out;
    }
    TagStore::new().get::<T>(&GuestTags(&src), &sim_core::epoch::SIM, datum).ok().flatten()
}
