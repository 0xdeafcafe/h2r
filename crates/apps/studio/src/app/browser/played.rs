//! What the player (`app::anim::player`) takes of the session's animation
//! documents (`app/anim/played.rs`): a page opens none.

use map::TagId;
use tags::anim_sample::Pose;

use super::App;
use super::anim::{AnimError, AnimSummary};

impl App {
    pub(crate) fn played_docs(&self, _: TagId) -> Vec<(u64, AnimSummary)> {
        Vec::new()
    }

    pub(crate) fn played_frames(&self, _: u64) -> Option<usize> {
        None
    }

    pub(crate) fn played_revision(&self, _: u64) -> Option<u64> {
        None
    }

    pub(crate) fn played_pose(&self, _: u64, _: f32) -> Result<(Pose, Vec<Option<String>>), AnimError> {
        Err(AnimError::Refused("a page opens no animation of its own".to_owned()))
    }
}
