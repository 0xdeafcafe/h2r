//! One flock (`[0x51ecb4]`, stored at `1c7982`).

guest_layout::record! {
    /// One flock, `0x28` bytes with the salt word. Module `flocks`.
    pub struct Flock: 0x28, storage = bytes, salt_bytes = 2 {
        /// The scenario flock definition it was made from, none (-1) before it has one (`293b30`).
        definition @ 0x2: i16,
        /// The first object of the flock; the rest follow each object's swarm block (`293b30`).
        first_object @ 0x4: u32,
        /// How many objects the flock holds (`293b30`).
        count @ 0x8: i16,
        /// Ticks until the flock spawns its next object (`293b30`).
        spawn_timer @ 0xa: i16,
        /// Cleared when the flock's definition belongs to another bsp than the loaded one (`293b30`).
        o0c @ 0xc: u8,
        /// Set while the flock spawns (`293b30`).
        spawning @ 0xe: u8,
        /// Positive while the flock may spawn (`293b30`).
        o10 @ 0x10: i16,
    }
}
