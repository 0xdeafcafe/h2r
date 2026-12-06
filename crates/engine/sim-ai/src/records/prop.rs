//! One prop (`[0x50241c]`, stored at `25c1b3`): what an actor perceives of an object.

guest_layout::record! {
    /// One prop, `0xc4` bytes with the salt word. Module `perception`.
    pub struct Prop: 0xc4, storage = bytes, salt_bytes = 2 {
        /// The prop's word `+2`, copied to the reference's `+0x18` by `25c230`.
        o2 @ 0x2: i16,
        /// The prop's word `+4`: 1 and 0 matter to `25d610` and `25c230`.
        o4 @ 0x4: i16,
        /// A word `25c230` takes the maximum of.
        oc @ 0xc: i16,
        /// The tick `25d810` gives a prop it made a reference to: a minute's worth on.
        o10 @ 0x10: u32,
        /// The next prop of the clump (`26b230`).
        next @ 0x14: u32,
        /// The first prop reference to the prop (`1c9830`); the rest follow each reference's `next_of_prop`.
        first_ref @ 0x18: u32,
        /// The actor the prop belongs to, none when it has none (`1e1a00` clears it when the actor goes).
        actor @ 0x1c: u32,
        /// The prop's object (`1ca2d0`).
        object @ 0x8: u32,
        /// The team of the prop's object, set by `1c9a00`.
        team @ 0x20: i16,
        /// A byte `25d770` tests.
        o22 @ 0x22: u8,
        /// A byte `265d30` tests: set, the prop scores nothing.
        o26 @ 0x26: u8,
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
        /// A byte `25ac00` clears once the unit has been told (`1fb7e0`, 0xc2).
        o3c @ 0x3c: u8,
        /// A byte `26ba60` tests: set, no clump takes the prop.
        o34 @ 0x34: u8,
        /// A byte `26b7a0` sets once the clump has been told.
        o30 @ 0x30: u8,
        /// A byte `264940` sets once the unit has been told the prop faces it.
        o31 @ 0x31: u8,
        /// A byte `266540` sets once the unit has been told the prop is in the open (`1fb7e0`, 0xb7).
        o35 @ 0x35: u8,
        /// The word of the observation block `+0x3c` (`+0x94`) that holds an object (`26ae30` lets go of it).
        o94 @ 0x94: u32,
        /// Two bytes of the observation block `26ae30` clears with it.
        obd @ 0xbd: u8,
        /// The observation block's byte `26a210` sets from the object's flag bit 8.
        obf @ 0xbf: u8,
        obe @ 0xbe: u8,
    }
}
