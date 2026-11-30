//! One command script (`[0x502408]`, stored at `257d43`).

guest_layout::record! {
    /// One command script, `0xd4` bytes with the salt word. Module `command_scripts`.
    pub struct CommandScript: 0xd4, storage = bytes, salt_bytes = 2 {
        /// `272a00`: nonzero when the script names a style tag.
        style_set @ 0x86: u8,
        /// `272a00`: the style tag's slot (the low word).
        style_tag @ 0x88: u32,
        /// The level the script holds the actor at, plus one (`2662f0`); zero or less for none.
        o84 @ 0x84: i16,
        o46 @ 0x46: u8,
        o48 @ 0x48: i16,
        o4c @ 0x4c: u32,
        o52 @ 0x52: u8,
        o54 @ 0x54: i16,
        o58 @ 0x58: u32,
        oac @ 0xac: u8,
        ob0 @ 0xb0: u32,
        od1 @ 0xd1: u8,
        next @ 0x3c: u32,
        o30 @ 0x30: i16,
        o60 @ 0x60: f32,
    }
}
