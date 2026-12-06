//! The sight cache (`[0x557c6c]`, built at `1dfb76` with 256 entries).

guest_layout::record! {
    /// The sight cache. The size `0x400` is the buffer size that call passes; lane 2 fixes the entry size. Module `targeting`.
    pub struct SightCache: 0x400, storage = bytes {
        /// The hash function the cache is keyed by, set by `1c7f80` (`25dd20`).
        hash @ 0x2c: u32,
        /// The key compare function, set by `1c7f80` (`25dd30`).
        compare @ 0x30: u32,
    }
}
