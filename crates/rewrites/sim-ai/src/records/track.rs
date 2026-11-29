//! One track (`[0x502414]`, stored at `25c219`).

guest_layout::record! {
    /// One track, `0x124` bytes with the salt word. Module `perception`.
    pub struct Track: 0x124, storage = bytes, salt_bytes = 2 {
        /// The tick the track's block (`+0x70`) last saw its object, none when it has not (`1ca2d0`: the block's `+0x10`).
        o80 @ 0x80: u32,
        /// A float `1c9c80` raises by 0.2.
        o54 @ 0x54: f32,
        /// A float of the track's block at `+0x70` (its `+0x3c`) that `1c9a00` sets from `265d30`.
        o_ac @ 0xac: f32,
    }
}
