//! One squad (`[0x51e9d8]`, stored at `20098f`).

guest_layout::record! {
    /// One squad, `0x98` bytes with the salt word. Module `squads`.
    pub struct Squad: 0x98, storage = bytes, salt_bytes = 2 {
        /// A flag byte: `25b120` sets bit 3 when a reference's prop asks (`+0x25`); bit 7 asks the
        /// hand-off (`1c7bb0`) to clear it again (`203cc0`) and the sweep list (`1c8700`) to pass the squad over.
        o2 @ 0x2: u8,
        /// How many actors the squad holds (`1c8700`, `1c88c0`).
        o0a @ 0xa: i16,
        /// The object `25f290` reads the squad's anchor from (`+0x80`), none when the squad has none.
        o80 @ 0x80: u32,
        /// The squad's word the hand-off (`1c7bb0`) clears when it asks (`203cc0`).
        o28 @ 0x28: u16,
        /// `272a00`: the scenario squad's index, -1 for none.
        scenario_squad @ 0x2a: i16,
        /// The first actor of the squad, none when it has none; the rest follow the actors' `next_in_squad`.
        first_actor @ 0x68: u32,
        /// The team byte `1e0160` and `1e02f0` give a squad that has none from its first actor.
        o76 @ 0x76: u8,
        /// The key the sweep list (`1c8700`) sorts the squad by, none to pass it over.
        o78 @ 0x78: u32,
        /// The structure bsp the squad was last handed to (`1c7bb0`), -1 when it is not on one.
        o7e @ 0x7e: i16,
        /// Behaviour enable bits before command and character styles (1a7b30).
        behaviours @ 0x84: [u32; 5],
    }
}
