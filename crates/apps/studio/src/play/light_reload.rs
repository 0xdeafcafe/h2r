//! The paired game's `lighting.reload` after a Environment tool bake
//! (docs/apps/studio/light-lens.md, "Bake"): a finished bake sets `app.light_bake.reload_outbox`; the pump sends it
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
        let job = app.light_bake.reload_for.take();
        let method = agent_proto::method::LIGHTING_RELOAD;
        let other_map = self.is_paired().then(|| app.light_bake.reload_refusal(job, self.map())).flatten();
        app.light_bake.reload = if !self.is_paired() {
            // No game to tell: its next load of the map reads the bundle.
            Reload::Idle
        } else if let Some(why) = other_map {
            // A reload only applies to its own map: the game's world is
            // of another, and its next load of the baked map reads the
            // bundle.
            if let Some(job) = job {
                app.light_bake.skip_reload(job, why.clone());
            }
            Reload::Refused(why)
        } else if !self.has_method(method) {
            Reload::Refused("the paired game has no lighting.reload (a build without the native renderer)".into())
        } else {
            app.light_bake.reload_inflight = job;
            self.call(method, Value::Null, Purpose::LightingReload);
            Reload::Sending
        };
    }

    pub(super) fn lighting_reload_answer(&mut self, app: &mut App, result: Result<Value, agent_proto::RpcError>) {
        app.light_bake.reload = match result {
            Ok(state) => {
                app.info("game: lighting.reload: the active BSP swaps in the new lightmaps");
                if let Some(job) = app.light_bake.reload_inflight.take() {
                    app.light_bake_applied(job);
                }
                Reload::Done(state)
            }
            Err(e) => {
                app.light_bake.reload_inflight = None;
                app.error(format!("lighting.reload: {}", e.message));
                Reload::Refused(e.message)
            }
        };
    }
}
