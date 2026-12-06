//! One firing-position set (`[0x51eca4]`, stored at `1c78f8`).

guest_layout::record! {
    /// One firing set, `0x484` bytes with the salt word. Module `firing_positions`.
    pub struct FiringSet: 0x484, storage = bytes, salt_bytes = 2 {
    }
}
