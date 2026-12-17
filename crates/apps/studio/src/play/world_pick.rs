//! The World's `world.pick` calls on the paired game
//! (docs/apps/studio/world-pick.md): once a frame the one call
//! `app::world_pick::WorldPicks::next_call_in` gives (a click first, else the
//! pointer's newest point), and its answer back to the hover or the click.
//! One call is in flight at a time, so a moving pointer never queues
//! behind its own old points and the game is asked only while Studio's
//! pointer is over its picture.
use agent_proto_render::method::WORLD_PICK;
use serde_json::Value;

use super::Play;
use super::link::Purpose;
use crate::app::App;

impl Play {
    /// Once a frame: the next `world.pick`, if any.
    pub(super) fn world_pick_pump(&mut self, app: &mut App, now: std::time::Instant) {
        let rect = super::pane_size::pick_rect(app);
        let w = &mut app.pairing.world_pick;
        if !self.is_paired() || self.game_load().is_some() || self.map().is_none() || self.map() != app.session.map_name() {
            w.forget();
            return;
        }
        if self.methods.is_none() {
            return;
        }
        if !self.has_method(WORLD_PICK) {
            if w.pointer.is_some() || w.click.is_some() {
                w.note = Some(format!("the game does not offer {WORLD_PICK}"));
            }
            w.forget();
            return;
        }
        if let Some((serial, params)) = w.next_call_in(now, rect) {
            self.call(WORLD_PICK, params, Purpose::WorldPick(serial));
        }
    }

    /// The game's answer to one `world.pick`: a hover's is kept for the
    /// viewport, a click's is selected.
    pub(super) fn world_pick_answer(&mut self, app: &mut App, serial: u64, result: Result<Value, agent_proto::RpcError>) {
        let result = result.map_err(|e| format!("{WORLD_PICK}: {}", e.message));
        if let Some(answer) = app.pairing.world_pick.answered(serial, result) {
            app.land_world_click(answer);
        }
        crate::perf::keep_drawing("world pick");
    }
}
