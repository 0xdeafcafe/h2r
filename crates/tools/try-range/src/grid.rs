//! The grid of the room, which Studio's Preview draws too. Strengths are
//! shares of the accent added to the dark background in gamma space.

use serde::{Deserialize, Serialize};

pub struct Lines {
    pub step: f32,
    pub width: f32,
    pub strength: f32,
}

pub const FINE: Lines = Lines { step: 1.0, width: 0.82, strength: 0.19 };
pub const MAJOR: Lines = Lines { step: 10.0, width: 1.05, strength: 0.28 };
pub const FLOOR: f32 = 0.023;
pub const GLOW: f32 = 0.065;
pub const FALLOFF: f32 = 11.0;

/// Whoever makes the room gives its colours: they are Studio's theme's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Colours {
    /// The lines, at full strength.
    pub floor: [f32; 3],
    /// The dark they are drawn on.
    pub wall: [f32; 3],
}
