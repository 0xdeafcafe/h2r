//! Setting a local session user's player identifier.

/// Dwords in a player identifier.
pub const IDENTIFIER_WORDS: u32 = 3;

pub trait IdentifierCopy {
    type Error;
    fn copy_identifier_word(&mut self, word: u32) -> Result<(), Self::Error>;
}

pub fn set_identifier<S: IdentifierCopy>(user: &mut S) -> Result<(), S::Error> {
    for word in 0..IDENTIFIER_WORDS {
        user.copy_identifier_word(word)?;
    }
    Ok(())
}
