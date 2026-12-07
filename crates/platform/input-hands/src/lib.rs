//! The headset's hands (`docs/platform/input/input.md`, "Headset
//! controllers"; `docs/extensions/game/vr-head-look.md`), apart from the
//! `input` crate so a change to the VR feel rebuilds this crate and its users,
//! not every crate that reads a gamepad.
//!
//! * [`hands`]: both controllers' grip and aim poses, latched from the headset.
//! * [`gestures`]: the melee and reload motions read off those poses.
//! * [`hand_aim`], [`hand_limits`], [`hand_snap`], [`hand_rest`], [`gun_aim`]:
//!   where the hands aim, how far they may go from the head, the soft snap,
//!   hands at rest and the held gun's muzzle. The numbers are `vr_tuning`'s.
//! * [`hand_admit`], [`hand_command`]: the inputs the sim admits each tick and
//!   the commands made from them.
//! * [`headset`]: the Touch controllers as a host pad (an `input::HostBackend`).

pub mod gestures;
pub mod grip_role;
pub mod gun_aim;
pub mod hand_admit;
pub mod hand_aim;
pub mod hand_command;
pub mod hand_limits;
pub mod hand_rest;
pub mod hand_snap;
pub mod hands;
pub mod headset;
