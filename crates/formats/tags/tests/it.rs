//! This crate's integration test files as one test binary: one link and one
//! executable instead of 5 (docs/dev/build-speed.md).
//!
//! Each file stays where it was and is a module here; its tests gain the
//! file's name as a prefix, so `--test it map_build::` runs what
//! `--test map_build` did. A new file needs a `mod` line below, or a
//! `[[test]]` of its own in Cargo.toml (the last test here fails until it
//! has one or the other).

tag_defs_data::install_for_tests!();

#[path = "collision_leaves.rs"]
mod collision_leaves;
#[path = "map_build.rs"]
mod map_build;
#[path = "map_write.rs"]
mod map_write;
#[path = "tag_registry.rs"]
mod tag_registry;
#[path = "tag_schema.rs"]
mod tag_schema;

include!("../../../../scripts/it_guard.rs");
