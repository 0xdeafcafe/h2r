//! This build cannot pair with a game. No reads or simulated values.
use super::{App, script_live::Live};

#[derive(Default)]
pub(crate) struct Sampler;

impl Live {
    pub(crate) fn update(&mut self, _app: &mut App) {
        self.note = "Live script values need desktop Studio";
    }
}
