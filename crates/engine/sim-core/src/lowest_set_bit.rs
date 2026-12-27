//! The first member of a bitmap word.

/// The position of the lowest set bit, or `None` for an empty word.
pub fn lowest_set_index(members: u32) -> Option<u32> {
    (members != 0).then(|| members.trailing_zeros())
}
