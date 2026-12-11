//! The paired game's `water.reload` and `water.state` for the Water tool
//! (docs/apps/studio/water.md, "Placed water in the game"): an edit sets
//! `app.water.reload_outbox`, the pump sends it once the game's methods are
//! in, and the answer is the tool's reload line (`app::water::Reload`). The
//! game's loader lays the package's surfaces into the level's water; it
//! needs no word of what they are.
use serde_json::Value;

use super::Play;
use super::link::Purpose;
use crate::App;
use crate::app::water::Reload;

impl Play {
    /// Sends the queued reload and state asks, or says why they can't go.
    /// With no game paired nothing is asked: the game's next load of the
    /// map reads the package.
    pub(super) fn send_water(&mut self, app: &mut App) {
        // A paired game is asked once per level which looks its water has.
        if !app.water.looks_asked && app.water.game_looks.is_empty() && self.is_paired() && self.methods.is_some() {
            app.water.looks_asked = true;
            app.water.state_outbox = true;
        }
        if !app.water.reload_outbox && !app.water.state_outbox {
            return;
        }
        if !self.is_paired() {
            app.water.reload_outbox = false;
            app.water.state_outbox = false;
            app.water.reload = Reload::Idle;
            return;
        }
        if self.methods.is_none() {
            // Paired, the method list not in yet: ask once it is.
            return;
        }
        if std::mem::take(&mut app.water.state_outbox) && self.has_method(agent_proto::method::WATER_STATE) {
            self.call(agent_proto::method::WATER_STATE, Value::Null, Purpose::WaterState);
        }
        if std::mem::take(&mut app.water.reload_outbox) {
            let method = agent_proto::method::WATER_RELOAD;
            app.water.reload = if self.has_method(method) {
                self.call(method, Value::Null, Purpose::WaterReload);
                Reload::Sending
            } else {
                Reload::Refused("the game has no placed water (a build without the native renderer)".into())
            };
        }
    }

    pub(super) fn water_reload_answer(&mut self, app: &mut App, result: Result<Value, agent_proto::RpcError>) {
        match result {
            Ok(state) => {
                app.water.reload = Reload::Done;
                app.water_take_state(&state);
            }
            Err(e) => {
                app.error(format!("water.reload: {}", e.message));
                app.water.reload = Reload::Refused(e.message);
            }
        }
    }

    pub(super) fn water_state_answer(&mut self, app: &mut App, result: Result<Value, agent_proto::RpcError>) {
        match result {
            Ok(state) => app.water_take_state(&state),
            Err(e) => app.info(format!("game: water.state: {}", e.message)),
        }
    }
}
