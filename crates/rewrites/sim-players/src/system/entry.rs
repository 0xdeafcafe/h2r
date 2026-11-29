//! The tick record's per-player entry (`0x5c` bytes at `R + 0xc + 0x5c * i`)
//! and the three pure leaves of `players_before` that work on it, read from
//! `h2 disasm`: `14d0a0` ([`Entry::applies`]), `14d040` ([`Entry::neutral`])
//! and `14f6f0` ([`apply_flags`]).

use crate::Player;

/// Bytes of one entry.
pub const ENTRY_SIZE: usize = sim_world::ENTRY_BYTES;
/// Entries in the record, one per player slot.
pub const ENTRIES: usize = sim_world::ENTRIES;
/// Where the entries start in the record.
pub const ENTRY_BASE: u32 = 0xc;

/// One entry, as retail lays it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry(pub [u8; ENTRY_SIZE]);

impl Default for Entry {
    fn default() -> Self {
        Entry([0; ENTRY_SIZE])
    }
}

impl Entry {
    /// An entry from its bytes; `None` when `b` is not [`ENTRY_SIZE`] long.
    pub fn from_slice(b: &[u8]) -> Option<Self> {
        Some(Entry(b.try_into().ok()?))
    }

    pub fn u8_at(&self, o: usize) -> u8 {
        self.0[o]
    }
    pub fn u16_at(&self, o: usize) -> u16 {
        u16::from_le_bytes([self.0[o], self.0[o + 1]])
    }
    pub fn u32_at(&self, o: usize) -> u32 {
        u32::from_le_bytes([self.0[o], self.0[o + 1], self.0[o + 2], self.0[o + 3]])
    }
    pub fn f32_at(&self, o: usize) -> f32 {
        f32::from_bits(self.u32_at(o))
    }
    pub fn set_u8(&mut self, o: usize, v: u8) {
        self.0[o] = v;
    }
    pub fn set_u16(&mut self, o: usize, v: u16) {
        self.0[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }
    pub fn set_u32(&mut self, o: usize, v: u32) {
        self.0[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// The requested primary weapon slot, or -1.
    pub fn weapon_slot(&self) -> i8 {
        self.u8_at(0x20) as i8
    }

    pub(super) fn action_kind(&self) -> u16 {
        self.u16_at(0x28)
    }

    pub(super) fn action_parameter(&self) -> u8 {
        self.u8_at(0x2a)
    }

    pub(super) fn action_target(&self) -> u32 {
        self.u32_at(0x2c)
    }

    pub(super) fn action_active(&self) -> bool {
        self.u8_at(0x1c) & 8 != 0
    }

    /// The exponent of the `f32` at `o` is all ones: `and 0x7f800000; cmp
    /// 0x7f800000`.
    fn not_finite(&self, o: usize) -> bool {
        self.u32_at(o) & 0x7f80_0000 == 0x7f80_0000
    }

    /// `14d0a0`: the entry is one the phase may apply. Retail's order: the
    /// floats `+8`, `+4`, `+0x14`, `+0x18` finite, `+0x14` in `[0, max]`,
    /// `+0xc`, `+0x10` finite and in `[min, max]`; the bytes `+0x20`,
    /// `+0x21` -1 or `0..4` and not equal unless -1; the words `+0x22` -1 or
    /// `0..2`, `+0x24` -1 or `0..4`; `+0x1d` no bit but bit 0; then `+0x50`,
    /// `+0x54` in `[0, max]` (`ok`). With both zero and `+0x4c` bit 0 clear
    /// the answer is `ok`; otherwise `ok` and `+0x34` not -1. Last the word
    /// at `+0x28` in `0..9` and, when not 0, `+0x2c` not -1. A comparison
    /// with a NaN fails, as `comiss; jb` does.
    pub fn applies(&self, range_max: f32, range_min: f32) -> bool {
        if [8, 4, 0x14, 0x18].into_iter().any(|o| self.not_finite(o)) {
            return false;
        }
        let in_range = |v: f32, lo: f32| v >= lo && range_max >= v;
        if !in_range(self.f32_at(0x14), 0.0) {
            return false;
        }
        if [0xc, 0x10].into_iter().any(|o| self.not_finite(o)) {
            return false;
        }
        if !in_range(self.f32_at(0xc), range_min) || !in_range(self.f32_at(0x10), range_min) {
            return false;
        }
        let byte_ok = |v: i8| v == -1 || (0..4).contains(&v);
        let (a, b) = (self.u8_at(0x20) as i8, self.u8_at(0x21) as i8);
        if !byte_ok(a) || !byte_ok(b) || (a != -1 && a == b) {
            return false;
        }
        let (w22, w24) = (self.u16_at(0x22) as i16, self.u16_at(0x24) as i16);
        if !(w22 == -1 || (0..2).contains(&w22)) || !(w24 == -1 || (0..4).contains(&w24)) {
            return false;
        }
        if self.u8_at(0x1d) & 0xfe != 0 {
            return false;
        }
        let (x, y) = (self.f32_at(0x50), self.f32_at(0x54));
        let ok = in_range(x, 0.0) && in_range(y, 0.0);
        // `ucomiss v, 0; lahf; test ah, 0x44; jp`: the jump is taken unless
        // `v` is equal to zero (a NaN takes it).
        let idle = x == 0.0 && y == 0.0 && self.u8_at(0x4c) & 1 == 0;
        if !ok || (!idle && self.u32_at(0x34) == u32::MAX) {
            return false;
        }
        let kind = self.u16_at(0x28) as i16;
        if !(0..9).contains(&kind) {
            return false;
        }
        kind == 0 || self.u32_at(0x2c) != u32::MAX
    }

    /// `14d040`: the neutral entry. Zeroes the `0x5c` bytes (`rep stosd`),
    /// then -1 in the words `+0x1e`, `+0x22`, `+0x24`, the bytes `+0x20`,
    /// `+0x21` and the dwords `+0x34`, `+0x38`, `+0x3c`, `+0x2c`, `+0x30`.
    /// It saves and restores `esi` and `edi`, which the phase reloads from
    /// and stores back to `+4` and `+8`: those two words keep their values.
    pub fn neutral(&mut self) {
        let (keep4, keep8) = (self.u32_at(4), self.u32_at(8));
        self.0 = [0; ENTRY_SIZE];
        for o in [0x1e, 0x22, 0x24] {
            self.set_u16(o, 0xffff);
        }
        self.set_u8(0x20, 0xff);
        self.set_u8(0x21, 0xff);
        for o in [0x34, 0x38, 0x3c, 0x2c, 0x30] {
            self.set_u32(o, u32::MAX);
        }
        self.set_u32(4, keep4);
        self.set_u32(8, keep8);
    }
}

fn or8(e: &mut Entry, o: usize, v: u8) {
    e.set_u8(o, e.u8_at(o) | v);
}

fn and8(e: &mut Entry, o: usize, v: u8) {
    e.set_u8(o, e.u8_at(o) & v);
}

/// `14f6f0` (the player, the entry): the entry's buttons and the player's
/// held state. The buttons `[e]` lose the ones held last tick (`~P+0x38`)
/// and `P+0x38` keeps the held ones in `0x16100074`. Then the entry's flag
/// word `+0x1c` against the player's latches `P+0x3c` (bits 0 and 4) and
/// `P+2` (bits 4 and 5), flag by flag as retail branches: `b0` the entry's
/// bit 0, `b4` its bit 4, `l0` and `l4` the latches read at the entry.
pub fn apply_flags(p: &mut Player, e: &mut Entry) {
    let held = e.u32_at(0);
    let last = p.u32_at(0x38);
    e.set_u32(0, !last & held);
    let l0 = p.u8_at(0x3c) & 1 != 0;
    p.set_u32(0x38, held & 0x1610_0074);
    let b0 = e.u8_at(0x1c) & 1 != 0;
    let word = e.u16_at(0x1c);
    let l4 = (p.u8_at(0x3c) >> 4) & 1 != 0;
    let b4 = (word as u8 >> 4) & 1 != 0;
    e.set_u16(0x1c, if b0 && !l0 { word | 4 } else { word & 0xfffb });
    // Bit 3: pressed this tick; latch bit 0 follows the entry's bit 0.
    if !b0 && l0 {
        or8(e, 0x1c, 8);
        p.set_u8(0x3c, p.u8_at(0x3c) & 0xfe);
    } else {
        and8(e, 0x1c, 0xf7);
        if b0 {
            p.set_u8(0x3c, p.u8_at(0x3c) | 1);
        } else {
            p.set_u8(0x3c, p.u8_at(0x3c) & 0xfe);
        }
    }
    // Bit 6: bit 4 newly set; bit 7: bit 4 released; latch bit 4 follows.
    if b4 && !l4 {
        or8(e, 0x1c, 0x40);
    } else {
        and8(e, 0x1c, 0xbf);
    }
    if !b4 && l4 {
        or8(e, 0x1c, 0x80);
        p.set_u16(0x3c, p.u16_at(0x3c) & 0xffef);
    } else {
        and8(e, 0x1c, 0x7f);
        if b4 {
            p.set_u8(0x3c, p.u8_at(0x3c) | 0x10);
        } else {
            p.set_u16(0x3c, p.u16_at(0x3c) & 0xffef);
        }
    }
    if p.u8_at(2) & 0x10 != 0 {
        and8(e, 0x1c, 0xf0);
        if b0 {
            p.set_u8(2, p.u8_at(2) | 0x10);
        } else {
            p.set_u16(2, p.u16_at(2) & 0xffef);
        }
    }
    if p.u8_at(2) & 0x20 != 0 {
        and8(e, 0x1c, 0x0f);
        if b4 {
            p.set_u16(2, p.u16_at(2) | 0x20);
        } else {
            p.set_u8(2, p.u8_at(2) & 0xdf);
        }
    }
}
