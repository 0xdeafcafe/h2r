//! Typed tag records for the stages that read a tag's fields
//! (docs/engine/sim-tags/tag-store.md): a record decoded once per epoch
//! from the guest's tag index and held by the store the memory gives
//! (`GuestRead::with_tag_store`), else decoded afresh. These live
//! readers are enabled by `simulation-readers`.

#[cfg(feature = "simulation-readers")]
use std::sync::Arc;

use guest_layout::View;
pub use guest_layout::{TagEntry, tags::TAG_ENTRIES_GLOBAL};
#[cfg(feature = "simulation-readers")]
pub use sim_tags::generated::layout::{Bitm, BitmImages, MatgRasterizerData, Vrtx, VrtxPrograms};
#[cfg(feature = "simulation-readers")]
use sim_tags::Record;

#[cfg(feature = "simulation-readers")]
use crate::guest::GuestRead;

/// Follow the unsigned low slot, even for a stale salt. A failed read or
/// address overflow gives `None`. Callers decide how to treat the none
/// datum and a readable null pointer, which yields a view at zero.
pub fn tag_view<V: View>(read: impl Fn(u32) -> Option<u32>, datum: u32) -> Option<V> {
    let tags = read(TAG_ENTRIES_GLOBAL)?;
    let slot = (datum & 0xffff) * TagEntry::SIZE;
    let at = tags.checked_add(slot)?.checked_add(TagEntry::ADDRESS.offset)?;
    read(at).map(V::at)
}

/// `0x00137550` returns the image address, zero for a missing image.
/// The guest reads the slot before testing CX and wraps address arithmetic.
#[cfg(feature = "simulation-readers")]
pub fn bitmap_element(read: &dyn Fn(u32) -> Option<u32>, datum: u32, index: i16) -> Option<u32> {
    use guest_layout::tags::entry_layout;

    let table = read(TAG_ENTRIES_GLOBAL)?;
    let bitmap = Bitm::at(read(entry_layout::data_field(table, datum))?);
    if bitmap.addr == 0 || index < 0 || i32::from(index) >= read(bitmap.addr_of(Bitm::IMAGES_COUNT))? as i32 {
        return Some(0);
    }
    let first = read(bitmap.addr_of(Bitm::IMAGES))?;
    Some(first.wrapping_add(index as u32 * BitmImages::SIZE))
}

/// The `T` record of tag `datum`. `None` when the tag does not resolve, is
/// not of `T`'s group, or does not read.
#[cfg(feature = "simulation-readers")]
pub fn record<T: Record>(mem: &dyn GuestRead, datum: u32) -> Option<Arc<T>> {
    use crate::guest::WordMem;
    use sim_objects::defs::GuestTags;
    use sim_tags::TagStore;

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
