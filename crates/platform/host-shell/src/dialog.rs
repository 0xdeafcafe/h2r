//! The system's open and save dialogs, which wait for the person's answer.

use std::path::{Path, PathBuf};

/// A dialog being put together.
#[derive(Default)]
pub struct Dialog(rfd::FileDialog);

impl Dialog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Offers only files that end in one of `extensions`, as a kind called
    /// `name`.
    #[must_use]
    pub fn kind(self, name: impl Into<String>, extensions: &[impl ToString]) -> Self {
        Self(self.0.add_filter(name, extensions))
    }

    /// Begins in the folder `path`.
    #[must_use]
    pub fn folder(self, path: impl AsRef<Path>) -> Self {
        Self(self.0.set_directory(path))
    }

    /// Offers `name` for the file.
    #[must_use]
    pub fn name(self, name: impl Into<String>) -> Self {
        Self(self.0.set_file_name(name))
    }

    #[must_use]
    pub fn title(self, title: impl Into<String>) -> Self {
        Self(self.0.set_title(title))
    }

    /// A file to open. `None` when the person took none.
    pub fn open(self) -> Option<PathBuf> {
        self.0.pick_file()
    }

    pub fn open_folder(self) -> Option<PathBuf> {
        self.0.pick_folder()
    }

    /// Where to save.
    pub fn save(self) -> Option<PathBuf> {
        self.0.save_file()
    }
}
