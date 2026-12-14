//! One joint-behaviour record (`[0x502424]`, stored at `1c78c3`): `edx = 0xbc` the element size, `ebx = 0x14` the slot count at `1c78a3`.
//! (The plan page lists the two the other way round.)

guest_layout::record! {
    /// One joint record, `0xbc` bytes with the salt word. Module `behaviour::joint`.
    pub struct Joint: 0xbc, storage = bytes, salt_bytes = 2 {
        /// References shared by the participating actors' behaviour layers.
        o80 @ 0x80: u32,
        o84 @ 0x84: u32,
        o88 @ 0x88: u32,
        /// 1b68f0 clears the second reference at state 1.
        o94 @ 0x94: i16,
    }
}
