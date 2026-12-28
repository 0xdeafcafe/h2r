//! The Game view's line to the game that plays in the page
//! (docs/apps/studio-web/web-play.md, "The console"): its agent API, by the
//! calls the page makes of the game's worker.

use serde_json::Value;

use super::There;
use crate::app::App;

pub(super) const NONE: &str = "No game is playing. Press Play to use Game commands.";

/// Only the desktop's tests show a made-up game.
pub(super) fn stand_in(_: &App) -> bool {
    false
}

pub(super) fn there(app: &App) -> Option<There> {
    let game = &app.pairing.game;
    game.running().then(|| {
        let level = game.map().to_owned();
        There { session: format!("{}:{level}", game.run()), level, local: false, paused: game.paused() }
    })
}

/// The number of a call that is out.
pub(super) struct Reply(u32);

impl Reply {
    pub(super) fn take(&self, app: &mut App) -> Option<Result<Value, String>> {
        app.pairing.game.answer(self.0)
    }
}

pub(super) fn ask(app: &mut App, method: &'static str, params: Value) -> Option<Reply> {
    app.pairing.game.call_apart(method, params).map(Reply)
}
