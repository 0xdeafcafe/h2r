//! The front document's preview in the one session: Game > Preview in
//! game (`app::commands::catalogue`, `preview-in-game`) runs
//! [`Action::PreviewInGame`], the command `game.preview` runs
//! (docs/apps/studio/game-view.md); a sound's own button asks [`in_game`].

use crate::app::{Action, App, Doc};

pub(super) fn in_game(app: &App, doc: Option<Doc>) -> Result<Action, String> {
    let doc = doc.ok_or("no document is open")?;
    app.in_game_available(doc)?;
    Ok(Action::PreviewInGame(Some(doc)))
}
