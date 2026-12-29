//! What goes between two things that stand in a level
//! (docs/apps/studio/whole-levels.md, "Join").
//!
//! ```text
//!  two rough areas ─► Lip ─► Frame ─► Join ─► question() ─► a model
//!                                      │                       │
//!                                      ├─ straight() ─► Answer ◄┘ read()
//!                                      └─ make() ─► checks ─► Made: faces, and what is left at each end
//! ```
//!
//! Lengths are world units and z is up. A frame has x from the first side to
//! the second, y to the left and z up, with the first side's edge at 0.
#![forbid(unsafe_code)]

mod answer;
mod area;
mod ask;
mod build;
mod frame;
mod lip;
mod materials;
mod open;
mod solid;
mod walk;

pub use answer::{Answer, MAX_SHAPES, Shape, What};
pub use area::{Area, Skin};
pub use ask::{
    APPROACHES, Counts, Join, MAX_AROUND, MAX_DISTANCE, MAX_EDGE_POINTS, Problem, Ticked,
};
pub use build::{MEETS, Made, Meets};
pub use frame::{End, Frame};
pub use lip::{Kind, Lip};
pub use materials::Materials;
pub use mesh_edit::math::Vec3;
pub use walk::Player;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;
