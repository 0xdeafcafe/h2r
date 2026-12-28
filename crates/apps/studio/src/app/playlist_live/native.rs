//! h2studio's calls to Live for its playlists, each of which waits for the
//! answer: the agent API's callers want it.

use super::PlaylistLiveAction;
use crate::app::live_account::PLAYLISTS_NOT_ADMIN;
use crate::app::{App, Doc, ToolKind};

impl App {
    /// [`crate::app::Action::PlaylistLive`].
    pub(in crate::app) fn run_playlist_live(&mut self, action: PlaylistLiveAction) {
        let done = if self.live_account.admin_now() {
            match action {
                PlaylistLiveAction::Open => self.playlist_live_open(),
                PlaylistLiveAction::Compare => self.playlist_live_compare(),
                PlaylistLiveAction::Publish => self.playlist_live_publish(),
                PlaylistLiveAction::PutBack => self.playlist_live_put_back(),
            }
        } else {
            Err(PLAYLISTS_NOT_ADMIN.to_owned())
        };
        self.playlists_told(done);
    }

    fn playlist_live_open(&mut self) -> Result<String, String> {
        let served = self.live_account.read_playlists()?;
        self.hoppers.open_served(&served.bytes, &served.table)?;
        self.playlists_seen(served)?;
        self.set_tab_item(Doc::Playlists, None, None);
        self.hopper_selected = 0;
        self.hopper_preset = None;
        self.tool = ToolKind::Playlists;
        self.refresh_playlist_sources();
        Ok("Opened the playlists Live serves".to_owned())
    }

    fn playlist_live_compare(&mut self) -> Result<String, String> {
        if !self.hoppers.is_open() {
            return Err("Open the playlists Live serves first".to_owned());
        }
        let served = self.live_account.read_playlists()?;
        self.playlists_compared(served)
    }

    fn playlist_live_publish(&mut self) -> Result<String, String> {
        let (hash, next, changed) = self.playlists_to_publish()?;
        let done = self.live_account.replace_playlists(&hash, &next)?;
        self.playlists_published(next, changed, done)
    }

    fn playlist_live_put_back(&mut self) -> Result<String, String> {
        let old = self.kept_playlists()?;
        let now = self.live_account.read_playlists()?;
        let hash = Self::playlists_to_put_back(&now, &old)?;
        let done = self.live_account.replace_playlists(&hash, &old)?;
        self.playlists_are_back(old, done)
    }
}
