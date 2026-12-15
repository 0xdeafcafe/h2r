//! The overlap history: the last decals placed, one entry each, which
//! setup's gate counts hits in and writes into (`0x17f096..0x17f304`).
//! Retail keeps 24 entries of `0x2c` bytes at `[0x4ea94c]+0x380c`.

/// Bytes of an entry.
pub const ENTRY_SIZE: usize = 0x2c;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OverlapEntry {
    /// `+0`: the decal tag; 0 is an empty entry.
    pub tag: u32,
    /// `+4`: the placement, moved by the object matrix when there is one.
    pub position: [u32; 3],
    /// `+0x10`: the tag's upper radius times its overlap scale.
    pub radius: u32,
    /// `+0x14`: the caller's hit position (`0x510c80`).
    pub hit: [u32; 3],
    /// `+0x20`: the caller's site (`0x46dd4c`).
    pub site: u32,
    /// `+0x24`: the game time the entry stops counting at; 0 never.
    pub expiry: u32,
    /// `+0x28`: the present counter's low word when it was written
    /// (`0x485aa0`); the least is overwritten first.
    pub stamp: u32,
}

impl OverlapEntry {
    pub fn to_guest(&self) -> [u8; ENTRY_SIZE] {
        let words = [
            self.tag,
            self.position[0],
            self.position[1],
            self.position[2],
            self.radius,
            self.hit[0],
            self.hit[1],
            self.hit[2],
            self.site,
            self.expiry,
            self.stamp,
        ];
        let mut b = [0u8; ENTRY_SIZE];
        for (i, w) in words.iter().enumerate() {
            b[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        b
    }

    pub fn from_guest(b: &[u8; ENTRY_SIZE]) -> Self {
        let w = |i: usize| u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
        Self {
            tag: w(0),
            position: [w(1), w(2), w(3)],
            radius: w(4),
            hit: [w(5), w(6), w(7)],
            site: w(8),
            expiry: w(9),
            stamp: w(10),
        }
    }
}
