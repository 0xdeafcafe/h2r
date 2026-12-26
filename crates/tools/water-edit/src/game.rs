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
    row("level", Shows::Partly, "as level rectangles (Laid::rects)", "the document's own mesh, with its shore"),
    row("rectangle", Shows::Yes, "as a level rectangle", ""),
    row("outline", Shows::Partly, "as level rectangles", "the document's own mesh, with its corners"),
    row("lake", Shows::Partly, "as level rectangles that go under the bank", "the document's own mesh, with its shore"),
    row("river", Shows::No, "nothing: the game places level water only", "the document's own mesh"),
    row("look", Shows::Partly, "a water material of the level's own", "colour, clarity and waves from the document"),
    row("foam", Shows::Partly, "where the level's own material paints it", "foam by the distance to the shore"),
    row("flow", Shows::Partly, "one scroll for a material", "a way of its own at every place"),
    row("floating", Shows::No, "nothing: placed water holds nothing up", "a body of water in the simulation"),
    row("under water", Shows::No, "nothing", "fog, colour, sound and drowning for an eye under it"),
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
