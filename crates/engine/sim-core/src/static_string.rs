//! Static strings compare unsigned bytes through the first terminator.

use std::cmp::Ordering;

/// Read only the pairs needed to decide the comparison. The first byte in
/// each pair comes from the argument and the second from the stored string.
pub fn compare<E>(mut pair: impl FnMut(u32) -> Result<(u8, u8), E>) -> Result<Ordering, E> {
    let mut index = 0u32;
    loop {
        let (argument, stored) = pair(index)?;
        let order = argument.cmp(&stored);
        if order != Ordering::Equal || argument == 0 {
            return Ok(order);
        }
        index = index.wrapping_add(1);
    }
}
