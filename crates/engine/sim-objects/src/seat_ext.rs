//! Halo 3 seat flags past Halo 2's range (docs/games/h3/vehicles.md, "Seat
//! flags"). `h3_convert::vehicles::seat_flags` carries bits 19 to 30 in the
//! same flags word of a `vehi` seat (`+0x0` of the `0xb0`-byte seat at
//! `+0x1c8`); Halo 2's code tests none of them. A game's step reads them
//! here, from the word a host's `seat_flags` answers, so the engine names no
//! game.

/// Halo 3 `melee instant killable` (bit 20): a melee blow on the rider kills.
pub const MELEE_INSTANT_KILLABLE: u32 = 1 << 20;
/// Halo 3 `exits to ground` (bit 24): leaving the seat lands the rider on the
/// ground rather than the vehicle's exit marker.
pub const EXITS_TO_GROUND: u32 = 1 << 24;
/// Halo 3 `prevents weapon stowing` (bit 30): the converter also sets Halo 2's
/// `allows weapons` (bit 5) on a passenger seat that has it.
pub const PREVENTS_WEAPON_STOWING: u32 = 1 << 30;

/// Whether a melee blow on the rider of a seat with `flags` kills at once.
pub fn melee_kills(flags: u32) -> bool {
    flags & MELEE_INSTANT_KILLABLE != 0
}

/// Whether a seat with `flags` keeps the rider's weapon in hand.
pub fn keeps_weapon(flags: u32) -> bool {
    flags & PREVENTS_WEAPON_STOWING != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_carried_bits_read_from_the_seat_word() {
        assert!(melee_kills(1 << 20 | 1 << 2));
        assert!(!melee_kills(1 << 19));
        assert!(keeps_weapon(1 << 30));
        assert!(!keeps_weapon(1 << 5));
    }
}
