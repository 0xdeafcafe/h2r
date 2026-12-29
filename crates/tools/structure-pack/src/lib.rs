//! Ready-made structures cut from a level
//! (docs/apps/studio/structure-pack.md): a base, a tower or a bridge as one
//! thing a level maker places.
//!
//! - [`recipe`]: the committed file that names each structure and says
//!   which volume of which level it is.
//! - [`level`]: a level as this crate is handed it. Nothing here reads a
//!   file; the caller decodes the owner's disc.
//! - [`find`]: proposals for recipes, for a person to judge and name.
//! - [`take`]: a recipe's faces out of the level.
//! - [`rim`]: where a structure is open, and what was across each edge.
//! - [`foot`]: the line where it met the ground.
//! - [`close`]: its holes closed with the level's own pieces, or listed.
//! - [`joint`]: the openings another piece can join it at.
//! - [`snap`]: a cut moved to the level's own corners and doorways.
//! - [`collide`]: what of the level's collision is the structure's.
//! - [`along`]: the doors, lights, scenery and the like that come with it.
//! - [`whole`]: a level with everything there, as one more structure.
//! - [`slice`]: flat cuts through what stands in a map.
//! - [`settle`]: all of that done to a chosen structure.
//! - [`pieces`]: a structure split into walls, floors and roofs.
//! - [`pack`]: a structure on its own, as the pack holds it.
//! - [`placed`]: which structures stand in a level, and where.
//! - [`cutter`]: what cuts them again for a level that only names them.
//! - [`sketch`]: a structure as it is shown while it is put somewhere.
//!
//! No face is ever made up: a structure is faces of the level, some of them
//! split where the volume ends.
#![forbid(unsafe_code)]

pub mod along;
mod cap;
pub mod close;
pub mod collide;
pub mod cutter;
pub mod find;
pub mod foot;
pub mod handmade;
mod hang;
pub mod joining;
pub mod joint;
pub mod level;
pub mod matter;
mod near;
pub mod pack;
pub mod pieces;
pub mod placed;
mod plan;
pub mod played;
pub mod recipe;
pub mod rim;
pub mod settle;
mod shell;
pub mod sketch;
pub mod slice;
pub mod snap;
pub mod take;
pub mod volume;
pub mod whole;

#[cfg(test)]
mod fixtures;

pub use along::{Along, Field, Thing, ThingKind, along};
pub use cap::plinth::{Plinth, plinth};
pub use cap::shut::{Lid, shut};
pub use close::{Closed, Hole, Patch, PatchFace, Unclosed, Was, close};
pub use collide::{Collided, Collision, Solid, Through, collide};
pub use cutter::Cutter;
pub use find::{Backdrop, Found, Proposal, Settings, choose, find, number, stand_alone};
pub use foot::{Foot, Loose, Rim, foot};
pub use handmade::{HandFace, Handmade, Wear};
pub use joint::{Joint, JointKind};
pub use level::{Cluster, Level, Light};
pub use matter::{Matter, Words, is_street, matter};
pub use pack::{Index, Packed, Stand};
pub use placed::{Placed, Placements};
pub use played::{Played, Share};
pub use recipe::{Close, Kind, Recipe, Recipes, State, Style, Volume};
pub use rim::{Across, OpenEdge, rim};
pub use settle::{Extent, Settled};
pub use sketch::Sketch;
pub use slice::{Cut, Keep, Plane};
pub use snap::snap;
pub use take::{CutEdge, Taken, TakenFace, take};
pub use volume::{Convex, Side};
