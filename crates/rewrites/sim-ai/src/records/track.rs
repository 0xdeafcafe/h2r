//! One track (`[0x502414]`, stored at `25c219`).

guest_layout::record! {
    /// One track, `0x124` bytes with the salt word. Module `perception`.
    pub struct Track: 0x124, storage = bytes, salt_bytes = 2 {
    }
}
