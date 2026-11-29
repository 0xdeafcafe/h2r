//! Particles on Rust-owned data (docs/engine/sim-effects.md, "Particle
//! store, update and stepper"; phase 6 of docs/engine/sim-rewrite.md).
//!
//! - [`records`]: the particle (`0x40`), emitter (`0x4c`) and system
//!   (`0x54`) layouts.
//! - [`table`]: their pools, the world's `kind::PARTICLES` section, and the
//!   import and scatter that keep the guest's arrays equal while a guest
//!   still reads them.
//! - [`update`]: `PARTICLE_SYSTEM_UPDATE` `0x247140` over the pools.
//! - [`birth`]: the data half of `PARTICLE_BIRTH` `0x247950` and the
//!   birth accumulator.
//! - [`shape`]: the shape stage `0x249170` and the property sampler
//!   `0x246cd0`, over the retail image and tag data.
//! - [`stepper`]: `start`, `tick` and `read`, with no guest running.
//!
//! The property evaluator `0x173ba0` with its inputs `0x248df0`, the emitter
//! step `0x247470`'s rate and location work, and the attachment and event
//! tail of `0x247950` are not ported; the stepper asks its [`stepper::Env`]
//! for them, and an `Env` that cannot answer a tag says so by name
//! (`Stepper::gaps`).

pub mod birth;
pub mod records;
pub mod shape;
pub mod stepper;
pub mod table;
pub mod update;

#[cfg(test)]
mod tests;

pub use records::{Emitter, Particle, System};
pub use stepper::{Stepper, View};
pub use table::{ParticleStore, ParticleTable};
