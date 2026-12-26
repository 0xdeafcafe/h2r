//! The command-script engine's reset command: it blanks the block of controls
//! an actor obeys while a script drives it (`258cc0`).

/// The words of an actor's scripted control block.
pub const CONTROL_WORDS: u32 = 9;

/// One actor's scripted control block.
pub trait IndividualControl {
    type Error;

    fn clear_word(&mut self, index: u32) -> Result<(), Self::Error>;
    /// Clears the halfword that opens the second word.
    fn clear_selector(&mut self) -> Result<(), Self::Error>;
}

/// Blanks the block and answers 0, as every command that ends nothing does.
/// The selector is stored once more after the block, as retail does.
pub fn reset_individual_control<C: IndividualControl>(control: &mut C) -> Result<i16, C::Error> {
    for index in 0..CONTROL_WORDS {
        control.clear_word(index)?;
    }
    control.clear_selector()?;
    Ok(0)
}
