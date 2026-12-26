//! The paired game's `water.reload` and `water.state` for the Water tool
//! (docs/apps/studio/water.md, "In the game"): an edit sets
//! `app.water.reload_outbox`, the pump sends it once the game's methods are
//! in, and the answer is the tool's reload line (`app::water::Reload`). The
//! game's loader lays the package's surfaces into the level's water; it
//! needs no word of what they are.
use serde_json::{Value, json};
use std::time::{Duration, Instant};

use super::Play;
use super::link::Purpose;
use crate::App;
use crate::app::water::Reload;

impl Play {
    /// Sends the queued reload and state asks, or says why they can't go.
    /// With no game paired nothing is asked: the game's next load of the
    /// map reads the package.
    pub(super) fn send_water(&mut self, app: &mut App) {
        app.water_keep_up();
        // A game still on another level, or loading this one, has nothing to
        // say of it yet.
        let here = self.game_load().is_none() && self.map().is_some_and(|map| app.water_target().is_ok_and(|(_, open)| open.eq_ignore_ascii_case(&crate::app::water::bare(map))));
        // A paired game is asked once per level which looks its water has,
        // whatever tool is in hand: the Level pane counts them.
        if here && !app.water.looks_asked && app.water.game_looks.is_empty() && self.is_paired() && self.methods.is_some() {
            app.water.looks_asked = true;
            app.water.state_outbox = true;
        }
        if here && app.water.retry_state.is_some_and(|at| at <= Instant::now()) {
            app.water.retry_state = None;
            app.water.state_outbox = true;
        }
        if !app.water.reload_outbox && !app.water.state_outbox && app.water.pick_ray.is_none() {
            return;
        }
        if !self.is_paired() {
            app.water.pick_ray = None;
            app.water.looks_asked = false;
            app.water.reload_outbox = false;
            app.water.state_outbox = false;
            app.water.reload = Reload::Idle;
            return;
        }
        if self.methods.is_none() {
            // Paired, the method list not in yet: ask once it is.
            return;
        }
        if let Some(ray) = app.water.pick_ray.take()
            && app.water.on && self.has_method(agent_proto::method::WATER_STATE)
        {
            app.water.pick_serial = app.water.pick_serial.wrapping_add(1);
            // A click on the bank must not pick a second lake behind it.
            let limit = app.session.surface_hit_visible(&ray, &app.layers).map(|p| {
                let v = scenario_edit::geometry::sub(p, ray.origin);
                scenario_edit::geometry::dot(v, ray.dir) / scenario_edit::geometry::dot(ray.dir, ray.dir)
            });
            self.call(agent_proto::method::WATER_STATE,
                json!({"ray":{"origin":ray.origin,"dir":ray.dir}}),
                Purpose::WaterPick(app.session.world_rev(), app.water.pick_serial, limit));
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

    pub(super) fn water_pick_answer(&mut self, app: &mut App, world: u64, serial: u64, limit: Option<f32>, result: Result<Value, agent_proto::RpcError>) {
        if !app.water.on || app.session.world_rev() != world || serial != app.water.pick_serial
            || app.water.drag.is_some() || app.water.pick_ray.is_some() {
            return;
        }
        let Ok(state) = result else { return };
        let Some(map) = state["map"].as_str() else { return };
        if !app.water_target().is_ok_and(|(_, open)| open.eq_ignore_ascii_case(&crate::app::water::bare(map))) {
            return;
        }
        app.water_take_state(&state);
        if let Some(id) = visible_hit(&state, limit)
            && let Err(why) = app.water_select_builtin(id) {
            app.info(why);
        }
    }

    pub(super) fn water_reload_answer(&mut self, app: &mut App, result: Result<Value, agent_proto::RpcError>) {
        match result {
            Ok(state) => {
                app.water.reload = Reload::Done;
                app.water_take_state(&state);
                // The reload answer describes the previous BSP.
                app.water.retry_state = Some(Instant::now() + Duration::from_secs(1));
            }
            Err(e) => {
                app.error(format!("water.reload: {}", e.message));
                app.water.reload = Reload::Refused(e.message);
            }
        }
    }

    pub(super) fn water_state_answer(&mut self, app: &mut App, result: Result<Value, agent_proto::RpcError>) {
        match result {
            Ok(state) => {
                app.water_take_state(&state);
                if state["loaded"] == false || state["map"].as_str().is_some_and(|map|
                    !app.water_target().is_ok_and(|(_, open)| open.eq_ignore_ascii_case(&crate::app::water::bare(map)))) {
                    app.water.retry_state = Some(Instant::now() + Duration::from_secs(1));
                }
            }
            Err(e) => app.info(format!("game: water.state: {}", e.message)),
        }
    }
}

fn visible_hit(state: &Value, limit: Option<f32>) -> Option<&str> {
    let hit = &state["hit"];
    let distance = hit["distance"].as_f64()? as f32;
    if !distance.is_finite() || distance < 0. || limit.is_some_and(|l| distance > l + 0.01) {
        return None;
    }
    hit["id"].as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_bank_hides_water_but_the_water_mesh_can_be_the_level_hit() {
        let state = json!({"hit":{"id":"lake","distance":2.0}});
        assert_eq!(visible_hit(&state,None),Some("lake"));
        assert_eq!(visible_hit(&state,Some(2.)),Some("lake"));
        assert_eq!(visible_hit(&state,Some(1.)),None);
        assert_eq!(visible_hit(&json!({"hit":null}),None),None);
    }
}
