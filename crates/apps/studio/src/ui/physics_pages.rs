//! The physics lab as the World's Playtest pane holds it: the running
//! game's bodies (`ui::physics_lab`), and the shapes a model collides with.

use dear_imgui_rs::Ui;

use super::{controls, modeling, physics_lab};
use crate::app::{Action, App};
use crate::theme;

#[derive(Default)]
pub(super) struct PhysicsPages {
    shapes: modeling::physics::Panel,
    editing: bool,
}

impl PhysicsPages {
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        if let Some(page) = controls::segmented(ui, &["Simulation", "Shapes"], "physics-page", usize::from(self.editing)) {
            self.editing = page == 1;
        }
        if self.editing {
            theme::panel_body(ui, "##physics-editor", || self.shapes.editor(ui, app, actions));
        } else {
            physics_lab::draw(ui, app, actions);
        }
    }
}
