//! Halo 1 in our additions to the game: the converted maps' command atoms, conversations,
//! flags, glow, lightning, particle physics, recordings, squads, sound promotion and HUD
//! text, and the script builtins. It sits above `game-core` and `game-render` (the builtins
//! call `h1_cinematics`) and below `game`, which re-exports it.
//!
//! The core's and the render crate's modules answer to `crate::x` here through private globs, so a Halo 1 module
//! names them as it did inside `game`.
#![recursion_limit = "256"]

use game_core::*;
use game_render::*;

pub mod h1_recordings;
pub mod h1_script_builtins;
pub mod h1_conversation;
pub mod h1_particle_physics;
pub mod h1_flag;
pub mod h1_glow;
pub mod h1_lightning;
pub mod h1_sound_promotion;
pub mod h1_squad_storage;
pub mod hs_runtime;
pub mod h1_ai_control;
pub mod h1_command_atoms;
pub mod h1_hud_text;
