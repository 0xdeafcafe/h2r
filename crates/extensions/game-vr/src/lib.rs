//! The headset's side of our additions to the game: the head pose and the eye stream, the
//! hand aim, grip and interact hooks, the reticle's cast and the VR capture. It sits above
//! `game-core` and below `game`, which re-exports it.
//!
//! The core's modules answer to `crate::x` here through a private glob, so a VR module
//! names them as it did inside `game`.
#![recursion_limit = "256"]

use game_core::*;

#[cfg(feature = "gpu")]
pub mod frame_writer;
#[cfg(feature = "gpu")]
pub mod vr_cull_snapshot;
pub mod vr_capture;
pub mod vr_wide;
pub mod vr_rig;
pub mod vr_body;
pub mod menu_panel;
#[cfg(feature = "gpu")]
pub mod vr_grip;
#[cfg(feature = "gpu")]
pub mod vr_fit;
#[cfg(feature = "gpu")]
pub mod vr_tuning;
pub mod head_audio;
pub mod head_eyes;
pub mod stand_in;
pub mod stream_frames;
pub mod stream_perf;
pub mod render_record;
pub mod eye_wire;
pub mod aim_hit;
pub mod pickup_cue;
pub mod grunt_carry_glue;
pub mod middle_finger;
pub mod hand_aim_glue;
pub mod hand_authority;
pub mod hand_interact;
pub mod shield_hand;
pub mod head_look_glue;
pub mod head_pose_adb;
pub mod head_pose_server;
pub mod app_control;
pub mod vr_record;
#[cfg(feature = "gpu")]
mod xr_projection;
pub mod head_testcard;
