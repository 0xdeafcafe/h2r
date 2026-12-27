//! Sim mode's pure parts (docs/live/sim-bench/sim.md): match, batch and bot
//! tuning files ([`config`]), pacing and speed-up ([`clock`]), the metrics
//! tally and the match report ([`metrics`]), the superbounce practice's
//! tally ([`bounce`]), a clanker's training ([`clanker`]), the A/B
//! comparison of a batch ([`compare`]) and
//! the bounce tuning sweep ([`sweep`]) and its bot-parameter form ([`tune`]), the bounce site training's
//! plan and report ([`train`]), the seam drops ([`drops`]) and the forked
//! bounce search ([`bounces`]; docs/live/bots/training/bounce-search-fork.md), a
//! Firefight match's table, seat rule and report section ([`firefight`]),
//! the spatial trace of a `detail = "spatial"` match ([`spatial`]), the render-blind gate's comparison ([`blind`]), and pinned golden state series ([`golden`]).
//!
//! Nothing here touches the game: the boot glue (`boot::sim_glue`) reads
//! the game and feeds this crate plain values, and `h2 sim` (the CLI) runs
//! the processes. So all of it is tested without a run.

pub mod batch;
pub mod blind;
pub mod bounce;
pub mod bounces;
pub mod clanker;
pub mod clock;
pub mod compare;
pub mod config;
pub mod diff;
pub mod drops;
pub mod firefight;
pub mod golden;
pub mod metrics;
pub mod spatial;
pub mod sweep;
pub mod train;
pub mod tune;
pub mod verdict;

/// The environment variable that turns sim mode on: the match file's path.
pub const ENV: &str = "H2_SIM";
/// Where the boot writes the report at the end of the match.
pub const REPORT_ENV: &str = "H2_SIM_REPORT";
