//! One swarm (`[0x5044c8]`, stored at `28d973`).

guest_layout::record! {
    /// One swarm, `0x34` bytes with the salt word. Module `swarms`.
    pub struct Swarm: 0x34, storage = bytes, salt_bytes = 2 {
        /// The swarm's first object handle (`1e13f0`).
        object @ 0x18: u32,
    }
}
