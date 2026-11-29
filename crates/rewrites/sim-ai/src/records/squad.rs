//! One squad (`[0x51e9d8]`, stored at `20098f`).

guest_layout::record! {
    /// One squad, `0x98` bytes with the salt word. Module `squads`.
    pub struct Squad: 0x98, storage = bytes, salt_bytes = 2 {
    }
}
