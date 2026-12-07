//! The paired game's `lighting.reload` after a Environment tool bake
//! (docs/apps/studio/light-lens.md, "Bake"): a finished bake or the tool's
//! **Reload game** sets `app.light_bake.reload_outbox`; the pump sends it
//! once the game's methods are in, and the answer is the tool's reload
//! line (`app::light_bake::Reload`).
use serde_json::Value;

use super::Play;
use super::link::Purpose;
use crate::App;
use crate::app::light_bake::Reload;

impl Play {
    /// Sends the queued reload, or says why it can't go. A bake that ends
    /// with no game paired asks nothing.
    pub(super) fn send_lighting_reload(&mut self, app: &mut App) {
        app.light_bake_settle();
        if !app.light_bake.reload_outbox || (self.is_paired() && self.methods.is_none()) {
            // Paired, the method list not in yet: ask once it is.
            return;
        }
        app.light_bake.reload_outbox = false;
        let method = agent_proto::method::LIGHTING_RELOAD;
        app.light_bake.reload = if !self.is_paired() {
            // No game to tell: its next load of the map reads the bundle.
            Reload::Idle
        } else if !self.has_method(method) {
            Reload::Refused("the paired game has no lighting.reload (a build without the native renderer)".into())
        } else {
            self.call(method, Value::Null, Purpose::LightingReload);
            Reload::Sending
        };
    }

    pub(super) fn lighting_reload_answer(&mut self, app: &mut App, result: Result<Value, agent_proto::RpcError>) {
        app.light_bake.reload = match result {
            Ok(state) => {
                app.info("game: lighting.reload: the active BSP reloads with the new lightmaps");
                Reload::Done(state)
            }
            Err(e) => {
                app.error(format!("lighting.reload: {}", e.message));
                Reload::Refused(e.message)
            }
        };
    }
}
