//! The record functions (docs/engine/decal-builder-port.md, "The 18 functions"): lane B's
//! `record_new` `0x17cfa0`, `keep_trim` `0x17ce60`, `record_clone` `0x17d100` and
//! `spread_clusters` `0x180b60`, which lane D's `emit` calls.
//!
//! Lane A fixes the signatures here so lanes B and D build in parallel; lane B replaces each
//! body and may widen an argument list, in which case it says so in its report and lane D
//! follows. Until then the bodies panic with the lane named, so nothing can run on a guess.
//! The functions work over [`DecalSink`](super::DecalSink)'s record primitives (a record is 16
//! dwords) and draw from the stream word through [`DecalSink::seed`](super::DecalSink::seed),
//! in retail's order: `record_new` makes its keep draw, then any `keep_trim` draws, then the
//! lifetime and decay draws and the colour draw.

use super::{DrawCache, Env, Placement, RecordId, TagData};

/// `0x17cfa0`: a root record for `tag` holding `quads` quads, with its salted datum, its keep
/// flag, its history entry and its bucket link. `None` when the datum array is full or the
/// history refuses.
pub fn record_new(
    _env: &mut Env<'_>,
    _tag: TagData,
    _cache: &mut DrawCache,
    _placement: &Placement,
    _quads: u32,
) -> Option<RecordId> {
    todo!("decal builder lane B: record_new 0x17cfa0")
}

/// `0x17ce60`: while more than [`Limits::kept_low`](super::Limits::kept_low) roots are kept,
/// draws and clears the keep flag down a root's chain; gives up after
/// [`Limits::trim_passes`](super::Limits::trim_passes) passes.
pub fn keep_trim(_env: &mut Env<'_>) {
    todo!("decal builder lane B: keep_trim 0x17ce60")
}

/// `0x17d100`: a copy of `root` for `cluster`, with the new salt kept, the root linked at `+0x38`
/// and its bucket linked. `None` when the datum array is full.
pub fn record_clone(_env: &mut Env<'_>, _root: RecordId, _cluster: u32) -> Option<RecordId> {
    todo!("decal builder lane B: record_clone 0x17d100")
}

/// `0x180b60`: floods the clusters within `reach` of `centre` from the placement's cluster (at
/// most [`Limits::flood_clusters`](super::Limits::flood_clusters)) and chains a clone of `root`
/// per cluster other than its own through `+0x3c`.
pub fn spread_clusters(
    _env: &mut Env<'_>,
    _root: RecordId,
    _placement: &Placement,
    _centre: [u32; 3],
    _reach: u32,
) {
    todo!("decal builder lane B: spread_clusters 0x180b60")
}
