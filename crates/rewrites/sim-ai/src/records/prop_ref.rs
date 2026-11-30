//! One actor-to-prop reference (`[0x502418]`, stored at `25c1ec`).

guest_layout::record! {
    /// One prop reference, `0x3c` bytes with the salt word. Module `perception`.
    pub struct PropRef: 0x3c, storage = bytes, salt_bytes = 2 {
        /// The actor that holds the reference (`1ca2d0`).
        actor @ 0x4: u32,
        /// The prop the reference is to (`1c9a00`).
        prop @ 0x8: u32,
        /// A float the reference's owner clears when it lets go (`25c820`).
        o10 @ 0x10: f32,
        /// A word `25c230` sets to the larger of the prop's `+0xc` and the given level.
        o1a @ 0x1a: i16,
        /// A word `25cca0` tests for 3.
        o1c @ 0x1c: i16,
        /// The object of the prop (`1c9a00`).
        object @ 0x20: u32,
        /// The track the reference holds, none when it has none (`1e1a00`).
        track @ 0x14: u32,
        /// The next prop reference of the same actor (`1e1a00`).
        next @ 0x2c: u32,
        /// The next prop reference to the same prop (`1c9830`), none at the end.
        next_of_prop @ 0x34: u32,
        /// The one before it in the prop's list (`269250`), none at the head.
        prev_of_prop @ 0x38: u32,
        /// The perception kind: an index into the static table at `0x470f18` (`1e2570`).
        o18 @ 0x18: i16,
        /// A kind of the reference (`295bd0`: 1 and 2 count the same).
        o24 @ 0x24: i16,
        /// A byte `264330` tests: above zero, a reference past state 2 takes the observation.
        o26 @ 0x26: u8,
        /// A byte `264940` compares with 3.
        o27 @ 0x27: u8,
        /// A time the reference has run (`295bd0`).
        o28 @ 0x28: f32,
        /// A word `26a8d0` clears.
        o0c @ 0xc: i16,
        /// The previous prop reference of the same actor (`26abd0`), none at the head.
        prev @ 0x30: u32,
        /// The previous prop reference to the same prop (`26ac60`), none at the head.
        prev_of_prop @ 0x38: u32,
    }
}
