//! A screen of the menus' map opened in the game (`app::ui_flow::in_game`):
//! the files as they are edited here go first, by `ui.reload`, and then the
//! game's `ui.open`.

use agent_proto::RpcError;
use agent_proto::method::{UI_OPEN, UI_RELOAD};
use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use crate::App;
use crate::app::ui_flow::in_game::Ask;

impl Play {
    /// Once a frame: what was asked goes to the game.
    pub(super) fn menu_open_pump(&mut self, app: &mut App) {
        let Some(ask) = app.ui_screens.in_game.take() else { return };
        if let Err(why) = self.menu_open(&ask) {
            app.flow_opened(Err(why));
        }
    }

    fn menu_open(&self, ask: &Ask) -> Result<(), String> {
        if !self.is_paired() {
            return Err("no game is there".to_owned());
        }
        self.require_method(UI_OPEN)?;
        if !ask.files.is_empty() {
            self.require_method(UI_RELOAD)?;
            self.call(UI_RELOAD, json!({ "screens": ask.files }), Purpose::MenuOpen);
        }
        self.call(UI_OPEN, json!({ "screen": ask.screen }), Purpose::MenuOpen);
        Ok(())
    }

    pub(super) fn menu_open_answer(&mut self, app: &mut App, method: &str, result: Result<Value, RpcError>) {
        match (method, result) {
            (UI_RELOAD, Ok(_)) => {}
            (UI_RELOAD, Err(why)) => app.error(format!("The game shows its own files of the screens: {}", why.message)),
            (_, result) => app.flow_opened(result.map(drop).map_err(|why| why.message)),
        }
    }
}
