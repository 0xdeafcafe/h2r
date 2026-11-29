//! The Game panel's cameras on the own game's `render.view`
//! (docs/editor/game-view.md, "Own mode", "Cameras").
//!
//! * **Player**: the game's own first-person view; `render.view` is reset.
//! * **Free**: a private world view, placed once (at the viewport's eye, or
//!   where `game.camera` says) and then left where it is.
//! * **Editor**: the free view driven by the viewport's eye. The eye is sent
//!   once a frame at most, and only when it changed since the last send.
//!
//! [`Sync::step`] is the whole policy over a [`Link`], so tests drive it with
//! the invented game (`play::testing::StageGame`); `Play::drive_camera` runs
//! it once a frame over the real link without waiting on the answer.

use agent_proto::{ViewParams, method};
use scenario_edit::geometry::{Camera, Vec3};
use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;
use super::stage::Link;
use crate::App;

/// The panel's camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Player,
    Free,
    Editor,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Player, Self::Free, Self::Editor];

    pub fn name(self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Free => "free",
            Self::Editor => "editor",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Player => "Player",
            Self::Free => "Free",
            Self::Editor => "Editor",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// An eye in the conventions of `render.view`: radians, yaw about +z from
/// +x towards +y, pitch up positive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub eye: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}

impl Pose {
    /// The pose the viewport's camera draws from, or `None` when it is not
    /// finite.
    pub fn of(camera: &Camera) -> Option<Self> {
        let forward = camera.forward();
        let pose = Self {
            eye: camera.eye(),
            yaw: forward[1].atan2(forward[0]),
            pitch: forward[2]
                .clamp(-1.0, 1.0)
                .asin()
                .clamp(-ViewParams::PITCH_LIMIT, ViewParams::PITCH_LIMIT),
        };
        (pose.eye.iter().all(|v| v.is_finite()) && pose.yaw.is_finite() && pose.pitch.is_finite()).then_some(pose)
    }

    /// The `render.view` params.
    pub fn params(&self) -> Value {
        json!({"eye": self.eye, "yaw": self.yaw, "pitch": self.pitch})
    }
}

/// What the panel's camera has sent to the game.
#[derive(Debug, Default)]
pub struct Sync {
    mode: Mode,
    /// A choice not yet sent: the explicit placement `game.camera` gave a
    /// Free view, if any.
    due: Option<Option<Pose>>,
    /// The pose the game last drew from `render.view`; `None` after a reset
    /// or before any.
    sent: Option<Pose>,
}

impl Sync {
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Choose `mode`; the next [`Sync::step`] sends it. `place` is where a
    /// Free view starts (default: the viewport's eye).
    pub fn choose(&mut self, mode: Mode, place: Option<Pose>) {
        self.mode = mode;
        self.due = Some(place);
        self.sent = None;
    }

    /// The game was not there this frame (or is a new one): whatever it
    /// drew from is gone, so Editor sends again when it is back.
    pub fn forget(&mut self) {
        self.sent = None;
        // A private view a new game does not have is placed again.
        if self.mode != Mode::Player && self.due.is_none() {
            self.due = Some(None);
        }
    }

    /// Once a frame, with the viewport's `eye`: send what the mode needs,
    /// at most one `render.view`. `Ok(true)` when one was sent.
    pub fn step(&mut self, game: &mut dyn Link, eye: Option<Pose>) -> Result<bool, String> {
        if let Some(place) = self.due.take() {
            let pose = match self.mode {
                Mode::Player => None,
                _ => match place.or(eye) {
                    Some(pose) => Some(pose),
                    // No eye to place yet: try again next frame.
                    None => {
                        self.due = Some(place);
                        return Ok(false);
                    }
                },
            };
            let params = pose.map_or_else(|| json!({"reset": true}), |p| p.params());
            if let Err(why) = game.call(method::RENDER_VIEW, params) {
                self.due = Some(place);
                return Err(why);
            }
            self.sent = pose;
            return Ok(true);
        }
        let Some(pose) = eye.filter(|_| self.mode == Mode::Editor) else {
            return Ok(false);
        };
        if self.sent == Some(pose) {
            return Ok(false);
        }
        game.call(method::RENDER_VIEW, pose.params())?;
        self.sent = Some(pose);
        Ok(true)
    }
}

/// The real game's link: the call goes to the link's thread and its answer
/// is not held up for.
struct Queued<'a>(&'a Play);

impl Link for Queued<'_> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.0.call(method, params, Purpose::Control("camera"));
        Ok(Value::Null)
    }
}

impl Play {
    /// Once a frame: the panel's camera, over the own game's link. With no
    /// own game paired that offers `render.view` there is nothing to send,
    /// and the next one is told the camera again.
    pub(super) fn drive_camera(&mut self, app: &mut App) {
        let up = self.is_paired()
            && self.child_endpoint.is_some()
            && self.endpoint() == self.child_endpoint.as_ref()
            && self.has_method(method::RENDER_VIEW);
        if !up {
            app.pairing.view.forget();
            return;
        }
        let eye = Pose::of(app.session.camera());
        if let Err(why) = app.pairing.view.step(&mut Queued(self), eye) {
            app.error(why);
        }
    }
}

#[cfg(test)]
mod tests;
