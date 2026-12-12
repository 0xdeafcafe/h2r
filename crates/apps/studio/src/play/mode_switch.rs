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
//!  session paused (mounted) --Play--> the game's own resume, nothing else moves
//! ```
//!
//! [`Rest`] is what the simulation is doing and [`Stance`] what a caller
//! that needs the game held (the cinematic seek) may do with it: one
//! predicate for an owned, current, ready, writable game, with a real
//! session pause kept apart from the unmounted (Edit) state, which still
//! services calls. `game.status` publishes the stance.

use super::Play;
use agent_proto::discover::MapMatch;

use super::warm::PlayState;
use crate::App;

/// What the own game's simulation is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rest {
    /// No game of Studio's is up (idle or booting).
    Gone,
    /// Mounted and ticking.
    Playing,
    /// Mounted, and the game's own session is paused.
    SessionPaused,
    /// Unmounted: held at rest, paused in place or kept after Stop.
    Unmounted,
}

/// The rest from Studio's state: the lifecycle, a held start, a pause in
/// place and the game's own session pause.
pub fn rest_of(state: PlayState, held: bool, sim_paused: bool, session_paused: bool) -> Rest {
    match state {
        PlayState::Idle | PlayState::Booting => Rest::Gone,
        PlayState::Warm => Rest::Unmounted,
        PlayState::Playing if held || sim_paused => Rest::Unmounted,
        PlayState::Playing if session_paused => Rest::SessionPaused,
        PlayState::Playing => Rest::Playing,
    }
}

/// What a caller may do with the game now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stance {
    /// Not a game this editor owns, is paired to, has loaded on this map or
    /// may write to: the reason.
    Foreign(&'static str),
    /// The simulation is mounted and ticking.
    Playing,
    /// The game's own session is paused: its calls answer on the next tick.
    SessionPaused,
    /// Edit: unmounted and servicing calls.
    Edit,
}

impl Stance {
    /// The name `game.status` publishes.
    pub fn name(self) -> &'static str {
        match self {
            Stance::Foreign(_) => "foreign",
            Stance::Playing => "playing",
            Stance::SessionPaused => "session_paused",
            Stance::Edit => "edit",
        }
    }
}

/// The one predicate: `available` is the owned, paired, current, ready,
/// writable check (the reason when it fails), `rest` the simulation and
/// `session_paused` the game's own pause (which also holds an unmounted game).
pub fn stance(available: Result<(), &'static str>, rest: Rest, session_paused: bool) -> Stance {
    if let Err(why) = available {
        return Stance::Foreign(why);
    }
    match rest {
        Rest::Gone => Stance::Foreign("no game of Studio's is running"),
        Rest::Playing => Stance::Playing,
        Rest::SessionPaused => Stance::SessionPaused,
        Rest::Unmounted if session_paused => Stance::SessionPaused,
        Rest::Unmounted => Stance::Edit,
    }
}

/// What a switch does, from where the game stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// Walk here: the Spartan at the camera's ground point, simulation mounted.
    Walk,
    /// Mount the simulation of the paused Spartan again.
    Resume,
    /// The game's own session is paused: resume it, and move nothing.
    ResumeSession,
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
        self.rest(app) == Rest::Playing
    }

    /// What the own game's simulation is doing.
    pub fn rest(&self, app: &App) -> Rest {
        rest_of(app.pairing.play_state, app.pairing.held, self.sim_paused(), self.paused)
    }

    /// Why this is not a game a mode or seek call may act on: Studio's own
    /// child on the paired endpoint, its methods and status read, no load
    /// under way, the open map's (not a different one) and writable.
    pub(super) fn available(&self, app: &App) -> Result<(), &'static str> {
        if !self.is_paired() {
            Err("not paired with a game")
        } else if !self.own_view().is_some_and(|own| own.running) {
            Err("not the game Studio started")
        } else if self.methods.is_none() || self.status.is_none() {
            Err("waiting for the game's method list and status")
        } else if self.game_load().is_some() {
            Err("the game is loading a map")
        } else if self.map_match(app) == MapMatch::Different {
            Err("the game is on another map than the open one")
        } else if !self.session.is_none_or(|s| s.writes().is_ok()) {
            Err("this session takes no writes (co-op or client)")
        } else {
            Ok(())
        }
    }

    /// The shared predicate, published as `game.status`' `stance`.
    pub fn stance(&self, app: &App) -> Stance {
        stance(self.available(app), self.rest(app), self.paused)
    }

    /// The mode shown now, `"play"` or `"edit"`.
    pub fn mode_name(&self, app: &App) -> &'static str {
        if self.is_playing(app) { "play" } else { "edit" }
    }

    /// What asking for `want_play` (and `here`) does now.
    pub fn mode_switch(&self, app: &App, want_play: bool, here: bool) -> Switch {
        if want_play && !here && self.rest(app) == Rest::SessionPaused {
            return Switch::ResumeSession;
        }
        decide(want_play, here, self.is_playing(app), self.sim_paused())
    }

    /// Carry out `Request::Mode`. Whatever moves the camera or the mount
    /// is preflighted whole first: a refusal emits nothing.
    pub(super) fn mode_request(&mut self, app: &mut App, want_play: bool, here: bool) {
        match self.mode_switch(app, want_play, here) {
            Switch::Walk => self.walk_here(app, None),
            Switch::Resume => match self.available(app) {
                Ok(()) => self.resume_request(app),
                Err(why) => self.game_refusal(app, format!("Play: {why}")),
            },
            Switch::ResumeSession => {
                if let Err(why) = self.available(app) {
                    self.game_refusal(app, format!("Play: {why}"));
                } else if let Some(why) = self.controls().resume {
                    self.game_refusal(app, format!("Play: {why}"));
                } else {
                    self.resume();
                }
            }
            Switch::Pause => self.pause_request(app),
            Switch::Stay => {}
        }
    }
}
