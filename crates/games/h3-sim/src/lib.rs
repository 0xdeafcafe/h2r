//! Halo 3 biped movement, shields and damage as a native sim system
//! (docs/rewrites/h3-bipeds.md).
//!
//! | Module | Holds |
//! |---|---|
//! | [`seam`] | [`register`]: the `MovementStep` this crate gives `sim-objects` |
//! | [`lookup`] | the marker lookup at object creation: a definition in Halo 3's format has Halo 3's data |
//! | [`state`] | the per-biped state and its saved layout |
//! | [`store`] | [`H3Store`], the world's `H3` section |
//! | [`biped`] | the step the biped update branches to (the ground and airborne modes run; slices 8 to 10 fill the rest) |
//! | [`ground`] | the ground mode's maths: root motion to velocity, slopes, adhesion, crouch |
//! | [`contact`] | the ground rule over a move's contacts (`0x820e7498`) |
//! | [`damage`] | the shield and body maths: the hit and the recharge, and the damage step registered |
//! | [`air`] | the airborne mode's solve, the jump, the landing classes, gravity, leaving the ground, the dead counters |
//! | [`grenade`] | the four grenade slots (docs/rewrites/h3-weapons.md, slice 6): the cycle, pickup, throw, release, drop and loadout, and the grenade step registered |
//! | [`weapon`] | the weapon system (docs/rewrites/h3-weapons.md): the trigger loop, the charge, the type-7 heat latch, and the weapon step registered |
//!
//! Float rules are `sim-core`'s: `clippy.toml` bans `mul_add`, except in
//! [`ground`], [`air`] and [`damage`], which fuse where Halo 3's code does (decision 4a).
#![deny(clippy::disallowed_methods)]

pub mod air;
pub mod biped;
pub mod contact;
pub mod ground;
pub mod damage;
pub mod grenade;
pub mod lookup;
pub mod seam;
pub mod state;
pub mod store;
pub mod weapon;

#[cfg(test)]
mod air_tests;
#[cfg(test)]
mod collision_tests;
#[cfg(test)]
mod ground_tests;
#[cfg(test)]
mod tests;

pub use seam::register;
pub use sim_objects::steps::Step;
pub use store::H3Store;
