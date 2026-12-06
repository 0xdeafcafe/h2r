//! The query kernels: the whole segment query's object model rays, the
//! instanced-geometry placement, the segment–sphere pretest and the
//! ordered visit batches (docs/rewrites/sim-collision/sim-rewrite-collision.md).

#[cfg(feature = "runtime-glue")]
pub mod abi;
pub mod batch;
pub mod features;
pub mod instance;
pub mod liquid;
pub mod model;
pub mod sphere;

pub use batch::{MarkBytes, VisitAnswer, box_batch, visit_batch};
pub use instance::PlacementMatrix;
pub use model::{ObjectHit, ObjectQuery, PartRay, trace_objects, trace_objects_with};
pub use sphere::{End, Quadratic, Sphere, SphereOffset, Sweep};
