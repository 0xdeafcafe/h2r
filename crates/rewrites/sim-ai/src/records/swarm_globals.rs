//! The swarm globals block (`[0x5044cc]`, stored at `1c7851`).

guest_layout::record! {
    /// The swarm globals, `0x20` bytes. Module `swarms`.
    pub struct SwarmGlobals: 0x20, storage = bytes {
    }
}
