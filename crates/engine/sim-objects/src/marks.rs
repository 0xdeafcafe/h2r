//! The object visit marks (docs/engine/sim-objects/object-update.md,
//! "Visit marks").
//!
//! A walk that must reach each object once bumps a generation and stamps
//! each object it reaches with it: one `u32` per object slot, indexed by
//! the handle's low 16 bits, with an in-use byte set while it walks.
//! Retail keeps the 2,048 marks at a fixed address that ends at the
//! objects array's global, so a slot at 2,048 or above would overwrite
//! `[0x4e0300]` and the structure globals after it. [`Marks`] names where
//! the marks are and how many slots they cover; every Rust reader takes
//! the address of a slot's mark from it ([`Marks::at`]), never from a
//! number of its own.
//!
//! [`Marks::RETAIL`] is retail's storage; no lifted code reads or writes
//! the marks (the last readers are typed kernels in
//! [`crate::mark_walks`]). A larger pool ([`crate::limits::ObjectLimits`]) needs
//! its marks elsewhere: [`crate::object_storage::initialize`] allocates
//! them from the game-state block and its entry calls [`install`]; the in-use byte and the generation stay at retail's
//! addresses. [`current`] is what the entries pass to the kernels.

use crate::limits::{LIMITS, ObjectLimits};
use guest_layout::points;
use std::sync::atomic::{AtomicU64, Ordering};

/// Where the marks are and how many slots they cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Marks {
    /// The in-use byte (`u8`).
    pub active: u32,
    /// The generation (`u32`).
    pub generation: u32,
    /// Slot 0's mark; slot `n`'s is `base + 4 * n`.
    pub base: u32,
    /// Slots with a mark.
    pub slots: u32,
}

/// Retail's fixed words: the in-use byte, the generation, the 2,048
/// marks and the objects array's global after them, through the
/// structure globals at `0x4e033c`. A relocated array may not touch them.
const RETAIL_WORDS: (u32, u32) = (points::OBJECT_MARKS_ACTIVE.base, 0x004e_0340);

impl Marks {
    /// Retail's marks: `0x4de300`, 2,048 slots, the in-use byte at
    /// `0x4de2f8` and the generation at `0x4de2fc`.
    pub const RETAIL: Self = Self {
        active: points::OBJECT_MARKS_ACTIVE.base,
        generation: points::OBJECT_MARKS_GENERATION.base,
        base: points::OBJECT_MARKS.base,
        slots: ObjectLimits::RETAIL.slots,
    };

    /// Marks for `limits.slots` objects with the array at `base`; the
    /// in-use byte and the generation are retail's.
    pub const fn sized(base: u32, limits: &ObjectLimits) -> Self {
        Self { base, slots: limits.slots, ..Self::RETAIL }
    }

    /// The address of the mark of `handle`'s slot (its low 16 bits), or
    /// `None` past [`Self::slots`]. Retail does no bound check; within
    /// the pool the address is retail's `base + 4 * slot`.
    pub const fn at(&self, handle: u32) -> Option<u32> {
        let slot = handle & 0xffff;
        if slot < self.slots { Some(self.base.wrapping_add(4 * slot)) } else { None }
    }

    /// The array's size in bytes.
    pub const fn bytes(&self) -> u32 {
        4 * self.slots
    }

    /// The first byte past the array.
    pub const fn end(&self) -> u32 {
        self.base.wrapping_add(self.bytes())
    }

    /// The memory the marks occupy, as `(address, bytes)`: the in-use
    /// byte and the generation, then the array. Retail's two spans are
    /// contiguous.
    pub const fn spans(&self) -> [(u32, u32); 2] {
        [(self.active, 8), (self.base, self.bytes())]
    }

    /// Whether the array is retail's.
    pub const fn is_retail_storage(&self) -> bool {
        self.base == Self::RETAIL.base
    }
}

/// Why [`install`] refused a placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// More slots than a handle's signed 16-bit index reaches (`0x7fff`).
    TooManySlots(u32),
    /// More than 2,048 slots in retail's array, which ends at `[0x4e0300]`.
    RetailArrayTooSmall(u32),
    /// The array is not word aligned, or wraps the address space.
    Misplaced(u32),
    /// The array overlaps retail's fixed words (`0x4de2f8..0x4e0340`).
    OverlapsRetailWords(u32),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Refusal::TooManySlots(n) => write!(f, "object marks: {n} slots, past a handle's 0x7fff"),
            Refusal::RetailArrayTooSmall(n) => write!(f, "object marks: {n} slots do not fit retail's 2048 at 0x4de300"),
            Refusal::Misplaced(base) => write!(f, "object marks: an array at {base:#x} is unaligned or wraps"),
            Refusal::OverlapsRetailWords(base) => write!(f, "object marks: an array at {base:#x} overlaps 0x4de2f8..0x4e0340"),
        }
    }
}

