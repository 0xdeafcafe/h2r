//! What the Model screen has in the browser where the native build edits a
//! mesh or writes a package: each pane says that it is not here, and why.

use super::Facts;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::Cx;

/// The Shape pane.
pub(super) fn shape(cx: &mut Cx<'_, '_>) {
    let why = "The mesh tools keep their work in a package, and the page has none";
    feedback::empty(cx.ui, "model-shape-none", Icon::Mesh, "Not in the browser", why, None, cx.room);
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
