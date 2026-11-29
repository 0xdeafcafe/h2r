//! One command script (`[0x502408]`, stored at `257d43`).

guest_layout::record! {
    /// One command script, `0xd4` bytes with the salt word. Module `command_scripts`.
    pub struct CommandScript: 0xd4, storage = bytes, salt_bytes = 2 {
    }
}
