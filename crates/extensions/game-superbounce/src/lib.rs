//! The Superbounce game type and the Pogo Stick in our additions to the game: the mode, its HUD,
//! readout, guide, assist and verifier, the pogo's pose, camera, ride and sound, the practice bot
//! and teabag. It sits above `game-core` and below `game`, which re-exports it.
//!
//! The core's modules answer to `crate::x` here through a private glob, so a Superbounce
//! module names them as it did inside `game`.
#![recursion_limit = "256"]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

use game_core::*;

pub mod player_bot;
pub mod player_goto;
pub mod pogo;
pub mod pogo_agent;
pub mod pogo_camera;
pub mod pogo_mode;
pub mod pogo_pose;
pub mod pogo_pose_glue;
pub mod pogo_ride;
pub mod pogo_skeleton;
pub mod pogo_sound;
pub mod superbounce_assist;
pub mod superbounce_capsule;
pub mod superbounce_charge;
pub mod superbounce_flight;
pub mod superbounce_ghost;
pub mod superbounce_guide;
pub mod superbounce_hud;
pub mod superbounce_mode;
pub mod superbounce_prompts;
pub mod superbounce_readout;
pub mod superbounce_reload;
pub mod superbounce_seams;
pub mod superbounce_second;
pub mod superbounce_targets;
pub mod superbounce_verify;
pub mod superbounce_view;
pub mod superbounce_world;
pub mod teabag;
