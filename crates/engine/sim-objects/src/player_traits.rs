//! A player's traits and the globals' player information, as the engine
//! host reads them for a registered movement step
//! (docs/games/h3/bipeds.md, "The engine host").
//!
//! The traits are Halo 2's own: the game variant's options
//! (`variants::ext::Ext`) that a game with extras already applies to the
//! Halo 2 path. They are not copied: a game registers one [`Source`] that
//! reads them from the running game ([`set_source`]), and the host asks it
//! ([`variant`]). With no source every trait is neutral. The variant's
//! damage, shield and health options scale Halo 2's own shield and body
//! damage for every biped (docs/extensions/game/game-options.md), so no
//! step reads them here.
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

use std::sync::RwLock;

use guest_layout::memory::GuestMemory;

/// A player's traits as factors of the game's (1.0 is neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerTraits {
    /// Movement speed.
    pub speed: f32,
    /// Gravity.
    pub gravity: f32,
}

impl Default for PlayerTraits {
    fn default() -> Self {
        PlayerTraits { speed: 1.0, gravity: 1.0 }
    }
}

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
