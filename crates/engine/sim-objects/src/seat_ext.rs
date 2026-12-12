//! Halo 3 seat flags past Halo 2's range (docs/games/h3/vehicles.md, "Rules
//! and limits"). `h3_convert::vehicles::seat_flags` carries bits 19 to 30 in the
//! same flags word of a `vehi` seat (`+0x0` of the `0xb0`-byte seat at
//! `+0x1c8`); Halo 2's own code tests none of them. A game's step reads them
//! here, from the word a host's `seat_flags` answers, so the engine names no
//! game.
//!
//! | Bit | Flag | Read by |
//! |---|---|---|
//! | 20 | melee instant killable | [`melee_kills`]: the melee hook (`sim_bridge::sim_melee`) |
//! | 22 | allows exit and detach | [`allows_detach`]: the turret detach trigger (`unit_update::detach`) |
//! | 23 | blocks headshots | [`blocks_headshots`]: the damage section pass (`damage::apply`) |
//! | 27 | disallow AI shooting | [`disallows_ai_shooting`]: the weapon's trigger input (`weapon::triggers`) |
//! | 30 | prevents weapon stowing | [`keeps_weapon`]: the converter sets Halo 2's `allows weapons` |
//!
//! Bits 21 (leader preference), 24 (exits to ground), 25, 26, 28 and 29 are
//! carried and read by nothing: the code that would read them is Halo 2's
//! guest code (docs/games/h3/vehicles.md, "Rules and limits").

/// Halo 3 `melee instant killable` (bit 20): a melee blow on the rider kills.
pub const MELEE_INSTANT_KILLABLE: u32 = 1 << 20;
/// Halo 3 `leader preference` (bit 21): the AI's seat choice. Not read.
pub const LEADER_PREFERENCE: u32 = 1 << 21;
/// Halo 3 `allows exit and detach` (bit 22): the rider may tear a turret off
/// its mount.
pub const ALLOWS_EXIT_AND_DETACH: u32 = 1 << 22;
/// Halo 3 `blocks headshots` (bit 23): a headshot on the rider deals body
/// damage.
pub const BLOCKS_HEADSHOTS: u32 = 1 << 23;
/// Halo 3 `exits to ground` (bit 24): leaving the seat lands the rider on the
/// ground rather than the vehicle's exit marker. Not read.
pub const EXITS_TO_GROUND: u32 = 1 << 24;
/// Halo 3 `disallow AI shooting` (bit 27): an AI in the seat does not fire.
pub const DISALLOW_AI_SHOOTING: u32 = 1 << 27;
/// Halo 3 `prevents weapon stowing` (bit 30): the converter also sets Halo 2's
/// `allows weapons` (bit 5) on a passenger seat that has it.
pub const PREVENTS_WEAPON_STOWING: u32 = 1 << 30;

/// Halo 2's seat flags `driver` (bit 2) and `gunner` (bit 3): the seats whose
/// rider controls the vehicle's own weapons.
const DRIVER_OR_GUNNER: u32 = 1 << 2 | 1 << 3;

/// Whether a melee blow on the rider of a seat with `flags` kills at once.
pub fn melee_kills(flags: u32) -> bool {
    flags & MELEE_INSTANT_KILLABLE != 0
}

/// Whether a seat with `flags` keeps the rider's weapon in hand.
pub fn keeps_weapon(flags: u32) -> bool {
    flags & PREVENTS_WEAPON_STOWING != 0
}

/// Whether the rider of a seat with `flags` may detach a turret.
pub fn allows_detach(flags: u32) -> bool {
    flags & ALLOWS_EXIT_AND_DETACH != 0
}

/// Whether a headshot on the rider of a seat with `flags` is body damage.
pub fn blocks_headshots(flags: u32) -> bool {
    flags & BLOCKS_HEADSHOTS != 0
}

/// Whether an AI in a seat with `flags` holds its fire.
pub fn disallows_ai_shooting(flags: u32) -> bool {
    flags & DISALLOW_AI_SHOOTING != 0
}

/// Whether an AI in a seat with `flags` holds the fire of the vehicle's own
/// weapons: the seat disallows AI shooting and is a driver's or a gunner's
/// (a passenger's rider holds only its own weapon).
pub fn disallows_vehicle_fire(flags: u32) -> bool {
    disallows_ai_shooting(flags) && flags & DRIVER_OR_GUNNER != 0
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
        assert!(allows_detach(1 << 22));
        assert!(!allows_detach(1 << 21 | 1 << 23));
        assert!(blocks_headshots(1 << 23));
        assert!(!blocks_headshots(1 << 22 | 1 << 24));
        assert!(disallows_ai_shooting(1 << 27));
        assert!(!disallows_ai_shooting(1 << 26 | 1 << 28));
    }

    #[test]
    fn only_a_drivers_or_gunners_seat_holds_the_vehicles_fire() {
        assert!(disallows_vehicle_fire(1 << 27 | 1 << 3));
        assert!(disallows_vehicle_fire(1 << 27 | 1 << 2));
        assert!(!disallows_vehicle_fire(1 << 27), "a passenger");
        assert!(!disallows_vehicle_fire(1 << 3), "a gunner that may shoot");
    }
}
