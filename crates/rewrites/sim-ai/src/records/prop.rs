//! One prop (`[0x50241c]`, stored at `25c1b3`): what an actor perceives of an object.

guest_layout::record! {
    /// One prop, `0xc4` bytes with the salt word. Module `perception`.
    pub struct Prop: 0xc4, storage = bytes, salt_bytes = 2 {
    }
}
