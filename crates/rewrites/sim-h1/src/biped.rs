//! The Halo 1 biped step: Halo 1's biped update `0x4c980`, the update slot
//! of the biped type definition at `0x1fc228` (docs/rewrites/h1-physics.md,
//! "Biped step").
//!
//! Empty: the stages (airborne and landing timers, seat handling, facing,
//! movement, physics, move and slide, ground fit, jump, animation
//! requests) are slices 13 to 15.

use h1_contract::physics::entry::Read;

use crate::Step;
use crate::state::H1Object;
use crate::world::World;

/// What the step does not do yet, for the caller's gap.
pub const UNPORTED: &str = "the Halo 1 biped step (0x4c980) is not ported (docs/rewrites/h1-physics.md, slices 13 to 15)";

/// One tick of `object`, whose entry is `entry`, over `world`.
pub fn step(object: &mut H1Object, entry: &Read, world: &mut dyn World) -> Step {
    let _ = (object, entry, world);
    Step::Unported(UNPORTED)
}
