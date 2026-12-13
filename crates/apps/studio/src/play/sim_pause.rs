//! Pause during Play (docs/apps/studio/editor-play.md, "Pause and the
//! Spartan"): the own game's simulation is unmounted in place (`sim.mount`,
//! no ticks, the picture held live), the Spartan is kept as a figure, and
//! the World's camera leaves his head for the free editor camera
//! (`play::fly_out`) to look around and edit the frozen moment. Resume
//! mounts it again: the game goes on from the same tick with the player in
//! control.
//!
//! ```text
//!  Playing --Pause--> read the Spartan -> unmount, Editor camera --Resume--> mount, Spartan's view
//!                              |
//!                              +--Stop--> unmount stays, the World is Studio's drawing (the figure stands in it)
//! ```

use serde_json::json;

use super::figure::Then;
use super::link::Purpose;
use super::warm::PlayState;
use super::{Play, SIM_MOUNT, camera};
use crate::App;

impl Play {
    /// Whether a Pause can freeze the own game's simulation in place: the
    /// game Studio started plays, offers `sim.mount` and is not paused.
    pub fn can_pause_sim(&self, app: &App) -> bool {
        self.rests() && !self.sim_paused && !app.pairing.held && app.pairing.play_state == PlayState::Playing
    }

    /// Whether the own game is paused in place.
    pub fn sim_paused(&self) -> bool {
        self.sim_paused
    }

    /// Pause (the bar, `P`, `game.pause`): in place when the game can rest,
    /// else the game's own `session.pause`.
    pub(super) fn pause_request(&mut self, app: &mut App) {
        if self.sim_paused || self.figure_wait.is_some() {
            return;
        }
        if self.can_pause_sim(app) {
            self.keep_figure(app, Then::Pause);
        } else {
            self.pause();
        }
    }

    /// Resume: mounts a game paused in place, else the game's own resume.
    pub(super) fn resume_request(&mut self, app: &mut App) {
        if self.sim_paused {
            self.resume_sim(app);
        } else {
            self.resume();
        }
    }

    /// The Spartan is kept: unmount, hand the World's camera to the editor
    /// and the keyboard back to Studio.
    pub(super) fn finish_pause(&mut self, app: &mut App) {
        self.sim_paused = true;
        self.call(SIM_MOUNT, json!({"mounted": false}), Purpose::Control("mount"));
        app.pairing.view.choose(camera::Mode::Editor, None);
        app.pairing.input.request_release();
    }

    /// Mount a game paused in place: the Spartan is live again (the figure
    /// goes) and the World shows his view.
    fn resume_sim(&mut self, app: &mut App) {
        self.sim_paused = false;
        app.pairing.figure = None;
        // A step still running is dropped, so its burst ends here.
        self.end_step("the game resumed before the step ended", true);
        self.call(SIM_MOUNT, json!({"mounted": true}), Purpose::Control("mount"));
        app.pairing.view.choose(camera::Mode::Player, None);
    }
}
