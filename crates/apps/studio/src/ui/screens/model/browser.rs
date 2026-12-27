//! What the Model screen has in the browser where the native build makes a
//! model of a file, or clips of another's: each says that it is not here,
//! and why.

use super::{Desk, Facts};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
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

/// Putting a model together of pieces, which `App::mesh_refusal` rests.
pub(super) mod build {
    use map::TagId;

    use super::{Cx, Desk};
    use crate::app::App;

    pub(in super::super) const HINT: &str = "";

    #[derive(Default)]
    pub(in super::super) struct Build;

    /// None is ever shown.
    pub(in super::super) fn shows(_: &App, _: TagId) -> bool {
        false
    }

    impl Build {
        pub(in super::super) fn begin(&mut self, _: &mut Cx<'_, '_>, _: &mut Desk, _: TagId) {}

        pub(in super::super) fn document(&mut self, _: &mut Cx<'_, '_>, _: &mut Desk) {}

        pub(in super::super) fn side(&mut self, _: &mut Cx<'_, '_>, _: &mut Desk) {}
    }
}

/// The Bring clips pane.
pub(super) mod port {
    use super::{Cx, Facts, Icon, feedback};

    #[derive(Default)]
    pub(in super::super) struct Ports;

    impl Ports {
        pub(in super::super) fn draw(&mut self, cx: &mut Cx<'_, '_>, _: &Facts) {
            let why = "The clips it makes are new tags, which a package's build adds to a level";
            feedback::empty(cx.ui, "model-port-none", Icon::Download, "Not in the browser", why, None, cx.room);
        }
    }
}
