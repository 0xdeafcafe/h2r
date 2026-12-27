//! The game's own code that draws its menus, by the names Studio calls it,
//! and the disc its pictures are read from (docs/apps/studio/design/ui-screens.md).
//! The browser build has these from `app/browser/screen_kit.rs`.

use std::path::{Path, PathBuf};

pub(crate) use boot::ui_kit;

use super::art_reads::{Got, Place};

/// A disc image, for the screens drawn from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiscFiles(PathBuf);

impl DiscFiles {
    pub(super) fn at(iso: &Path) -> Self {
        Self(iso.to_path_buf())
    }

    /// The menu tags of `map` and what they draw with.
    pub(super) fn open(&self, map: &str) -> Got<ui_kit::preview::Disc> {
        ui_kit::preview::Disc::open_map(&self.0, map).map_err(|e| format!("{e:#}"))
    }

    /// What `job` makes of the disc. In the browser the bytes may be on their
    /// way ([`super::art_reads::READING`]).
    pub(super) fn read<T>(&self, _what: Place, job: impl FnOnce() -> Got<T>) -> Got<T> {
        job()
    }

    /// Whether the job that runs lacks bytes, so that nothing it made is
    /// kept.
    pub(super) fn lacks(&self) -> bool {
        false
    }
}
