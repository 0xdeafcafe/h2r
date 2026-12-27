//! The front document's preview in the one session: Game > Preview in
//! game (`app::commands::catalogue`, `preview-in-game`) runs
//! [`Action::PreviewInGame`], the command `game.preview` runs
//! (docs/apps/studio/game-view.md); a sound's own button asks [`in_game`].

use crate::app::shortcuts::Command;
use crate::app::{Action, App, Doc};
use crate::ui::kit::tips::Bound;

/// The key of a button that previews `doc`: it previews the document in
/// front, so there is none while that is another.
pub(super) fn key(app: &App, doc: Doc) -> Bound {
    if app.front_doc() == Some(doc) { Bound::Shell(Command::PreviewInGame) } else { Bound::None }
}

pub(super) fn in_game(app: &App, doc: Option<Doc>) -> Result<Action, String> {
    let doc = doc.ok_or("no document is open")?;
    if let Some(why) = app.in_game_off(doc) {
        return Err(why);
    }
    Ok(Action::PreviewInGame(Some(doc)))
}
