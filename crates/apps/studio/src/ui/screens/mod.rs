//! The window's screens (docs/apps/studio/screens.md), one a file. Add a
//! new one to [`all`] and take its page out of the old panels.

#[cfg(not(feature = "native"))]
mod browser_world;
mod shortcuts;
mod world;

use super::shell::{Screen, SharedPane};

#[cfg(feature = "native")]
pub(super) fn all() -> Vec<Box<dyn Screen>> {
    vec![Box::new(shortcuts::Shortcuts::default())]
}

/// The browser's, which has a level screen of its own.
#[cfg(not(feature = "native"))]
pub(super) fn all() -> Vec<Box<dyn Screen>> {
    vec![Box::new(browser_world::BrowserWorld::default()), Box::new(shortcuts::Shortcuts::default())]
}

/// The panes several screens have, in the order of their tabs.
pub(super) fn shared() -> Vec<Box<dyn SharedPane>> {
    Vec::new()
}
