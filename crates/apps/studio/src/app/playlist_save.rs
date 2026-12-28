//! The open playlists as an item of the package that saves go to: where
//! Save writes them, as the page says it, and the write itself.

use std::path::{Path, PathBuf};

use content::package::Kind;

use super::App;
use super::package_doc::{self, Refusal};

/// The path a playlist file saved as a new item of a package takes (or its
/// first free `-<n>` sibling).
pub(super) const PLAYLIST_SOURCE: &str = "playlists/multiplayer_hopper.dat";

/// Where the Playlists Save writes ([`App::playlist_save_place`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistPlace {
    pub package: String,
    /// The file in the package.
    pub file: String,
    /// The open file is this item: Save updates it. Else Save adds it as
    /// a new item, a copy of the file it was opened from.
    pub own: bool,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn save_playlist_item(&mut self, target: &str) -> Result<PathBuf, Refusal> {
        let file = self.hoppers.build().map_err(|e| Refusal::Refused(e.to_string()))?;
        let format = self.hoppers.format().expect("built");
        let bytes = hopper_edit::write_file(&file, format).map_err(|e| Refusal::Refused(e.to_string()))?;
        let path = package_doc::put_document(
            &self.data_root(), target, Kind::Playlist, self.playlist_origin(),
            PLAYLIST_SOURCE, &bytes,
        )?;
        self.hoppers.save_map_variants(&path, &bytes).map_err(|e| Refusal::Refused(e.to_string()))?;
        self.hoppers.mark_saved(&path, file);
        Ok(path)
    }

    /// The playlist file Save updates in place when it is an item of the
    /// target: the open `.dat`.
    pub(super) fn playlist_origin(&self) -> Option<&Path> {
        self.hoppers.path().filter(|p| p.extension().is_some_and(|ext| ext == "dat"))
    }

    /// Where the Playlists Save writes ([`Self::save_playlist_item`]), as
    /// the page and the command's text say it: the open file's own item
    /// in the save package (`App::save_package`: the edit target, else
    /// Unsorted), else a new item there; the reason when it cannot take it.
    pub(crate) fn playlist_save_place(&self) -> Result<PlaylistPlace, String> {
        let package = self.patch_package(None);
        let data = self.data_root();
        if package == super::patch_store::SCRATCH && package_doc::read(&data, &package).is_err() {
            // Unsorted is made by the Save that first writes to it.
            return Ok(PlaylistPlace { package, file: PLAYLIST_SOURCE.to_owned(), own: false });
        }
        let place = package_doc::document_place(&data, &package, Kind::Playlist, self.playlist_origin(), PLAYLIST_SOURCE);
        place.map(|(file, own)| PlaylistPlace { package, file, own }).map_err(|e| e.to_string())
    }
}
