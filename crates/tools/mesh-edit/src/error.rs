//! Why an operation was refused.

use std::fmt;

/// Why an operation was refused. A refused operation changed nothing
/// (`Mesh::apply` works on a copy and swaps it in only on success).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeshError {
    /// An id names a dead or never-made element.
    Dead,
    /// A face with fewer than three corners or a repeated corner, or an
    /// edge from a vertex to itself.
    Degenerate,
    /// A face with the same vertex cycle as an existing one (either
    /// direction).
    DuplicateFace,
    /// The operation needs selected elements and none are.
    NothingSelected,
    /// An edge has the wrong number of faces for the operation (extruding
    /// an edge with two faces, filling across a three-face edge).
    NotBoundary,
    /// A side to round is not one that two faces share.
    OneFace,
    /// There is no face on the edge to cut across.
    NothingToCut,
    /// Two loops to bridge share vertices, or are not
    /// closed boundary loops.
    LoopMismatch,
    /// The two vertices are not non-adjacent corners of one face.
    NoSharedFace,
    /// A sculpt stroke was refused: why, in a sentence.
    Stroke(String),
    /// A weight operation was refused: why, in a sentence.
    Weights(String),
    /// The input does not describe a mesh.
    BadInput(String),
    /// The operation left the mesh failing `validate`: a kernel bug. The
    /// mesh is unchanged.
    Invalid(String),
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MeshError::Dead => write!(f, "that point, side or face is not there any more"),
            MeshError::Degenerate => write!(f, "a face needs three corners apart from each other"),
            MeshError::DuplicateFace => write!(f, "there is a face with these corners already"),
            MeshError::NothingSelected => write!(f, "nothing is picked"),
            MeshError::NotBoundary => write!(f, "it needs open sides: ones with a face on one side only"),
            MeshError::OneFace => write!(f, "a side is rounded between two faces, and one that is picked has a face on one side only: leave the open sides out"),
            MeshError::NothingToCut => write!(f, "there is no face there to cut across"),
            MeshError::LoopMismatch => write!(f, "the two do not join: each needs to be open all the way round, with no point in common"),
            MeshError::NoSharedFace => write!(f, "the two points are not across one face from each other"),
            MeshError::Stroke(why) => write!(f, "sculpt: {why}"),
            MeshError::Weights(why) => write!(f, "weights: {why}"),
            MeshError::BadInput(what) => write!(f, "{what}"),
            MeshError::Invalid(what) => write!(f, "operation broke an invariant: {what}"),
        }
    }
}

impl std::error::Error for MeshError {}
