//! The builder side of the tag repository: what turns tags into a map and a
//! map into tags (docs/formats/tags/tag-repo.md).
//!
//! `tags::repo` holds the repository's data: the loose tag, the file
//! format, the store, the skeletons. This crate reads and writes those
//! through it:
//!
//! - [`build`] turns loose tags into a [`map::build::TagSet`], through each
//!   tag's [`laid`] tree;
//! - [`extract`] reads a retail map into loose tags, and keeps a store up
//!   to date with a disc;
//! - [`drive`] runs an extraction over any reader: the CLI's and the browser's;
//! - [`compile`] prepares a store from a disc's maps (`h2 store prepare`);
//! - [`catalogue`] lists a store's assets by hash, by their [`normal`] form.
//!
//! It is its own crate so that an edit here does not rebuild the crates
//! that only read the store.

pub mod build;
pub mod catalogue;
pub mod compile;
pub mod drive;
pub mod extract;
pub mod laid;
pub mod locales;
pub mod normal;

pub use build::{BuildOptions, to_tag_set, to_tag_set_reusing};
pub use extract::{
    EXTRACT_VERSION, Layouts, MapSource, Plan, SharedFiles, compare, plan, plan_sets, store_map,
    store_map_of, update,
};
pub use laid::{Laid, lay};

#[cfg(test)]
mod low_detail_tests;
#[cfg(test)]
mod onto_edited_tests;
#[cfg(test)]
mod schema_tests;
#[cfg(test)]
mod tests;
