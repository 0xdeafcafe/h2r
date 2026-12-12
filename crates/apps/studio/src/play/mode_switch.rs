//! The Edit/Play switch (docs/apps/studio/editor-play.md, "Edit and Play"):
//! one key (P), one bar button and `game.mode` move between **Edit** (the
//! free editor camera, the Spartan frozen where he stands, the simulation
//! unmounted) and **Play** (the Spartan's view, the simulation mounted).
//! It is the pause/resume path of `play::sim_pause` (same tick, same
//! Spartan, never a relaunch) and, with no Spartan yet or on "Spartan to
//! camera", Walk here.
//!
//! ```text
//!  Edit --Play--> paused Spartan: resume      no Spartan (or here): walk here
//!  Play --Edit--> pause in place
//! ```

use super::Play;
use super::warm::PlayState;
use crate::App;

/// What a switch does, from where the game stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// Walk here: the Spartan at the camera's ground point, simulation mounted.
    Walk,
    /// Mount the simulation of the paused Spartan again.
    Resume,
    /// Unmount it in place.
    Pause,
    /// Already there.
    Stay,
}

/// The one rule: `want_play` is the mode asked for, `here` the Spartan to
/// camera, `playing` whether the Spartan is live now, `frozen` whether he is
/// paused in place.
pub fn decide(want_play: bool, here: bool, playing: bool, frozen: bool) -> Switch {
    match (want_play, playing) {
        (true, _) if here => Switch::Walk,
        (true, true) => Switch::Stay,
        (true, false) if frozen => Switch::Resume,
        (true, false) => Switch::Walk,
        (false, true) => Switch::Pause,
        (false, false) => Switch::Stay,
    }
}

impl Play {
    /// Whether the Spartan is live: Studio's game plays and nothing holds
    /// the simulation.
    pub fn is_playing(&self, app: &App) -> bool {
        app.pairing.play_state == PlayState::Playing && !self.paused && !self.sim_paused() && !app.pairing.held
    }

    /// The mode shown now, `"play"` or `"edit"`.
    pub fn mode_name(&self, app: &App) -> &'static str {
        if self.is_playing(app) { "play" } else { "edit" }
    }

    /// What asking for `want_play` (and `here`) does now.
    pub fn mode_switch(&self, app: &App, want_play: bool, here: bool) -> Switch {
        decide(want_play, here, self.is_playing(app), self.sim_paused())
    }

    /// Carry out `Request::Mode`.
    pub(super) fn mode_request(&mut self, app: &mut App, want_play: bool, here: bool) {
        match self.mode_switch(app, want_play, here) {
            Switch::Walk => self.walk_here(app, None),
            Switch::Resume => self.resume_request(app),
            Switch::Pause => self.pause_request(app),
            Switch::Stay => {}
        }
    }
}
