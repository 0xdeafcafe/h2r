//! A player's traits and the globals' player information, as the engine
//! host reads them for a registered movement or damage step
//! (docs/games/h3/bipeds.md, "The engine host").
//!
//! The traits are Halo 2's own: the game variant's options
//! (`variants::ext::Ext`: gravity, damage dealt, shield strength, health and
//! speed, each a percent) that a game with extras already applies to the
//! Halo 2 path. They are not copied: a game registers one [`Source`] that
//! reads them from the running game ([`set_source`]), and the host asks it
//! ([`variant`]). With no source every trait is neutral.
//!
//! Gravity and speed are already in the numbers the host reads: the
//! variant scales the world's gravity constant (`BipedHost::step_gravity`)
//! and each player's movement multiplier (Halo 2's player record `+0x19c`).
//! A source leaves them at 1 so that neither is applied twice; the host
//! fills `speed` from the record.
//!
//! | Trait | Where a registered step reads it |
//! |---|---|
//! | `speed` | the player's movement multiplier, as `Motion::full_speed` |
//! | `gravity` | `Motion::player_gravity`, the player's gravity scale (1 from a source: the world's gravity carries the variant's) |
//! | `damage`, `health` | the damage resistance trait: `health / damage` ([`PlayerTraits::scales`]) |
//! | `shield` | the shield vitality trait, the shield's ceiling |

use std::sync::RwLock;

use guest_layout::memory::GuestMemory;

use crate::damage_steps::Scales;

/// A player's traits as factors of the game's (1.0 is neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerTraits {
    /// Movement speed.
    pub speed: f32,
    /// Gravity.
    pub gravity: f32,
    /// Damage dealt.
    pub damage: f32,
    /// Shield strength.
    pub shield: f32,
    /// Health.
    pub health: f32,
    /// Shield recharge rate (Halo 3's trait; Halo 2's game variant has no
    /// such option, so no source sets it and it stays 1).
    pub recharge_rate: f32,
}

impl Default for PlayerTraits {
    fn default() -> Self {
        PlayerTraits { speed: 1.0, gravity: 1.0, damage: 1.0, shield: 1.0, health: 1.0, recharge_rate: 1.0 }
    }
}

impl PlayerTraits {
    /// The scales a hit on, or a recharge of, a player with these traits
    /// reads: the damage resistance trait is the health over the damage
    /// dealt (a hit is divided by it) and the shield vitality trait is the
    /// shield strength, each absent (`None`) at 1. The difficulty scales
    /// are [`DIFFICULTY`].
    pub fn scales(&self) -> Scales {
        let resistance = self.health / self.damage;
        Scales {
            resistance: (resistance.is_finite() && resistance != 1.0).then_some(resistance),
            shield_cap: (self.shield.is_finite() && self.shield != 1.0).then_some(self.shield),
            recharge_rate: (self.recharge_rate.is_finite() && self.recharge_rate != 1.0).then_some(self.recharge_rate),
            shield: DIFFICULTY,
            body: DIFFICULTY,
            recharge: DIFFICULTY,
            ..Scales::default()
        }
    }
}

/// The difficulty scale of a match: multiplayer plays on normal, whose
/// scales are all 1.
pub const DIFFICULTY: f32 = 1.0;

/// The globals' player information a movement step reads: the numbers
/// `h3_map::biped::Globals::player_information` holds, as the converted
/// `matg` carries them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerInfo {
    /// `run_forward`: the speed a stick held forward walks at when no
    /// animation drives the biped (world units a second).
    pub run_forward: f32,
    /// `airborne_acceleration`: `Motion::air_acceleration`.
    pub airborne_acceleration: f32,
    /// `stun_movement_penalty`: `Motion::stun_penalty`.
    pub stun_movement_penalty: f32,
    /// `stun_jumping_penalty`: `Motion::jump_penalty`.
    pub stun_jumping_penalty: f32,
    /// `player_control`'s `full_speed_multiplier` (Halo 2's block of the
    /// same name; retail 1): `Motion::full_speed_multiplier`.
    pub full_speed_multiplier: f32,
}

/// Reads the traits of the running game.
pub type Source = fn(&dyn GuestMemory) -> PlayerTraits;

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

/// Registers the game's source of the traits (once, at startup).
pub fn set_source(source: Source) {
    *SOURCE.write().unwrap_or_else(|e| e.into_inner()) = Some(source);
}

/// The running game's traits through the registered source; neutral with none.
pub fn variant(m: &dyn GuestMemory) -> PlayerTraits {
    let source = *SOURCE.read().unwrap_or_else(|e| e.into_inner());
    source.map_or_else(PlayerTraits::default, |s| s(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_traits_scale_nothing() {
        let s = PlayerTraits::default().scales();
        assert_eq!((s.resistance, s.shield_cap), (None, None));
        assert_eq!((s.shield, s.body, s.recharge), (1.0, 1.0, 1.0));
    }

    #[test]
    fn a_recharge_rate_trait_reaches_the_scales_and_neutral_does_not() {
        let t = PlayerTraits { recharge_rate: 2.0, ..PlayerTraits::default() };
        assert_eq!(t.scales().recharge_rate, Some(2.0));
        assert_eq!(PlayerTraits::default().scales().recharge_rate, None);
        assert_eq!(PlayerTraits { recharge_rate: f32::NAN, ..PlayerTraits::default() }.scales().recharge_rate, None);
    }

    #[test]
    fn health_over_damage_is_the_resistance_and_the_shield_is_its_ceiling() {
        let t = PlayerTraits { health: 2.0, damage: 0.5, shield: 1.5, ..PlayerTraits::default() };
        let s = t.scales();
        assert_eq!(s.resistance, Some(4.0));
        assert_eq!(s.shield_cap, Some(1.5));
        let broken = PlayerTraits { damage: 0.0, ..PlayerTraits::default() };
        assert_eq!(broken.scales().resistance, None, "a zero is no trait");
    }
}
