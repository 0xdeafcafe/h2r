//! Theater from recorded state. A film plays from its state track
//! (`film::state`, the `SPEC` blocks) and the sim events in it, never by
//! running the simulation again; replaying the film's inputs is the
//! determinism test, not playback.
//!
//! ```text
//! record (game thread, tick end)            play (no sim)
//! sim-state views ──> capture::Capture       film::file::FilmReader
//!   objects, players, events,  ──> Frame       └─> playback::Track ── a block a seek
//!   effect and sound starts         │                 └─> playback::Playback ── 30 Hz clock
//!                                   v                       ├─> particles (fixed tick, seeded)
//!          film::state::BlockEncoder ─> FilmWriter          ├─> camera::Rig (free, third person)
//!                                                          └─> scene::scene ──> FrameScene
//! ```
//!
//! - [`capture`]: one frame a tick from `sim_state`'s typed views and the
//!   effects and sound tables.
//! - [`locations`]: the effect locations' array `[0x4ea938]`, where an
//!   effect with no object is.
//! - [`playback`]: the track decoded a block at a time, the fixed clock,
//!   and [`playback::Sample`], two frames and the blend between them.
//! - [`particles`]: each effect start's particle systems, stepped at 30 Hz
//!   by `sim_effects::particle::Stepper` from the start's seed, so the same
//!   film shows the same particles at any frame rate.
//! - [`camera`]: the free camera and any player's third person; first
//!   person is [`camera::FirstPersonSource`], a seam the seats port fills.
//! - [`scene`]: the `FrameScene` a sample draws, through
//!   [`scene::Models`] for what each tag draws.

pub mod camera;
pub mod capture;
pub mod locations;
pub mod particles;
pub mod playback;
pub mod scene;

#[cfg(test)]
mod tests;
