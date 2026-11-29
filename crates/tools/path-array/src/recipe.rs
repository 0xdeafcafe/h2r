//! The recipe: what Studio stores and edits, and what the fitting returns.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::vec::{cross, Vec3};

/// A control point with two handles.
///
/// Handles are offsets from `position`: the outgoing handle leads into the
/// next segment, the incoming one out of the previous. Zero handles give a
/// straight, unevenly paced segment; `PathRecipe::polyline` sets thirds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlPoint {
    pub position: Vec3,
    pub handle_in: Vec3,
    pub handle_out: Vec3,
    /// Roll about the path's forward axis here, degrees; blended by arc
    /// length to the next point.
    pub tilt: f64,
    /// Uniform scale here, blended like `tilt`.
    pub scale: f64,
}

impl Default for ControlPoint {
    fn default() -> Self {
        ControlPoint {
            position: [0.0; 3],
            handle_in: [0.0; 3],
            handle_out: [0.0; 3],
            tilt: 0.0,
            scale: 1.0,
        }
    }
}

impl ControlPoint {
    /// A point with no handles.
    pub fn corner(position: Vec3) -> Self {
        ControlPoint {
            position,
            ..Default::default()
        }
    }

    /// A point whose handles are `handle` forward and its opposite back.
    pub fn smooth(position: Vec3, handle: Vec3) -> Self {
        ControlPoint {
            position,
            handle_out: handle,
            handle_in: [-handle[0], -handle[1], -handle[2]],
            ..Default::default()
        }
    }
}

/// One piece of the repeating set: its length along the path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PieceSpec {
    pub length: f64,
}

impl Default for PieceSpec {
    fn default() -> Self {
        PieceSpec { length: 1.0 }
    }
}

/// How pieces are spaced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Spacing {
    /// End to end, as many as fit.
    PieceLength,
    /// A fixed gap after each piece (negative overlaps), as many as fit.
    Gap { gap: f64 },
    /// Exactly `count` pieces; the gap is whatever fills the length.
    Count { count: u32 },
}

/// How a piece is turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    /// Up follows the rotation-minimising frame.
    Follow,
    /// Up is world up (Z) as far as the path's direction allows.
    Upright,
}

/// A path and how to fill it. Everything Studio needs to keep the path
/// editable; `place` turns it into plain placements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PathRecipe {
    pub points: Vec<ControlPoint>,
    /// Joins the last point back to the first.
    pub closed: bool,
    /// The pieces, used in turn: piece `i` of the output is
    /// `pieces[i % pieces.len()]`.
    pub pieces: Vec<PieceSpec>,
    pub spacing: Spacing,
    pub align: Align,
    /// Extra roll for every piece, degrees.
    pub bank: f64,
    /// Distance from the start of the path to the first piece.
    pub start_offset: f64,
    /// Distance from the last piece to the end of the path.
    pub end_offset: f64,
    /// Stretches the pieces and gaps by up to `MAX_STRETCH` so the last one
    /// ends on the end of the path (`PieceLength` and `Gap`).
    pub scale_to_fit: bool,
    /// Shift in each piece's own frame: right, up, forward.
    pub offset: Vec3,
}

impl Default for PathRecipe {
    fn default() -> Self {
        PathRecipe {
            points: Vec::new(),
            closed: false,
            pieces: vec![PieceSpec::default()],
            spacing: Spacing::PieceLength,
            align: Align::Follow,
            bank: 0.0,
            start_offset: 0.0,
            end_offset: 0.0,
            scale_to_fit: false,
            offset: [0.0; 3],
        }
    }
}

impl PathRecipe {
    /// Straight segments through `points`, paced evenly (handles at a third
    /// of each segment).
    pub fn polyline(points: &[Vec3], closed: bool) -> PathRecipe {
        let n = points.len();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let p = points[i];
            let prev = if i > 0 {
                Some(points[i - 1])
            } else if closed && n > 1 {
                Some(points[n - 1])
            } else {
                None
            };
            let next = if i + 1 < n {
                Some(points[i + 1])
            } else if closed && n > 1 {
                Some(points[0])
            } else {
                None
            };
            let third = |q: Option<Vec3>| match q {
                Some(q) => [
                    (q[0] - p[0]) / 3.0,
                    (q[1] - p[1]) / 3.0,
                    (q[2] - p[2]) / 3.0,
                ],
                None => [0.0; 3],
            };
            out.push(ControlPoint {
                position: p,
                handle_in: third(prev),
                handle_out: third(next),
                ..Default::default()
            });
        }
        PathRecipe {
            points: out,
            closed,
            ..Default::default()
        }
    }
}

/// One piece placed on the path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    /// The piece's centre.
    pub position: Vec3,
    /// Unit direction of the piece's long axis (the chord of its span).
    pub forward: Vec3,
    /// Unit, perpendicular to `forward`.
    pub up: Vec3,
    /// Which piece of the recipe's set: `pieces[piece]`.
    pub piece: usize,
    /// The per-point scale at the piece.
    pub scale: f64,
    /// Factor along `forward` from `scale_to_fit`; 1 when not stretched.
    pub stretch: f64,
    /// Arc distance from the start of the path to the piece's centre.
    pub distance: f64,
}

impl Placement {
    /// `forward` crossed with `up`.
    pub fn right(&self) -> Vec3 {
        cross(self.forward, self.up)
    }
}

/// The result of fitting the recipe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    /// Arc length of the path.
    pub length: f64,
    pub placements: Vec<Placement>,
}

/// Why a recipe cannot be placed.
#[derive(Clone, Debug, PartialEq)]
pub enum PathError {
    TooFewPoints { have: usize },
    NonFinite,
    ZeroLength,
    NoPieces,
    BadPieceLength { index: usize, length: f64 },
    BadSpacing { reason: &'static str },
    BadOffset,
    TooMany { limit: usize },
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PathError::TooFewPoints { have } => {
                write!(f, "a path needs at least 2 points, it has {have}")
            }
            PathError::NonFinite => write!(f, "a path value is not a finite number"),
            PathError::ZeroLength => write!(f, "the path has no length"),
            PathError::NoPieces => write!(f, "the recipe has no pieces"),
            PathError::BadPieceLength { index, length } => {
                write!(
                    f,
                    "piece {index} has length {length}; it must be a positive number"
                )
            }
            PathError::BadSpacing { reason } => write!(f, "bad spacing: {reason}"),
            PathError::BadOffset => write!(f, "offsets must be finite and not negative"),
            PathError::TooMany { limit } => {
                write!(f, "the recipe places more than {limit} pieces")
            }
        }
    }
}

impl std::error::Error for PathError {}
