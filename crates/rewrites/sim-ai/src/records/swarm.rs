//! One swarm (`[0x5044c8]`, stored at `28d973`).

guest_layout::record! {
    /// One swarm, `0x34` bytes with the salt word. Module `swarms`.
    pub struct Swarm: 0x34, storage = bytes, salt_bytes = 2 {
        /// The actor that drives the swarm, none when it has none (`28e160`).
        actor @ 0x4: u32,
        /// The count of objects in the swarm (`28e390`).
        objects @ 0x14: i16,
        /// A word `28f700` clears once the swarm has gone two seconds.
        o1c @ 0x1c: i16,
        /// The tick the swarm last moved (`28f700`).
        since @ 0x20: u32,
        /// The swarm's first object handle (`1e13f0`); the next is in that object's block.
        object @ 0x18: u32,
        /// Set when the swarm was spawned from a spawner (`28e200`).
        spawned @ 0x31: u8,
    }
}
