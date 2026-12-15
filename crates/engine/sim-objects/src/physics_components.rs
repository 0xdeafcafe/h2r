//! The physics component array's setup `1cec30`
//! (docs/engine/sim-havok/havok-runtime.md, "The component pool"):
//!
//! ```text
//! a = [[0x468758]](bytes)       system allocator, vtable slot 0 (0x11ca20), thiscall
//! if a: 0x16b5f0(a, "havok components", [0x468758]; ecx 4, edx 0xa0, ebx 0x200)
//!       a+0x2a |= 4             the contiguous flag
//! [0x51e9b8] = a
//! ```
//!
//! [`initialize`] is that sequence over a [`PoolHost`] at a
//! [`PhysicsLimits`] count: the allocator stays a guest call, `0x16b5f0` is
//! [`DatumArray::initialize_contiguous`]. The allocator is a
//! `VirtualAlloc` of the bytes asked (`0x3312cc`, `MEM_COMMIT |
//! MEM_TOP_DOWN`), not the game-state arena, so a larger count asks it for
//! more bytes and nothing else moves. The teardown (`0x1c2600`) clears the
//! header and frees the block through the allocator the header names,
//! whatever its size.

use std::sync::atomic::{AtomicU64, Ordering};

use guest_layout::datum::{DatumArray, flags, layout};

use crate::limits::PhysicsLimits;
use crate::pool_setup::{self, PoolHost};

/// The global holding the array's address.
pub const ARRAY: u32 = 0x0051_e9b8;
/// The system allocator object; its vtable (`0x453308`) slot 0 allocates.
pub const ALLOCATOR: u32 = 0x0046_8758;
/// Retail's allocator slot: `(bytes)`, `ecx` the allocator, `ret 4`.
pub const ALLOCATE: u32 = 0x0011_ca20;
/// The array's name, `"havok components"`.
pub const NAME: u32 = 0x0045_5abc;
/// Bytes per component.
pub const SIZE: u32 = 0xa0;
/// The data's alignment: `1 << 4` bytes (`mov ecx, 4` at `0x1cec51`).
pub const ALIGNMENT_BITS: u8 = 4;

/// The guest functions [`initialize`] calls.
pub const GUEST_CALLS: &[u32] = &[ALLOCATE];

/// The bytes asked of the allocator for `count` components: the header,
/// the alignment slack, the elements and the bitmap. `0x1409b` at retail's
/// count (`push 0x1409b` at `0x1cec3a`).
pub const fn bytes(count: u32) -> u32 {
    pool_setup::bytes(count, SIZE) + (1 << ALIGNMENT_BITS) - 1
}

/// Raised setups the allocator refused, so made at retail's count: each
/// is one `gap` line (logged once per count) and one count here.
pub static REFUSED: AtomicU64 = AtomicU64::new(0);

/// `1cec30` at `limits`: the block from the allocator, the array laid out
/// in it, its contiguous flag set and [`ARRAY`] stored. The array's
/// address, or 0 when the allocator answered 0 (the global is then 0, as
/// retail leaves it). A count over retail's that the allocator refuses
/// (`0x11ca20` answers 0 when `VirtualAlloc` fails) is a gap, logged once
/// and counted in [`REFUSED`], and the allocator is asked again for
/// retail's count.
pub async fn initialize<H: PoolHost + Send>(h: &mut H, limits: PhysicsLimits) -> Result<u32, H::Error> {
    let mut count = limits.components;
    let allocator = h.mem(|m| m.u32(ALLOCATOR))?;
    let mut at = h.alloc(allocator, bytes(count)).await?;
    let retail = PhysicsLimits::RETAIL.components;
    if at == 0 && count > retail {
        logging::warn_once!(
            target: "gap",
            "physics components: the allocator refused {:#x} bytes for {} components; the array stays at retail's {}",
            bytes(count),
            count,
            retail
        );
        REFUSED.fetch_add(1, Ordering::Relaxed);
        count = retail;
        at = h.alloc(allocator, bytes(count)).await?;
    }
    h.mem(|m| {
        if at != 0 {
            let a = DatumArray::at(at);
            a.initialize_contiguous(m, NAME, count as i32, SIZE as i32, ALIGNMENT_BITS, allocator)?;
            let f = m.u8(at.wrapping_add(layout::FLAGS))?;
            m.set_u8(at.wrapping_add(layout::FLAGS), f | flags::CONTIGUOUS)?;
        }
        m.set_u32(ARRAY, at)
    })?;
    Ok(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_what_retail_pushes() {
        assert_eq!(bytes(PhysicsLimits::RETAIL.components), 0x1409b);
        assert_eq!(bytes(0x800), 0x4c + 0xf + 0x800 * 0xa0 + 0x100);
    }
}
