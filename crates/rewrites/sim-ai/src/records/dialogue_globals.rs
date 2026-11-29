//! The dialogue globals block (`[0x4f939c]`, stored at `20b973`).

guest_layout::record! {
    /// The dialogue globals, `0xfb8` bytes, no salt. Module `dialogue`.
    pub struct DialogueGlobals: 0xfb8, storage = bytes {
    }
}
