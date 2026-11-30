//! The Game panel's overlays on the own game's picture
//! (docs/apps/studio/game-view.md, "Overlays"): the editor's marks drawn by the
//! game itself, as `debug.view` world lines (trigger and kill volumes,
//! barriers, spawn points, netgame flags, nav) and as `editor.marks`
//! (the selection, `play::presence`).
//!
//! In editor mode the editor's kinds are on from the start. [`Sync::step`]
//! is the whole policy over a [`Link`], so tests drive it with the invented
//! game (`play::testing::StageGame`); `Play::drive_overlays` runs it once a
//! frame over the real link without waiting on the answer.

use agent_proto::debug::{self, View};
use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use super::stage::Link;
use crate::App;

/// The views an editor-mode game starts with.
pub const EDITOR: [View; 6] = [
    View::TriggerVolumes,
    View::KillVolumes,
    View::InvisibleBarriers,
    View::SpawnPoints,
    View::NetgameFlags,
    View::Nav,
];

/// How far from the player the lines reach, world units: the most
/// `debug.view` takes, as a free or editor camera looks well past the
/// game's default of 48.
pub const RANGE: u16 = *debug::RANGE.end();

/// Which overlays are on, and what the own game has been told of them.
#[derive(Debug)]
pub struct Sync {
    on: [bool; View::COUNT],
    selection: bool,
    /// The pairing the set was last sent to; `None` before any, or after
    /// the game was gone, so the next one is sent the whole set.
    sent_to: Option<u64>,
    /// Kinds toggled since the set was sent, in order.
    changed: Vec<View>,
}

impl Default for Sync {
    fn default() -> Self {
        let mut on = [false; View::COUNT];
        for view in EDITOR {
            on[view as usize] = true;
        }
        Self { on, selection: true, sent_to: None, changed: Vec::new() }
    }
}

impl Sync {
    pub fn is_on(&self, view: View) -> bool {
        self.on[view as usize]
    }

    /// Turn `view` on or off; the next [`Sync::step`] tells the game.
    pub fn set(&mut self, view: View, on: bool) {
        if self.on[view as usize] != on {
            self.on[view as usize] = on;
            self.changed.retain(|&v| v != view);
            self.changed.push(view);
        }
    }

    /// The selection's marks (`editor.marks`, sent by `play::presence`).
    pub fn selection(&self) -> bool {
        self.selection
    }

    pub fn set_selection(&mut self, on: bool) {
        self.selection = on;
    }

    /// The views that are on, in [`View::ALL`]'s order.
    pub fn on(&self) -> impl Iterator<Item = View> + '_ {
        View::ALL.into_iter().filter(|&v| self.is_on(v))
    }

    /// The own game was not there this frame: the next one is told the
    /// whole set.
    pub fn forget(&mut self) {
        self.sent_to = None;
        self.changed.clear();
    }

    /// Once a frame, with the pairing the own game is on: a new game gets
    /// the range and every kind that is on (its own start with all off);
    /// the same game gets one `debug.view` per toggle. The calls sent.
    pub fn step(&mut self, game: &mut dyn Link, pairing: u64) -> Result<usize, String> {
        if self.sent_to != Some(pairing) {
            self.changed.clear();
            game.call(debug::method::VIEW, json!({"range": RANGE}))?;
            let mut sent = 1;
            for view in self.on().collect::<Vec<_>>() {
                game.call(debug::method::VIEW, toggle(view, true))?;
                sent += 1;
            }
            self.sent_to = Some(pairing);
            return Ok(sent);
        }
        let mut sent = 0;
        while let Some(&view) = self.changed.first() {
            game.call(debug::method::VIEW, toggle(view, self.is_on(view)))?;
            self.changed.remove(0);
            sent += 1;
        }
        Ok(sent)
    }
}

fn toggle(view: View, on: bool) -> Value {
    json!({"name": view.name(), "on": on})
}

/// The real game's link: the call goes to the link's thread and its answer
/// is not held up for.
struct Queued<'a>(&'a Play);

impl Link for Queued<'_> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.0.call(method, params, Purpose::Control("overlays"));
        Ok(Value::Null)
    }
}

impl Play {
    /// Once a frame: the panel's overlays, over the own game's link in
    /// editor mode. With no such game offering `debug.view` there is
    /// nothing to send, and the next one is told the whole set.
    pub(super) fn drive_overlays(&mut self, app: &mut App) {
        let up = self.is_paired()
            && self.child_endpoint.is_some()
            && self.endpoint() == self.child_endpoint.as_ref()
            && self.own_game.as_ref().is_some_and(|(_, editor)| *editor)
            && self.has_method(debug::method::VIEW);
        if !up {
            app.pairing.overlays.forget();
            return;
        }
        if let Err(why) = app.pairing.overlays.step(&mut Queued(self), self.pairing_id) {
            app.error(why);
        }
    }
}

#[cfg(test)]
mod tests;
