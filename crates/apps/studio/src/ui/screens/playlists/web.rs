//! What the browser's Playlists page has of its own: the page's files, and
//! Live by the account the site has signed in. h2studio's is `native.rs`
//! (docs/apps/studio/design/playlists.md, "In the browser").

use std::sync::Arc;

use crate::app::live_account::{LiveAction, Standing};
use crate::app::map_pack::Picture;
use crate::app::playlist_live::PlaylistLiveAction;
use crate::app::{Action, App, PlaylistsFrom};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::Cx;

/// The button that gives the visitor a file of them, and what it does.
pub(super) const EXPORT: (&str, &str) = ("Download", "Gives you their file, and one of the Forge maps they play");
/// Where the game types come from.
pub(super) const GAMES: &str = "A playlist plays the game types made from a script: the built-in ones and those of a file.";
/// What reads them again looks for.
pub(super) const AGAIN: &str = "Looks for Forge maps your packages got since";

/// Whether the playlists are shown. Anyone may make some; Live's own are its
/// admins'.
pub(super) fn may(_app: &App) -> bool {
    true
}

pub(super) fn refused(_cx: &mut Cx<'_, '_>) {}

/// Once a frame: the levels of the disc, by name and picture, and who is
/// signed in.
pub(super) fn read(app: &mut App) {
    app.read_match_levels();
    app.live_account.entry();
}

/// Why Live's own cannot be opened.
pub(super) fn live_off(app: &App) -> Option<&'static str> {
    match app.live_account.entry_ref() {
        _ if app.live_account.busy() => Some("Another Live request is in progress"),
        _ if app.live_account.is_admin() => None,
        Some(_) => Some("Live gives these to its admins, and the account this site has signed in is not one"),
        None => Some("Sign in to Live on this site as an admin first: Tools > Live account"),
    }
}

/// How many playlists are not as Live has them, once that was read.
pub(super) fn differ(app: &mut App) -> Option<usize> {
    app.playlist_live.read().then(|| app.playlist_changes().len())
}

pub(super) fn open_live(cx: &mut Cx<'_, '_>) {
    cx.actions.push(Action::PlaylistLive(PlaylistLiveAction::Open));
}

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

/// The Changes dock: an admin's, and for anyone else why it is empty.
pub(super) fn live(cx: &mut Cx<'_, '_>) {
    let (title, words, act) = match cx.app.live_account.standing() {
        Standing::Admin(_) => return super::live::draw(cx),
        Standing::Asking => ("Asking who is signed in".to_owned(), "", None),
        Standing::SignedOut => (
            "Nobody is signed in to Live here".to_owned(),
            "Sign in on this site as an admin to compare these playlists with Live and publish them. Download gives you their file",
            Some(("Sign in", "Opens this site's sign-in in a new tab")),
        ),
        Standing::Unsaid(who) => (
            format!("Live did not say whether {who} is an admin"),
            "Only an admin compares and publishes playlists",
            Some(("Ask again", "Asks Live who is signed in and what it may do")),
        ),
        Standing::Player(who) => (
            format!("{who} is not an admin on Live"),
            "Only an admin compares and publishes playlists. Download gives you their file",
            Some(("Live account", "Opens this site's sign-in in a new tab, for another account")),
        ),
    };
    let unsaid = matches!(cx.app.live_account.standing(), Standing::Unsaid(_));
    if feedback::empty(cx.ui, "playlist-live-account", Icon::Lock, &title, words, act, cx.room) {
        cx.actions.push(Action::Live(if unsaid { LiveAction::Look } else { LiveAction::Menu }));
    }
}
