//! The window's screens (docs/apps/studio/screens.md), one a file. Add a
//! new one to [`all`] and take its page out of the old panels.

mod shortcuts;

use super::shell::Screen;

pub(super) fn all() -> Vec<Box<dyn Screen>> {
    vec![Box::new(shortcuts::Shortcuts::default())]
}