impl std::error::Error for Refusal {}

/// Whether `m` is a placement the walks can use.
pub fn check(m: &Marks) -> Result<(), Refusal> {
    if m.slots > 0x7fff {
        return Err(Refusal::TooManySlots(m.slots));
    }
    if m.is_retail_storage() {
        return if m.slots <= Marks::RETAIL.slots { Ok(()) } else { Err(Refusal::RetailArrayTooSmall(m.slots)) };
    }
    if m.base % 4 != 0 || m.base.checked_add(m.bytes()).is_none() {
        return Err(Refusal::Misplaced(m.base));
    }
    let (lo, hi) = RETAIL_WORDS;
    if m.base < hi && m.end() > lo {
        return Err(Refusal::OverlapsRetailWords(m.base));
    }
    Ok(())
}

const fn pack(m: &Marks) -> u64 {
    ((m.base as u64) << 32) | m.slots as u64
}

/// The installed array, `base << 32 | slots`.
static CURRENT: AtomicU64 = AtomicU64::new(pack(&Marks::sized(Marks::RETAIL.base, &LIMITS)));

/// The marks the entries hand the kernels: retail's until [`install`].
pub fn current() -> Marks {
    let v = CURRENT.load(Ordering::Acquire);
    Marks { base: (v >> 32) as u32, slots: v as u32, ..Marks::RETAIL }
}

/// Makes `m` the marks every walk uses from its next entry on, when
/// [`check`] passes. The caller has allocated and cleared the array; the
/// in-use byte and the generation stay at retail's addresses.
pub fn install(m: Marks) -> Result<(), Refusal> {
    check(&m)?;
    CURRENT.store(pack(&m), Ordering::Release);
    Ok(())
}

/// Back to retail's marks.
pub fn reset() {
    CURRENT.store(pack(&Marks::RETAIL), Ordering::Release);
}

/// The mark of `handle` when [`Marks::at`] has one; past the array, a gap
/// (logged once) and `None`, which a walk treats as already marked: the
/// object is skipped, nothing is written past the array.
pub fn at_or_gap(m: &Marks, handle: u32, walk: &'static str) -> Option<u32> {
    let at = m.at(handle);
    if at.is_none() {
        logging::gap!((), "object marks: {walk} reached a slot past the {} marks at {:#x}", m.slots, m.base);
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retail_is_the_array_before_the_objects_global() {
        let r = Marks::RETAIL;
        assert_eq!((r.active, r.generation, r.base, r.slots), (0x004d_e2f8, 0x004d_e2fc, 0x004d_e300, 0x800));
        assert_eq!(r.end(), points::OBJECTS.base);
        assert_eq!(r.at(0xe200_0005), Some(0x004d_e314));
        assert_eq!(r.at(0x0000_07ff), Some(0x004e_02fc));
        assert_eq!(r.at(0x0000_0800), None);
        assert_eq!(r.spans(), [(0x004d_e2f8, 8), (0x004d_e300, 0x2000)]);
        assert_eq!(current(), Marks::RETAIL);
        assert_eq!(check(&r), Ok(()));
    }

    #[test]
    fn a_raised_pool_needs_its_own_array() {
        let raised = ObjectLimits::scaled(0x1000, 0x20_0000);
        let in_place = Marks::sized(Marks::RETAIL.base, &raised);
        assert_eq!(check(&in_place), Err(Refusal::RetailArrayTooSmall(0x1000)));
        let moved = Marks::sized(0x0080_0000, &raised);
        assert_eq!(check(&moved), Ok(()));
        assert_eq!(moved.at(0x0800), Some(0x0080_2000));
        assert_eq!(moved.at(0x0fff), Some(0x0080_3ffc));
        assert_eq!(moved.at(0x1000), None);
        assert_eq!((moved.active, moved.generation), (Marks::RETAIL.active, Marks::RETAIL.generation));
        assert_eq!(check(&Marks::sized(0x004d_c000, &raised)), Err(Refusal::OverlapsRetailWords(0x004d_c000)));
        assert_eq!(check(&Marks::sized(0x004e_0300, &raised)), Err(Refusal::OverlapsRetailWords(0x004e_0300)));
        assert_eq!(check(&Marks::sized(0x0080_0002, &raised)), Err(Refusal::Misplaced(0x0080_0002)));
        assert_eq!(check(&Marks::sized(0xffff_f000, &raised)), Err(Refusal::Misplaced(0xffff_f000)));
        assert_eq!(check(&Marks::sized(0x0080_0000, &ObjectLimits::scaled(0x8000, 0))), Err(Refusal::TooManySlots(0x8000)));
    }
}
