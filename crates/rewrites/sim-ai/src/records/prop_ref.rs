//! One actor-to-prop reference (`[0x502418]`, stored at `25c1ec`).

guest_layout::record! {
    /// One prop reference, `0x3c` bytes with the salt word. Module `perception`.
    pub struct PropRef: 0x3c, storage = bytes, salt_bytes = 2 {
        /// A kind of the reference (`295bd0`: 1 and 2 count the same).
        o24 @ 0x24: i16,
        /// A time the reference has run (`295bd0`).
        o28 @ 0x28: f32,
    }
}
