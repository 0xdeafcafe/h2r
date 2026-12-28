//! The running game, as the cinematics ask of it: whether one is there,
//! what its camera looks through, and the calls (`cinematic.*`, `unit.*`).
//! The browser's Studio has none: `no_game.rs`.

use scenario_edit::BlockKind;

use super::Placed;
pub(super) use crate::api::cinematics::{game_call, play_on, stop_on};
use crate::app::{Action, App, Selection};
use crate::play::camera::{Mode, Pose};

impl Placed {
    /// The Game panel's free view from here. The view has no roll, and
    /// its pitch stops short of straight up and down.
    pub fn pose(&self) -> Pose {
        let limit = agent_proto_render::ViewParams::PITCH_LIMIT;
        Pose {
            eye: self.position,
            yaw: self.orientation[0],
            pitch: self.orientation[1].clamp(-limit, limit),
            // A Halo 2 camera point holds no lens; the script's
            // camera_set_field_of_view is slice 3.
            fov: crate::camera::DEFAULT_FOV,
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Pick placement `index` of `block` and bring it into view.
    pub(super) fn cinematic_go_to(&mut self, block: BlockKind, index: usize) {
        self.dispatch(Action::GoTo(Selection::Placement(block, index)));
    }

    /// Whether a game is paired.
    pub(super) fn cinematic_paired(&self) -> bool {
        self.pairing.published.as_ref().is_some_and(|s| s["state"] == "connected")
    }

    /// Whether Studio's own game is there to look through.
    pub fn cinematic_can_look(&self) -> bool {
        self.pairing.link.as_deref().is_some_and(|l| l.own.as_ref().is_some_and(|own| own.running))
    }

    /// Have the Game panel draw from `placed`, or give the view back to the
    /// player.
    pub(super) fn cinematic_game_eye(&mut self, placed: Option<Placed>) {
        match placed {
            Some(placed) => self.pairing.view.choose(Mode::Free, Some(placed.pose())),
            None => self.pairing.view.choose(Mode::Player, None),
        }
    }
}
