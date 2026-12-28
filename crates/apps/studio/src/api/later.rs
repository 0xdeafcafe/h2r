//! Calls that wait for something ick reads behind the window: the tags of
//! every level while the Index is built ([`Behind::Index`]) and a clean-up
//! of the workspace ([`Behind::Prune`]). The call is put by, the others go
//! on, and it runs again and is answered once what it waits for is in. Its
//! client is told what that is meanwhile ([`super::doing`]).
//!
//! A build of the Index can take minutes, so only a client that asked for
//! progress waits for it: any other is answered NOT_YET at once, with how
//! far the build is, and asks again itself. A copy of a tag and a tag brought
//! into a level ([`MADE_LATER`]) wait for every client. When the reading
//! fails the call runs again too, and is answered with why.

use super::doing::{Doing, doing};
use super::{m, server};
use crate::app::App;
use crate::app::side_reads::Behind;

/// What is made once the tags are in, whoever asked. Neither has written
/// anything when it finds them unread.
const MADE_LATER: [&str; 2] = [m::TAG_NEW_FROM, m::TAG_TAKE];

pub(super) struct Later {
    call: server::Incoming,
    behind: Behind,
    /// What its client is told, and the telling.
    told: Option<(String, Doing)>,
}

/// What a wait for `behind` is, in words that follow "Studio is"; none when
/// it is over.
fn waits(app: &App, behind: Behind) -> Option<String> {
    match behind {
        Behind::Index => {
            let index = app.index_status();
            app.levels_being_read().then(|| match (index["maps_done"].as_u64(), index["maps_total"].as_u64()) {
                (Some(done), Some(of @ 1..)) => format!("reading the tags of every level, {done} of {of}"),
                _ => "reading the tags of every level".to_owned(),
            })
        }
        Behind::Prune => app.workspace_pruning().then(|| "cleaning up the workspace".to_owned()),
    }
}

impl Later {
    /// Puts by a call that `failed` on something still being read, or gives
    /// it back to be answered.
    pub(super) fn take(app: &mut App, call: server::Incoming, failed: bool) -> Result<Later, server::Incoming> {
        let stays = |behind| behind != Behind::Index || call.request.progress || MADE_LATER.contains(&call.request.method.as_str());
        match app.reads.behind.take() {
            Some(behind) if failed && call.request.id.is_some() && stays(behind) => {
                let mut later = Later { call, behind, told: None };
                later.tell(app);
                Ok(later)
            }
            _ => Err(call),
        }
    }

    fn tell(&mut self, app: &App) {
        let now = waits(app, self.behind);
        if now.as_deref() != self.told.as_ref().map(|(what, _)| what.as_str()) {
            self.told = None;
            self.told = now.map(|what| (what.clone(), doing(what)));
        }
    }

    /// The call once it can be answered, or this again. One whose client has
    /// hung up asks for nothing any more, but a clean-up's answer is taken.
    pub(super) fn settle(mut self, app: &App) -> Result<Option<server::Incoming>, Later> {
        if self.behind == Behind::Index && self.call.abandoned() {
            return Ok(None);
        }
        self.tell(app);
        if self.told.is_some() { Err(self) } else { Ok(Some(self.call)) }
    }
}
