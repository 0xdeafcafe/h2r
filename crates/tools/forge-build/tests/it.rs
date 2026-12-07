//! This crate's integration test files as one test binary: one link and one
//! executable instead of 8 (docs/dev/build-speed.md).
//!
//! Each file stays where it was and is a module here; its tests gain the
//! file's name as a prefix. A new file needs a `mod` line below, or a
//! `[[test]]` of its own in Cargo.toml (the last test here fails until it
//! has one or the other).

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

#[path = "areas.rs"]
mod areas;
#[path = "blockout.rs"]
mod blockout;
#[path = "entry.rs"]
mod entry;
#[path = "games.rs"]
mod games;
#[path = "ground.rs"]
mod ground;
#[path = "links.rs"]
mod links;
#[path = "materialise.rs"]
mod materialise;
#[path = "record.rs"]
mod record;

include!("../../../../scripts/it_guard.rs");
