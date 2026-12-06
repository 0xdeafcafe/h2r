//! Sketch to terrain (docs/apps/studio/blockout.md, "Sketch to terrain"):
//! a map's `plan.yaml` and the generator that turns it into a candidate
//! block-out document.
//!
//! - [`plan`]: the plan: its frame, and its marks (regions, paths and
//!   points), each with a tip from the vocabulary, a note, and the brush it
//!   names.
//! - [`sketch`]: a sketch under the plan, calibrated to world units, and
//!   the `sketch.yaml` record Accept writes beside it.
//! - [`generate`]: `generate(plan, source, options)`, pure and
//!   deterministic: the same plan over the same source gives the same bytes.
//!   It answers a [`Proposal`]: the candidate [`blockout_build::Document`]
//!   and a [`Receipt`] that says, mark by mark, what it made, what it left
//!   and why. A mark the generator cannot make yet is carried in the receipt
//!   as `unsupported` (a tip of the vocabulary) or `unread` (a tip outside
//!   it), with its fields; none is dropped.
//!
//! The first cut makes what the Boarding Lock study needs: rectangular
//! `cover` and `high-ground` regions as blocks, and straight east or west
//! `footpath`s as ramps, in exact hundredths of a world unit. Terrain,
//! symmetry, gauge words, routes and placements are later rows of the
//! page's "Generation" table.
#![forbid(unsafe_code)]

pub mod generate;
pub mod plan;
pub mod sketch;

pub use generate::{Left, MarkReceipt, Options, Proposal, Receipt, Status, generate, revision};
pub use plan::{Mark, Plan, References, Section};

/// Why a plan generates nothing: where (`mark.field`, or the plan's field)
/// and what is wrong. A refused plan writes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub at: String,
    pub why: String,
}

impl Refusal {
    pub fn new(at: impl Into<String>, why: impl Into<String>) -> Self {
        Self { at: at.into(), why: why.into() }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.at, self.why)
    }
}

impl std::error::Error for Refusal {}

pub type Result<T> = std::result::Result<T, Refusal>;

/// The Boarding Lock study (an original cargo-lane map): its plan, the
/// block-out it was drawn over, and the proposal the generator makes of the
/// two. Tests in this crate and in Studio run it.
pub mod fixtures {
    pub const BOARDING_LOCK_PLAN: &str = include_str!("../fixtures/boarding-lock.plan.yaml");
    pub const BOARDING_LOCK_SOURCE: &str = include_str!("../fixtures/boarding-lock.source.yaml");
    pub const BOARDING_LOCK_PROPOSAL: &str = include_str!("../fixtures/boarding-lock.proposal.yaml");
}

#[cfg(test)]
mod tests;
