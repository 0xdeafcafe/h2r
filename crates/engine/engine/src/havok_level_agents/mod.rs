//! The level-mesh collision agents, as typed entries
//! (docs/engine/sim-havok/havok-level-agents.md): the agents that pair a
//! body with a tree of child shapes (the level's MOPP, a BV tree, their
//! welding wrappers). The pair pass (`havok_passes::collide`) reaches them
//! inline; these entries answer every other call by address.
pub mod children;
pub mod reversed;
pub mod sphere_weld;
pub mod tree;
pub mod wide;

/// Every guest function the entries here call, for the lift.
pub const GUEST_CALLS: &[&[u32]] = &[reversed::GUEST_CALLS, children::GUEST_CALLS, sphere_weld::GUEST_CALLS];

#[cfg(test)]
mod tests {
    use guest_layout::entry::live_in::{ECX, missing};

    /// The debug live-in check (`Cx::call`) panics on a register the callee's
    /// own instructions read that the call leaves unset. The fixed callees
    /// here: the welding agent's direct process call (`0x2fa2f0`, the agent
    /// in ecx, which the reversed entry sets) and the sphere welding agent's
    /// closest-feature query (`0x308d90`, cdecl, reading no register: its
    /// arguments are all on the stack). Every virtual goes through
    /// `children::vcall`, which sets ecx; a cdecl callee read from the
    /// dispatcher's table (`children::ccall`, an agent's create function)
    /// sets none. The registrations (`sim_physics::havok_registration`) make
    /// the dispatcher's functions rows of the table, and the range below
    /// holds them to ecx too. `0x2ead90` and `0x2ee8b0` save registers below
    /// an aligned `esp`, where the analysis loses them: the allow-list of
    /// `guest_layout::entry::live_in` says so, with the instructions.
    #[test]
    fn no_fixed_callee_reads_a_register_the_call_leaves_unset() {
        assert_eq!(missing(super::reversed::WELD, ECX).own, 0);
        assert_eq!(missing(super::reversed::TREE, ECX).own, 0);
        assert_eq!(missing(super::reversed::SPHERE_WELD, ECX).own, 0);
        assert_eq!(missing(super::sphere_weld::CLOSEST, 0).own, 0);
        // Every function of the collide code a virtual can land in (shapes,
        // agents, the dispatcher, the managers) needs at most ecx.
        for target in 0x002d_9000..0x0031_0000u32 {
            assert_eq!(missing(target, ECX).own, 0, "{target:#x}");
        }
    }
}
