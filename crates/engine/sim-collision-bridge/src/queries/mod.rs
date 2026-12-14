//! Guest adapters for the query entries: E (the instanced-geometry trace
//! `0x00244980`), J (the whole segment query `0x001697c0`) and the
//! object-reference sphere pretest `0x0011e5e0`. See
//! docs/engine/sim-collision/collision-queries-entries.md.
pub mod hull_light;
pub mod instance;
pub mod object_flags;
pub mod placement_test;
pub mod point_test;
pub mod query;
pub(crate) mod regs;
pub mod ray_triangle;
pub mod sphere_root;
pub mod selection;
pub mod sphere_contact;
mod sphere;
pub mod volume_query;
pub mod wrappers;

pub use instance::{Query, ReturnPrediction, populated, trace};
pub use query::{Prediction, Trace, query, trace_batch};
pub use sphere::object_sphere_pretest;
