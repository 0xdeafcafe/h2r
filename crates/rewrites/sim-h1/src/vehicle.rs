//! The Halo 1 vehicle step: Halo 1's vehicle update `0x39450`, the update
//! slot of the vehicle type definition at `0x1fc2d0` (docs/rewrites/h1-physics.md,
//! "Vehicle step").
//!
//! Empty: the stages (driver input, the type control by the table at
//! `0x39cf8`, the physics entry `0x84d40`, the common tail and the flight
//! ceiling) are slices 6 to 12.

use h1_contract::physics::entry::Read;

use crate::Step;
use crate::state::H1Object;
use crate::world::World;

/// What the step does not do yet, for the caller's gap.
pub const UNPORTED: &str = "the Halo 1 vehicle step (0x39450) is not ported (docs/rewrites/h1-physics.md, slices 6 to 12)";

/// One tick of `object`, whose entry is `entry`, over `world`.
pub fn step(object: &mut H1Object, entry: &Read, world: &mut dyn World) -> Step {
    let _ = (object, entry, world);
    Step::Unported(UNPORTED)
}
