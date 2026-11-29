//! One clump (`[0x502420]`, stored at `1c788a`): `edx = 0x50` the element size, `ebx = 0x14` the slot count at `1c786a`.
//! (The plan page lists the two the other way round.)

guest_layout::record! {
    /// One clump, `0x50` bytes with the salt word. Module `clumps`.
    pub struct Clump: 0x50, storage = bytes, salt_bytes = 2 {
        /// Actors counted on the clump: `1e2a90` adds one a tick.
        actors @ 0x3e: i16,
        /// A count `1c95d0` compares with 3.
        o26 @ 0x26: i16,
    }
}
