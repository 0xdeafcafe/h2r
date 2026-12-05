//! The filter targets' headers.

use guest_layout::memory::GuestMemory;

/// The level-0 header of one filter target.
pub(crate) fn target_header(mem: &dyn GuestMemory, index: u32) -> Option<u32> {
    let descriptor = engine::shadow_constants::global::TARGETS
        .checked_add(index.checked_mul(engine::shadow_constants::global::TARGET_STRIDE)?)?;
    if mem.u32(descriptor + 0x88).ok()? == 0
        || mem.u8(descriptor + 0x95).ok()? != 0
        || mem.i32(descriptor + 0x78).ok()? <= 0
    {
        return None;
    }
    Some(descriptor + 0x18)
}
