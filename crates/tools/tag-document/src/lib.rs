//! A level's tags as the tag editor holds them, with no window and no
//! program around them (docs/apps/studio/editor-tags.md, "The document"):
//! [`tag_doc::TagDoc`] with its edits and undo, the fields by name
//! ([`tag_api`]), what uses what, and the search of a level's values
//! ([`values`]). Studio edits with it, and a worker of the browser's page
//! searches a whole disc with it.
#![forbid(unsafe_code)]

#[cfg(test)]
tag_defs_data::install_for_tests!();

pub mod field_addr;
pub mod fields;
pub mod kinds;
pub mod live;
pub mod query;
pub mod shared_refs;
pub mod string_ids;
pub mod tag_api;
pub mod tag_changes;
pub mod tag_doc;
pub mod values;

pub use tag_doc::TagDoc;
