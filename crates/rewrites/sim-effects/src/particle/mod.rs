//! Particles on Rust-owned data (docs/rewrites/sim-effects/sim-effects.md, "Particle
//! store, update and stepper"; phase 6 of docs/rewrites/sim-rewrite.md).
//!
//! - [`records`]: the particle (`0x40`), emitter (`0x4c`) and system
//!   (`0x54`) layouts.
//! - [`table`]: their pools, the world's `kind::PARTICLES` section, and the
//!   import and scatter that keep the guest's arrays equal while a guest
//!   still reads them.
//! - [`update`]: `PARTICLE_SYSTEM_UPDATE` `0x247140` over the pools.
//! - [`birth`]: the data half of `PARTICLE_BIRTH` `0x247950` and the
//!   birth accumulator.
//! - [`inputs`]: the property evaluator `0x173ba0` and its input function
//!   `0x248df0`.
//! - [`shape`]: the shape stage `0x249170` and the property sampler
//!   `0x246cd0`, over the retail image and tag data.
//! - [`place`]: the placement leaves `0x143070`, `0x142eb0`, `0x142da0`,
//!   `0x1201a0`, `0x2ba3e0` and `0x4efb0`.
//! - [`emitter`]: the emitter step `0x247470` and the birth `0x247950`
//!   with its attachments and event tail, over the typed table.
//! - [`clock`]: the system clock `0x175270`, the location `0x248620` and
//!   `0x248d90`, and the emission fade `0x248970`.
//! - [`colour`]: the system colour `0x175a80` with the unpack `0x131bb0`
//!   and pack `0x131ed0`.
//! - [`owner`]: the effect owner's 16 system pairs `0x178af0`, `0x178b30`
//!   and `0x178b80`.
//! - [`walk`]: the effect's location walk `0x178c80` with the location
//!   filter `0x17ae50` and the surface test, over the system clock.
//! - [`stepper`]: `start`, `tick` and `read`, with no guest running.
//!
//! What the world answers (the systems of a tag, the interface objects, the
//! ground, the birth events) is the stepper's [`stepper::Env`]; an `Env`
//! that cannot answer an effect tag says so by name (`Stepper::gaps`).

pub mod birth;
pub mod clock;
pub mod colour;
pub mod emitter;
pub mod inputs;
pub mod owner;
pub mod place;
pub mod records;
pub mod shape;
pub mod stepper;
pub mod table;
pub mod update;
pub mod walk;

#[cfg(test)]
mod clock_tests;
#[cfg(test)]
mod tests;

pub use records::{Emitter, LocationRecord, Particle, System};
pub use stepper::{Stepper, View};
pub use table::{ParticleStore, ParticleTable};
