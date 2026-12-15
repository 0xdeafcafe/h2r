//! One swarm spawner (`[0x5044c4]`, stored at `28d9a2`): `Limits::swarm_spawners` in one block (retail five), no salt.

guest_layout::record! {
    /// One swarm spawner, `0x50` bytes. Module `swarms`.
    pub struct SwarmSpawner: 0x50, storage = bytes {
        /// A handle `28d930` sets to none.
        first @ 0x0: u32,
        /// A count `28d930` clears.
        count @ 0x4c: u16,
        /// The swarm the spawner made (`28e200` clears it when the swarm goes).
        swarm @ 0x48: u32,
    }
}
