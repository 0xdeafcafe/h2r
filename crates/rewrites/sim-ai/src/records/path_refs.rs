//! The path references block (`[0x4f93a0]`, stored at `1dfb70`).

guest_layout::record! {
    /// The path references, `0x640` bytes, no salt. Module `path::refs`.
    pub struct PathRefs: 0x640, storage = bytes {
    }
}
