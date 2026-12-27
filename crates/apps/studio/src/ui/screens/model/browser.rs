//! What the Model screen has in the browser where the native build makes a
//! model of a file: it says that it is not here, and why.

use super::Desk;
use crate::ui::shell::Cx;

/// Bringing in a model of a file, which `App::mesh_refusal` rests.
pub(super) mod bring {
    use map::TagId;

    use super::{Cx, Desk};
    use crate::app::App;

    pub(in super::super) const HINT: &str = "";

    pub(in super::super) fn begin(_: &mut Cx<'_, '_>, _: &mut Desk, _: TagId) {}

    /// None is ever shown.
    pub(in super::super) fn shows(_: &App, _: TagId) -> bool {
        false
    }

    pub(in super::super) fn draw(_: &mut Cx<'_, '_>, _: &mut Desk, _: TagId) {}
}
