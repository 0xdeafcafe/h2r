//! One squad (`[0x51e9d8]`, stored at `20098f`).

guest_layout::record! {
    /// One squad, `0x98` bytes with the salt word. Module `squads`.
    pub struct Squad: 0x98, storage = bytes, salt_bytes = 2 {
        /// A flag byte: `25b120` sets bit 3 when a reference's prop asks (`+0x25`).
        o2 @ 0x2: u8,
        /// `272a00`: the scenario squad's index, -1 for none.
        scenario_squad @ 0x2a: i16,
        /// The team byte `1e0160` and `1e02f0` give a squad that has none from its first actor.
        o76 @ 0x76: u8,
    }
}
