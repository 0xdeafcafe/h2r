//! The curve tool's maths (docs/tools/path-array/studio-path-tool.md): a cubic bezier
//! path with several segments, an arc-length table, rotation-minimising
//! frames with a tilt per control point, and the fitting of pieces of a
//! given length along it.
//!
//! `PathRecipe` is the serialisable value; `PathRecipe::place` returns a
//! `Layout` of `Placement`s. Angles in a recipe are degrees; lengths are in
//! the units of the control points. Z is up. The crate knows nothing of
//! Studio, Forge or Halo formats.

mod bezier;
mod curve;
mod fit;
mod recipe;
mod vec;

pub use bezier::Cubic;
pub use curve::{Curve, Frame, SAMPLES_PER_SEGMENT, WORLD_UP};
pub use fit::{MAX_PLACEMENTS, MAX_STRETCH, MIN_STEP};
pub use recipe::{
    Align, ControlPoint, Layout, PathError, PathRecipe, PieceSpec, Placement, Spacing,
};
pub use vec::Vec3;
