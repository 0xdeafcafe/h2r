//! The per-player AI slots (`[0x4f55cc]`, stored at `1c77f9`).

guest_layout::record! {
    /// The per-player AI slots, `0x38` bytes, no salt. Module `notices`.
    pub struct PlayerSlots: 0x38, storage = bytes {
    }
}
