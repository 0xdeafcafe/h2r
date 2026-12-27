//! Eviction of a vertex shader from the page pool's block directory.

use guest_layout::handle::DatumHandle;

/// The directory stores four words per block. The first survives eviction.
pub struct Eviction {
    pub offset: u32,
    pub invalid: u32,
    pub fields: [u32; 3],
}

/// Slot selection ignores the allocation salt. Invalidate the last word
/// first, then the two middle words, in the order observers see them.
pub fn release(block: DatumHandle) -> Eviction {
    Eviction {
        offset: u32::from(block.index()) * 16,
        invalid: u32::MAX,
        fields: [12, 4, 8],
    }
}
