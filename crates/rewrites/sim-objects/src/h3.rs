//! The branch to Halo 3's biped step (docs/rewrites/h3-bipeds.md, "How it
//! works"): under the `halo3` movement model ([`crate::movement`]) a biped
//! whose definition is in Halo 3's format asks its host for the Halo 3 step
//! ([`crate::biped::BipedHost::h3_step`]); a step that is not ported yet is
//! a named gap, and Halo 2's update carries the object that tick.

pub use sim_h3::Step;

/// A host's answer while no `H3` store is attached to it.
pub const NO_STORE: &str = "the host holds no H3 store (docs/rewrites/h3-bipeds.md, slice 5)";

/// The step's answer: whether it ran. An unported step logs its gap and
/// answers `false`, and the caller runs Halo 2's update.
pub(crate) fn ran(step: Step, kind: &str, definition: u32) -> bool {
    match step {
        Step::Ran => true,
        Step::Unported(why) => {
            logging::gap!(false, "h3 {kind} (definition {definition:#010x}): {why}")
        }
    }
}
