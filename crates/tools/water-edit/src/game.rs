//! What a running game draws of a map's water, so an author is told where
//! the two differ.

use serde::Serialize;

use crate::doc::{Shape, Waters};

/// Whether the game draws something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shows {
    Yes,
    /// Some of it, or only on some levels.
    Partly,
    No,
}

/// One line of the list Studio shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    /// What it is about: a shape of water, or a part of the document.
    pub part: &'static str,
    pub shows: Shows,
    /// What a game does with it today.
    pub how: &'static str,
    /// What is missing; empty when nothing is.
    pub needs: &'static str,
}

const fn row(part: &'static str, shows: Shows, how: &'static str, needs: &'static str) -> Row {
    Row { part, shows, how, needs }
}

/// Every part of a map's water and what the game does with it.
pub const ROWS: [Row; 11] = [
    row("level", Shows::Yes, "its own mesh, in Retail and in Evolve", ""),
    row("rectangle", Shows::Yes, "its own mesh, in Retail and in Evolve", ""),
    row("outline", Shows::Yes, "its own mesh, in Retail and in Evolve", ""),
    row("lake", Shows::Yes, "its own mesh, up to its shore, in Retail and in Evolve", ""),
    row("river", Shows::Yes, "its own mesh, down its bed, in Retail and in Evolve", ""),
    row(
        "look",
        Shows::Yes,
        "colour, clarity, waves, ripples and shine; or a water material of the level's own by name",
        "",
    ),
    row("foam", Shows::Yes, "along the shore, measured from the ground, and on the crests", ""),
    row("flow", Shows::Yes, "the pattern goes with the water, and Halo 3's carries what floats in it", ""),
    row(
        "floating",
        Shows::Partly,
        "things float in Halo 3's water, on the waves that are drawn; nothing floats in Halo 1's or Halo 2's",
        "",
    ),
    row(
        "under water",
        Shows::Partly,
        "fog and colour under Halo 3's water that things float in",
        "the sound and the drowning; and the fog where nothing floats",
    ),
    row("split screen", Shows::No, "nothing", "a water pass for each view"),
];

impl Waters {
    /// The rows about what this water has, in the list's order. `level` is
    /// whether the ground has a water level.
    pub fn shows(&self, level: bool) -> Vec<Row> {
        let shape = |part: &str| {
            self.bodies.iter().any(|b| {
                part == match b.shape {
                    Shape::Rectangle { .. } => "rectangle",
                    Shape::Outline { .. } => "outline",
                    Shape::Lake { .. } => "lake",
                    Shape::River { .. } => "river",
                }
            })
        };
        let some = level || !self.bodies.is_empty();
        let moves = |flow: [f32; 2]| flow != [0.0; 2];
        let has = |part: &str| match part {
            "level" => level,
            "flow" => (level && moves(self.level.flow)) || shape("river") || self.bodies.iter().any(|b| moves(b.flow)),
            "floating" => (level && self.level.floats) || self.bodies.iter().any(|b| b.floats),
            "look" | "foam" | "under water" | "split screen" => some,
            other => shape(other),
        };
        ROWS.iter().filter(|r| has(r.part)).copied().collect()
    }
}
