//! What the Model screen has in the browser where `h2studio` puts a model
//! together of pieces: the reason it is not here (`web/gated.rs`).

use map::TagId;

use super::Desk;
use crate::app::App;
use crate::ui::shell::Cx;

pub(super) const HINT: &str = "";

/// Why the way to it rests.
pub(super) const REFUSAL: Option<&str> =
    Some("Not in the browser: h2studio reads the pieces out of the game's models. Bring in a model, or start from one in the game");

#[derive(Default)]
pub(super) struct Build;

/// None is ever shown.
pub(super) fn shows(_: &App, _: TagId) -> bool {
    false
}

impl Build {
    /// Never, as [`REFUSAL`] rests its card.
    pub(super) fn begin(&mut self, _: &mut Cx<'_, '_>, _: &mut Desk, _: TagId) {}

    pub(super) fn document(&mut self, _: &mut Cx<'_, '_>, _: &mut Desk) {}

    pub(super) fn side(&mut self, _: &mut Cx<'_, '_>, _: &mut Desk) {}
}
