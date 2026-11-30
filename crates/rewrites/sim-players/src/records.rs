//! The players' typed records (docs/rewrites/sim-world/sim-world.md, "Typed records"):
//! [`Player`], one datum of retail's players array, and [`PlayerGlobals`],
//! the players' globals block. Both keep retail's layout in `bytes` storage,
//! so the phases that still address a field by its datum offset
//! (`system/`) and the guest's scatter and import read the same bytes the
//! accessors decode.

guest_layout::record! {
    /// One player datum, `0x21c` bytes with the salt word (`+0`) left to
    /// the pool: bytes `0..2` are zero here and not saved. The named fields
    /// are the ones the views read (`guest_layout::player`); the rest is
    /// the untyped remainder `sim-bridge/untyped-bytes.toml` bounds, which
    /// the phases still read and write by offset.
    pub struct Player: 0x21c, storage = bytes, salt_bytes = 2 {
        /// Bit 1: the player is leaving and is not listed.
        flags @ 0x02: u16,
        /// The machine id: the console's Ethernet address, or a phantom's.
        machine @ 0x14: [u8; 6],
        /// The local controller index, -1 for a remote player.
        controller @ 0x24: i32,
        /// The local user index, -1 for a remote player.
        local_user @ 0x28: i16,
        /// The unit object the player controls.
        unit @ 0x2c: u32,
        /// The name: 32 UTF-16 code units, NUL-terminated unless full.
        name_units @ 0x44: [u16; 32],
        /// The state byte the HUD reads.
        state @ 0x88: u8,
        /// Team index.
        team @ 0xc0: i8,
        /// Spawn protection ticks left.
        spawn_grace @ 0x194: i16,
        /// Active camouflage ticks left.
        camo_timer @ 0x198: i16,
        /// A second player timer that counts down while the player has a unit.
        secondary_timer @ 0x19a: i16,
        /// Remaining lives when the round limits them.
        lives_left @ 0x1ac: u16,
        /// Primary sort key of the players waiting to respawn.
        respawn_order @ 0x1b4: i32,
    }
}

/// [`Player::flags`] bit 1: leaving, not listed.
pub const LEAVING: u16 = 1 << 1;

impl Player {
    /// The name, up to its NUL (a full buffer is taken whole).
    pub fn name(&self) -> String {
        let units = self.name_units();
        let len = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        String::from_utf16_lossy(&units[..len])
    }

    /// Whether the player is listed in a roster: live and not leaving.
    /// A pool record is live by being in the pool.
    pub fn listed(&self) -> bool {
        self.flags() & LEAVING == 0
    }

    /// The fields of the datum by the datum's own offsets: offset `d` is
    /// byte `d` of the record, whose salt prefix is zero. Every offset the
    /// phases use is at least 2.
    pub fn u8_at(&self, d: usize) -> u8 {
        self.bytes[d]
    }
    pub fn u16_at(&self, d: usize) -> u16 {
        u16::from_le_bytes([self.bytes[d], self.bytes[d + 1]])
    }
    pub fn u32_at(&self, d: usize) -> u32 {
        u32::from_le_bytes([self.bytes[d], self.bytes[d + 1], self.bytes[d + 2], self.bytes[d + 3]])
    }
    pub fn set_u8(&mut self, d: usize, v: u8) {
        self.bytes[d] = v;
    }
    pub fn set_u16(&mut self, d: usize, v: u16) {
        self.bytes[d..d + 2].copy_from_slice(&v.to_le_bytes());
    }
    pub fn set_u32(&mut self, d: usize, v: u32) {
        self.bytes[d..d + 4].copy_from_slice(&v.to_le_bytes());
    }
}

guest_layout::record! {
    /// The players' globals block (`0x130` bytes at `[0x4e8c20]`).
    pub struct PlayerGlobals: 0x130, storage = bytes {
        /// How many local players the game splits the screen for.
        local_player_count @ 0x08: u16,
        /// How many controllers are bound to a player.
        controller_count @ 0x0a: u16,
        /// The player index each of the four local users maps to,
        /// `u32::MAX` for an unmapped user.
        local_users @ 0x0c: [u32; 4],
        /// The player handle each of the four controllers is bound to,
        /// `u32::MAX` for an unbound one.
        controllers @ 0x1c: [u32; 4],
        /// Bit `i`: machine slot `i` of [`Self::machines`] is in the session.
        machine_mask @ 0x2c: u32,
        /// The 16 machine slots' ids, six bytes each.
        machines @ 0x30: [u8; 0x60],
        /// Non-zero: the host's machine id at `+0x91` is set.
        host_set @ 0x90: u8,
        /// The host's machine id.
        host_machine @ 0x91: [u8; 6],
        /// The machine slot of the host, -1 for none.
        host_slot @ 0x98: i32,
    }
}
