//! What the Model screen has in the browser where the native build edits a
//! mesh or writes a package: each pane says that it is not here, and why.

use super::{Bench, Desk, Facts};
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

    const WHY: &str = "What the mesh tools make is a new tag, which a package's build adds to a level";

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

        /// The material its pane is on, of which there is none.
        pub(in super::super) fn wrapped(&mut self, cx: &mut Cx<'_, '_>, _: &mut super::lay::Look) -> Option<u16> {
            feedback::empty(cx.ui, "model-wrap-none", Icon::Mesh, "Not in the browser", WHY, None, cx.room);
            None
        }

        pub(in super::super) fn side(&mut self, cx: &mut Cx<'_, '_>, _: &Facts, _: &mut Desk) {
            feedback::empty(cx.ui, "model-shape-none", Icon::Mesh, "Not in the browser", WHY, None, cx.room);
        }
    }
}

/// Bumps: the model stands there and can be turned.
pub(super) mod bumps {
    use scenario_edit::native_view::preview::Matrix;

    use super::shape::Eye;
    use super::{Cell, Cx, Desk, Facts, Icon, feedback};
    use crate::ui::kit::marks::Over;
    use crate::ui::kit::stage::StageHit;

    const WHY: &str = "The shapes it bumps with are new tags, which a package's build adds to a level";

    #[derive(Default)]
    pub(in super::super) struct Bench;

    impl Bench {
        pub(in super::super) fn look(&mut self, _: &mut Cx<'_, '_>, _: &Facts) {}

        pub(in super::super) fn leave(&mut self) {}

        pub(in super::super) fn holds(&self) -> bool {
            false
        }

        pub(in super::super) fn tools(&mut self, _: &mut Cx<'_, '_>, _: &Facts, _: &mut Desk) {}

        pub(in super::super) fn draw(&mut self, _: &mut Cx<'_, '_>, _: &mut Desk, _: &Eye, _: &[Matrix], _: &StageHit, _: &Over) {}

        pub(in super::super) fn table(&mut self, cx: &mut Cx<'_, '_>, _: &Facts, _: &mut Desk) {
            feedback::empty(cx.ui, "model-bumps-none", Icon::Collide, "Not in the browser", WHY, None, cx.room);
        }

        pub(in super::super) fn side(&mut self, cx: &mut Cx<'_, '_>, _: &mut Desk) {
            feedback::empty(cx.ui, "model-bumps-side-none", Icon::Collide, "Not in the browser", WHY, None, cx.room);
        }

        pub(in super::super) fn cells(&self, _: &mut Vec<Cell>) {}

        pub(in super::super) fn hint(&self) -> String {
            format!("Not in the browser. {WHY}.")
        }
    }
}

/// How a picture lies on the model: the picture is not drawn that way, and
/// the pane says so.
pub(super) mod lay {
    use std::sync::Arc;

    use dear_imgui_rs::Ui;
    use scenario_edit::geometry::Camera;
    use scenario_edit::native_view::preview::Piece;

    use super::laid::{Shown, Skinned};
    use super::{Bench, Cx, Desk, Facts, Icon, feedback};
    use crate::ui::kit::marks::Over;

    /// The model has one look here, its own.
    #[derive(Default)]
    pub(in super::super) struct Look;

    #[derive(Default)]
    pub(in super::super) struct Ways {
        pub look: Look,
    }

    #[derive(Default)]
    pub(in super::super) struct Lay {
        pub ways: Ways,
        pub near: Option<bool>,
    }

    impl Lay {
        pub(in super::super) fn live(&self, _: &Ui) -> bool {
            false
        }

        pub(in super::super) fn picks(&self, _: &Ui, _: Bench) -> bool {
            false
        }

        pub(in super::super) fn shown(&self, _: &mut Cx<'_, '_>) -> Option<(String, Shown)> {
            None
        }

        pub(in super::super) fn over(&mut self, _: Option<(u32, u16)>) {}

        pub(in super::super) fn pick(&mut self, _: Option<(u32, u16)>, _: Option<&str>) {}

        pub(in super::super) fn on_model(&mut self, _: &Ui, _: &Over, _: &Skinned, _: &Camera, _: f32) {}

        pub(in super::super) fn looks_at(&mut self, _: &Skinned) -> Option<Option<([f32; 3], [f32; 3])>> {
            None
        }

        pub(in super::super) fn beside(&mut self, _: &mut Cx<'_, '_>, _: &Facts, _: &Desk, _: Option<Arc<Piece>>, _: Option<u16>) {}

        pub(in super::super) fn draw(&mut self, cx: &mut Cx<'_, '_>, _: &Facts, _: &Desk, _: Option<Arc<Piece>>) {
            let why = "How a picture lies on the model is in the app you install";
            feedback::empty(cx.ui, "model-lay-none", Icon::Picture, "Not in the browser", why, None, cx.room);
        }
    }
}

/// What [`lay`] would draw the model as, and find its faces by.
pub(super) mod laid {
    use scenario_edit::geometry::Camera;
    use scenario_edit::native_view::preview::{Matrix, Piece};

    use crate::app::model_view::Posed;
    use crate::app::model_view::raster::Canvas;

    /// There is none.
    pub(in super::super) enum Shown {}

    impl Shown {
        pub(in super::super) fn draw(&self, _: &Posed, _: &Camera, _: [u32; 2]) -> Canvas {
            match *self {}
        }
    }

    pub(in super::super) struct Skinned;

    impl Skinned {
        pub(in super::super) fn new(_: &Piece, _: &[Matrix]) -> Self {
            Self
        }

        pub(in super::super) fn at(&self, _: &Camera, _: f32, _: [f32; 2]) -> Option<(u32, u16, f32)> {
            None
        }
    }
}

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
