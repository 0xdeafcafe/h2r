//! One squad group (`[0x51e9dc]`, stored at `2009bc`).

guest_layout::record! {
    /// One squad group, `0x38` bytes with the salt word. Module `squads`.
    pub struct SquadGroup: 0x38, storage = bytes, salt_bytes = 2 {
    }
}
