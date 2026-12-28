//! What the Changes pane asks of the edits made during play
//! (`app::play_changes`), in the window and in the page.

use super::changes;
use crate::app::App;

/// What was done to the open level since it was saved, the newest first, but
/// for what was changed during play.
pub(super) fn level_steps(app: &mut App) -> impl Iterator<Item = (u64, String)> {
    let during = app.during_play();
    app.unsaved_level_steps().filter(move |(serial, _)| !during.has(*serial))
}

/// What was changed during play, and not kept or put back since.
pub(super) fn during_play(app: &mut App) -> changes::DuringPlay {
    let during = app.during_play();
    changes::DuringPlay {
        changes: during.rows.iter().map(|row| changes::Played { id: row.id, name: row.name.clone(), off: row.off.clone(), redo: row.redo, go: row.go() }).collect(),
        others: during.others,
        sky: during.sky,
    }
}

/// Keeps change `id`, or all that was changed during play.
pub(super) fn keep_played(app: &mut App, id: Option<u64>) {
    app.keep_played(id);
}

/// Puts change `id` back, or all that was changed during play. One that
/// can't be says why.
pub(super) fn put_back_played(app: &mut App, id: Option<u64>) {
    match id {
        Some(id) => {
            if let Err(why) = app.put_back_played(id) {
                app.error(why);
            }
        }
        None => {
            app.put_back_all_played();
        }
    }
}
