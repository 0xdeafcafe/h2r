//! Studio's ground (docs/apps/studio/ground.md): one height sheet over the
//! level, cut into blocks.
//!
//! - [`sheet`]: [`Ground`], the heights, holes and locks. A block is one of
//!   the running game's live patches: 32 world units, 64 x 64 cells, heights
//!   in 1/512 of a unit. Neighbouring blocks share their edge samples, so
//!   there is no seam to keep in step.
//! - [`op`]: [`Op`], everything that changes a ground, as a value. An op
//!   reads the ground, drafts new values and commits them in one go, so it
//!   either happens whole or not at all.
//! - [`edit`]: [`Change`], what an op did: the blocks whose patch differs,
//!   and the [`Edit`] that undoes or repeats it exactly. [`History`] keeps
//!   them.
//! - [`brush`]: strokes and ramps. [`drag`]: a stroke while the mouse is
//!   down, which ends as the same ground the whole stroke would give.
//! - [`stamp`]: ground copied elsewhere, or onto the other half of the map.
//!   [`cut`]: slices and raised areas. [`area`]: the shapes they work in, and
//!   locks. [`water`]: the lakes a water level makes. [`pools`]: where the
//!   level's other water stands, for the shores.
//! - [`paint`]: up to four materials, blended: rules lay them by themselves
//!   ([`rules`]), and hand paint lies over the rules. [`materials`]: the
//!   ground and cliffs of the disc's levels, which it is made of. [`look`]:
//!   materials and rules to start from, in one go.
//! - [`erode`]: rain and settling. [`regenerate`]: new ground from a seed and
//!   a style. [`run`]: either one a step at a time, so a window can show it
//!   happen and stop it.
//! - [`patch`]: a block as `world.patch.set` takes it.
//! - [`triangles`]: the whole ground as few triangles as its shape allows,
//!   the same for drawing and collision. [`join`]: where it meets a building
//!   corner for corner. [`cave`]: tunnels and chambers under it.
//! - [`resize`]: the sheet itself, larger or smaller.
//! - [`query`]: what the brush says: the height, the slope, and who can walk
//!   or drive up it.
//! - [`recipe`]: a ground as a package keeps it. [`blend`] and [`seen`]: its
//!   paint and its light, for the level built from it.
//!
//! Heights are whole numbers and every sum is plain arithmetic (`+ - * /`,
//! `sqrt`, `floor`, `round`), so the same op on the same ground gives the
//! same bits on every machine and in the browser. Nothing here opens a file,
//! starts a thread or reads a clock.
#![forbid(unsafe_code)]

pub mod area;
pub mod blend;
pub mod brush;
pub mod cave;
pub mod cut;
pub mod drag;
pub mod edit;
pub mod erode;
mod field;
pub mod join;
pub mod look;
pub mod op;
pub mod outline;
pub mod paint;
pub mod patch;
pub mod pools;
pub mod query;
mod rain;
pub mod recipe;
pub mod regenerate;
pub mod resize;
mod ridges;
pub mod roam;
pub mod rules;
pub mod run;
pub mod seen;
mod shape;
pub mod sheet;
pub mod stamp;
mod swath;
pub mod triangles;
pub mod water;

pub use area::Area;
pub use brush::{Brush, Ramp, Side, Stroke};
pub use cave::{Cave, Dug, Lining};
pub use cut::{Extrude, Slice};
pub use drag::Drag;
pub use edit::{Change, Edit, History, Work};
pub use erode::Erode;
pub use join::{Join, Strip};
pub use look::{Dress, Kind, Look, Offer};
pub use materials::{Biome, Source};
pub use surface_materials::lay;
pub use surface_materials::sources as materials;
pub use mesh_edit::Falloff;
pub use op::Op;
pub use paint::{Fill, Material, Paint, Repaint, Weights};
pub use patch::Patch;
pub use pools::Stretch;
pub use query::{Climb, Climber, Point, Relief};
pub use recipe::{Recipe, Step};
pub use regenerate::{Regenerate, Style};
pub use resize::{Lost, Resize};
pub use rules::{By, Rule, When};
pub use run::Run;
pub use sheet::{BlockId, Ground};
pub use stamp::{Level, Mirror, Stamp, Symmetry};
pub use triangles::{BlockMesh, Budget, Built, MOST_TRIANGLES};
pub use water::Lake;

/// Why an op or a ground was refused. Nothing has changed when one is
/// returned.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Error {
    /// The sheet's place, size or samples.
    #[error("ground: {0}")]
    Sheet(String),
    /// A value the op cannot take.
    #[error("{what}: {why}")]
    Bad { what: &'static str, why: String },
    /// A block's heights would not fit the game's patch.
    #[error("block {block:?} would be {rise:.1} units from its lowest to its highest point, and the game holds {max:.1}")]
    TooTall { block: BlockId, rise: f32, max: f32 },
    /// What must be exact is already more triangles than the budget.
    #[error("the ground needs {needs} triangles and may have {budget}; the most are in blocks {costly:?}")]
    OverBudget { needs: usize, budget: usize, costly: Vec<BlockId> },
    /// An edit made on another state of the ground.
    #[error("this edit was made on a different state of the ground")]
    Stale,
}

pub(crate) fn bad(what: &'static str, why: impl Into<String>) -> Error {
    Error::Bad { what, why: why.into() }
}

/// `v` as a `f64`, refused unless it is finite and in `lo..=hi`.
pub(crate) fn within(what: &'static str, v: f32, lo: f32, hi: f32) -> Result<f64> {
    if v.is_finite() && v >= lo && v <= hi {
        Ok(f64::from(v))
    } else {
        Err(bad(what, format!("{v} is not between {lo} and {hi}")))
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests;
