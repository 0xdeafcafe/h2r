//! The tag editor's document (docs/apps/studio/editor-tags.md, "The
//! document"): `crates/tools/tag-document`, which a worker of the browser's
//! page reads levels with too.
pub use ::tag_document::tag_doc::*;

#[cfg(test)]
#[path = "tag_doc_tests.rs"]
mod form_tests;
