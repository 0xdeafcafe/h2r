//! The level-mesh collision agents, as typed entries
//! (docs/engine/sim-havok/havok-level-agents.md): the agents that pair a
//! body with a tree of child shapes (the level's MOPP, a BV tree, their
//! welding wrappers). The pair pass (`havok_passes::collide`) reaches them
//! inline; these entries answer every other call by address.
pub mod children;
pub mod reversed;
pub mod sphere_weld;
pub mod tree;

/// Every guest function the entries here call, for the lift.
pub const GUEST_CALLS: &[&[u32]] = &[reversed::GUEST_CALLS, children::GUEST_CALLS, sphere_weld::GUEST_CALLS];
