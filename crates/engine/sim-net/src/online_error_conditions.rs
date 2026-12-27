//! The error the game shows for an online service's error code.

/// Pairs of a service error and the game's condition for it.
pub const MAPPED_ERRORS: u32 = 40;
/// The condition for an error with no pair.
pub const UNMAPPED_CONDITION: u32 = 0x6f;

pub trait ErrorConditions {
    type Error;
    fn service_error(&mut self, pair: u32) -> Result<u32, Self::Error>;
    fn condition(&mut self, pair: u32) -> Result<u32, Self::Error>;
    fn next_pair(&mut self, pair: u32);
}

/// The condition paired with `error`, from the first pair that has it.
pub fn mapped_condition<T: ErrorConditions>(
    table: &mut T,
    error: u32,
) -> Result<Option<u32>, T::Error> {
    for pair in 0..MAPPED_ERRORS {
        if table.service_error(pair)? == error {
            return table.condition(pair).map(Some);
        }
        table.next_pair(pair);
    }
    Ok(None)
}
