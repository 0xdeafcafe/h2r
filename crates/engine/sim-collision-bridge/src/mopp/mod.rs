//! Guest adapters for the MOPP entries: F (the integer box query
//! `0x00300150`) and I (the general ray `0x00301800` and its callbacks),
//! and the standalone walks `walk_box` (`0x002ff8b0`) and `walk_ray`
//! (`0x003009e0`); and the level keys of a wide map (`wide_keys`).
//! See docs/engine/sim-collision/collision-queries-entries.md.
pub mod boxq;
pub mod live_child;
pub mod live_keys;
pub mod ray;
pub mod walk_box;
pub mod walk_ray;
pub mod wide_keys;

pub use boxq::mopp_box;
pub use ray::CollectorCast;
