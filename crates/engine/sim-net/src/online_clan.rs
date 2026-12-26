//! The online menu's driver clan. The packed record ends in a halfword.

pub const CLAN_WORDS: u32 = 424;

pub trait ClanBuffer {
    type Error;

    fn current_status(&mut self) -> Result<u8, Self::Error>;
    fn begin_copy(&mut self) -> Result<(), Self::Error>;
    fn copy_word(&mut self) -> Result<(), Self::Error>;
    fn copy_tail(&mut self) -> Result<(), Self::Error>;
    fn begin_clear(&mut self);
    fn clear_word(&mut self) -> Result<(), Self::Error>;
    fn clear_tail(&mut self) -> Result<(), Self::Error>;
    fn final_status(&mut self) -> Result<u8, Self::Error>;
}

/// Supply the complete clan record or a blank record if the driver has none.
/// Read the status again after writing, since the output can overlap the menu.
pub fn online_menu_get_clan<B: ClanBuffer>(buffer: &mut B) -> Result<u8, B::Error> {
    if buffer.current_status()? != 0 {
        buffer.begin_copy()?;
        for _ in 0..CLAN_WORDS {
            buffer.copy_word()?;
        }
        buffer.copy_tail()?;
    } else {
        buffer.begin_clear();
        for _ in 0..CLAN_WORDS {
            buffer.clear_word()?;
        }
        buffer.clear_tail()?;
    }
    buffer.final_status()
}
