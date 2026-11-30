//! One track (`[0x502414]`, stored at `25c219`).

guest_layout::record! {
    /// One track, `0x124` bytes with the salt word. Module `perception`.
    pub struct Track: 0x124, storage = bytes, salt_bytes = 2 {
        /// The object the track follows (`1c9f30` lets go of it when the object is deleted).
        object @ 0x40: u32,
        /// A byte `1c9f30` clears with `object`.
        o69 @ 0x69: u8,
        /// A byte `1c9f30` clears with `object`.
        o6a @ 0x6a: u8,
        /// The tick the track's block (`+0x70`) last saw its object, none when it has not (`1ca2d0`: the block's `+0x10`).
        o80 @ 0x80: u32,
        /// The track block's `+0x28`, cleared when an actor is told of its object (`1e2570`).
        o98 @ 0x98: i16,
        /// The track block's `+0x2a`, set then.
        o9a @ 0x9a: u8,
        /// The track block's `+0x58`: what `1e2570` adds the amount to.
        oc8 @ 0xc8: f32,
        /// A float `1c9c80` raises by 0.2.
        o54 @ 0x54: f32,
        /// A float of the track's block at `+0x70` (its `+0x3c`) that `1c9a00` sets from `265d30`.
        o_ac @ 0xac: f32,
    }
}
