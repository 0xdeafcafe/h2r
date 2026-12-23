//! One vocalisation (`[0x4f9398]`, stored at `20b9a2`).

guest_layout::record! {
    /// One vocalisation, `0x54` bytes with the salt word. Module `dialogue`.
    pub struct Vocalisation: 0x54, storage = bytes, salt_bytes = 2 {
        /// The object that speaks, none when it has none (`210020` compares it with the object it drops).
        speaker @ 0x4: u32,
        /// The game tick the vocalisation is queued for; a list is in order of it (`20f1a0` walks it while the ticks are due).
        scheduled_tick @ 0x14: i32,
        /// The object spoken to (`210020` compares it with the object it drops).
        listener @ 0x28: u32,
        /// A byte `210130` sets to 1 on each vocalisation of a list before `20fe20` walks it.
        o48 @ 0x48: u8,
        /// The next vocalisation of the same list, none at the end (`210020`, `210130`).
        next @ 0x50: u32,
    }
}
