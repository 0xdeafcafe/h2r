//! Halo 3 biped movement, shields and damage as a native sim system
//! (docs/games/h3/bipeds.md).
//!
//! | Module | Holds |
//! |---|---|
//! | [`seam`] | [`register`]: the movement, damage, weapon and vehicle behaviour seams this crate gives `sim-objects` |
//! | [`lookup`] | the marker lookup at object creation: a definition in Halo 3's format has Halo 3's data |
//! | [`state`] | the per-biped state and its saved layout |
//! | [`report`] | the biped's state as named values for `probe.move`, registered with the store |
//! | [`report_weapon`] | a weapon's and a unit's grenade state as named values for `probe.weapon` |
//! | [`store`] | [`H3Store`], the world's `H3` section |
//! | [`biped`] | the step the biped update branches to (the ground and airborne modes run, with the stun count and a player's hit stun; the dash is not entered, the lunge is Halo 2's) |
//! | [`ground`] | the ground mode's maths: root motion to velocity, slopes, adhesion, crouch |
//! | [`contact`] | the ground rule over a move's contacts (`0x820e7498`) |
//! | [`damage`] | the shield and body maths: the hit and the recharge, and the damage step registered |
//! | [`detach`] | tearing a placed turret off its mount: which turrets, the weapon each becomes, the hold, and the detach rule registered |
//! | [`air`] | the airborne mode's solve, the jump, the landing classes, gravity, leaving the ground, the dead counters |
//! | [`stun`] | the `biped_stun` task's count and its damping of the ground change, a player's hit stun, its countdown, and the aftermath that applies it |
//! | [`impulse`] | the impulse a hit gives: the gates, the scale, the vector and flags the physics queue takes |
//! | [`dash`] | the melee dash's start, speed, tick budget, end test and end limit (formulas; `dash::lunge` is wired on a landed melee strike through `WeaponStep::lunge`; Halo 3's tracker and steering are not ported) |
//! | [`grenade`] | the four grenade slots (docs/games/h3/weapon-sim.md, slice 6): the cycle, pickup, throw, release, drop and loadout, and the grenade step registered |
//! | [`machine`] | Halo 3's machine rules (docs/engine/sim-objects/devices.md, slice 6): the door obstacle test, its crossing question and the pathfinding-mobile class, registered as the machine rules |
//! | [`vehicle`] | the `vehi` extension's behaviours (the Hornet's self-righting, the Chopper's boost and gyroscope), and the vehicle behaviour registered |
//! | [`projectile`] | the grenade projectiles (docs/games/h3/weapon-sim.md, slice 7): the spike's drag and attach, the firebomb's detonation offset, and the projectile step registered |
//! | [`weapon`] | the weapon system (docs/games/h3/weapon-sim.md): the trigger loop, the charge, the type-7 heat latch, and the weapon step registered |
//!
//! Float rules are `sim-core`'s: `clippy.toml` bans `mul_add`, except in
//! [`ground`], [`air`], [`damage`], [`stun`], [`dash`] and [`machine`], which fuse where Halo 3's code does (decision 4a).
#![deny(clippy::disallowed_methods)]

pub mod air;
pub mod biped;
pub mod contact;
pub mod dash;
pub mod ground;
pub mod impulse;
pub mod damage;
pub mod detach;
pub mod grenade;
pub mod lookup;
pub mod machine;
pub mod projectile;
pub mod report;
pub mod report_weapon;
pub mod seam;
pub mod stun;
pub mod state;
pub mod store;
pub mod vehicle;
pub mod weapon;

#[cfg(test)]
mod air_tests;
#[cfg(test)]
mod collision_tests;
#[cfg(test)]
mod dash_tests;
#[cfg(test)]
mod ground_tests;
#[cfg(test)]
mod impulse_tests;
#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod stun_tests;
#[cfg(test)]
mod tests;

pub use seam::register;
pub use sim_objects::steps::Step;
pub use store::H3Store;
