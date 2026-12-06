//! The recorded-animation datum (`[0x4f5724]`, stored at `1fb328`; one slot).

guest_layout::record! {
    /// One recorded-animation datum, `0xa0` bytes with the salt word. Module `recorded`.
    pub struct RecordedAnimation: 0xa0, storage = bytes, salt_bytes = 2 {
    }
}
