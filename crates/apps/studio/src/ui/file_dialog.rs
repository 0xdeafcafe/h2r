//! The native file dialog behind one switch. Every picker of Studio begins
//! with [`FileDialog::new`]. A headless run opens none: each picker answers
//! `None` there, so a test may click any **…** command. Without the switch
//! such a click reaches the system's own dialog, which panics off the main thread
//! in a process without a window, which is what a headless test is.
//! `Headless::new` turns it off; pages that hide their picker altogether
//! still read `Studio::dialogs`.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(true);

/// Why a command that asks for a file is off where no dialog can open.
pub(super) const NO_WINDOW: &str = "File pickers open in the window only";

/// Whether a picker opens a dialog. A run sets it once, before its first
/// frame.
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The system's dialog (`host_shell::dialog`), or none.
#[derive(Default)]
pub struct FileDialog(Option<host_shell::dialog::Dialog>, #[cfg(test)] String);

impl FileDialog {
    pub fn new() -> Self {
        Self(
            if ON.load(Ordering::Relaxed) { Some(host_shell::dialog::Dialog::new()) } else { None },
            #[cfg(test)]
            String::new(),
        )
    }

    /// Tells a test that listens which picker was asked for.
    #[cfg(test)]
    fn told(self, picks: &str) -> Self {
        if self.0.is_none() {
            heard::outside(&format!("pick {picks}: {}", self.1));
        }
        self
    }

    #[cfg(not(test))]
    fn told(self, _: &str) -> Self {
        self
    }

    pub fn add_filter(mut self, name: impl Into<String>, extensions: &[impl ToString]) -> Self {
        self.0 = self.0.map(|d| d.kind(name, extensions));
        self
    }

    pub fn set_directory<P: AsRef<Path>>(mut self, path: P) -> Self {
        self.0 = self.0.map(|d| d.folder(path));
        self
    }

    pub fn set_file_name(mut self, file_name: impl Into<String>) -> Self {
        self.0 = self.0.map(|d| d.name(file_name));
        self
    }

    pub fn set_title(mut self, title: impl Into<String>) -> Self {
        let title = title.into();
        #[cfg(test)]
        self.1.clone_from(&title);
        self.0 = self.0.map(|d| d.title(title));
        self
    }

    /// The file picked: `None` when the picker is cancelled, and when no
    /// dialog can open.
    pub fn pick_file(self) -> Option<PathBuf> {
        self.told("a file").0?.open()
    }

    /// The folder picked, on the terms of [`Self::pick_file`].
    pub fn pick_folder(self) -> Option<PathBuf> {
        self.told("a folder").0?.open_folder()
    }

    /// Where to save, on the terms of [`Self::pick_file`].
    pub fn save_file(self) -> Option<PathBuf> {
        self.told("where to save").0?.save()
    }
}

/// Where to write the map the HUD page has open, with the changes to its
/// HUDs.
pub fn hud_map(app: &crate::app::App) -> Option<PathBuf> {
    let name = app.hud.own()?.name.split(' ').next().unwrap_or("map").to_owned();
    let dialog = FileDialog::new().set_title("Save map with HUD edits as").add_filter("Map", &["map"]);
    dialog.set_file_name(format!("{name}_hud.map")).save_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With the switch off no picker opens a dialog: each answers `None`.
    #[test]
    fn no_dialog_opens_while_the_switch_is_off() {
        let was = ON.load(Ordering::Relaxed);
        set(false);
        let off = FileDialog::new().set_title("A test").add_filter("Text", &["txt"]).set_file_name("a.txt");
        assert_eq!(off.pick_file(), None);
        assert_eq!(FileDialog::new().pick_folder(), None);
        assert_eq!(FileDialog::new().save_file(), None);
        heard::listen();
        assert_eq!(FileDialog::new().set_title("Sound").pick_file(), None);
        let asked: Vec<_> = heard::stop().iter().map(ToString::to_string).collect();
        assert_eq!(asked, ["outside: pick a file: Sound"], "a press on it is told");
        set(was);
    }
}
