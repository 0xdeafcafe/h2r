//! This crate's integration test files as one test binary: one link and one
//! executable instead of 2 (docs/dev/build-speed.md).
//!
//! Each file stays where it was and is a module here; its tests gain the
//! file's name as a prefix, so `--test it tag_repo::` runs what
//! `--test tag_repo` did. A new file needs a `mod` line below, or a
//! `[[test]]` of its own in Cargo.toml (the last test here fails until it
//! has one or the other).

tag_defs_data::install_for_tests!();

#[path = "tag_defs.rs"]
mod tag_defs;
#[path = "tag_repo.rs"]
mod tag_repo;

include!("../../../../scripts/it_guard.rs");
