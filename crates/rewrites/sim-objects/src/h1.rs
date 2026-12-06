//! The branch to Halo 1's movement (docs/rewrites/h1-physics.md, "How it
//! works"): the vehicle and biped updates test the definition's `h1mv`
//! mark first. A definition without it (every Halo 2 object) takes no
//! branch and runs Halo 2's update unchanged. One with it asks its host
//! for the Halo 1 step ([`crate::vehicle::VehicleHost::h1_step`],
//! [`crate::biped::BipedHost::h1_step`]); a step that is not ported yet is
//! a named gap, and Halo 2's update carries the object that tick.

pub use sim_h1::Step;
pub use sim_h1::lookup::named as entry;

/// Where a definition holds the mark and the entry's datum.
pub const MARK_AT: u32 = sim_h1::lookup::MARK_AT as u32;
pub const ID_AT: u32 = sim_h1::lookup::ID_AT as u32;

/// A host's answer while no `H1` store is attached to it.
pub const NO_STORE: &str = "the host holds no H1 store (docs/rewrites/h1-physics.md, slice 8 attaches it)";

/// The step's answer: whether it ran. An unported step logs its gap and
/// answers `false`, and the caller runs Halo 2's update.
pub(crate) fn ran(step: Step, kind: &str, entry: u32) -> bool {
    match step {
        Step::Ran => true,
        Step::Unported(why) => {
            logging::gap!(false, "h1 {kind} (h1mv {entry:#010x}): {why}")
        }
    }
}
