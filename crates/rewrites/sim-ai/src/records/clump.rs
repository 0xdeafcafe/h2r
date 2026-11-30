//! One clump (`[0x502420]`, stored at `1c788a`): `edx = 0x50` the element size, `ebx = 0x14` the slot count at `1c786a`.
//! (The plan page lists the two the other way round.)

guest_layout::record! {
    /// One clump, `0x50` bytes with the salt word. Module `clumps`.
    pub struct Clump: 0x50, storage = bytes, salt_bytes = 2 {
        /// The clump's team word (`1c9830` compares it with a pair of teams).
        team @ 0x12: i16,
        /// The first prop of the clump, none when it has none (`26b230`).
        first_prop @ 0x14: u32,
        /// Actors counted on the clump: `1e2a90` adds one a tick.
        actors @ 0x3e: i16,
        /// The first actor of the clump, none when it has none (`1c89b0`); the rest follow the
        /// actors' `next_in_clump`.
        first_actor @ 0x18: u32,
        /// A signed count the density test `26bc60` sums over the clumps of a side.
        o10 @ 0x10: i16,
        /// The tick the clump's age (`26b660`) counts from.
        o28 @ 0x28: u32,
        /// The tick `26b770` last stamped.
        o40 @ 0x40: u32,
        /// A count `1c95d0` compares with 3.
        /// Set while the clump is in use (`268510`).
        active @ 0x1c: u8,
        /// Ticks of age `268510` counts, from the oldest.
        o1e @ 0x1e: i16,
        o26 @ 0x26: i16,
        o30 @ 0x30: u8,
        /// The tick `26b7a0` last stamped.
        o34 @ 0x34: u32,
        /// The clump's position (`269e60` measures the distance from it): `+4`, `+8`, `+0xc`.
        o4 @ 0x4: f32,
        o8 @ 0x8: f32,
        oc @ 0xc: f32,
        /// Actors counted on the clump (`26b290` divides the class tallies by it).
        o10 @ 0x10: i16,
        /// The tick a clump went idle at (`26a4f0` ages it).
        o20 @ 0x20: u32,
        /// How many props the clump may hold (`26a4f0` raises it when it takes one from a victim).
        o24 @ 0x24: i16,
        /// The tick the state `+0x26` last changed (`26b290`).
        o28 @ 0x28: u32,
        /// The clump's radius scale (`269e60` divides the distance by it).
        o2c @ 0x2c: f32,
    }
}
