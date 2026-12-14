//! Halo 3 biped movement as a native sim system, beside Halo 2's shields and
//! damage
//! (docs/games/h3/bipeds.md).
//!
//! | Module | Holds |
//! |---|---|
//! | [`seam`] | [`register`]: the movement, damage, weapon and vehicle behaviour seams this crate gives `sim-objects` |
//! | [`lookup`] | the marker lookup at object creation: a definition in Halo 3's format has Halo 3's data |
//! | [`state`] | the per-biped state and its saved layout |
//! | [`report`] | the biped's state as named values for `probe.move`, registered with the store |
//! | [`report_weapon`] | a unit's grenade state as named values for `probe.weapon` |
//! | [`report_equipment`] | a unit's equipment slot and a deployed item's state as named values |
//! | [`trace`] | what the movement step saw and chose on its last tick, for `probe.move` |
//! | [`store`] | [`H3Store`], the world's `H3` section |
//! | [`biped`] | the step the biped update branches to (the ground and airborne modes run, with the stun count and a player's hit stun; the dash is not entered, the lunge is Halo 2's) |
//! | [`ground`] | the ground mode's maths: root motion to velocity, slopes, adhesion, crouch |
//! | [`coop_roster`] | the co-op roster provider: each seat of a converted campaign level its Chief, Arbiter or Elite biped, and the start's starting profile |
//! | [`contact`] | the ground rule over a move's contacts (`0x820e7498`) |
//! | [`hit`] | what a hit leaves on a Halo 3 biped once Halo 2's damage has taken it (a player's movement stun, an EMP's `biped_stun`), and the damage step registered |
//! | [`detach`] | tearing a placed turret off its mount: which turrets, the weapon each becomes, the hold, and the detach rule registered |
//! | [`air`] | the airborne mode's solve, the jump, the landing classes, gravity, leaving the ground, the dead counters |
//! | [`stun`] | the `biped_stun` task's count and its damping of the ground change, a player's hit stun, its countdown, and the aftermath that applies it |
//! | [`dash`] | the melee lunge: the dash speed on a landed strike, through `WeaponStep::lunge` (Halo 3's tracker and steering are not ported) |
//! | [`equipment`] | the deployable equipment (docs/games/h3/equipment.md): the kinds, what a use deploys, each kind's effect each tick, and the equipment step registered |
//! | [`grenade`] | the four grenade slots (docs/games/h3/weapon-sim.md, slice 6): the cycle, pickup, throw, release, drop and loadout, and the grenade step registered |
//! | [`machine`] | Halo 3's machine rules (docs/engine/sim-objects/devices.md, slice 6): the door obstacle test, its crossing question and the pathfinding-mobile class, registered as the machine rules |
//! | [`vehicle`] | the `vehi` extension's behaviours (the Hornet's self-righting, the Chopper's boost and gyroscope), and the vehicle behaviour registered |
//! | [`projectile`] | the grenade projectiles (docs/games/h3/weapon-sim.md, slice 7): the spike's drag and attach, the firebomb's detonation offset, and the projectile step registered |
//! | [`weapon`] | the rules Halo 2's weapon update lacks (docs/games/h3/weapons.md): the type-7 heat latch, spew-charge's fresh press and tracer, the melee blow, and the weapon step registered |
//!
//! Float rules are `sim-core`'s: `clippy.toml` bans `mul_add`, except in
//! [`ground`], [`air`], [`stun`], [`dash`] and [`machine`], which fuse where Halo 3's code does (decision 4a).
#![deny(clippy::disallowed_methods)]

pub mod air;
pub mod biped;
pub mod contact;
pub mod coop_roster;
pub mod dash;
pub mod ground;
pub mod detach;
pub mod equipment;
pub mod grenade;
pub mod hit;
pub mod lookup;
pub mod machine;
pub mod projectile;
pub mod report;
pub mod report_equipment;
pub mod report_weapon;
pub mod seam;
pub mod stun;
pub mod state;
pub mod store;
pub mod trace;
pub mod vehicle;
pub mod water;
pub mod weapon;

#[cfg(test)]
mod air_tests;
#[cfg(test)]
mod collision_tests;
#[cfg(test)]
mod coop_roster_tests;
#[cfg(test)]
mod dash_tests;
#[cfg(test)]
mod ground_tests;
#[cfg(test)]
#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod stun_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod water_tests;

pub use seam::register;
pub use sim_objects::steps::Step;
pub use store::H3Store;
