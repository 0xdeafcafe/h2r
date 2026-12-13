//! The physics inspector's calls on the paired game
//! (docs/apps/studio/physics-lab.md): `havok.bodies`, `havok.contacts`,
//! `world.object` and `world.query`, a cycle at a time, only while the
//! panel is drawn or an agent asked lately. The state and what the answers
//! mean are `app::physics_lab`'s.

use std::time::Instant;

use serde_json::Value;

use super::Play;
use super::link::Purpose;
use crate::app::App;
use crate::app::physics_lab::Key;

impl Play {
    /// Once a frame: the level followed, and the next cycle's calls when
    /// the inspector is looked at.
    pub(super) fn physics_lab_pump(&mut self, app: &mut App, now: Instant) {
        let loading = self.game_load().is_some();
        let wanted = app.physics_lab.take_wanted(now);
        if !self.is_paired() {
            app.physics_lab.follow(None);
            return;
        }
        // A load ends what was read: nothing old shows over the new level.
        if loading {
            app.physics_lab.follow(None);
            return;
        }
        let key = self.map().map(|map| Key {
            pairing: self.pairing_id,
            map: map.to_owned(),
            activation: self.status_activation.unwrap_or(0),
        });
        app.physics_lab.follow(key);
        if !wanted {
            return;
        }
        let tick = self
            .status
            .as_ref()
            .map_or(0, |s| s.at.tick.unwrap_or(s.at.ticks));
        if let Some((id, asks)) = app.physics_lab.begin(now, tick, |m| self.has_method(m)) {
            for (method, params) in asks {
                self.call(method, params, Purpose::PhysicsLab(id));
            }
        }
    }

    /// The game's answer to one call of cycle `id`.
    pub(super) fn physics_lab_answer(
        &mut self,
        app: &mut App,
        id: u64,
        method: &str,
        result: Result<Value, agent_proto::RpcError>,
    ) {
        app.physics_lab
            .answer(id, method, result.map_err(|e| (e.code, e.message)));
    }
}
