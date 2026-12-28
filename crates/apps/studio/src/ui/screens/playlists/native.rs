//! What h2studio's Playlists page has of its own: Xbox Live, which serves
//! the playlists to an admin alone, and files by their dialogs. The browser
//! build has `web.rs` in its place.

use std::path::PathBuf;
use std::sync::Arc;

use live_proto::hopper::defaults;

use crate::app::live_account::{LiveAction, PLAYLISTS_NOT_ADMIN};
use crate::app::map_pack::Picture;
use crate::app::playlist_live::PlaylistLiveAction;
use crate::app::{Action, App};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::Cx;

/// The button that writes a file of them, and what it does.
pub(super) const EXPORT: (&str, &str) = ("Export…", "Writes them to a file of their own");
/// Where the game types come from.
pub(super) const GAMES: &str = "A playlist plays the game types made from a script: the built-in ones, those saved in the game and those of a file.";
/// What reads them again looks for.
pub(super) const AGAIN: &str = "Looks for game types and Forge maps saved since";

/// Why Live's own cannot be opened: the page is an admin's alone, so nothing.
pub(super) fn live_off(_app: &App) -> Option<&'static str> {
    None
}

/// Where a copy of the playlist file goes.
pub(in crate::ui) fn save_dialog(dialogs: bool, app: &App) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    let name = app.hoppers.path().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    FileDialog::new()
        .set_title("Export the playlists")
        .add_filter("Playlists", &["dat"])
        .set_file_name(name.unwrap_or_else(|| "multiplayer_hopper.dat".into()))
        .save_file()
}

/// Whether the playlists are shown: to an admin alone.
pub(super) fn may(app: &App) -> bool {
    app.live_account.is_admin()
}

/// The page of anyone else.
pub(super) fn refused(cx: &mut Cx<'_, '_>) {
    let act = Some(("The Live menu", "Opens the Live menu, where you sign in"));
    let words = PLAYLISTS_NOT_ADMIN.split(':').next().unwrap_or(PLAYLISTS_NOT_ADMIN);
    if feedback::empty(cx.ui, "playlist-not-admin", Icon::Lock, words, "Sign in to Live as an admin to change them", act, cx.room) {
        cx.actions.push(Action::Live(LiveAction::Menu));
    }
}

/// Once a frame.
pub(super) fn read(_app: &mut App) {}

/// How many playlists are not as Live has them, once that was read.
pub(super) fn differ(app: &mut App) -> Option<usize> {
    app.playlist_live.read().then(|| app.playlist_changes().len())
}

pub(super) fn open_live(cx: &mut Cx<'_, '_>) {
    cx.actions.push(Action::PlaylistLive(PlaylistLiveAction::Open));
}

pub(super) fn open_built_in(cx: &mut Cx<'_, '_>) {
    cx.actions.push(Action::NewDefaultHopper);
}

pub(super) fn open_blank(cx: &mut Cx<'_, '_>) {
    cx.actions.push(Action::NewHopper);
}

pub(super) fn open_file(cx: &mut Cx<'_, '_>) {
    let asked = FileDialog::new().set_title("Open playlists").add_filter("Playlists", &["dat"]);
    cx.actions.extend(asked.pick_file().map(Action::OpenHopper));
}

pub(super) fn export(cx: &mut Cx<'_, '_>) {
    cx.actions.extend(save_dialog(cx.studio.dialogs, cx.app).map(Action::ExportPlaylist));
}

pub(super) fn add_game(cx: &mut Cx<'_, '_>) {
    let asked = FileDialog::new().set_title("Add a game type").add_filter("Game type", &[variants::portable::EXTENSION]);
    cx.actions.extend(asked.pick_file().map(Action::LoadVariantFile));
}

/// The picture of the level with map id `map`, and what it is kept by.
pub(super) fn picture(app: &App, map: u32) -> Option<(String, Arc<Picture>)> {
    let file = defaults::map_file(map)?;
    Some((format!("playlist:{file}"), app.halo2_card(file)?.picture.clone()?))
}

pub(super) use super::live::draw as live;
