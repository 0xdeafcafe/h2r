//! What the browser's Playlists page has of its own: the page's files, and
//! no Live. h2studio's is `native.rs`
//! (docs/apps/studio/design/playlists.md, "In the browser").

use std::sync::Arc;

use crate::app::map_pack::Picture;
use crate::app::{Action, App, PlaylistsFrom};
use crate::ui::screens::parts::words_in;
use crate::ui::shell::Cx;

/// Why Live's own cannot be opened.
pub(super) const LIVE_OFF: Option<&str> = Some("Not in the browser: h2studio is what signs in to Live");
/// The button that gives the visitor a file of them, and what it does.
pub(super) const EXPORT: (&str, &str) = ("Download", "Gives you their file, and one of the Forge maps they play");
/// Where the game types come from.
pub(super) const GAMES: &str = "A playlist plays the game types made from a script: the built-in ones and those of a file.";
/// What reads them again looks for.
pub(super) const AGAIN: &str = "Looks for Forge maps your packages got since";

/// Whether the playlists are shown. Nothing here reaches Live, so anyone may
/// make some.
pub(super) fn may(_app: &App) -> bool {
    true
}

pub(super) fn refused(_cx: &mut Cx<'_, '_>) {}

/// Once a frame: the levels of the disc, by name and picture.
pub(super) fn read(app: &mut App) {
    app.read_match_levels();
}

pub(super) fn differ(_app: &mut App) -> Option<usize> {
    None
}

pub(super) fn open_live(_cx: &mut Cx<'_, '_>) {}

pub(super) fn open_built_in(cx: &mut Cx<'_, '_>) {
    cx.actions.push(Action::OpenPlaylists(PlaylistsFrom::BuiltIn));
}

pub(super) fn open_blank(cx: &mut Cx<'_, '_>) {
    cx.actions.push(Action::OpenPlaylists(PlaylistsFrom::Blank));
}

pub(super) fn open_file(cx: &mut Cx<'_, '_>) {
    cx.actions.push(Action::OpenPlaylists(PlaylistsFrom::File));
}

pub(super) fn export(cx: &mut Cx<'_, '_>) {
    cx.actions.push(Action::DownloadPlaylists);
}

pub(super) fn add_game(cx: &mut Cx<'_, '_>) {
    cx.actions.push(Action::PickGameType);
}

/// The picture of the level with map id `map`, and what it is kept by.
pub(super) fn picture(app: &App, map: u32) -> Option<(String, Arc<Picture>)> {
    Some((format!("playlist:{map}"), app.match_level_picture(map)?))
}

/// The Live pane.
pub(super) fn live(cx: &mut Cx<'_, '_>) {
    words_in(cx.ui, "Not in the browser: h2studio signs in to Live as an admin, says what these would change for everyone and publishes them.");
    words_in(cx.ui, "Save them here and export the package, or press Download, and open that in h2studio.");
}
