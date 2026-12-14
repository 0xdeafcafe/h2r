//! Optional per-task area lists on a scenario order. The two words occupy
//! padding in the 0x7c-byte order. Ordinary orders leave both words zero.

/// Offset of the marker and the flags for the lists present.
pub const DESCRIPTOR: usize = 0x22;
/// Offset of the first alternate's absolute index in the same order block.
pub const FIRST: usize = 0x2a;
pub const MARKER: u16 = 0x5a00;
pub const SEARCH: u16 = 1;
pub const GUARD: u16 = 2;
pub const PURSUIT: u16 = 4;

/// Alternates are consecutive in ascending flag order, skipping absent
/// tasks. Reject the entire extension if any referenced row is out of range.
pub fn alternate(descriptor: u16, first: u16, task: u16, base: u16, count: u32) -> Option<u16> {
    const MASK: u16 = SEARCH | GUARD | PURSUIT;
    let flags = descriptor & MASK;
    if descriptor & !MASK != MARKER
        || !task.is_power_of_two()
        || flags & task == 0
        || first <= base
        || u32::from(first) + flags.count_ones() > count.min(0x8000)
    {
        return None;
    }
    Some(first + (flags & (task - 1)).count_ones() as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_order_area_lists_are_dense_and_bounded() {
        let bits = MARKER | SEARCH | PURSUIT;
        assert_eq!(alternate(bits, 5, SEARCH, 1, 7), Some(5));
        assert_eq!(alternate(bits, 5, GUARD, 1, 7), None);
        assert_eq!(alternate(bits, 5, PURSUIT, 1, 7), Some(6));
        assert_eq!(alternate(bits, 5, SEARCH, 1, 6), None);
        assert_eq!(alternate(bits, 5, SEARCH, 5, 7), None);
        assert_eq!(alternate(bits, 0x7fff, SEARCH, 1, 0x8001), None);
        assert_eq!(alternate(bits, 5, SEARCH | PURSUIT, 1, 7), None);
        assert_eq!(alternate(bits | 8, 5, SEARCH, 1, 7), None);
        assert_eq!(alternate(SEARCH, 5, SEARCH, 1, 7), None);
        assert_eq!(alternate(0, 0, SEARCH, 1, 7), None);
    }
}
