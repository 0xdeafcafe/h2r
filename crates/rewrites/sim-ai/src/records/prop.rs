//! One prop (`[0x50241c]`, stored at `25c1b3`): what an actor perceives of an object.

guest_layout::record! {
    /// One prop, `0xc4` bytes with the salt word. Module `perception`.
    pub struct Prop: 0xc4, storage = bytes, salt_bytes = 2 {
        /// The actor the prop belongs to, none when it has none (`1e1a00` clears it when the actor goes).
        actor @ 0x1c: u32,
        /// The prop's object (`1ca2d0`).
        object @ 0x8: u32,
        /// The team of the prop's object, set by `1c9a00`.
        team @ 0x20: i16,
        /// Whether the actor's team is hostile to it (`1df560`), set by `1c9a00`.
        o23 @ 0x23: u8,
        /// The other relation (`1df5d0`), set by `1c9a00`.
        o24 @ 0x24: u8,
        /// A byte `1ca2d0` requires set beside `o23`.
        o25 @ 0x25: u8,
        /// A float `1c9c80` adds the amount to.
        o28 @ 0x28: f32,
        /// A float the damage notice adds to (`1c95d0`).
        o2c @ 0x2c: f32,
    }
}
