//! Strings kept in a buffer of fixed size.

/// The longest string a buffer of `capacity` bytes holds beside its
/// terminator.
pub const fn longest(capacity: u32) -> u32 {
    capacity - 1
}

/// The characters before the terminator, at most [`longest`].
pub fn length<E>(capacity: u32, mut character: impl FnMut(u32) -> Result<u8, E>) -> Result<u32, E> {
    for index in 0..longest(capacity) {
        if character(index)? == 0 {
            return Ok(index);
        }
    }
    Ok(longest(capacity))
}
