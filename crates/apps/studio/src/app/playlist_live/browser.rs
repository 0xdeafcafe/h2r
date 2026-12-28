//! The page's calls to Live for its playlists (docs/apps/studio-web/web-editor.md,
//! "Live"). The answer comes in a later frame, so each call is in two parts,
//! and what the second one needs waits with [`Asked`] or [`Replacing`].

use super::PlaylistLiveAction;
use crate::app::App;
use crate::app::live_account::{PLAYLISTS_NOT_ADMIN, Replaced, Served};

/// What the playlists Live serves are read for.
pub(in crate::app) enum Asked {
    Open,
    Compare,
    /// These, which were kept here, go back in their place.
    PutBack(Served),
}

/// What is on its way to Live in place of the playlists it serves.
pub(in crate::app) enum Replacing {
    /// The open ones, as they were at the press, and how many that changes.
    Publish { next: Served, changed: usize },
    /// The ones that were kept here.
    PutBack(Served),
}

impl App {
    /// [`crate::app::Action::PlaylistLive`]. What is refused at once is said,
    /// and the rest when Live has answered.
    pub(in crate::app) fn run_playlist_live(&mut self, action: PlaylistLiveAction) {
        if let Err(why) = self.ask_playlist_live(action) {
            self.playlists_told(Err(why));
        }
    }

    fn ask_playlist_live(&mut self, action: PlaylistLiveAction) -> Result<(), String> {
        if !self.live_account.is_admin() {
            return Err(PLAYLISTS_NOT_ADMIN.to_owned());
        }
        match action {
            // Those with changes stay the first time, which was said.
            PlaylistLiveAction::Open if !self.playlists_give_way() => Ok(()),
            PlaylistLiveAction::Open => self.live_account.read_playlists(Asked::Open),
            PlaylistLiveAction::Compare if !self.hoppers.is_open() => Err("Open some playlists first".to_owned()),
            PlaylistLiveAction::Compare => self.live_account.read_playlists(Asked::Compare),
            PlaylistLiveAction::Publish => {
                let (hash, next, changed) = self.playlists_to_publish()?;
                self.live_account.replace_playlists(&hash, Replacing::Publish { next, changed })
            }
            PlaylistLiveAction::PutBack => {
                let old = self.kept_playlists()?;
                self.live_account.read_playlists(Asked::PutBack(old))
            }
        }
    }

    /// Live answered with the playlists it serves, or did not.
    pub(in crate::app) fn playlists_served(&mut self, what: Asked, served: Result<Served, String>) {
        let done = match (what, served) {
            (_, Err(why)) => Err(why),
            (Asked::Open, Ok(served)) => self.open_served_playlists(served),
            (Asked::Compare, Ok(served)) => self.playlists_compared(served),
            (Asked::PutBack(old), Ok(now)) => {
                let sent = Self::playlists_to_put_back(&now, &old)
                    .and_then(|hash| self.live_account.replace_playlists(&hash, Replacing::PutBack(old)));
                match sent {
                    // Told once Live took them.
                    Ok(()) => return,
                    Err(why) => Err(why),
                }
            }
        };
        self.playlists_told(done);
    }

    fn open_served_playlists(&mut self, served: Served) -> Result<String, String> {
        // What was changed while Live answered is not dropped.
        if !self.playlists_give_way() {
            return Err("The open playlists have changes that are not saved, so those on Live were not opened".to_owned());
        }
        self.hoppers.open_served(&served.bytes, &served.table)?;
        self.playlists_seen(served)?;
        self.playlists_from_live();
        Ok("Opened the playlists Live serves".to_owned())
    }

    /// Live took what was sent, or did not.
    pub(in crate::app) fn playlists_replaced(&mut self, what: Replacing, done: Result<Replaced, String>) {
        let done = done.and_then(|done| match what {
            Replacing::Publish { next, changed } => self.playlists_published(next, changed, done),
            Replacing::PutBack(old) => self.playlists_are_back(old, done),
        });
        self.playlists_told(done);
    }
}
