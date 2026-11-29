//! One swarm spawner (`[0x5044c4]`, stored at `28d9a2`): five in one block, no salt.

guest_layout::record! {
    /// One swarm spawner, `0x50` bytes. Module `swarms`.
    pub struct SwarmSpawner: 0x50, storage = bytes {
    }
}
