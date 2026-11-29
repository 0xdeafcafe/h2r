//! Guest adapters for the MOPP entries: F (the integer box query
//! `0x00300150`) and I (the general ray `0x00301800` and its callbacks).
//! See docs/engine/collision-queries-entries.md.
pub pub mod boxq;
pub mod ray;
pub mod walk_box;

pub use boxq::mopp_box;
pub use ray::CollectorCast;
