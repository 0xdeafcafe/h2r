//! Availability of the daily announcement and initialization of match FAQs.

/// An empty announcement has no storage status to consult.
pub fn message_of_the_day_ready<E>(
    first_unit: u16,
    storage_flags: impl FnOnce() -> Result<u8, E>,
) -> Result<bool, E> {
    Ok(first_unit != 0 && storage_flags()? & 2 != 0)
}

pub const FAQ_COUNT: u32 = 32;
pub const FAQ_UNITS: u32 = 256;

/// Clear the text without overwriting the header or unused UTF-16 tails.
pub fn clear_match_faq<E>(
    mut set_first_unit: impl FnMut(u32, u16) -> Result<(), E>,
) -> Result<(), E> {
    for index in 0..FAQ_COUNT {
        set_first_unit(index, 0)?;
    }
    Ok(())
}
