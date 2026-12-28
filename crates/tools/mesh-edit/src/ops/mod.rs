//! The operations' bodies, called by `Mesh::apply` (`op.rs`).
//!
//! Every operation is written with whole-face edits: record the faces it
//! changes as `Poly`s, then rebuild them (keeping their ids), add new ones
//! and kill old ones. The disk and radial links are kept by those
//! primitives alone. An operation may fail half-way: `apply` runs it on a
//! copy, so a failure leaves the mesh as it was.

mod across;
#[cfg(test)]
mod across_tests;
#[cfg(test)]
mod bridge_tests;
mod add;
mod bevel;
mod cut;
mod delete;
mod extrude;
mod inset;
mod merge;
mod quads;
mod remesh;
mod sculpt;
mod shade;
mod simplify;
mod slice;
mod snip;
mod surface;
mod transform;
mod trimesh;
mod unwrap;
mod uv;
mod weights;
pub use across::{CutPath, PlaneStart};
pub use add::{PieceCorner, PieceFace};
pub use uv::Projection;
pub use weights::{Bind, BoneLine, WeightBrush, WeightStroke, WeightsOn};

pub use remesh::MAX_REMESH_FACES;
pub use sculpt::{Brush, Falloff, MAX_PASSES, MAX_VERTS, RayHit, Stroke};
pub use transform::Affine;
pub use slice::SliceKeep;
pub use snip::SnipTo;
pub use trimesh::closest_on_triangle;
