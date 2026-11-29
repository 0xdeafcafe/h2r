//! One track (`[0x502414]`, stored at `25c219`).

guest_layout::record! {
    /// One track, `0x124` bytes with the salt word. Module `perception`.
    pub struct Track: 0x124, storage = bytes, salt_bytes = 2 {
        /// A float of the track's block at `+0x70` (its `+0x3c`) that `1c9a00` sets from `265d30`.
        o_ac @ 0xac: f32,
    }
}
