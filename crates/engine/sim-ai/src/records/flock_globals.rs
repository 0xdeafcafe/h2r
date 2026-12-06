//! The flock globals block (`[0x5044d0]`, stored at `1c7934`).

guest_layout::record! {
    /// The flock globals, `0x10` bytes. Module `flocks`.
    pub struct FlockGlobals: 0x10, storage = bytes {
    }
}
