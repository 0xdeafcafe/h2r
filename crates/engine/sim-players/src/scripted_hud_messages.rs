//! Slot occupancy for scripted HUD messages.

pub const LOCAL_USER_COUNT: u32 = 4;
pub const SLOTS_PER_USER: u32 = 4;
pub const USER_SIZE: u32 = 0x4e0;
pub const SLOT_SIZE: u32 = 0x88;
pub const USED_OFFSET: u32 = 0x82;

/// A store that can clear occupancy while retaining the other message fields.
pub trait MessageLists {
    type Error;

    fn begin_list(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn mark_free(&mut self, offset: u32) -> Result<(), Self::Error>;

    fn end_list(&mut self) {}
}

/// Free each user's scripted message slots in storage order.
pub fn clear_scripted_messages<L: MessageLists>(lists: &mut L) -> Result<(), L::Error> {
    for user in 0..LOCAL_USER_COUNT {
        lists.begin_list()?;
        for slot in 0..SLOTS_PER_USER {
            lists.mark_free(user * USER_SIZE + slot * SLOT_SIZE + USED_OFFSET)?;
        }
        lists.end_list();
    }
    Ok(())
}
