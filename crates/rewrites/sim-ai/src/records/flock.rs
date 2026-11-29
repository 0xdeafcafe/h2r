//! One flock (`[0x51ecb4]`, stored at `1c7982`).

guest_layout::record! {
    /// One flock, `0x28` bytes with the salt word. Module `flocks`.
    pub struct Flock: 0x28, storage = bytes, salt_bytes = 2 {
    }
}
