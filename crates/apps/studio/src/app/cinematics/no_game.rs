//! The browser's `game.rs` and `seek.rs`: no game runs beside a page, so
//! nothing is seeked, looked through or possessed, and each call says so.
//! What the timeline plays is Studio's own picture of the level.

use agent_proto::RpcError;
use scenario_edit::BlockKind;
use serde_json::Value;

use super::Placed;
use crate::app::{Action, App};

/// Why, in the sentence of the call that failed.
const NO_GAME: &str = "a page has no running game: h2studio plays a cinematic in it";

fn none() -> RpcError {
    RpcError::new(agent_proto::code::UNAVAILABLE, NO_GAME)
}

pub(super) fn game_call(_: &mut App, _method: &str, _params: Value) -> Result<Value, RpcError> {
    Err(none())
}

pub(super) fn play_on(_: &mut App, _name: &str) -> Result<Value, RpcError> {
    Err(none())
}

pub(super) fn stop_on(_: &mut App, _name: Option<&str>) -> Result<Value, RpcError> {
    Err(none())
}

/// The seeks of a game: none.
pub mod seek {
    #[derive(Debug, Default)]
    pub struct Driver;

    impl Driver {
        pub fn busy(&self) -> bool {
            false
        }

        pub fn invalidate(&mut self) {}
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Pick placement `index` of `block` and bring it into view.
    pub(super) fn cinematic_go_to(&mut self, block: BlockKind, index: usize) {
        self.dispatch(Action::Select(Some((block, index))));
        self.dispatch(Action::FocusSelected);
    }

    pub(super) fn cinematic_paired(&self) -> bool {
        false
    }

    pub fn cinematic_can_look(&self) -> bool {
        false
    }

    pub(super) fn cinematic_game_eye(&mut self, _: Option<Placed>) {}

    pub fn cinematic_seek_follow(&mut self, _live: bool) {}

    pub fn cinematic_seek_to(&mut self, _tick: u32, _live: bool) {}

    pub fn cinematic_seek_play(&mut self, _tick: u32) {}

    pub fn cinematic_seek_pump(&mut self) -> bool {
        false
    }

    pub fn cinematic_seek_restore(&mut self) -> Result<(), String> {
        Err(NO_GAME.to_owned())
    }
}
