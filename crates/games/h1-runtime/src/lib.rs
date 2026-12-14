//! Halo 1 in the game, for converted Halo 1 maps (docs/games/h1/README.md):
//! the command atoms, conversations, flags, glow, lightning, particle
//! physics, recordings, squads, sound promotion, HUD text, the script
//! builtins, the cinematic screen effect, projectile velocity curves and the
//! scope zoom. Boot and the browser pass [`Halo1`] to the shared hook plan
//! through [`game_core::GameFeatures`].
//!
//! The core's and the render crate's modules answer to `crate::x` here
//! through private globs, so a Halo 1 module names them as it did inside
//! `game`.
#![recursion_limit = "256"]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

use game_core::*;
use game_render::*;
// Named outright (the glob above also carries it) so the AI control's and the
// conversations' `crate::coop_players::...` paths do not rest on the glob alone.
use game_core::coop_players;

pub mod h1_projectiles;
pub mod h1_scope_zoom;
pub mod h1_recordings;
pub mod h1_passengers;
pub mod h1_script_builtins;
pub mod h1_conversation;
pub mod h1_particle_physics;
pub mod h1_flag;
pub mod h1_glow;
pub mod h1_lightning;
pub mod h1_sound_promotion;
pub mod h1_squad_storage;
mod h1_registration;
pub use h1_registration::{GUEST_CALL_LISTS, Halo1};
pub mod h1_ai_control;
pub mod h1_coop_roster;
pub mod h1_command_atoms;
pub mod h1_hud_text;
pub mod h1_cinematics;
