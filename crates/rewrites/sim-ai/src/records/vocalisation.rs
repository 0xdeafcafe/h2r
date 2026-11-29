//! One vocalisation (`[0x4f9398]`, stored at `20b9a2`).

guest_layout::record! {
    /// One vocalisation, `0x54` bytes with the salt word. Module `dialogue`.
    pub struct Vocalisation: 0x54, storage = bytes, salt_bytes = 2 {
    }
}
