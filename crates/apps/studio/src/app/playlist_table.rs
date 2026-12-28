//! The question a playlist save asks before it replaces map variants that
//! were never read (docs/apps/studio/editor-play.md, "Map variants").
//!
//! The entries' map variants are a file beside the `.dat`, which names the
//! `.dat` by hash. One kept for another version of the file is left out
//! when the playlist opens, so a save over it would lose it. The window's
//! saves are held ([`Ask`]) until the user says so; `doc.save` and
//! `doc.save_as` refuse, and take `replace_map_variants`.

use std::path::{Path, PathBuf};

use content::package::Kind;

use super::{Action, App, ToolKind, package_doc};

/// A save held until the user agrees to what it replaces.
pub struct Ask {
    save: Action,
    /// What is beside the file, and why it was not read.
    pub why: String,
}

#[derive(Default)]
pub struct PlaylistTable {
    pub ask: Option<Ask>,
    /// The save running now has the user's word, or its caller's.
    agreed: bool,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The map variants a playlist saved at `path` would replace unread, if
    /// any: which file, and why it was not read.
    pub(crate) fn playlist_table_over(&self, path: &Path) -> Option<String> {
        hopper_edit::unread_map_variants(path)
    }

    /// The open playlist file, when it is the item of `package` that Save
    /// writes. A new item takes a free path: there is nothing beside it.
    pub(crate) fn playlist_item_over(&self, package: &str) -> Option<PathBuf> {
        let origin = self.playlist_origin()?;
        let place = package_doc::document_place(
            &self.data_root(), package, Kind::Playlist, Some(origin), super::playlist_save::PLAYLIST_SOURCE,
        );
        place.is_ok_and(|(_, own)| own).then(|| origin.to_owned())
    }

    /// Whether `save` waits for the user's word: it would replace map
    /// variants that were not read. It is an error line too, so whoever ran
    /// the save knows it did not happen.
    pub(super) fn playlist_save_asks(&mut self, save: &Action) -> bool {
        // A file that cannot be built says why itself.
        if self.playlist_table.agreed || self.hoppers.build().is_err() {
            return false;
        }
        let over = match save {
            Action::SaveHopper => self.playlist_item_over(&self.patch_package(None)),
            Action::SaveHopperAs(path) | Action::ExportPlaylist(path) => Some(path.clone()),
            _ => None,
        };
        let Some(why) = over.and_then(|path| self.playlist_table_over(&path)) else {
            return false;
        };
        self.error(format!("Playlists not saved: {why}"));
        self.playlist_table.ask = Some(Ask { save: save.clone(), why });
        true
    }

    /// Run `save` with leave to replace map variants that were not read,
    /// when `agreed`.
    pub(crate) fn with_playlist_table_agreed<R>(&mut self, agreed: bool, save: impl FnOnce(&mut App) -> R) -> R {
        self.playlist_table.agreed = agreed;
        let done = save(self);
        self.playlist_table.agreed = false;
        done
    }

    /// The user's answer: replace them and save, or leave everything as it
    /// is. An action the unsaved-changes prompt holds goes on once the
    /// playlists are saved.
    pub fn playlist_table_answer(&mut self, replace: bool) {
        let Some(ask) = self.playlist_table.ask.take() else { return };
        if !replace {
            return;
        }
        self.with_playlist_table_agreed(true, |app| app.run(ask.save));
        if !self.tool_dirty(ToolKind::Playlists)
            && let Some((held, _)) = self.pending.take()
        {
            self.dispatch(held);
        }
    }
}
