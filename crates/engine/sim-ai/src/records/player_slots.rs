//! The per-player AI slots (`[0x4f55cc]`, stored at `1c77f9`).
//!
//! The guest's block holds two slots, the count retail's player functions repeat. The store holds
//! `Limits::player_slots` (one a player of the players array in the game): slots 0 and 1 are this
//! block, the rest are the store's own (`Ai::more_player_slots`), read and written through
//! `Ai::player_slot` and `Ai::set_player_slot`, and mirrored to their home in guest memory
//! (`guest::home_slot_at`) for the lifted callers of `1c8180`.

use guest_layout::RecordImage;

/// Slots in the guest's block (`1c77f9` makes `0x38` bytes; `1c80f0`, `1c8150`, `1c8180` count two).
pub const SLOTS: usize = 2;

guest_layout::record! {
    /// One slot, `0x1c` bytes: what the AI keeps of a player (`1c81c0`).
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

impl PlayerSlot {
    /// A slot as the allocator's init (`1c7fa0`) leaves one: no player, nothing near, the rest zero.
    pub fn empty() -> Self {
        let mut s = Self::default();
        s.set_player(u32::MAX);
        s.set_near_object(u32::MAX);
        s
    }
}

guest_layout::record! {
    /// The guest's per-player AI slots, `0x38` bytes, no salt: [`SLOTS`] of [`PlayerSlot`]. Module `notices`.
    pub struct PlayerSlots: 0x38, storage = bytes {
    }
}

impl PlayerSlots {
    /// Slot `i` of the guest's two, copied out.
    pub fn slot(&self, i: usize) -> PlayerSlot {
        let at = i * PlayerSlot::SIZE;
        PlayerSlot::from_retail(&self.bytes[at..at + PlayerSlot::SIZE])
    }

    /// Writes slot `i` of the guest's two back.
    pub fn set_slot(&mut self, i: usize, s: &PlayerSlot) {
        let at = i * PlayerSlot::SIZE;
        self.bytes[at..at + PlayerSlot::SIZE].copy_from_slice(&s.bytes);
    }
}
