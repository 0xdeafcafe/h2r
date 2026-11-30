//! The per-player AI slots (`[0x4f55cc]`, stored at `1c77f9`).

use guest_layout::RecordImage;

/// Slots in the block: one per local player (`1c81c0` counts two).
pub const SLOTS: usize = 2;

guest_layout::record! {
    /// One slot, `0x1c` bytes: what the AI keeps of a local player (`1c81c0`).
    pub struct PlayerSlot: 0x1c, storage = bytes {
        /// The player handle, -1 for none.
        player @ 0x0: u32,
        /// The object the player was last noticed near, -1 for none.
        near_object @ 0x4: u32,
        /// Word cleared with `near_object`.
        near_word @ 0x8: i16,
        /// Ticks left before `near_object` is dropped.
        near_timer @ 0xa: i16,
        /// A tick `26ba60` ages against the tick rate: a slot noticed within a second keeps a clump from taking a prop.
        o0c @ 0xc: u32,
        /// The tick the player was last noticed (`1c9c80`).
        noticed_at @ 0x10: u32,
        /// A value `0xbaf40` derives from the noticed unit (`1c9c80`).
        noticed_value @ 0x14: u32,
        /// The vehicle seat state noticed last (`1c81c0`, signed byte).
        seat_state @ 0x18: i8,
        /// The flipped-vehicle notice's result (`20ba60` with `0x57`).
        flipped_notice @ 0x19: u8,
    }
}

guest_layout::record! {
    /// The per-player AI slots, `0x38` bytes, no salt: [`SLOTS`] of [`PlayerSlot`]. Module `notices`.
    pub struct PlayerSlots: 0x38, storage = bytes {
    }
}

impl PlayerSlots {
    /// Slot `i`, copied out.
    pub fn slot(&self, i: usize) -> PlayerSlot {
        let at = i * PlayerSlot::SIZE;
        PlayerSlot::from_retail(&self.bytes[at..at + PlayerSlot::SIZE])
    }

    /// Writes slot `i` back.
    pub fn set_slot(&mut self, i: usize, s: &PlayerSlot) {
        let at = i * PlayerSlot::SIZE;
        self.bytes[at..at + PlayerSlot::SIZE].copy_from_slice(&s.bytes);
    }
}
