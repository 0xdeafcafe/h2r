//! What the Model screen has in the browser where the native build edits a
//! mesh or writes a package: each pane says that it is not here, and why.

use super::{Desk, Facts};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::{Cell, Cx};

/// Shape: the model stands there and can be turned, and nothing of it can
/// be changed.
pub(super) mod shape {
    use scenario_edit::geometry::Camera;

    use super::{Cell, Cx, Desk, Facts, Icon, feedback};
    use crate::ui::kit::marks::Over;
    use crate::ui::kit::touch::Touch;

    const WHY: &str = "The mesh tools keep their work in a package, and the page has none";

    /// Where the picture is looked at from, and where it lies.
    pub(in super::super) struct Eye {
        pub camera: Camera,
        pub aspect: f32,
        pub corner: [f32; 2],
        pub room: [f32; 2],
        pub bounds: ([f32; 3], [f32; 3]),
    }

    #[derive(Default)]
    pub(in super::super) struct Shape;

    impl Shape {
        pub(in super::super) fn look(&mut self, _: &mut Cx<'_, '_>, _: &Facts, _: &mut Desk) {}

        pub(in super::super) fn leave(&mut self, _: &mut crate::app::App) {}

        pub(in super::super) fn has_keys(&self) -> bool {
            false
        }

        pub(in super::super) fn holds(&self) -> bool {
            false
        }

        /// A drag turns the picture: there is nothing to pick.
        pub(in super::super) fn turns(&self) -> bool {
            true
        }

        pub(in super::super) fn part(&self) -> Option<String> {
            None
        }

        pub(in super::super) fn facts(&self) -> Option<(String, String)> {
            None
        }

        pub(in super::super) fn draw(&mut self, _: &mut Cx<'_, '_>, _: &mut Desk, _: &Eye, _: &Touch, _: &Over, _: Option<String>) {}

        pub(in super::super) fn tools(&mut self, _: &mut Cx<'_, '_>) {}

        pub(in super::super) fn strip(&mut self, _: &mut Cx<'_, '_>) {}

        pub(in super::super) fn cells(&self, _: &Facts, _: &mut Vec<Cell>) {}

        pub(in super::super) fn hint(&self) -> String {
            format!("Not in the browser. {WHY}.")
        }

        pub(in super::super) fn wrapped(&mut self, cx: &mut Cx<'_, '_>) {
            feedback::empty(cx.ui, "model-wrap-none", Icon::Mesh, "Not in the browser", WHY, None, cx.room);
        }

        pub(in super::super) fn side(&mut self, cx: &mut Cx<'_, '_>, _: &Facts, _: &mut Desk) {
            feedback::empty(cx.ui, "model-shape-none", Icon::Mesh, "Not in the browser", WHY, None, cx.room);
        }
    }
}

/// The Bring clips pane.
pub(super) mod port {
    use super::{Cx, Facts, Icon, feedback};

    #[derive(Default)]
    pub(in super::super) struct Ports;

    impl Ports {
        pub(in super::super) fn draw(&mut self, cx: &mut Cx<'_, '_>, _: &Facts) {
            let why = "The clips it makes are kept in a package, and the page has none";
            feedback::empty(cx.ui, "model-port-none", Icon::Download, "Not in the browser", why, None, cx.room);
        }
    }
}
