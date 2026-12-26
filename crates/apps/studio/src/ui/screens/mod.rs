//! The window's screens (docs/apps/studio/screens.md), one a file. Add a
//! new one to [`all`] and take its page out of the old panels.

mod library;
mod shortcuts;
pub(in crate::ui) mod tag;
pub(super) mod world;

use super::shell::{Screen, SharedPane};

pub(super) fn all() -> Vec<Box<dyn Screen>> {
    vec![Box::new(shortcuts::Shortcuts::default()), Box::new(tag::Tag::default())]
}

/// The panes several screens have, in the order of their tabs.
pub(super) fn shared() -> Vec<Box<dyn SharedPane>> {
    vec![Box::new(library::Library::default())]
}
