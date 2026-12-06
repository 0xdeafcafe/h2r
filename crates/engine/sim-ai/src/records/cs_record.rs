//! One command-script record (`[0x502404]`, stored at `257d70`).

guest_layout::record! {
    /// One command-script record, `0x8c` bytes with the salt word. Module `command_scripts`.
    pub struct CsRecord: 0x8c, storage = bytes, salt_bytes = 2 {
    }
}
