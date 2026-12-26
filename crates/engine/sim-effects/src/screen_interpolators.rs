//! The runtime values behind the scenario's screen effect functions.

/// The state block: one header word, then 16 entries of eight words.
pub const STATE_WORDS: u32 = 1 + 16 * 8;

/// Clear the state block for a new map, one word at a time in ascending
/// order. Before the block is allocated there is nothing to clear.
pub fn reset<E>(
    allocated: bool,
    mut clear_word: impl FnMut(u32) -> Result<(), E>,
) -> Result<(), E> {
    if allocated {
        for word in 0..STATE_WORDS {
            clear_word(word)?;
        }
    }
    Ok(())
}
