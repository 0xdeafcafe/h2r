//! The **Steer in 3D** button of a field that places something over a model
//! (`crate::app::steer`): a marker's place, the name of a unit's marker, a
//! point of a camera's track. It asks for the dialog
//! (`crate::ui::screens::tag::steer`), which the Tag screen draws.

use dear_imgui_rs::Ui;

use super::{Cx, RUN_GAP, Row};
use crate::app::steer;
use crate::ui::kit::popup_anchor::keep_last_item;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::steer_button;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len};
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::end_at;

/// The button's place at the right of a field, and the room it leaves.
#[derive(Clone, Copy)]
pub(super) struct Beside {
    /// What the field itself has of the width.
    pub width: f32,
    tool: Area,
    /// It has its words, not its icon alone.
    words: bool,
}

/// The button beside a field that needs `least` of `width`.
fn beside(ui: &Ui, width: f32, least: f32) -> Beside {
    let long = steer_button("steer", None).natural(ui);
    let words = width >= least + long + RUN_GAP;
    let mut dock = Dock::new(ui, Area::here(ui, [width, size::field()]));
    let tool = dock.gap(RUN_GAP).cut(Edge::Right, Len::Is(if words { long } else { size::FIELD }));
    Beside { width: dock.rest().width().max(1.0), tool, words }
}

impl Cx<'_, '_> {
    pub(super) fn steers(&self, r: &Row) -> bool {
        self.form && self.doc.tag(self.tag).is_some_and(|t| steer::steers(t.group, &r.path))
    }

    /// Room for the button beside `r`'s field, when it has one.
    pub(super) fn steer_room(&self, r: &Row, width: f32, least: f32) -> Option<Beside> {
        self.steers(r).then(|| beside(self.ui, width, least))
    }

    /// The button, of the field that starts at `start`. The field stays the
    /// item drawn last.
    pub(super) fn steer_beside(&mut self, r: &Row, _start: [f32; 2], room: Beside) {
        let ui = self.ui;
        if room.tool.is_empty() {
            return;
        }
        let pressed = keep_last_item(|| {
            // The field can wrap. Restore its measured end after drawing the dock.
            let end = ui.cursor_screen_pos();
            let pressed = room.tool.draw(ui, |area| {
                if room.words {
                    steer_button("steer", r.read_only).width(area.width()).show(ui)
                } else {
                    Tool::new("steer", Icon::Steer, "Steer in 3D", "Places it and turns it over the model")
                        .side(area.width()).off(r.read_only).show(ui)
                }
            }).unwrap_or(false);
            end_at(ui, end);
            pressed
        });
        // It is the row's last part.
        let last = self.st.cursor.last_part();
        self.part(r, last, room.tool.corners().0, room.tool.width());
        if pressed || (r.read_only.is_none() && last > 0 && self.part_pressed(r) == Some(last)) {
            self.ask_steer(r);
        }
    }

    pub(super) fn ask_steer(&mut self, r: &Row) {
        self.st.steer = Some((self.tag, r.path.clone()));
    }
}
