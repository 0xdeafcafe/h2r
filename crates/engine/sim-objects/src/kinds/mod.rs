//! The kinds' typed methods (docs/engine/sim-world/sim-world-design.md, "Stores"):
//! what retail's per-type functions compute, written as methods of the
//! kind's record ([`ObjectRecord`](crate::ObjectRecord)) over the kind's
//! part, with no guest address or register. A method here replaces the
//! guest function its doc names; the host answers only what lives outside
//! the object table (the image's constants, the tag data).
//!
//! | Module | Kind | Functions |
//! |---|---|---|
//! | [`unit`] | unit (shared by the biped and the vehicle) | `c4970`, `c48f0`, `cc380`, `10f5f0`, `c7070`, `f42f0`, `e6fe0`, `113da0`, `113df0` |
//! | [`biped`] | biped | `e4050` |
//! | [`weapon`] | weapon | `fdfb0` and its groups, the leaf queries, the barrel and magazine writers (`100390` to `102cc0`) |
//! | [`projectile`] | projectile | the step and the typed part (`f8eb0`, `f8de0`) |
//! | [`equipment`] | equipment | the item update `10b4d0`, its only update |
//! | [`parts`] | equipment, garbage, scenery, machine, control, light fixture, sound scenery, crate, creature | the kind part records ([`crate::kind_state::KindState`] holds them) |

pub mod biped;
pub mod equipment;
pub mod parts;
pub mod projectile;
pub mod unit;
pub mod weapon;
