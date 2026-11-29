//! One actor-to-prop reference (`[0x502418]`, stored at `25c1ec`).

guest_layout::record! {
    /// One prop reference, `0x3c` bytes with the salt word. Module `perception`.
    pub struct PropRef: 0x3c, storage = bytes, salt_bytes = 2 {
    }
}
